//! Bounded, user-initiated downloads. Never rotate the user's live selector to probe nodes.
use crate::{
    core::{Core, Files},
    proxy::{Group, Reply, Request},
    subscriptions,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_yaml::Value;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

#[cfg(not(target_os = "android"))]
use std::process::Stdio;
#[cfg(any(not(target_os = "android"), test))]
use std::time::Duration;

mod selection;
pub use selection::Review;

// Request an exact-size binary sample independent of release asset retention.
const PROBE_HOST: &str = "speed.cloudflare.com";
pub const SIZE: u64 = 4 * 1024 * 1024;
const PROBE: &str = "LiteDownloadProbe";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    #[serde(skip)]
    pub selected: Option<(String, String)>,
    pub running: bool,
    pub message: String,
    pub rates: BTreeMap<String, u64>,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub revision: Option<u64>,
}
enum Event {
    Node(usize, usize, String),
    Rate(String, u64),
    Done(Result<()>),
}
pub struct Job {
    cancelled: Arc<AtomicBool>,
    rx: mpsc::Receiver<Event>,
    group: String,
    review: Review,
    auto: bool,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn rate(output: &[u8]) -> Option<u64> {
    let mut fields = std::str::from_utf8(output).ok()?.split_whitespace();
    if fields.next()? != "200"
        || fields.next()?.parse::<u64>().ok()? != SIZE
        || !fields
            .next()?
            .eq_ignore_ascii_case("application/octet-stream")
    {
        return None;
    }
    let sec = fields.next()?.parse::<f64>().ok()?;
    (sec.is_finite() && sec > 0.).then_some((SIZE as f64 / sec) as u64)
}
#[cfg(target_os = "android")]
fn download(port: u16, cancel: &AtomicBool) -> Option<u64> {
    let output = crate::platform::android::probe_http(
        &format!("https://{PROBE_HOST}/__down?bytes={SIZE}"),
        Some(port),
        false,
        SIZE as i32,
        cancel,
    )
    .ok()?;
    rate(output.as_bytes())
}

#[cfg(not(target_os = "android"))]
fn download(port: u16, cancel: &AtomicBool) -> Option<u64> {
    let mut child = subscriptions::curl()
        .ok()?
        .args([
            "-q",
            "-sf",
            "--proto",
            "=https",
            "--proxy",
            &format!("http://127.0.0.1:{port}"),
            "--noproxy",
            "localhost",
            "--max-filesize",
            &SIZE.to_string(),
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code} %{size_download} %{content_type} %{time_total}",
            "--connect-timeout",
            "6",
            "--max-time",
            "20",
            &format!("https://{PROBE_HOST}/__down?bytes={SIZE}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return rate(&child.wait_with_output().ok()?.stdout);
            }
            Ok(None) if !cancel.load(Ordering::Relaxed) => {
                std::thread::sleep(Duration::from_millis(80))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(windows)]
fn uplink() -> Result<String> {
    use std::os::windows::process::CommandExt;
    let err = crate::i18n::t().bandwidth.tun_interface;
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or(err)?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    // Bind only the disposable core's outbound sockets. Don't feed its traffic
    // back into the live TUN or change the system routing table.
    let script = r#"
        [Console]::OutputEncoding=[Text.Encoding]::UTF8
        Get-NetRoute -DestinationPrefix '0.0.0.0/0' |
            Where-Object { $_.InterfaceAlias -ne 'ClashLite' -and $_.NextHop -ne '0.0.0.0' } |
            Sort-Object { $_.RouteMetric + $_.InterfaceMetric } |
            Select-Object -First 1 -ExpandProperty InterfaceAlias
    "#;
    let out = std::process::Command::new(exe)
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|_| err)?;
    let name = String::from_utf8(out.stdout).map_err(|_| err)?;
    if !out.status.success() || name.trim().is_empty() {
        return Err(err);
    }
    Ok(name.trim().into())
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_uplink(output: &str) -> Option<String> {
    const VIRTUAL: &[&str] = &[
        "utun", "lo", "gif", "stf", "anpi", "awdl", "llw", "bridge", "ap", "feth", "vmenet", "ppp",
        "ipsec",
    ];
    let mut ipv4 = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed == "Internet:" {
            ipv4 = true;
            continue;
        }
        if trimmed == "Internet6:" {
            break;
        }
        if !ipv4 {
            continue;
        }
        let mut cols = trimmed.split_whitespace();
        let (Some(dest), Some(gateway), Some(flags), Some(netif)) =
            (cols.next(), cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if dest != "default"
            || gateway == "0.0.0.0"
            || gateway.starts_with("link#")
            || !flags.contains('U')
            || !flags.contains('G')
            || flags.contains('R')
            || flags.contains('B')
            || netif == "ClashLite"
            || VIRTUAL.iter().any(|prefix| netif.starts_with(prefix))
            || !netif
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            continue;
        }
        return Some(netif.to_owned());
    }
    None
}

#[cfg(target_os = "macos")]
fn uplink() -> Result<String> {
    let err = crate::i18n::t().bandwidth.tun_interface;
    // While TUN is active, `scutil` PrimaryInterface and `route get default`
    // can point at `utun*`; scan the IPv4 routing table to find the physical gateway.
    let out = std::process::Command::new("/usr/sbin/netstat")
        .args(["-rn", "-f", "inet"])
        .output()
        .map_err(|_| err)?;
    if !out.status.success() {
        return Err(err);
    }
    let table = String::from_utf8(out.stdout).map_err(|_| err)?;
    parse_macos_uplink(&table).ok_or(err)
}
fn probe(
    files: Files,
    group: &Group,
    _tun: bool,
    cancel: &AtomicBool,
    tx: &mpsc::Sender<Event>,
    measure: impl Fn(u16, &AtomicBool) -> Option<u64>,
) -> Result<()> {
    let err = crate::i18n::t().bandwidth.config_failed;
    let raw = subscriptions::read_snapshot(&files.yaml)?;
    let profile = crate::core::merged_profile(&raw).map_err(|_| err)?;
    let members: std::collections::HashSet<_> = group.members.iter().map(String::as_str).collect();
    let mut nodes = Vec::new();
    let mut names = Vec::new();
    #[cfg(any(windows, target_os = "macos"))]
    let interface = _tun.then(uplink).transpose()?;
    for node in profile["proxies"]
        .as_sequence()
        .ok_or(crate::i18n::t().bandwidth.no_nodes)?
    {
        let Some(name) = node["name"].as_str() else {
            continue;
        };
        if name == PROBE
            || !members.contains(name)
            || node["server"].as_str().is_none()
            || node.get("dialer-proxy").is_some()
            || matches!(node["type"].as_str(), Some("direct" | "reject" | "dns"))
        {
            continue;
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        let copy = node.clone();
        #[cfg(any(windows, target_os = "macos"))]
        let mut copy = node.clone();
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(n) = &interface
            && copy.get("interface-name").is_none()
        {
            copy["interface-name"] = n.clone().into();
        }
        nodes.push(copy);
        names.push(name.to_owned());
    }
    if names.is_empty() {
        return Err(crate::i18n::t().bandwidth.nested_only);
    }
    #[cfg(target_os = "android")]
    let dir =
        tempfile::tempdir_in(crate::platform::android::data_dir().ok_or(err)?).map_err(|_| err)?;
    #[cfg(not(target_os = "android"))]
    let dir = tempfile::tempdir().map_err(|_| err)?;

    let mut config = serde_yaml::to_value(json!({
        "mixed-port":free_port()?, "mode":"rule",
        "proxy-groups":[{"name":PROBE,"type":"select","proxies":names}],
        "rules":[format!("MATCH,{PROBE}")]
    }))
    .map_err(|_| err)?;
    config["proxies"] = Value::Sequence(nodes);
    for key in [
        "ipv6",
        "tcp-concurrent",
        "global-client-fingerprint",
        "hosts",
    ] {
        if let Some(v) = profile.get(key) {
            config[key] = v.clone();
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    crate::service::verify_core(&files.exe)?;
    let yaml = serde_yaml::to_string(&config).map_err(|_| err)?;
    let mut core = Core::start_bandwidth_probe(&files, dir.path(), &yaml)?;
    let port = core.http_port.ok_or(err)?;
    for (i, name) in names.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if tx
            .send(Event::Node(i + 1, names.len(), name.clone()))
            .is_err()
        {
            break;
        }
        let selected = core
            .controller
            .apply(Request::Select(PROBE.into(), name.clone()), &mut core.mode)
            .is_ok_and(|s| s.groups.iter().any(|g| g.name == PROBE && g.now == *name));
        let score = selected
            .then(|| measure(port, cancel))
            .flatten()
            .unwrap_or_default();
        if tx.send(Event::Rate(name.clone(), score)).is_err() {
            break;
        }
    }
    Ok(())
}
fn free_port() -> Result<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|s| s.local_addr())
        .map(|a| a.port())
        .map_err(|_| crate::i18n::t().bandwidth.no_port)
}
impl Job {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn start(
        core: &mut Core,
        files: &Files,
        name: String,
        auto: bool,
        tun: bool,
        status: &crate::service::Status,
        reviewed: Option<Review>,
    ) -> Result<Self> {
        let snapshot = core
            .controller
            .apply(Request::Refresh, &mut core.mode)
            .map_err(|_| crate::i18n::t().bandwidth.read_groups)?;
        let changed = crate::i18n::t().bandwidth.group_changed;
        let group = snapshot
            .groups
            .iter()
            .find(|g| g.name == name)
            .ok_or(changed)?;
        let review = Review::new(status, group, &snapshot);
        if reviewed.is_some_and(|expected| {
            expected != review || core.mode != status.mode || status.network.tun() != tun
        }) {
            return Err(changed);
        }
        if auto && !group.selectable() {
            return Err(crate::i18n::t().bandwidth.not_selectable);
        }
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::<AtomicBool>::default();
        let token = cancelled.clone();
        let target = group.clone();
        let files = Files {
            exe: files.exe.clone(),
            yaml: files.yaml.clone(),
            bundled_geo: files.bundled_geo.clone(),
            ..Default::default()
        };
        std::thread::spawn(move || {
            let result = probe(files, &target, tun, &token, &tx, download);
            let _ = tx.send(Event::Done(result));
        });
        Ok(Self {
            rx,
            cancelled,
            group: name,
            review,
            auto,
        })
    }
    pub(crate) fn initial_report(&self) -> Report {
        Report {
            running: true,
            group: self.group.clone(),
            revision: Some(self.review.revision()),
            message: crate::i18n::t().service.speed_preparing.into(),
            ..Default::default()
        }
    }

    fn poll_cancelled(&self, report: &mut Report) -> bool {
        // Discard queued scores. Keep the slot until curl and the probe core exit.
        loop {
            match self.rx.try_recv() {
                Ok(Event::Done(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                    report.running = false;
                    report.message = crate::i18n::t().bandwidth.cancelled.into();
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Ok(_) => {}
            }
        }
    }
    pub fn tick(&self, report: &mut Report, core: &mut Core, groups: &impl Fn(Reply)) -> bool {
        if self.cancelled.load(Ordering::Relaxed) {
            return self.poll_cancelled(report);
        }
        match self.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Ok(Event::Node(i, total, name)) => {
                report.message = format!("{}  ·  {i}/{total}  ·  {name}", self.group)
            }
            Ok(Event::Rate(name, n)) => {
                report.rates.insert(name, n);
            }
            result => {
                report.running = false;
                report.message = match result {
                    Ok(Event::Done(Ok(()))) => self.finish(report, core, groups),
                    Ok(Event::Done(Err(e))) => e.into(),
                    _ => crate::i18n::t().bandwidth.interrupted.into(),
                };
            }
        }
        true
    }
    fn finish(&self, report: &mut Report, core: &mut Core, groups: &impl Fn(Reply)) -> String {
        let Some((name, n)) = report
            .rates
            .iter()
            .filter(|(_, n)| **n > 0)
            .max_by_key(|(_, n)| *n)
        else {
            return crate::i18n::t().bandwidth.none_succeeded.into();
        };
        let best = format!("{name}  ·  {}", speed(*n));
        if !self.auto {
            return crate::i18n::t().bandwidth.fastest(&best);
        }
        let before = &self.group;
        if !core
            .controller
            .apply(Request::Refresh, &mut core.mode)
            .is_ok_and(|s| {
                s.groups.iter().any(|g| {
                    g.name == *before && g.selectable() && self.review.unchanged(core.mode, g, &s)
                })
            })
        {
            return crate::i18n::t().bandwidth.changed_kept(&best);
        }
        let result = core.controller.apply(
            Request::Select(before.clone(), name.clone()),
            &mut core.mode,
        );
        let ok = result
            .as_ref()
            .is_ok_and(|s| s.groups.iter().any(|g| g.name == *before && g.now == *name));
        groups(result);
        if ok {
            report.selected = Some((before.clone(), name.clone()));
            crate::i18n::t().bandwidth.selected(before, &best)
        } else {
            crate::i18n::t().bandwidth.unconfirmed(&best)
        }
    }
}
pub fn speed(n: u64) -> String {
    if n == 0 {
        crate::i18n::t().common.failed.into()
    } else if n < 1048576 {
        format!("{:.0} KiB/s", n as f64 / 1024.)
    } else {
        format!("{:.2} MiB/s", n as f64 / 1048576.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE; synthetic loopback proxies only"]
    fn local_group_download_visits_each_eligible_node_and_honors_cancellation() {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};
        use std::time::Duration;
        // Each fixture answers the one synthetic request itself. It never dials
        // the destination, so neither a public server nor a real profile is used.
        let endpoint = |marker: u8| {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                let mut client = listener.accept().unwrap().0;
                client
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buf = [0u8; 32];
                client.read_exact(&mut buf[..2]).unwrap();
                assert_eq!(buf[0], 5);
                let count = buf[1] as usize;
                client.read_exact(&mut buf[..count]).unwrap();
                client.write_all(&[5, 0]).unwrap();
                client.read_exact(&mut buf[..10]).unwrap();
                assert_eq!(buf[..10], [5, 1, 0, 1, 127, 0, 0, 1, 0, 80]);
                client
                    .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
                    .unwrap();
                // Read the complete request first. On Windows closing a socket
                // with unread headers can reset the stream before the proxy
                // receives our response, intermittently producing HTTP 502.
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 4096);
                    client.read_exact(&mut buf[..1]).unwrap();
                    request.push(buf[0]);
                }
                assert!(request.starts_with(b"GET "));
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\n{marker}"
                );
                client.write_all(response.as_bytes()).unwrap();
            });
            (port, handle)
        };
        let (a, first) = endpoint(1);
        let (b, second) = endpoint(2);
        let dir = tempfile::tempdir().unwrap();
        // Android packages the CLI and the verified Geo files in different directories.
        let installed = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let exe = dir.path().join(installed.file_name().unwrap());
        std::fs::copy(&installed, &exe).unwrap();
        let files = Files {
            exe,
            bundled_geo: Some(installed.parent().unwrap().to_owned()),
            yaml: dir.path().join("sample.yaml"),
            ..Default::default()
        };
        // Test inherited node fields as well as an inherited dialer restriction.
        let raw = format!(
            "local: &local {{type: socks5, server: 127.0.0.1}}
via: &via {{dialer-proxy: First}}
proxies:
  - {{name: First, <<: *local, port: {a}}}
  - {{name: Second, type: socks5, server: 127.0.0.1, port: {b}}}
  - {{name: Omitted, <<: *local, port: 1}}
  - {{name: Chained, <<: [*local, *via], port: 1}}"
        );
        std::fs::write(&files.yaml, raw).unwrap();
        let group = Group {
            name: "Pick".into(),
            members: vec![
                "First".into(),
                "Chained".into(),
                "Second".into(),
                "DIRECT".into(),
            ],
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        probe(
            files.clone(),
            &group,
            false,
            &AtomicBool::new(true),
            &tx,
            |_, _| panic!("cancelled"),
        )
        .unwrap();
        assert!(rx.try_recv().is_err());
        let measure = |port: u16, _: &AtomicBool| {
            let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            client.write_all(b"GET http://127.0.0.1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
            let mut reply = String::new();
            client.read_to_string(&mut reply).unwrap();
            assert!(
                reply.starts_with("HTTP/1.1 200 "),
                "loopback response: {reply:?}"
            );
            reply
                .split_once("\r\n\r\n")
                .and_then(|(_, body)| body.trim().parse().ok())
        };
        probe(files, &group, false, &AtomicBool::default(), &tx, measure).unwrap();
        let mut seen = Vec::new();
        for event in rx.try_iter() {
            match event {
                Event::Node(i, n, _) => assert_eq!((i, n), (seen.len() + 1, 2)),
                Event::Rate(name, v) => seen.push((name, v)),
                Event::Done(_) => panic!("unexpected event"),
            }
        }
        assert_eq!(seen, [("First".to_owned(), 1), ("Second".to_owned(), 2)]);
        first.join().unwrap();
        second.join().unwrap();
    }
    #[test]
    fn sample_must_be_complete() {
        assert_eq!(
            rate(b"200 4194304 application/octet-stream 2.000"),
            Some(2097152)
        );
        for v in [
            "404 4194304 application/octet-stream 2",
            "206 4194304 application/octet-stream 2",
            "200 4194304 text/html 2",
            "200 4194303 application/octet-stream 2",
            "200 4194305 application/octet-stream 2",
            "200 4194304 application/octet-stream 0",
            "200 4194304 application/octet-stream NaN",
        ] {
            assert_eq!(rate(v.as_bytes()), None)
        }
    }
    #[test]
    fn cancelled_auto_test_holds_slot_until_worker_finishes() {
        let (tx, rx) = mpsc::channel();
        let job = Job {
            rx,
            cancelled: Default::default(),
            group: Default::default(),
            review: Default::default(),
            auto: true,
        };
        let mut report = Report {
            running: true,
            ..Default::default()
        };
        tx.send(Event::Rate("A".into(), 1000)).unwrap();
        job.cancel();
        assert!(!job.poll_cancelled(&mut report));
        assert!(report.running);
        tx.send(Event::Done(Ok(()))).unwrap();
        assert!(job.poll_cancelled(&mut report));
        assert!(!report.running);
        assert!(report.rates.is_empty() && report.selected.is_none());
    }
    #[test]
    fn cancellation_signals_worker() {
        let token = Arc::<AtomicBool>::default();
        let (_tx, rx) = mpsc::channel();
        let group = Group {
            name: "A".into(),
            kind: "Selector".into(),
            now: "x".into(),
            fixed: false,
            members: vec!["x".into()],
        };
        drop(Job {
            cancelled: token.clone(),
            rx,
            group: group.name,
            review: Default::default(),
            auto: true,
        });
        assert!(token.load(Ordering::Relaxed));
    }
    #[test]
    #[ignore = "requires packaged Concord, real test nodes and internet access"]
    #[cfg(windows)]
    fn live_download() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("test.json"),
            ..Default::default()
        };
        let raw = std::fs::read(std::env::var_os("CLASHLITE_TEST_PROFILE").unwrap()).unwrap();
        let v: Value = serde_yaml::from_slice(&raw).ok().unwrap();
        let mut nodes = Vec::new();
        let nic = uplink().unwrap();
        for node in v["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter(|p| matches!(p["type"].as_str(), Some("tuic" | "hysteria2" | "vless")))
            .take(3)
        {
            let mut n = node.clone();
            n["name"] = format!("Node{}", nodes.len()).into();
            n["interface-name"] = nic.clone().into();
            nodes.push(n);
        }
        assert_eq!(nodes.len(), 3);
        let profile = json!({"mixed-port":free_port().unwrap(),"proxies":nodes,"proxy-groups":[{"name":"Pick","type":"select","proxies":["REJECT","Node0","Node1","Node2"]}],"rules":["MATCH,REJECT"]});
        std::fs::write(&files.yaml, profile.to_string()).unwrap();
        files.profiles.migrate(&files.yaml);
        let mut c = Core::start(&files, dir.path()).unwrap();
        assert!(download(c.http_port.unwrap(), &AtomicBool::default()).is_none());
        let mut j = Job::start(
            &mut c,
            &files,
            "Pick".into(),
            false,
            true,
            &Default::default(),
            None,
        )
        .unwrap();
        let mut r = Report {
            running: true,
            ..Default::default()
        };
        let start = std::time::Instant::now();
        while r.running {
            assert!(start.elapsed() < Duration::from_secs(100));
            if j.tick(&mut r, &mut c, &|_| {}) {
                println!("{}", r.message)
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("{:?}", r.rates);
        assert!(r.rates.values().filter(|n| **n > 0).count() >= 2);
        let best = r.rates.iter().max_by_key(|(_, n)| *n).unwrap().0.clone();
        // Plain benchmark leaves the live selector on REJECT.
        let current = |core: &mut Core| {
            core.controller
                .apply(Request::Refresh, &mut core.mode)
                .unwrap()
                .groups
                .into_iter()
                .find(|g| g.name == "Pick")
                .unwrap()
                .now
        };
        assert_eq!(current(&mut c), "REJECT");
        j.auto = true;
        let manual = if best == "Node0" { "Node1" } else { "Node0" };
        c.controller
            .apply(Request::Select("Pick".into(), manual.into()), &mut c.mode)
            .unwrap();
        assert!(
            j.finish(&mut r, &mut c, &|_| {})
                .starts_with(&crate::i18n::t().bandwidth.changed_kept(""))
        );
        assert_eq!(current(&mut c), manual);
        c.controller
            .apply(Request::Select("Pick".into(), "REJECT".into()), &mut c.mode)
            .unwrap();
        println!("{}", j.finish(&mut r, &mut c, &|_| {}));
        let chosen = c
            .controller
            .apply(Request::Refresh, &mut c.mode)
            .unwrap()
            .groups
            .into_iter()
            .find(|g| g.name == "Pick")
            .unwrap()
            .now;
        assert_eq!(chosen, best);
        drop(c);
        files.profiles = files
            .profiles
            .apply(
                subscriptions::Operation::Site {
                    id: 1,
                    host: PROBE_HOST.into(),
                    target: Some(chosen),
                },
                dir.path(),
                &files.exe,
            )
            .unwrap();
        let c = Core::start(&files, dir.path()).unwrap();
        assert_eq!(
            c.controller.call("GET", "/configs", None).unwrap()["tun"]["enable"],
            false
        );
        let score = download(c.http_port.unwrap(), &AtomicBool::default()).unwrap();
        println!("{PROBE_HOST} rule + MATCH,REJECT: {}", speed(score));
        drop(c);
        files.profiles = files
            .profiles
            .apply(
                subscriptions::Operation::Site {
                    id: 1,
                    host: PROBE_HOST.into(),
                    target: None,
                },
                dir.path(),
                &files.exe,
            )
            .unwrap();
        let c = Core::start(&files, dir.path()).unwrap();
        assert!(download(c.http_port.unwrap(), &AtomicBool::default()).is_none());
    }

    #[test]
    fn parses_macos_uplink_skipping_tun_and_virtual_interfaces() {
        let table = "\
Routing tables

Internet:
Destination        Gateway            Flags               Netif Expire
default            link#23            UCSg                utun7
default            10.0.0.1           UGSc                bridge0
default            172.20.10.1        UGScIg              en0
127                127.0.0.1          UCS                 lo0

Internet6:
default            fe80::1            UGc                 en1
";
        assert_eq!(parse_macos_uplink(table).as_deref(), Some("en0"));
        assert_eq!(
            parse_macos_uplink("Internet:\ndefault link#23 UCSg utun7\n"),
            None
        );
    }
}
