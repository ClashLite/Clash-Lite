//! Follows the core's `/logs` stream on a worker thread.
use crate::proxy::Controller;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub mod view;

pub const LOG_PAGE: usize = 200;
pub type LogRow = (u64, String, String);

/// Both frontends filter in source order before applying their own page size.
pub fn matching_rows<'a>(
    entries: impl IntoIterator<Item = (u64, &'a str, &'a str)>,
    level: Option<&str>,
    query: &str,
) -> impl Iterator<Item = (u64, &'a str, &'a str)> {
    entries
        .into_iter()
        .filter(move |(_, entry_level, message)| {
            level.is_none_or(|level| level == *entry_level)
                && (query.is_empty() || message.to_lowercase().contains(query))
        })
}

/// Counts every matching record in source order, but owns messages only for rows on screen.
pub fn visible_rows<'a>(
    entries: impl IntoIterator<Item = (u64, &'a str, &'a str)>,
    level: Option<&str>,
    query: &str,
    limit: usize,
) -> (usize, Vec<LogRow>) {
    let capacity = limit.min(LOG_PAGE);
    let mut rows = Vec::with_capacity(capacity);
    let mut total = 0;
    for (time, entry_level, msg) in matching_rows(entries, level, query) {
        total += 1;
        if rows.len() < limit {
            rows.push((time, entry_level.to_owned(), msg.to_owned()));
        }
    }
    (total, rows)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Off,
    Error,
    #[default]
    Warning,
    Info,
    Debug,
}

impl Level {
    pub const ALL: [Level; 5] = [
        Level::Off,
        Level::Error,
        Level::Warning,
        Level::Info,
        Level::Debug,
    ];
    fn query(self) -> Option<&'static str> {
        match self {
            Level::Off => None,
            Level::Error => Some("error"),
            Level::Warning => Some("warning"),
            Level::Info => Some("info"),
            Level::Debug => Some("debug"),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Level::Off => crate::i18n::t().logs.level.off,
            Level::Error => crate::i18n::t().logs.level.error,
            Level::Warning => crate::i18n::t().logs.level.warning,
            Level::Info => crate::i18n::t().logs.level.info,
            Level::Debug => crate::i18n::t().logs.level.debug,
        }
    }
    /// The badge used by the log page, shared with application events.
    pub fn badge(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warning => "WARN",
            Level::Info => "INFO",
            Level::Debug | Level::Off => "DEBUG",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub time: u64,
    pub level: Level,
    pub text: String,
}

// Days since 1970-01-01 to a proleptic Gregorian date, in UTC.
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// One line per entry in the order shown, stamped in UTC so a shared file reads the same anywhere.
pub fn export<'a>(entries: impl IntoIterator<Item = (u64, &'a str, &'a str)>) -> String {
    let mut out = String::new();
    for (time, level, text) in entries {
        let (y, m, d) = civil((time / 86400) as i64);
        let s = time % 86400;
        out.push_str(&format!(
            "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z  {level:<5}  {text}\n",
            s / 3600,
            s / 60 % 60,
            s % 60
        ));
    }
    out
}

// VpnOwner holds Android's descriptor even if the Rust traffic stream has ended.
// These are service observations, not a query of the device's other VPNs.
#[cfg(any(target_os = "android", test))]
fn android_vpn_snapshot(flags: Option<i32>) -> String {
    let Some(flags @ 0..=27) = flags else {
        return "android_vpn=unknown\n".into();
    };
    let last = match flags >> 2 {
        0 => "none",
        1 => "engine_failure",
        2 => "revoked",
        3 => "user_stop",
        4 => "backend_stop",
        5 => "destroyed",
        _ => "other",
    };
    format!(
        "android_tun={}\nandroid_forwarder={}\nandroid_last_stop={last}\n",
        flags & 1 != 0,
        flags & 2 != 0
    )
}

/// Diagnostic files are shared outside the app. Only write fixed tokens, never
/// exception strings, provider URLs, process names or user-provided log text.
pub fn diagnostic<'a>(
    status: &crate::service::Status,
    entries: impl IntoIterator<Item = (u64, &'a str, &'a str, bool)>,
) -> String {
    use std::fmt::Write;
    let strings = crate::i18n::t();
    let known = [
        (strings.core.lost, "engine.lost"),
        (strings.service.core_unresponsive, "engine.unresponsive"),
        (strings.service.restart_exhausted, "engine.retry_limit"),
        (strings.core.invalid_yaml, "parse.invalid_yaml"),
        (strings.core.provider_local, "provider.local"),
        (strings.core.provider_url, "provider.url"),
        (strings.core.provider_type, "provider.type"),
        (strings.core.missing_proxy_source, "provider.missing_proxy"),
        (strings.core.missing_rule_source, "provider.missing_rules"),
        (strings.core.geodata_corrupt, "geo.invalid"),
        (strings.core.geodata_missing, "geo.missing"),
        (strings.geo.invalid, "geo.invalid"),
        (strings.geo.io, "geo.io"),
        (strings.geo.download, "geo.download"),
        (strings.geo.timeout, "geo.timeout"),
        (strings.geo.source, "geo.source"),
        (strings.geo.bad_source, "geo.source"),
        (strings.geo.too_large, "geo.limit"),
        (strings.geo.tls, "geo.tls"),
        (strings.geo.limited, "geo.rate_limit"),
        (strings.home.vpn_denied, "vpn.authorization"),
        (
            strings.home.vpn_permission_timeout,
            "vpn.permission_timeout",
        ),
        (strings.home.vpn_prompt_failed, "vpn.prompt"),
        (strings.settings.android_vpn.start_failed, "vpn.start"),
        (strings.settings.android_vpn.start_timeout, "vpn.timeout"),
        (strings.settings.android_vpn.forward_failed, "vpn.forward"),
        (strings.settings.android_vpn.empty_allowlist, "vpn.no_apps"),
        (strings.core.check_timeout, "validation.timeout"),
        (strings.core.port_busy, "listener.busy"),
        (strings.core.android_port_busy, "listener.busy"),
        (strings.core.android_owner_required, "vpn.owner_unavailable"),
        (strings.core.start_timeout, "startup.timeout"),
        (strings.subscription.request_timeout, "subscription.timeout"),
        (strings.subscription.invalid_link, "subscription.invalid"),
        (strings.subscription.duplicate, "subscription.duplicate"),
        (strings.subscription.unlock_failed, "vault.locked"),
        (strings.subscription.unlock_failed_android, "vault.locked"),
        (strings.service.links_locked_android, "vault.locked"),
        (
            strings.settings.system.vault_unavailable_android,
            "vault.unavailable",
        ),
        (strings.service.android_upgrade_failed, "migration.failed"),
        (strings.service.tun_reauth, "vpn.authorization"),
        (strings.service.tun_auth_interrupted, "vpn.interrupted"),
    ];
    let classify = |text: &str| {
        known
            .iter()
            .find(|(msg, _)| *msg == text)
            .map(|(_, tag)| *tag)
    };
    let mut report = format!(
        "ClashLite {} / {} / {}\nphase={:?}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        status.phase
    );
    let _ = writeln!(report, "service_tun={}", status.network.tun());
    let _ = writeln!(report, "retry_limit={}", status.restart_exhausted);
    #[cfg(target_os = "android")]
    report.push_str(&android_vpn_snapshot(
        crate::platform::android::vpn_diagnostic(),
    ));
    for (stage, message) in [
        (
            "subscription",
            status
                .library
                .result
                .as_ref()
                .and_then(|r| r.as_ref().err()),
        ),
        (
            "geo",
            status.geo.result.as_ref().and_then(|r| r.as_ref().err()),
        ),
        ("vpn", status.network_error.as_ref()),
        ("service", status.error.as_ref()),
    ] {
        if let Some(text) = message {
            let _ = writeln!(report, "{stage}={}", classify(text).unwrap_or("failed"));
        }
    }
    report.push_str("utc_seconds source level category\n");
    for (time, level, text, core) in entries {
        let level = match level.to_ascii_uppercase().as_str() {
            "ERROR" | "ERR" => "ERROR",
            "WARN" | "WARNING" => "WARN",
            "INFO" => "INFO",
            "DEBUG" => "DEBUG",
            _ => "OTHER",
        };
        let source = if core { "core" } else { "app" };
        let category = classify(text).unwrap_or("other");
        let _ = writeln!(report, "{time} {source} {level} {category}");
    }
    report
}

#[test]
fn diagnostic_distinguishes_engine_and_android_tunnel_ownership() {
    let mut status = crate::service::Status::default();
    let messages = crate::i18n::t();
    for (message, category) in [
        (messages.core.lost, "engine.lost"),
        (messages.service.core_unresponsive, "engine.unresponsive"),
        (messages.service.restart_exhausted, "engine.retry_limit"),
    ] {
        status.error = Some(message.into());
        let text = diagnostic(&status, []);
        assert!(text.contains("service_tun=false\n"));
        assert!(text.contains(&format!("service={category}\n")));
    }
    status.network = crate::network::Mode::Tun;
    assert!(diagnostic(&status, []).contains("service_tun=true\n"));
    for (index, last) in [
        "none",
        "engine_failure",
        "revoked",
        "user_stop",
        "backend_stop",
        "destroyed",
        "other",
    ]
    .iter()
    .enumerate()
    {
        for state in 0..4 {
            let text = android_vpn_snapshot(Some((index as i32) * 4 + state));
            assert!(text.contains(&format!("android_tun={}\n", state & 1 != 0)));
            assert!(text.contains(&format!("android_forwarder={}\n", state & 2 != 0)));
            assert!(text.contains(&format!("android_last_stop={last}\n")));
        }
    }
    for flags in [None, Some(-1), Some(28), Some(i32::MAX)] {
        assert_eq!(android_vpn_snapshot(flags), "android_vpn=unknown\n");
    }
}

#[test]
fn diagnostic_exports_only_known_geo_and_android_vpn_categories() {
    let mut status = crate::service::Status::default();
    let strings = crate::i18n::t();
    status.geo.result = Some(Err(strings.geo.tls.into()));
    status.network_error = Some(strings.settings.android_vpn.empty_allowlist.into());
    let report = diagnostic(
        &status,
        [
            (1, "warn", strings.geo.timeout, false),
            (
                2,
                "error",
                strings.settings.android_vpn.forward_failed,
                false,
            ),
            (3, "warn", strings.home.vpn_permission_timeout, false),
            (4, "error", strings.service.links_locked_android, false),
            (
                5,
                "error",
                strings.settings.system.vault_unavailable_android,
                false,
            ),
        ],
    );
    for token in [
        "geo=geo.tls",
        "vpn=vpn.no_apps",
        "1 app WARN geo.timeout",
        "2 app ERROR vpn.forward",
        "3 app WARN vpn.permission_timeout",
        "4 app ERROR vault.locked",
        "5 app ERROR vault.unavailable",
    ] {
        assert!(report.contains(token), "{token}");
    }
}

#[test]
fn diagnostic_omits_untrusted_values_even_in_levels_and_errors() {
    let private = "https://example.invalid/key?secret=q node-private 192.0.2.1";
    let mut status = crate::service::Status::default();
    status.library.result = Some(Err(crate::i18n::t().core.invalid_yaml.into()));
    status.network_error = Some(private.into());
    status.geo.result = Some(Err(private.into()));
    let report = diagnostic(
        &status,
        [(42, private, private, true), (43, "warn", private, false)],
    );
    assert!(report.contains("subscription=parse.invalid_yaml"));
    assert!(report.contains("vpn=failed"));
    assert!(report.contains("geo=failed"));
    assert!(report.contains("42 core OTHER other"));
    assert!(report.contains("43 app WARN other"));
    for value in private.split_whitespace() {
        assert!(!report.contains(value));
    }
}

const MAX_LINE: usize = 4096;
const FLUSH: Duration = Duration::from_millis(250);

fn parse(line: &str) -> Option<Entry> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let level = match v["type"].as_str()? {
        "error" => Level::Error,
        "warning" => Level::Warning,
        "info" => Level::Info,
        "debug" => Level::Debug,
        _ => return None,
    };
    let mut text: String = v["payload"].as_str()?.chars().take(MAX_LINE).collect();
    text.retain(|c| !c.is_control() || c == '\t');
    Some(Entry {
        time: crate::subscriptions::now(),
        level,
        text,
    })
}

/// A running subscription. Dropping it stops the worker.
pub struct Follow {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    pub level: Level,
    pub secret: String,
}

impl Follow {
    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn follow(
    api: &Controller,
    level: Level,
    sink: Arc<dyn Fn(Vec<Entry>) + Send + Sync>,
) -> Option<Follow> {
    let query = level.query()?;
    let stop = Arc::new(AtomicBool::new(false));
    let alive = Arc::new(AtomicBool::new(true));
    let handle = Follow {
        stop: stop.clone(),
        alive: alive.clone(),
        level,
        secret: api.secret.clone(),
    };
    let api = api.clone();
    std::thread::spawn(move || {
        let _ = run(&api, query, &stop, &*sink);
        alive.store(false, Ordering::Relaxed);
    });
    Some(handle)
}

fn run(
    api: &Controller,
    query: &str,
    stop: &AtomicBool,
    sink: &(dyn Fn(Vec<Entry>) + Send + Sync),
) -> std::io::Result<()> {
    let mut socket = TcpStream::connect_timeout(&api.address, Duration::from_millis(400))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    write!(
        socket,
        "GET /logs?level={query} HTTP/1.0\r\nHost: {}\r\nAuthorization: Bearer {}\r\n\r\n",
        api.address, api.secret
    )?;
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if !line.starts_with("HTTP/1.") || !line.contains(" 200 ") {
        return Err(std::io::Error::other("rejected"));
    }
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line == "\r\n" {
            break;
        }
    }
    // Short reads let the worker notice a stop request between log lines.
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(200)))?;
    let mut batch = Vec::new();
    let mut flushed = Instant::now();
    let mut raw = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) => break,
            Ok(_) if raw.ends_with(b"\n") => {
                if let Some(entry) = std::str::from_utf8(&raw).ok().and_then(parse) {
                    batch.push(entry);
                }
                raw.clear();
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e),
        }
        if raw.len() > MAX_LINE * 4 {
            raw.clear();
        }
        if !batch.is_empty() && flushed.elapsed() >= FLUSH {
            sink(std::mem::take(&mut batch));
            flushed = Instant::now();
        }
    }
    if !batch.is_empty() && !stop.load(Ordering::Relaxed) {
        sink(batch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn civil_dates_and_export_lines_use_utc() {
        assert_eq!(super::civil(0), (1970, 1, 1));
        assert_eq!(super::civil(19782), (2024, 2, 29));
        let text = super::export([(1709164805, "WARN", "port busy"), (0, "INFO", "start")]);
        assert_eq!(
            text,
            "2024-02-29 00:00:05Z  WARN   port busy\n1970-01-01 00:00:00Z  INFO   start\n"
        );
    }
    use super::*;

    #[test]
    fn parses_core_lines_and_strips_control_characters() {
        let e = parse(r#"{"type":"info","payload":"[TCP] a --> b\u001b[0m match"}"#).unwrap();
        assert_eq!(e.level, Level::Info);
        assert_eq!(e.text, "[TCP] a --> b[0m match");
        assert!(parse(r#"{"type":"trace","payload":"x"}"#).is_none());
        assert!(parse("not json").is_none());
        assert!(Level::Off.query().is_none());
        assert_eq!(
            serde_json::from_str::<Level>(r#""warning""#).unwrap(),
            Level::Warning
        );
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_core_reports_matched_connections() {
        use std::io::Read;
        let dir = tempfile::tempdir().unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let files = crate::core::Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            ..Default::default()
        };
        let raw = format!("mixed-port: {port}\nmode: rule\nrules: ['MATCH,DIRECT']\n");
        let core = crate::core::Core::start_raw(&files, dir.path(), None, &raw).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let _follow = follow(
            &core.controller,
            Level::Info,
            Arc::new(move |v| {
                let _ = tx.lock().unwrap().send(v);
            }),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let dst = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", core.http_port.unwrap())).unwrap();
        write!(
            client,
            "CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n\r\n",
            dst.local_addr().unwrap()
        )
        .unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        assert!(client.read(&mut [0; 256]).unwrap() > 0);
        let target = dst.local_addr().unwrap().to_string();
        let start = Instant::now();
        loop {
            let batch = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            if batch
                .iter()
                .any(|e| e.level == Level::Info && e.text.contains(&target))
            {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    #[test]
    fn follows_a_mock_stream_until_dropped() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Controller {
            address: server.local_addr().unwrap(),
            secret: "test".into(),
        };
        let peer = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            assert!(request.starts_with("GET /logs?level=info "));
            socket
                .write_all(
                    b"HTTP/1.0 200 OK\r\n\r\n{\"type\":\"info\",\"payload\":\"one\"}\n\n{\"type\":\"error\",\"payload\":\"two\"}\n",
                )
                .unwrap();
            std::thread::sleep(Duration::from_millis(800));
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let f = follow(
            &api,
            Level::Info,
            Arc::new(move |v| tx.lock().unwrap().send(v).unwrap()),
        )
        .unwrap();
        let got = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(
            got.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
            ["one", "two"]
        );
        assert_eq!(got[1].level, Level::Error);
        drop(f);
        peer.join().unwrap();
    }
}
