//! Concord's privileged mode only accepts an authenticated embedded session.
//! The bundled executable stays unprivileged for validation and local-only use.
use super::Process;
use crate::network::ListenerCheck;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
fn ipc() -> &'static str {
    crate::i18n::t().macos_tun.ipc
}
fn auth() -> &'static str {
    crate::i18n::t().macos_tun.auth
}
const WAIT: Duration = Duration::from_millis(50);
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TunRouteCheck {
    /// Fake-IP traffic is routed into the Concord TUN interface.
    Healthy(String),
    /// Fake-IP traffic is leaking onto another interface.
    Leaked(String),
    /// Probe unavailable or output unparseable (fail open).
    Unknown,
}

fn parse_route_interface(stdout: &str) -> Option<&str> {
    stdout.lines().find_map(|line| {
        let trimmed = line.trim();
        let rest = trimmed.strip_prefix("interface:")?;
        let iface = rest.trim();
        (!iface.is_empty()).then_some(iface)
    })
}

/// Concord gives its TUN the first address of the fake-IP range with a `/30`.
/// The probe stays inside that range and is routed through the same device.
pub(crate) fn fake_ip_route_target(range: &str) -> Option<(String, String)> {
    let (addr, prefix) = range.split_once('/')?;
    let addr: Ipv4Addr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if !(8..=30).contains(&prefix) {
        return None;
    }
    let probe = Ipv4Addr::from(u32::from(addr).checked_add(1)?);
    Some((probe.to_string(), addr.to_string()))
}

fn ifconfig_has_ipv4(stdout: &str, address: &str) -> bool {
    stdout.lines().any(|line| {
        let mut words = line.split_whitespace();
        matches!((words.next(), words.next()), (Some("inet"), Some(ip)) if ip == address)
    })
}

fn classify_route_interface(iface: &str, ifconfig: &str, address: &str) -> TunRouteCheck {
    if iface.starts_with("utun") && ifconfig_has_ipv4(ifconfig, address) {
        TunRouteCheck::Healthy(iface.to_owned())
    } else {
        TunRouteCheck::Leaked(iface.to_owned())
    }
}

/// Checks whether the kernel routes the Fake-IP probe through our TUN rather
/// than another VPN's `utun` or onto a physical interface like `en0`.
pub(crate) fn check_fake_ip_route(probe: &str, address: &str) -> TunRouteCheck {
    let Ok(output) = Command::new("/sbin/route")
        .args(["-n", "get", probe])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return TunRouteCheck::Unknown;
    };
    if !output.status.success() {
        return TunRouteCheck::Unknown;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let Some(iface) = parse_route_interface(&text) else {
        return TunRouteCheck::Unknown;
    };
    if !iface.starts_with("utun") {
        return TunRouteCheck::Leaked(iface.to_owned());
    }
    let Ok(output) = Command::new("/sbin/ifconfig")
        .arg(iface)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return TunRouteCheck::Unknown;
    };
    if !output.status.success() {
        return TunRouteCheck::Unknown;
    }
    classify_route_interface(iface, &String::from_utf8_lossy(&output.stdout), address)
}

enum RpcError {
    Timeout,
    Disconnected,
    Protocol(&'static str),
}

pub(super) struct EmbeddedSession {
    stream: TcpStream,
    next_id: u32,
    state_sub: Option<u64>,
    engine_running: bool,
    inbound_faults: Vec<String>,
}

impl EmbeddedSession {
    fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            next_id: 1,
            state_sub: None,
            engine_running: false,
            inbound_faults: Vec::new(),
        }
    }

    fn apply_state_snapshot(&mut self, snapshot: &Value) {
        if let Some(state) = snapshot["state"].as_str() {
            self.engine_running = state == "running";
        }
        if let Some(faults) = snapshot.get("faults").and_then(Value::as_array) {
            self.inbound_faults = faults
                .iter()
                .filter_map(|f| f["service"].as_str().map(str::to_owned))
                .collect();
        } else if snapshot.get("state").is_some() {
            self.inbound_faults.clear();
        }
    }

    fn rpc_with_timeout(
        &mut self,
        method: &str,
        params: Value,
        read_timeout: Duration,
    ) -> std::result::Result<Value, RpcError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        self.stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| RpcError::Disconnected)?;
        send_io(&mut self.stream, request.to_string().as_bytes())?;
        self.stream
            .set_read_timeout(Some(read_timeout))
            .map_err(|_| RpcError::Disconnected)?;
        // Drain asynchronous $/event state notifications while awaiting our reply.
        for _ in 0..64 {
            let bytes = read_io(&mut self.stream, 1024 * 1024)?;
            let response: Value = serde_json::from_slice(&bytes)
                .map_err(|_| RpcError::Protocol(crate::i18n::t().macos_tun.parse))?;
            if response.get("id").is_none() && response["method"] == "$/event" {
                let sub = response["params"]["sub"].as_u64();
                if self.state_sub.is_some()
                    && sub == self.state_sub
                    && let Some(items) = response["params"]["data"].as_array()
                {
                    for item in items {
                        self.apply_state_snapshot(item);
                    }
                }
                continue;
            }
            if response["id"] != id || response["jsonrpc"] != "2.0" {
                return Err(RpcError::Protocol(ipc()));
            }
            return response
                .get("result")
                .cloned()
                .ok_or(RpcError::Protocol(crate::i18n::t().macos_tun.apply));
        }
        Err(RpcError::Protocol(ipc()))
    }

    fn rpc(&mut self, method: &str, params: Value, read_timeout: Duration) -> Result<Value> {
        self.rpc_with_timeout(method, params, read_timeout)
            .map_err(|e| match e {
                RpcError::Timeout => crate::i18n::t().macos_tun.no_response,
                RpcError::Disconnected => crate::i18n::t().macos_tun.no_response,
                RpcError::Protocol(msg) => msg,
            })
    }

    fn has_http_fault(&self) -> bool {
        self.inbound_faults
            .iter()
            .any(|s| matches!(s.as_str(), "mixed" | "http"))
    }
}

fn classify_io(err: &std::io::Error) -> RpcError {
    match err.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => RpcError::Timeout,
        _ => RpcError::Disconnected,
    }
}

fn send_io(stream: &mut TcpStream, bytes: &[u8]) -> std::result::Result<(), RpcError> {
    let len = u32::try_from(bytes.len()).map_err(|_| RpcError::Protocol(ipc()))?;
    stream
        .write_all(&len.to_le_bytes())
        .and_then(|_| stream.write_all(bytes))
        .map_err(|e| classify_io(&e))
}

fn read_io(stream: &mut TcpStream, limit: usize) -> std::result::Result<Vec<u8>, RpcError> {
    let mut header = [0; 4];
    stream
        .read_exact(&mut header)
        .map_err(|e| classify_io(&e))?;
    let len = u32::from_le_bytes(header) as usize;
    if len > limit {
        return Err(RpcError::Protocol(ipc()));
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).map_err(|e| classify_io(&e))?;
    Ok(bytes)
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0; N];
    getrandom::fill(&mut buf).map_err(|_| ipc())?;
    Ok(buf)
}
fn token() -> Result<String> {
    Ok(random::<16>()?.iter().map(|b| format!("{b:02x}")).collect())
}

fn send(stream: &mut TcpStream, bytes: &[u8]) -> Result<()> {
    let len = u32::try_from(bytes.len()).map_err(|_| ipc())?;
    stream
        .write_all(&len.to_le_bytes())
        .and_then(|_| stream.write_all(bytes))
        .map_err(|_| ipc())
}
fn read(stream: &mut TcpStream, limit: usize) -> Result<Vec<u8>> {
    let mut header = [0; 4];
    stream.read_exact(&mut header).map_err(|_| ipc())?;
    let len = u32::from_le_bytes(header) as usize;
    if len > limit {
        return Err(ipc());
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).map_err(|_| ipc())?;
    Ok(bytes)
}

fn authenticate(stream: &mut TcpStream, key: &[u8]) -> Result<()> {
    let peer = read(stream, 16)?;
    if peer.len() != 16 {
        return Err(ipc());
    }
    let nonce = random::<16>()?;
    let proof = |role| -> Result<Hmac<Sha256>> {
        let mut mac = Hmac::new_from_slice(key).map_err(|_| ipc())?;
        mac.update(b"concord-ipc/1");
        mac.update(&[role]);
        mac.update(&peer);
        mac.update(&nonce);
        Ok(mac)
    };
    let mut reply = nonce.to_vec();
    reply.extend_from_slice(&proof(2)?.finalize().into_bytes());
    send(stream, &reply)?;
    proof(1)?
        .verify_slice(&read(stream, 32)?)
        .map_err(|_| ipc())
}

fn open_session(
    exe: &Path,
    home: &Path,
    api: SocketAddr,
    secret: &str,
    require_root: bool,
) -> Result<Process> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| ipc())?;
    listener.set_nonblocking(true).map_err(|_| ipc())?;
    let mut cmd = Command::new(exe);
    let worker_threads = std::env::var_os("TOKIO_WORKER_THREADS")
        .unwrap_or_else(|| crate::core::core_worker_threads().to_string().into());
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("TOKIO_WORKER_THREADS", worker_threads)
        .current_dir(home)
        .arg(listener.local_addr().map_err(|_| ipc())?.port().to_string())
        .stdout(Stdio::null());
    let mut process = Process::spawn_with_input_and_stderr_tail(&mut cmd, Stdio::piped())?;
    let key = token()?;
    writeln!(process.child.stdin.take().ok_or(ipc())?, "{key}").map_err(|_| ipc())?;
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
            _ => return Err(crate::i18n::t().macos_tun.wait),
        }
    };
    // Darwin can inherit O_NONBLOCK from the listening socket.
    stream.set_nonblocking(false).map_err(|_| ipc())?;
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).map_err(|_| ipc())?;
    stream.set_write_timeout(timeout).map_err(|_| ipc())?;
    authenticate(&mut stream, key.as_bytes())
        .map_err(|_| crate::i18n::t().macos_tun.session_auth)?;
    let mut session = EmbeddedSession::new(stream);
    let hello = session.rpc(
        "core.hello",
        json!({"protocol":{"min":1,"max":1},"client":{"name":"Clash Lite","version":env!("CARGO_PKG_VERSION")}}),
        Duration::from_secs(5),
    )?;
    let privileged = hello["platform"]["privileged"] == true;
    if require_root && !privileged {
        return Err(auth());
    }
    process.privileged = privileged;
    session.rpc(
        "core.init",
        json!({"home":home.to_str().ok_or(ipc())?}),
        Duration::from_secs(5),
    )?;
    session.rpc(
        "config.apply",
        json!({
            "source": {
                "whole": {
                    "path": home.join("config.yaml").to_str().ok_or(ipc())?,
                    "host": {
                        "externalController": api.to_string(),
                        "secret": secret
                    }
                }
            }
        }),
        Duration::from_secs(30),
    )?;
    session.rpc("engine.start", json!({}), Duration::from_secs(30))?;
    // Subscribe once to engine.state so inbound bind faults and stops are observed
    // directly from the authenticated core session without leaking subscriptions.
    let state = session.rpc("engine.state", json!({}), Duration::from_secs(5))?;
    session.state_sub = state["sub"].as_u64();
    session.apply_state_snapshot(&state["snapshot"]);
    if !session.engine_running || session.has_http_fault() {
        return Err(crate::i18n::t().macos_tun.no_port);
    }
    process.session = Some(Mutex::new(session));
    Ok(process)
}

// The embedded controller deliberately rejects REST patches to TUN.
// Session serializes these calls on the service thread, including rollback.
impl Process {
    pub(crate) fn set_tun(&self, enable: bool) -> Result<()> {
        let mut session = self
            .session
            .as_ref()
            .ok_or(auth())?
            .lock()
            .map_err(|_| ipc())?;
        let fail = if enable {
            crate::i18n::t().macos_tun.tun_start
        } else {
            crate::i18n::t().macos_tun.tun_stop
        };
        session
            .rpc(
                "config.patch",
                json!({
                    "tun": {
                        "enable": enable,
                        "autoRoute": true,
                        "autoDetectInterface": true,
                        "strictRoute": true,
                        "stack": "mixed",
                        "device": "ClashLite",
                        "dnsHijack": ["any:53", "tcp://any:53"]
                    }
                }),
                Duration::from_secs(30),
            )
            .map_err(|_| fail)?;
        let state = session
            .rpc("config.general", json!({}), Duration::from_secs(10))
            .map_err(|_| fail)?;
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

    // Verify listener ownership through the HMAC-authenticated embedded session
    // when proc_pidinfo returns EPERM for a root-owned Concord process.
    pub(crate) fn verify_embedded_listener(&self, port: u16) -> ListenerCheck {
        let Some(mutex) = self.session.as_ref() else {
            return ListenerCheck::Unknown;
        };
        let Ok(mut session) = mutex.lock() else {
            return ListenerCheck::Unknown;
        };
        let general = match session.rpc_with_timeout(
            "config.general",
            json!({}),
            Duration::from_millis(1500),
        ) {
            Ok(v) => v,
            Err(RpcError::Timeout) => return ListenerCheck::Unknown,
            Err(RpcError::Disconnected | RpcError::Protocol(_)) => {
                return ListenerCheck::NotListening;
            }
        };
        if !session.engine_running || session.has_http_fault() {
            return ListenerCheck::NotListening;
        }
        let loopback = general["bindAddress"].as_str() == Some("127.0.0.1")
            && general["allowLan"].as_bool() == Some(false);
        let port_matches = general["mixedPort"].as_u64() == Some(u64::from(port))
            || general["port"].as_u64() == Some(u64::from(port));
        if loopback && port_matches {
            ListenerCheck::Listening
        } else {
            ListenerCheck::NotListening
        }
    }
}

pub(crate) fn launch(exe: &Path, home: &Path, api: SocketAddr, secret: &str) -> Result<Process> {
    crate::service::verify_core(exe)?;
    open_session(exe, home, api, secret, true)
}

// Use an unprivileged embedded session for ordinary macOS cores as well so the
// kernel automatically closes the IPC socket on SIGKILL/crash and Concord exits
// instead of lingering as an orphan (macOS lacks PR_SET_PDEATHSIG/Job Objects).
pub(crate) fn launch_local(
    exe: &Path,
    home: &Path,
    api: SocketAddr,
    secret: &str,
) -> Result<Process> {
    open_session(exe, home, api, secret, false)
}

// Use a separate, fixed destination. Never set setuid on a file in the
// application bundle, the checkout or the user-writable profile directory.
const HELPER: &str = "/Library/PrivilegedHelperTools/app.clashlite.desktop.concord";
const AUTHORIZE: &str = r#"on run argv
    set cmd to "/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -c " & quoted form of (item 1 of argv) & " clashlite"
    repeat with i from 2 to count argv
        set cmd to cmd & " " & quoted form of (item i of argv)
    end repeat
    do shell script cmd with administrator privileges with prompt "PROMPT_TEXT"
end run"#;
fn authorize() -> String {
    AUTHORIZE.replace("PROMPT_TEXT", crate::i18n::t().macos_tun.prompt)
}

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
            return Err(crate::i18n::t().macos_tun.admin);
        }
        let mut child = Command::new("/usr/bin/osascript")
            .args(["-e", &authorize(), "--", INSTALL])
            .arg(source)
            .arg(env!("CONCORD_SHA256"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| auth())?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            if let Some(status) = child.try_wait().map_err(|_| auth())? {
                if !status.success() {
                    return Err(auth());
                }
                return Self::installed().ok_or(crate::i18n::t().macos_tun.verify);
            }
            sleep(Duration::from_millis(150));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(auth())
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
            assert_eq!(authenticate(&mut server, b"test"), Err(ipc()));
        }
    }

    #[test]
    fn embedded_session_verifies_listener_and_tracks_state_events() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let peer = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reply = |extra: Option<Value>, result: Value| {
                let req: Value = serde_json::from_slice(&read(&mut socket, 4096).unwrap()).unwrap();
                assert_eq!(req["method"], "config.general");
                if let Some(event) = extra {
                    send(&mut socket, event.to_string().as_bytes()).unwrap();
                }
                send(
                    &mut socket,
                    json!({"jsonrpc":"2.0","id":req["id"],"result":result})
                        .to_string()
                        .as_bytes(),
                )
                .unwrap();
            };
            // 1. Healthy loopback mixedPort match.
            reply(
                None,
                json!({"bindAddress":"127.0.0.1","allowLan":false,"mixedPort":7894,"port":0}),
            );
            // 2. Port mismatch -> NotListening.
            reply(
                None,
                json!({"bindAddress":"127.0.0.1","allowLan":false,"mixedPort":7895,"port":0}),
            );
            // 3. Non-loopback bindAddress -> NotListening.
            reply(
                None,
                json!({"bindAddress":"0.0.0.0","allowLan":false,"mixedPort":7894,"port":0}),
            );
            // 4. Async $/event reports mixed service bind fault -> NotListening.
            reply(
                Some(json!({
                    "jsonrpc":"2.0",
                    "method":"$/event",
                    "params":{"sub":1,"seq":1,"data":[{"state":"running","faults":[{"service":"mixed","reason":"address_in_use"}]}]}
                })),
                json!({"bindAddress":"127.0.0.1","allowLan":false,"mixedPort":7894,"port":0}),
            );
            // 5. Async $/event clears fault -> Listening again.
            reply(
                Some(json!({
                    "jsonrpc":"2.0",
                    "method":"$/event",
                    "params":{"sub":1,"seq":2,"data":[{"state":"running"}]}
                })),
                json!({"bindAddress":"127.0.0.1","allowLan":false,"mixedPort":7894,"port":0}),
            );
            // 6. Async $/event reports engine stopped -> NotListening.
            reply(
                Some(json!({
                    "jsonrpc":"2.0",
                    "method":"$/event",
                    "params":{"sub":1,"seq":3,"data":[{"state":"configured"}]}
                })),
                json!({"bindAddress":"127.0.0.1","allowLan":false,"mixedPort":7894,"port":0}),
            );
            // 7. Peer exits (EOF) -> NotListening.
            drop(socket);
        });
        let client = TcpStream::connect(addr).unwrap();
        let mut session = EmbeddedSession::new(client);
        session.state_sub = Some(1);
        session.engine_running = true;
        let mut cmd = Command::new("/usr/bin/true");
        let mut proc = Process::spawn(&mut cmd).unwrap();
        proc.session = Some(Mutex::new(session));

        assert_eq!(
            proc.verify_embedded_listener(7894),
            ListenerCheck::Listening
        );
        assert_eq!(
            proc.verify_embedded_listener(7894),
            ListenerCheck::NotListening
        );
        assert_eq!(
            proc.verify_embedded_listener(7894),
            ListenerCheck::NotListening
        );
        assert_eq!(
            proc.verify_embedded_listener(7894),
            ListenerCheck::NotListening
        );
        assert_eq!(
            proc.verify_embedded_listener(7894),
            ListenerCheck::Listening
        );
        assert_eq!(
            proc.verify_embedded_listener(7894),
            ListenerCheck::NotListening
        );
        peer.join().unwrap();
        assert_eq!(
            proc.verify_embedded_listener(7894),
            ListenerCheck::NotListening
        );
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
                "mixed-port: {}\nbind-address: 127.0.0.1\nallow-lan: false\nmode: direct\nrules: ['MATCH,DIRECT']\n",
                mixed.port()
            ),
        )
        .unwrap();
        assert_eq!(
            launch(&exe, home.path(), address, &secret).err(),
            Some(auth())
        );
        let mut process = open_session(&exe, home.path(), address, &secret, false).unwrap();
        assert!(!process.privileged());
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
        let mut fake_session = EmbeddedSession::new(fake);
        fake_session.engine_running = true;
        let real = process.session.replace(Mutex::new(fake_session)).unwrap();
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

    #[test]
    fn parses_and_classifies_macos_route_interfaces() {
        let leaked = "\
   route to: 198.18.0.9
destination: default
       mask: default
    gateway: 172.20.10.1
  interface: en0
      flags: <UP,GATEWAY,DONE,STATIC,PRCLONING,GLOBAL>
";
        assert_eq!(parse_route_interface(leaked), Some("en0"));
        assert_eq!(
            classify_route_interface("en0", "inet 198.18.0.1 --> 198.18.0.0", "198.18.0.1"),
            TunRouteCheck::Leaked("en0".into())
        );

        let healthy = "\
   route to: 198.18.0.9
destination: 0.0.0.0
       mask: 128.0.0.0
  interface: utun12
";
        assert_eq!(parse_route_interface(healthy), Some("utun12"));
        let own = "\
utun12: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1500
    inet 198.18.0.1 --> 198.18.0.0 netmask 0xfffffffc
";
        assert_eq!(
            classify_route_interface("utun12", own, "198.18.0.1"),
            TunRouteCheck::Healthy("utun12".into())
        );
        let other = "utun11: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1500\n\tinet 100.100.100.100 --> 100.100.100.100\n";
        assert_eq!(
            classify_route_interface("utun12", other, "198.18.0.1"),
            TunRouteCheck::Leaked("utun12".into())
        );

        assert_eq!(
            parse_route_interface("route: writing to routing socket"),
            None
        );
    }

    #[test]
    fn derives_the_concord_route_target_from_the_fake_ip_range() {
        assert_eq!(
            fake_ip_route_target("198.18.0.1/16"),
            Some(("198.18.0.2".into(), "198.18.0.1".into()))
        );
        assert_eq!(
            fake_ip_route_target("198.19.0.1/30"),
            Some(("198.19.0.2".into(), "198.19.0.1".into()))
        );
        assert_eq!(fake_ip_route_target("198.18.0.1"), None);
        assert_eq!(fake_ip_route_target("not-an-ip/16"), None);
        assert_eq!(fake_ip_route_target("198.18.0.1/31"), None);
        assert_eq!(fake_ip_route_target("255.255.255.255/8"), None);
    }
}
