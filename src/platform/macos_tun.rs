//! Concord's privileged mode only accepts an authenticated embedded session.
//! The bundled executable stays unprivileged for validation and local-only use.
use super::Process;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
const IPC: &str = "无法建立 Concord 安全会话，请检查内核版本。";
const AUTH: &str = "TUN 授权未完成，请使用管理员账户重试。";
const WAIT: Duration = Duration::from_millis(50);

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0; N];
    getrandom::fill(&mut buf).map_err(|_| IPC)?;
    Ok(buf)
}
fn token() -> Result<String> {
    Ok(random::<16>()?.iter().map(|b| format!("{b:02x}")).collect())
}

fn send(stream: &mut TcpStream, bytes: &[u8]) -> Result<()> {
    let len = u32::try_from(bytes.len()).map_err(|_| IPC)?;
    stream
        .write_all(&len.to_le_bytes())
        .and_then(|_| stream.write_all(bytes))
        .map_err(|_| IPC)
}
fn read(stream: &mut TcpStream, limit: usize) -> Result<Vec<u8>> {
    let mut header = [0; 4];
    stream.read_exact(&mut header).map_err(|_| IPC)?;
    let len = u32::from_le_bytes(header) as usize;
    if len > limit {
        return Err(IPC);
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).map_err(|_| IPC)?;
    Ok(bytes)
}

fn authenticate(stream: &mut TcpStream, key: &[u8]) -> Result<()> {
    let peer = read(stream, 16)?;
    if peer.len() != 16 {
        return Err(IPC);
    }
    let nonce = random::<16>()?;
    let proof = |role| -> Result<Hmac<Sha256>> {
        let mut mac = Hmac::new_from_slice(key).map_err(|_| IPC)?;
        mac.update(b"concord-ipc/1");
        mac.update(&[role]);
        mac.update(&peer);
        mac.update(&nonce);
        Ok(mac)
    };
    let mut reply = nonce.to_vec();
    reply.extend_from_slice(&proof(2)?.finalize().into_bytes());
    send(stream, &reply)?;
    proof(1)?.verify_slice(&read(stream, 32)?).map_err(|_| IPC)
}

fn rpc(stream: &mut TcpStream, id: u32, method: &str, params: Value) -> Result<Value> {
    let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
    send(stream, request.to_string().as_bytes())?;
    let bytes = read(stream, 1024 * 1024).map_err(|_| "未收到 Concord 响应。")?;
    let response: Value = serde_json::from_slice(&bytes).map_err(|_| "无法解析 Concord 响应。")?;
    if response["id"] != id || response["jsonrpc"] != "2.0" {
        return Err(IPC);
    }
    response
        .get("result")
        .cloned()
        .ok_or("Concord 未能应用配置或启动内嵌服务。")
}

fn open_session(
    exe: &Path,
    home: &Path,
    api: SocketAddr,
    secret: &str,
    require_root: bool,
) -> Result<Process> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| IPC)?;
    listener.set_nonblocking(true).map_err(|_| IPC)?;
    let mut cmd = Command::new(exe);
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .current_dir(home)
        .arg(listener.local_addr().map_err(|_| IPC)?.port().to_string())
        .stdout(Stdio::null());
    let mut process = Process::spawn_with_input(&mut cmd, Stdio::piped())?;
    let key = token()?;
    writeln!(process.child.stdin.take().ok_or(IPC)?, "{key}").map_err(|_| IPC)?;
    let start = Instant::now();
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && start.elapsed() < Duration::from_secs(5)
                    && process.child.try_wait().is_ok_and(|s| s.is_none()) =>
            {
                sleep(WAIT)
            }
            _ => return Err("等待 Concord 连接失败。"),
        }
    };
    // Darwin can inherit O_NONBLOCK from the listening socket.
    stream.set_nonblocking(false).map_err(|_| IPC)?;
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).map_err(|_| IPC)?;
    stream.set_write_timeout(timeout).map_err(|_| IPC)?;
    authenticate(&mut stream, key.as_bytes()).map_err(|_| "Concord 会话认证失败。")?;
    process.session = Some(stream);
    let stream = process.session.as_mut().ok_or(IPC)?;
    let hello = rpc(
        stream,
        1,
        "core.hello",
        json!({"protocol":{"min":1,"max":1},"client":{"name":"Clash Lite","version":env!("CARGO_PKG_VERSION")}}),
    )?;
    if require_root && hello["platform"]["privileged"] != true {
        return Err(AUTH);
    }
    rpc(
        stream,
        2,
        "core.init",
        json!({"home":home.to_str().ok_or(IPC)?}),
    )?;
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|_| IPC)?;
    rpc(
        stream,
        3,
        "config.apply",
        json!({"host":{"externalController":api.to_string(),"secret":secret}}),
    )?;
    rpc(stream, 4, "engine.start", json!({}))?;
    Ok(process)
}

// The embedded controller deliberately rejects REST patches to TUN.
// Session serializes these calls on the service thread, including rollback.
impl Process {
    pub(crate) fn set_tun(&self, enable: bool) -> Result<()> {
        let mut stream = self
            .session
            .as_ref()
            .ok_or(AUTH)?
            .try_clone()
            .map_err(|_| IPC)?;
        let fail = if enable {
            "TUN 启动失败，请检查系统授权或其他 VPN。"
        } else {
            "无法确认 TUN 已关闭，请停止服务并检查网络。"
        };
        let id = u32::from_le_bytes(random()?);
        rpc(
            &mut stream,
            id,
            "config.patch",
            json!({"tun":{"enable":enable,"autoRoute":true,"device":"ClashLite"}}),
        )
        .map_err(|_| fail)?;
        let state =
            rpc(&mut stream, id.wrapping_add(1), "config.general", json!({})).map_err(|_| fail)?;
        let tun = &state["tun"];
        if tun["enable"] != enable
            || (enable
                && (tun["autoRoute"] != true
                    || tun["autoDetectInterface"] != true
                    || tun["device"] != "ClashLite"))
        {
            return Err(fail);
        }
        Ok(())
    }
}

pub(crate) fn launch(exe: &Path, home: &Path, api: SocketAddr, secret: &str) -> Result<Process> {
    crate::service::verify_core(exe)?;
    open_session(exe, home, api, secret, true)
}

// Use a separate, fixed destination. Never set setuid on a file in the
// application bundle, the checkout or the user-writable profile directory.
const HELPER: &str = "/Library/PrivilegedHelperTools/app.clashlite.desktop.concord";
const AUTHORIZE: &str = r#"on run argv
    set cmd to "/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -c " & quoted form of (item 1 of argv) & " clashlite"
    repeat with i from 2 to count argv
        set cmd to cmd & " " & quoted form of (item i of argv)
    end repeat
    do shell script cmd with administrator privileges with prompt "Clash Lite 将安装仅供管理员运行的特权 Concord 内核，以便以后直接切换 TUN。更新内核后可能需要重新授权。"
end run"#;

// Only the pinned bytes are installed. Stage in the protected target directory
// so replacement is atomic and a failed update leaves the previous copy intact.
const INSTALL: &str = r#"
set -eu
umask 077
parent=/Library/PrivilegedHelperTools
[ ! -L "$parent" ]
if [ ! -e "$parent" ]; then /bin/mkdir -m 755 "$parent"; fi
[ "$(/usr/bin/stat -f '%u:%Lp' "$parent")" = 0:755 ]
dest="$parent/app.clashlite.desktop.concord"
[ ! -L "$dest" ] && [ ! -d "$dest" ] || exit 1
dir=$(/usr/bin/mktemp -d "$parent/.clashlite.XXXXXXXX")
trap '/bin/rm -f "$dir/concord"; /bin/rmdir "$dir"' EXIT
trap 'exit 1' HUP INT TERM
/usr/bin/head -c 67108864 < "$1" > "$dir/concord"
digest=$(/usr/bin/shasum -a 256 "$dir/concord")
[ "${digest%% *}" = "$2" ]
/usr/sbin/chown root:admin "$dir/concord"
/bin/chmod 4750 "$dir/concord"
/bin/mv -f "$dir/concord" "$dest"
"#;

#[derive(Clone)]
pub(crate) struct Grant {
    pub(crate) exe: PathBuf,
}

impl Grant {
    #[cfg(test)]
    pub(crate) fn unprivileged(exe: PathBuf) -> Self {
        Self { exe }
    }

    fn administrator() -> bool {
        Command::new("/usr/bin/id")
            .arg("-G")
            .output()
            .is_ok_and(|groups| {
                groups.status.success()
                    && String::from_utf8_lossy(&groups.stdout)
                        .split_whitespace()
                        .any(|g| g == "80")
            })
    }

    pub(crate) fn installed() -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let exe = PathBuf::from(HELPER);
        let parent = exe.parent()?.symlink_metadata().ok()?;
        let meta = exe.symlink_metadata().ok()?;
        if !parent.is_dir()
            || parent.uid() != 0
            || parent.mode() & 0o022 != 0
            || !meta.is_file()
            || meta.uid() != 0
            || meta.gid() != 80
            || meta.nlink() != 1
            || meta.mode() & 0o7777 != 0o4750
            || !Self::administrator()
            || crate::service::verify_core(&exe).is_err()
        {
            return None;
        }
        Some(Self { exe })
    }

    pub(crate) fn request(source: &Path) -> Result<Self> {
        crate::service::verify_core(source)?;
        if let Some(grant) = Self::installed() {
            return Ok(grant);
        }
        if !Self::administrator() {
            return Err("开启 TUN 需要使用 macOS 管理员账户。");
        }
        let mut child = Command::new("/usr/bin/osascript")
            .args(["-e", AUTHORIZE, "--", INSTALL])
            .arg(source)
            .arg(env!("CONCORD_SHA256"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| AUTH)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            if let Some(status) = child.try_wait().map_err(|_| AUTH)? {
                if !status.success() {
                    return Err(AUTH);
                }
                return Self::installed().ok_or("TUN 内核安装后校验失败，请重新授权。");
            }
            sleep(Duration::from_millis(150));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(AUTH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_forged_proof_and_oversized_frames() {
        for forged in [true, false] {
            let socket = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let mut client = TcpStream::connect(socket.local_addr().unwrap()).unwrap();
            let (mut server, _) = socket.accept().unwrap();
            if forged {
                send(&mut client, &[1; 16]).unwrap();
                send(&mut client, &[0; 32]).unwrap();
            } else {
                client.write_all(&u32::MAX.to_le_bytes()).unwrap();
            }
            assert_eq!(authenticate(&mut server, b"test"), Err(IPC));
        }
    }

    #[test]
    #[ignore = "requires pinned unprivileged Concord; never requests authorization or enables TUN"]
    fn embedded_loopback() {
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        crate::service::verify_core(&exe).unwrap();
        let home = tempfile::tempdir().unwrap();
        let bind = || TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let api = bind();
        let mixed = bind().local_addr().unwrap();
        let address = api.local_addr().unwrap();
        drop(api);
        let secret = token().unwrap();
        std::fs::write(
            home.path().join("config.yaml"),
            format!(
                "mixed-port: {}\nmode: direct\nrules: ['MATCH,DIRECT']\n",
                mixed.port()
            ),
        )
        .unwrap();
        assert_eq!(
            launch(&exe, home.path(), address, &secret).err(),
            Some(AUTH)
        );
        let mut process = open_session(&exe, home.path(), address, &secret, false).unwrap();
        process.set_tun(false).unwrap();
        let controller = crate::proxy::Controller { address, secret };
        let started = Instant::now();
        let state = loop {
            if let Ok(state) = controller.call("GET", "/configs", None) {
                break state;
            }
            assert!(started.elapsed() < Duration::from_secs(4));
            sleep(WAIT);
        };
        assert_eq!(state["tun"]["enable"], false);
        assert_eq!(state["tun"]["device"], "ClashLite");
        assert_eq!(state["mixed-port"], mixed.port());
        assert!(controller.call("GET", "/connections", None).is_ok());
        assert!(controller.call("GET", "/proxies", None).is_ok());
        assert!(crate::network::listens((process.child.id(), mixed.port())));
        // Only the test peer receives enable requests. Keep the real core and
        // an existing mixed-port connection alive throughout all four switches.
        let pid = process.child.id();
        let client = TcpStream::connect(mixed).unwrap();
        let listener = bind();
        let fake = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        fake.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let real = process.session.replace(fake).unwrap();
        let peer = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            for enabled in [true, false, true, false] {
                for method in ["config.patch", "config.general"] {
                    let req: Value =
                        serde_json::from_slice(&read(&mut socket, 2048).unwrap()).unwrap();
                    assert_eq!(req["method"], method);
                    let result = if method == "config.patch" {
                        assert_eq!(req["params"]["tun"]["enable"], enabled);
                        json!({})
                    } else {
                        json!({"tun":{"enable":enabled,"device":"ClashLite","autoRoute":true,"autoDetectInterface":true}})
                    };
                    send(
                        &mut socket,
                        json!({"jsonrpc":"2.0","id":req["id"],"result":result})
                            .to_string()
                            .as_bytes(),
                    )
                    .unwrap();
                }
            }
        });
        for enabled in [true, false, true, false] {
            process.set_tun(enabled).unwrap();
            assert_eq!(process.child.id(), pid);
            assert!(crate::network::listens((pid, mixed.port())));
        }
        peer.join().unwrap();
        process.session = Some(real);
        assert_eq!(
            controller.call("GET", "/configs", None).unwrap()["tun"]["enable"],
            false
        );
        drop(client);
        drop(process);
        assert!(TcpListener::bind(mixed).is_ok());
    }
}
