use crate::platform::{Process, executable};
use crate::preferences::Preferences;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
const PORT: &str = "没有可用的本地代理端口，请检查端口占用或配置。";
const INVALID: &str = "YAML 格式无效，请检查配置文件。";
const IO: &str = "无法读写本地文件，请检查路径和权限。";
const LOST: &str = "内核意外退出或控制连接已断开，请重新启动。";
const SHORT: Duration = Duration::from_millis(150);

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Files {
    #[serde(skip)]
    pub exe: PathBuf,
    pub yaml: PathBuf,
    #[serde(default)]
    pub profiles: crate::subscriptions::Catalog,
    #[serde(default)]
    pub prefs: Preferences,
}

fn check(path: &Path, ext: &[&str]) -> Result<()> {
    if !path.is_absolute()
        || !path.is_file()
        || !ext
            .iter()
            .any(|e| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(e)))
    {
        return Err("请选择有效的本地 Concord 程序和 YAML 文件。");
    }
    Ok(())
}

impl Process {
    fn verify(
        &mut self,
        timeout: Duration,
        timeout_error: &'static str,
        error: &'static str,
    ) -> Result<()> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().map_err(|_| error)? {
                return if status.success() { Ok(()) } else { Err(error) };
            }
            if start.elapsed() > timeout {
                return Err(timeout_error);
            }
            sleep(Duration::from_millis(30))
        }
    }
}

fn command(exe: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir).stdout(Stdio::null());
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("CLASH_")
        {
            cmd.env_remove(name);
        }
    }
    cmd
}

fn free() -> Result<TcpListener> {
    TcpListener::bind((LOCAL, 0)).map_err(|_| PORT)
}
pub const DEFAULT_PORT: u16 = 7890;

#[derive(Debug)]
struct Reservation {
    number: u16,
    _tcp: TcpListener,
    _udp: Option<UdpSocket>,
}

// Keep the candidates reserved until the validated config is handed to Concord.
fn reserve(
    first: u16,
    api: u16,
    udp: bool,
    preferred: &[u16],
    fallback: bool,
) -> Result<Reservation> {
    for number in first..=first.saturating_add(if fallback { 255 } else { 0 }) {
        if number == api || (number != first && preferred.contains(&number)) {
            continue;
        }
        let Ok(tcp) = TcpListener::bind((LOCAL, number)) else {
            continue;
        };
        let socket = if udp {
            let Ok(socket) = UdpSocket::bind((LOCAL, number)) else {
                continue;
            };
            Some(socket)
        } else {
            None
        };
        return Ok(Reservation {
            number,
            _tcp: tcp,
            _udp: socket,
        });
    }
    Err(PORT)
}

fn sanitized(raw: &str, api: u16, secret: &str, prefs: Preferences) -> Result<Value> {
    let mut v: Value = serde_yaml::from_str(raw).map_err(|_| INVALID)?;
    let map = v.as_mapping_mut().ok_or(INVALID)?;
    if !prefs.providers
        && ["proxy-providers", "rule-providers"].iter().any(|k| {
            map.get(*k)
                .is_some_and(|x| x.as_mapping().is_none_or(|m| !m.is_empty()))
        })
    {
        return Err("已禁用外部提供者，请在设置中开启「外部提供者」后重试。");
    }
    map.retain(|key, _| match key.as_str() {
        Some(
            "mode"
            | "port"
            | "socks-port"
            | "mixed-port"
            | "redir-port"
            | "tproxy-port"
            | "ipv6"
            | "proxies"
            | "proxy-groups"
            | "rules"
            | "sub-rules"
            | "hosts"
            | "authentication"
            | "unified-delay"
            | "tcp-concurrent"
            | "find-process-mode"
            | "global-client-fingerprint"
            | "keep-alive-interval"
            | "keep-alive-idle"
            | "disable-keep-alive"
            | "interface-name"
            | "routing-mark"
            | "sniffer"
            | "profile"
            | "geodata-mode"
            | "geodata-loader"
            | "geo-auto-update"
            | "geo-update-interval"
            | "geox-url"
            | "global-ua"
            | "etag-support"
            | "ntp"
            | "experimental",
        ) => true,
        Some("proxy-providers" | "rule-providers") => prefs.providers,
        Some("dns") => prefs.custom_dns,
        Some("listeners") => prefs.listeners,
        Some("bind-address") => prefs.allow_lan,
        _ => false,
    });
    if ![
        "mode",
        "port",
        "mixed-port",
        "socks-port",
        "listeners",
        "rules",
        "proxies",
        "proxy-groups",
        "proxy-providers",
        "rule-providers",
    ]
    .iter()
    .any(|key| map.contains_key(*key))
    {
        return Err(INVALID);
    }
    let mode = match v.get("mode") {
        None => "rule".to_owned(),
        Some(m) => m.as_str().ok_or(INVALID)?.to_ascii_lowercase(),
    };
    if !matches!(mode.as_str(), "direct" | "rule" | "global") {
        return Err("仅支持规则、全局或直连模式。");
    }
    v["mode"] = mode.into();
    if let Some(ipv6) = prefs.ipv6 {
        v["ipv6"] = ipv6.into();
    }
    if prefs.allow_lan {
        v["allow-lan"] = true.into();
        if v.get("bind-address").is_none() {
            v["bind-address"] = "*".into();
        }
    } else {
        v["allow-lan"] = false.into();
        v["bind-address"] = "127.0.0.1".into();
    }
    v["external-controller"] = format!("127.0.0.1:{api}").into();
    v["secret"] = secret.into();
    #[cfg(windows)]
    if v.get("find-process-mode").is_none() {
        v["find-process-mode"] = "always".into();
    }
    v["log-level"] = "silent".into();
    Ok(v)
}
fn prepare(
    raw: &str,
    api: u16,
    secret: &str,
    prefs: Preferences,
) -> Result<(Value, Vec<Reservation>)> {
    let mut v = sanitized(raw, api, secret, prefs)?;
    if let Some(port) = prefs.mixed_port {
        v["mixed-port"] = port.get().into();
    }
    let mut requested = vec![];
    for k in ["mixed-port", "port", "socks-port"] {
        if let Some(x) = v.get(k) {
            let p = x
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or("端口应为 0 到 65535 的整数。")?;
            if p == 0 {
                continue;
            }
            requested.push((k, p));
        }
    }
    if requested.is_empty() {
        requested.push(("mixed-port", DEFAULT_PORT));
    }
    let preferred: Vec<_> = requested.iter().map(|(_, p)| *p).collect();
    let mut ports = Vec::new();
    for (key, first) in requested {
        let guard = reserve(first, api, key != "port", &preferred, prefs.fallback)?;
        v[key] = guard.number.into();
        ports.push(guard);
    }
    Ok((v, ports))
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub struct Rate {
    pub up: u64,
    pub down: u64,
}
pub struct Core {
    pub controller: crate::proxy::Controller,
    process: Process,
    // Drop after Process so Windows releases any open config or database handles.
    _home: tempfile::TempDir,
    stream: BufReader<TcpStream>,
    last: Instant,
    pub version: String,
    pub mode: String,
    pub endpoint: String,
    pub http_port: Option<u16>,
}
// Stage only verified bundled databases. A cancelled first download may have
// left a truncated database in this app's private working directory.
fn stage_geo(exe: &Path, dir: &Path) -> Result<()> {
    for entry in include_str!("../scripts/geodata.lock").lines() {
        let mut fields = entry.split_whitespace();
        let name = fields.next().unwrap();
        let expected = fields.next().unwrap();
        let dest = dir.join(name);
        if crate::geodata::is_custom_valid(dir, name)
            || digest(&dest).is_ok_and(|sha| sha == expected)
        {
            continue;
        }
        let mut src = fs::File::open(exe.with_file_name(name))
            .map_err(|_| "缺少地理规则数据，请重新解压完整软件包。")?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| IO)?;
        std::io::copy(&mut src, &mut tmp).map_err(|_| IO)?;
        if digest(tmp.path()).map_err(|_| IO)? != expected {
            return Err("地理规则数据损坏，请重新解压完整软件包。");
        }
        tmp.persist(dest).map_err(|_| IO)?;
    }
    Ok(())
}

pub fn digest(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn validated(exe: &Path, dir: &Path, v: &Value) -> Result<tempfile::NamedTempFile> {
    let mut config = tempfile::NamedTempFile::new_in(dir).map_err(|_| IO)?;
    serde_yaml::to_writer(&mut config, v).map_err(|_| IO)?;
    config.flush().map_err(|_| IO)?;
    let mut cmd = command(exe, dir);
    // Capture diagnostics in an anonymous file: large warning lists can fill a pipe.
    // Never forward the raw diagnostic text, which may contain credentials.
    use std::io::Seek;
    let mut report = tempfile::tempfile_in(dir).map_err(|_| IO)?;
    cmd.args(["-t", "-c"])
        .arg(config.path())
        .stdout(report.try_clone().map_err(|_| IO)?);
    Process::spawn(&mut cmd)?.verify(
        Duration::from_secs(30),
        "配置校验超过 30 秒，请检查规则与地理数据。",
        "Concord 配置校验失败，请检查节点和规则。",
    )?;
    report.rewind().map_err(|_| IO)?;
    let diagnostics: serde_json::Value =
        serde_json::from_reader(report.take(8388608)).map_err(|_| "无法读取 Concord 校验结果。")?;
    let warnings = diagnostics["warnings"].as_array().ok_or(INVALID)?;
    if warnings.iter().any(|w| w["level"] == "error") {
        return Err("Concord 报告配置错误，已取消加载。");
    }
    Ok(config)
}
pub fn inspect(
    exe: &Path,
    dir: &Path,
    raw: &str,
    routes: &crate::routing::Routes,
    prefs: Preferences,
) -> Result<usize> {
    let mut v = sanitized(raw, 1, "validation", prefs)?;
    crate::routing::overlay(&mut v, routes)?;
    stage_geo(exe, dir)?;
    validated(exe, dir, &v)?;
    Ok(v["proxies"].as_sequence().map_or(0, Vec::len))
}
impl Core {
    pub fn start(files: &Files, dir: &Path) -> Result<Self> {
        Self::start_with_mode(files, dir, None)
    }
    pub fn start_with_mode(files: &Files, dir: &Path, mode: Option<&str>) -> Result<Self> {
        executable(&files.exe)?;
        check(&files.yaml, &["yaml", "yml", "json"])?;
        let mut raw = String::new();
        fs::File::open(&files.yaml)
            .map_err(|_| IO)?
            .take(8388609)
            .read_to_string(&mut raw)
            .map_err(|_| IO)?;
        if raw.len() > 8388608 {
            return Err("配置文件超过 8 MiB。");
        }
        Self::start_raw(files, dir, mode, &raw)
    }
    pub(crate) fn start_raw(
        files: &Files,
        dir: &Path,
        mode: Option<&str>,
        raw: &str,
    ) -> Result<Self> {
        let guard = free()?;
        let addr = guard.local_addr().map_err(|_| PORT)?;
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| "无法生成控制密钥。")?;
        let key: String = bytes.iter().map(|n| format!("{n:02x}")).collect();
        let (mut v, reservations) = prepare(raw, addr.port(), &key, files.prefs)?;
        if let Some(mode) = mode {
            v["mode"] = mode.into();
        }
        if let Some(routes) = files.profiles.routes() {
            crate::routing::overlay(&mut v, routes)?;
        }
        stage_geo(&files.exe, dir)?;
        // Concord run copies the profile to config.yaml. Isolate its mutable files.
        let home = tempfile::Builder::new()
            .prefix("run-")
            .tempdir_in(dir)
            .map_err(|_| IO)?;
        for line in include_str!("../scripts/geodata.lock").lines() {
            let name = line.split_whitespace().next().unwrap();
            let src = dir.join(name);
            let dest = home.path().join(name);
            if fs::hard_link(&src, &dest).is_err() {
                fs::copy(src, dest).map_err(|_| IO)?;
            }
        }
        let version = env!("CONCORD_VERSION").to_owned();
        let config = validated(&files.exe, dir, &v)?;
        let mut cmd = command(&files.exe, dir);
        cmd.args(["run", "-d"])
            .arg(home.path())
            .arg("-c")
            .arg(config.path());
        let ports: Vec<_> = reservations.iter().map(|r| r.number).collect();
        drop(reservations);
        drop(guard);
        let mut process = Process::spawn(&mut cmd)?;
        #[cfg(windows)]
        process.prefer_throughput();
        let start = Instant::now();
        loop {
            if process.child.try_wait().map_err(|_| LOST)?.is_some() {
                return Err(LOST);
            }
            if start.elapsed() > Duration::from_secs(10) {
                return Err("内核启动超时，请检查端口和配置。");
            }
            if let Ok(mut socket) = TcpStream::connect_timeout(&addr, SHORT) {
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .map_err(|_| LOST)?;
                socket.set_write_timeout(Some(SHORT)).map_err(|_| LOST)?;
                write!(
                    socket,
                    "GET /traffic HTTP/1.0\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\n\r\n"
                )
                .map_err(|_| LOST)?;
                let mut stream = BufReader::new(socket);
                let mut line = String::new();
                stream.read_line(&mut line).map_err(|_| LOST)?;
                if !line.starts_with("HTTP/1.") || !line.contains(" 200 ") {
                    return Err(LOST);
                }
                // Consume headers before reporting the stream as ready.
                loop {
                    line.clear();
                    if stream.read_line(&mut line).map_err(|_| LOST)? == 0
                        || start.elapsed() > Duration::from_secs(10)
                    {
                        return Err(LOST);
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                for p in &ports {
                    TcpStream::connect_timeout(&SocketAddr::from((LOCAL, *p)), SHORT)
                        .map_err(|_| PORT)?;
                }
                let bind_label = if files.prefs.allow_lan {
                    "0.0.0.0"
                } else {
                    "127.0.0.1"
                };
                let endpoint = ["mixed-port", "port", "socks-port"]
                    .into_iter()
                    .zip(["混合", "HTTP", "SOCKS"])
                    .filter_map(|(k, name)| {
                        v[k].as_u64()
                            .filter(|p| *p > 0)
                            .map(|p| format!("{name} {bind_label}:{p}"))
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                return Ok(Self {
                    controller: crate::proxy::Controller {
                        address: addr,
                        secret: key,
                    },
                    process,
                    _home: home,
                    stream,
                    last: Instant::now(),
                    version,
                    mode: v["mode"].as_str().unwrap_or_default().into(),
                    endpoint,
                    http_port: ["mixed-port", "port"]
                        .into_iter()
                        .filter_map(|k| v[k].as_u64())
                        .find(|p| *p > 0)
                        .map(|p| p as u16),
                });
            }
            sleep(Duration::from_millis(80))
        }
    }
    pub fn poll(&mut self) -> Result<Option<Rate>> {
        if self.process.child.try_wait().map_err(|_| LOST)?.is_some() {
            return Err(LOST);
        }
        if self.stream.buffer().is_empty() {
            let s = self.stream.get_ref();
            s.set_read_timeout(Some(Duration::from_millis(20)))
                .map_err(|_| LOST)?;
            match s.peek(&mut [0]) {
                Ok(0) => return Err(LOST),
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    // A slow TUN transition may have queued several valid samples.
                    // Only expire a stream that has no data waiting.
                    if self.last.elapsed() > Duration::from_secs(6) {
                        return Err(LOST);
                    }
                    return Ok(None);
                }
                Err(_) => return Err(LOST),
            }
        }
        self.stream
            .get_ref()
            .set_read_timeout(Some(SHORT))
            .map_err(|_| LOST)?;
        let mut line = String::new();
        if self.stream.read_line(&mut line).map_err(|_| LOST)? == 0 {
            return Err(LOST);
        }
        if !line.starts_with('{') {
            return Ok(None);
        }
        let rate = serde_json::from_str(&line).map_err(|_| LOST)?;
        self.last = Instant::now();
        Ok(Some(rate))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires packaged Concord and IPv6 loopback"]
    fn live_udp_and_ipv6_loopback() {
        use std::net::{Ipv6Addr, SocketAddrV6};
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("loopback.yaml"),
            ..Default::default()
        };
        let port = free().unwrap().local_addr().unwrap().port();
        fs::write(
            &files.yaml,
            format!("mixed-port: {port}\nipv6: true\nmode: direct\n"),
        )
        .unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        let timeout = Duration::from_secs(3);
        let connect = |request: &[u8]| {
            let mut socket = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
            socket.set_read_timeout(Some(timeout)).unwrap();
            socket.write_all(&[5, 1, 0]).unwrap();
            let mut auth = [0; 2];
            socket.read_exact(&mut auth).unwrap();
            assert_eq!(auth, [5, 0]);
            socket.write_all(request).unwrap();
            let mut header = [0; 4];
            socket.read_exact(&mut header).unwrap();
            assert_eq!(&header[..3], &[5, 0, 0]);
            let mut address = [0; 16];
            let len = match header[3] {
                1 => 4,
                4 => 16,
                _ => panic!("unexpected SOCKS address"),
            };
            socket.read_exact(&mut address[..len]).unwrap();
            let mut port = [0; 2];
            socket.read_exact(&mut port).unwrap();
            (socket, u16::from_be_bytes(port))
        };
        let v6 = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 0, 0, 0));
        for dest in [SocketAddr::from((LOCAL, 0)), v6] {
            let echo = UdpSocket::bind(dest).unwrap();
            let client = UdpSocket::bind((LOCAL, 0)).unwrap();
            echo.set_read_timeout(Some(timeout)).unwrap();
            client.set_read_timeout(Some(timeout)).unwrap();
            let (_control, relay) = connect(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]);
            let mut frame = vec![0, 0, 0];
            match dest {
                SocketAddr::V4(a) => {
                    frame.push(1);
                    frame.extend(a.ip().octets());
                }
                SocketAddr::V6(a) => {
                    frame.push(4);
                    frame.extend(a.ip().octets());
                }
            }
            frame.extend(echo.local_addr().unwrap().port().to_be_bytes());
            frame.extend(b"ping");
            client.send_to(&frame, (LOCAL, relay)).unwrap();
            let mut buf = [0; 128];
            let (size, peer) = echo.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..size], b"ping");
            echo.send_to(b"pong", peer).unwrap();
            let n = client.recv(&mut buf).unwrap();
            assert!(buf[..n].ends_with(b"pong"));
        }
        let echo = TcpListener::bind(v6).unwrap();
        let mut req = vec![5, 1, 0, 4];
        req.extend(Ipv6Addr::LOCALHOST.octets());
        req.extend(echo.local_addr().unwrap().port().to_be_bytes());
        let (mut client, _) = connect(&req);
        echo.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let mut peer = loop {
            if let Ok((socket, _)) = echo.accept() {
                break socket;
            }
            assert!(start.elapsed() < timeout);
            sleep(Duration::from_millis(10));
        };
        peer.write_all(b"ipv6").unwrap();
        let mut reply = [0; 4];
        client.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"ipv6");
    }
    #[test]
    fn restricts_controller_and_tun_while_passing_mihomo_ecosystem() {
        let (v, p) = prepare(
            "mode: Direct\nexternal-controller: 0.0.0.0:1\nsecret: old\nallow-lan: true\ntun: {enable: true}\nlisteners: [{name: in1, type: mixed, port: 17890}]\ndns: {enable: true, enhanced-mode: fake-ip}\nproxy-providers: {p1: {type: http, url: 'https://example.com/p.yaml'}}\nrule-providers: {r1: {type: http, behavior: domain, url: 'https://example.com/r.yaml'}}",
            1,
            "new",
            Preferences::default(),
        )
        .unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(v["mode"], "direct");
        assert_eq!(v["secret"], "new");
        assert_eq!(v["external-controller"], "127.0.0.1:1");
        assert_eq!(v["allow-lan"], false);
        assert_eq!(v["bind-address"], "127.0.0.1");
        assert!(v.get("tun").is_none());
        assert!(v.get("listeners").is_some());
        assert!(v.get("dns").is_some());
        assert!(v.get("proxy-providers").is_some());
        assert!(v.get("rule-providers").is_some());

        let lan_prefs = Preferences {
            allow_lan: true,
            ipv6: Some(true),
            custom_dns: false,
            providers: false,
            listeners: false,
            ..Default::default()
        };
        assert!(
            prepare("proxy-providers: {a: {type: http}}", 1, "new", lan_prefs).is_err()
        );
        let (v2, _) = prepare(
            "mode: rule\ndns: {enable: true}\nlisteners: [{}]",
            1,
            "new",
            lan_prefs,
        )
        .unwrap();
        assert_eq!(v2["allow-lan"], true);
        assert_eq!(v2["bind-address"], "*");
        assert_eq!(v2["ipv6"], true);
        assert!(v2.get("dns").is_none());
        assert!(v2.get("listeners").is_none());
    }
    #[test]
    fn rejects_invalid_configuration() {
        for s in ["", "a: [", "[]", "mode: fake", "port: -1", "port: 65536"] {
            assert!(prepare(s, 1, "", Preferences::default()).is_err(), "{s}")
        }
    }
    #[test]
    fn falls_forward_without_stealing_another_listener() {
        let busy = free().unwrap();
        let first = busy.local_addr().unwrap().port();
        let raw = format!("mixed-port: {first}\nport: {first}");
        let (v, guards) = prepare(&raw, 1, "", Preferences::default()).unwrap();
        assert!(guards[0].number > first);
        // HTTP only requires TCP. A lower port with busy UDP may still be usable.
        assert!(guards[1].number > first);
        assert_ne!(guards[1].number, guards[0].number);
        assert_eq!(v["mixed-port"], guards[0].number);
        assert_eq!(v["port"], guards[1].number);
        assert!(TcpListener::bind((LOCAL, guards[0].number)).is_err());
        assert!(UdpSocket::bind((LOCAL, guards[0].number)).is_err());
    }
    #[test]
    fn skips_udp_conflicts_and_control_port() {
        let busy = UdpSocket::bind((LOCAL, 0)).unwrap();
        let first = busy.local_addr().unwrap().port();
        let held = reserve(first, first + 1, true, &[first + 2], true).unwrap();
        assert!(held.number >= first + 3);
        assert!(reserve(u16::MAX, u16::MAX, true, &[], true).is_err());
    }
    #[test]
    fn preferred_port_overrides_yaml_and_fallback_can_be_disabled() {
        let prefs = Preferences {
            mixed_port: std::num::NonZeroU16::new(7890),
            fallback: false,
            ..Default::default()
        };
        assert!(prepare("mixed-port: 1080", 7890, "", prefs).is_err());
        let (v, ..) = prepare(
            "mixed-port: 1080",
            7890,
            "",
            Preferences {
                fallback: true,
                ..prefs
            },
        )
        .unwrap();
        assert!(v["mixed-port"].as_u64().unwrap() > 7890);
    }
    #[test]
    fn timeout_terminates_child() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--ignored", "--exact", "core::tests::sleeper"])
            .stdout(Stdio::null());
        let mut child = Process::spawn(&mut cmd).unwrap();
        assert!(
            child
                .verify(SHORT, "测试超时", "failed")
                .unwrap_err()
                .contains("超时")
        );
        drop(child);
    }
    #[test]
    #[ignore]
    fn sleeper() {
        sleep(Duration::from_secs(10))
    }
    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn live_geo_repair() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("geo.yaml"),
            ..Default::default()
        };
        fs::write(dir.path().join("GeoSite.dat"), b"truncated").unwrap();
        fs::write(&files.yaml,"mode: rule\nrules: ['GEOSITE,github,DIRECT','GEOSITE,CN,DIRECT','GEOIP,LAN,DIRECT','GEOIP,CN,DIRECT','MATCH,DIRECT']").unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        assert_eq!(core.mode, "rule");
        assert!(dir.path().join("Country.mmdb").is_file());
    }
    #[test]
    #[ignore = "requires the packaged core"]
    fn live_process_routing() {
        use crate::subscriptions::Operation;
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("process.yaml"),
            ..Default::default()
        };
        let port = free().unwrap().local_addr().unwrap().port();
        let raw = format!(
            "mixed-port: {port}\nmode: rule\nproxy-groups: [{{name: TestGroup, type: select, proxies: [REJECT]}}]\nrules: ['MATCH,REJECT']\n"
        );
        fs::write(&files.yaml, &raw).unwrap();
        files.profiles.migrate(&files.yaml);
        let process = std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        for (target, manual) in [("DIRECT", false), ("DIRECT", true), ("TestGroup", true)] {
            // The fallback must give the opposite result in both cases.
            let raw = if !manual {
                raw.replace(
                    "'MATCH,REJECT'",
                    &format!("'PROCESS-NAME,{process},DIRECT','MATCH,REJECT'"),
                )
            } else if target == "DIRECT" {
                raw.clone()
            } else {
                raw.replace("MATCH,REJECT", "MATCH,DIRECT")
            };
            fs::write(&files.yaml, &raw).unwrap();
            files.profiles = files
                .profiles
                .apply(
                    Operation::Route {
                        id: 1,
                        process: process.clone(),
                        target: manual.then(|| target.into()),
                    },
                    dir.path(),
                    &files.exe,
                    files.prefs,
                )
                .unwrap();
            let core = Core::start(&files, dir.path()).unwrap();
            let endpoint = core.endpoint.rsplit_once(' ').unwrap().1;
            let dst = free().unwrap();
            dst.set_nonblocking(true).unwrap();
            let mut client = TcpStream::connect(endpoint).unwrap();
            write!(
                client,
                "GET http://{0}/test HTTP/1.1\r\nHost: {0}\r\nConnection: close\r\n\r\n",
                dst.local_addr().unwrap()
            )
            .unwrap();
            let start = Instant::now();
            let reached = loop {
                if dst.accept().is_ok() {
                    break true;
                }
                if start.elapsed() > Duration::from_secs(2) {
                    break false;
                }
                sleep(Duration::from_millis(20));
            };
            assert_eq!(reached, target == "DIRECT", "{target}");
            assert_eq!(fs::read_to_string(&files.yaml).unwrap(), raw);
        }
    }
    #[test]
    #[ignore = "requires the packaged core"]
    fn live_reject_quarantined_node() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let raw = "proxies: [{name: sample, type: nonexistent, server: 127.0.0.1, port: 1234}]\nrules: ['MATCH,DIRECT']";
        let err = inspect(
            &exe,
            dir.path(),
            raw,
            &Default::default(),
            Preferences::default(),
        )
        .unwrap_err();
        assert!(err.contains("兼容性警告"));
        assert!(!err.contains("sample"));
    }
    #[test]
    #[ignore = "requires the packaged core"]
    fn live() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("test.yaml"),
            ..Default::default()
        };
        let busy = free().unwrap();
        let first = busy.local_addr().unwrap().port();
        let raw = format!("mixed-port: {first}\nmode: direct\nrules: ['MATCH,DIRECT']\n");
        fs::write(&files.yaml, &raw).unwrap();
        let original = dir.path().join("config.yaml");
        fs::write(&original, "do not overwrite").unwrap();
        let mut c = Core::start(&files, dir.path()).unwrap();
        #[cfg(windows)]
        c.process.assert_throughput_policy();
        let runtime = c._home.path().to_owned();
        assert!(runtime.join("config.yaml").is_file());
        assert_eq!(fs::read_to_string(&original).unwrap(), "do not overwrite");
        assert_eq!(c.mode, "direct");
        assert_eq!(fs::read_to_string(&files.yaml).unwrap(), raw);
        let end = Instant::now() + Duration::from_secs(6);
        loop {
            if c.poll().unwrap().is_some() {
                break;
            }
            assert!(Instant::now() < end);
            sleep(Duration::from_millis(50))
        }
        c.process.child.kill().unwrap();
        c.process.child.wait().unwrap();
        assert!(c.poll().is_err());
        drop(c);
        assert!(!runtime.exists());
        let c = Core::start(&files, dir.path()).unwrap();
        let p = c
            .endpoint
            .rsplit(':')
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        assert!(p > first);
        drop(c);
        assert!(TcpListener::bind((LOCAL, p)).is_ok());
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_connections() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("connections.yaml"),
            ..Default::default()
        };
        let port = TcpListener::bind((LOCAL, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        fs::write(&files.yaml,format!("mixed-port: {port}\nmode: rule\nproxy-groups: [{{name: Route, type: select, proxies: [DIRECT]}}]\nrules: ['MATCH,Route']\n")).unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        let dst = TcpListener::bind((LOCAL, 0)).unwrap();
        let mut client = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
        write!(
            client,
            "CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n\r\n",
            dst.local_addr().unwrap()
        )
        .unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut buf = [0; 256];
        assert!(client.read(&mut buf).unwrap() > 0);
        client.write_all(b"hello").unwrap();
        sleep(Duration::from_millis(300));
        let data = crate::connections::fetch(&core.controller).unwrap();
        let flow = data
            .iter()
            .find(|v| v.host == dst.local_addr().unwrap().to_string())
            .unwrap();
        assert_eq!(flow.chain, "Route → DIRECT");
        assert_eq!(flow.rule, "Match");
        assert_eq!(flow.up, 5);
        #[cfg(windows)]
        {
            assert!(flow.process.ends_with(".exe"));
            assert!(std::path::Path::new(&flow.path).is_file());
        }
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_mihomo_ecosystem() {
        let dir = tempfile::tempdir().unwrap();
        let exe: PathBuf = std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into();

        // Local HTTP server hosting a valid proxy-provider and rule-provider.
        let server_sock = TcpListener::bind((LOCAL, 0)).unwrap();
        let srv_port = server_sock.local_addr().unwrap().port();
        let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = stop_flag.clone();
        server_sock.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let proxies_body = "proxies:\n  - {name: ProviderDirect, type: socks5, server: 127.0.0.1, port: 1080}\n";
            let rules_body = "payload:\n  - 'DOMAIN,example.invalid'\n";
            while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
                if let Ok((mut stream, _)) = server_sock.accept() {
                    let _ = stream.set_nonblocking(false);
                    let mut req = [0u8; 1024];
                    let n = stream.read(&mut req).unwrap_or(0);
                    let head = String::from_utf8_lossy(&req[..n]);
                    let body = if head.contains("/rules.yaml") {
                        rules_body
                    } else {
                        proxies_body
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/yaml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                } else {
                    sleep(Duration::from_millis(15));
                }
            }
        });

        let main_port = TcpListener::bind((LOCAL, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let extra_port = TcpListener::bind((LOCAL, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let yaml_path = dir.path().join("mihomo.yaml");
        let raw = format!(
            "mixed-port: {main_port}
mode: rule
dns:
  enable: true
  enhanced-mode: fake-ip
  nameserver:
    - 114.114.114.114
listeners:
  - name: extra-in
    type: mixed
    port: {extra_port}
    listen: 127.0.0.1
proxy-providers:
  p1:
    type: http
    url: http://127.0.0.1:{srv_port}/proxies.yaml
    path: ./providers/p1.yaml
    interval: 3600
rule-providers:
  r1:
    type: http
    behavior: classical
    url: http://127.0.0.1:{srv_port}/rules.yaml
    path: ./rules/r1.yaml
    interval: 3600
proxy-groups:
  - name: AutoGroup
    type: select
    use:
      - p1
    proxies:
      - DIRECT
rules:
  - RULE-SET,r1,DIRECT
  - MATCH,AutoGroup
"
        );
        fs::write(&yaml_path, &raw).unwrap();

        let files = Files {
            exe: exe.clone(),
            yaml: yaml_path.clone(),
            prefs: Preferences {
                allow_lan: true,
                ipv6: Some(true),
                custom_dns: true,
                providers: true,
                listeners: true,
                ..Default::default()
            },
            ..Default::default()
        };

        let core = Core::start(&files, dir.path()).unwrap();
        assert!(core.endpoint.contains("0.0.0.0:"));
        // Verify Concord runtime configs reflect allow-lan & ipv6.
        let cfg = core.controller.call("GET", "/configs", None).unwrap();
        assert_eq!(cfg["allow-lan"], true);
        assert_eq!(cfg["ipv6"], true);
        // Verify extra listener from `listeners` is actively accepting connections.
        assert!(TcpStream::connect_timeout(&SocketAddr::from((LOCAL, extra_port)), Duration::from_secs(2)).is_ok());
        drop(core);

        // Verify disabling allow-lan & ipv6 takes effect.
        let files_local = Files {
            prefs: Preferences {
                allow_lan: false,
                ipv6: Some(false),
                custom_dns: false,
                providers: true,
                listeners: false,
                ..Default::default()
            },
            ..files
        };
        let core2 = Core::start(&files_local, dir.path()).unwrap();
        assert!(core2.endpoint.contains("127.0.0.1:"));
        let cfg2 = core2.controller.call("GET", "/configs", None).unwrap();
        assert_eq!(cfg2["allow-lan"], false);
        assert_eq!(cfg2["ipv6"], false);
        // Extra listener should not be active when listeners=false.
        assert!(TcpStream::connect_timeout(&SocketAddr::from((LOCAL, extra_port)), Duration::from_millis(200)).is_err());
        drop(core2);

        stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = server.join();
    }
}
