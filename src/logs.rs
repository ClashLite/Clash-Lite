//! Follows the core's `/logs` stream on a worker thread.
use crate::proxy::Controller;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub const LOG_PAGE: usize = 200;
pub type LogRow = (u64, String, String);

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
    for (time, entry_level, msg) in entries {
        if level.is_some_and(|level| level != entry_level) {
            continue;
        }
        if !query.is_empty() && !msg.to_lowercase().contains(query) {
            continue;
        }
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

#[derive(Default)]
struct Cancellation {
    stopped: AtomicBool,
    // The handle can wake a blocked worker without extending the socket
    // lifetime when the peer disconnects first.
    socket: Mutex<Weak<TcpStream>>,
}

impl Cancellation {
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

/// A running subscription. Dropping it stops the worker.
pub struct Follow {
    stop: Arc<Cancellation>,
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
        self.stop.stopped.store(true, Ordering::Release);
        if let Some(socket) = self.stop.socket.lock().unwrap().upgrade() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

pub fn follow(
    api: &Controller,
    level: Level,
    sink: Arc<dyn Fn(Vec<Entry>) + Send + Sync>,
) -> Option<Follow> {
    let query = level.query()?;
    let stop = Arc::new(Cancellation::default());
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
    stop: &Cancellation,
    sink: &(dyn Fn(Vec<Entry>) + Send + Sync),
) -> std::io::Result<()> {
    let stream = Arc::new(TcpStream::connect_timeout(
        &api.address,
        Duration::from_millis(400),
    )?);
    *stop.socket.lock().unwrap() = Arc::downgrade(&stream);
    // Drop may have raced the connect before it could see this socket.
    if stop.stopped() {
        return Ok(());
    }
    let mut socket = stream.as_ref();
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
    // An idle stream sleeps until data, EOF or cancellation. Only a
    // pending batch needs a deadline to flush sparse records.
    socket.set_read_timeout(None)?;
    let mut batch = Vec::new();
    let mut flushed = Instant::now();
    let mut raw = Vec::new();
    while !stop.stopped() {
        let was_empty = batch.is_empty();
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
        if stop.stopped() {
            return Ok(());
        }
        if !batch.is_empty() {
            let remaining = FLUSH.saturating_sub(flushed.elapsed());
            if remaining.is_zero() {
                sink(std::mem::take(&mut batch));
                flushed = Instant::now();
                if !was_empty {
                    socket.set_read_timeout(None)?;
                }
            } else if was_empty {
                socket.set_read_timeout(Some(remaining))?;
            }
        }
    }
    if !batch.is_empty() && !stop.stopped() {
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
        assert!(parse("").is_none());
        assert!(parse(r#"{"type":"debug","payload":"partial"#).is_none());
        let payload = "界".repeat(MAX_LINE + 1);
        let line = serde_json::json!({"type":"debug","payload":payload}).to_string();
        let entry = parse(&line).unwrap();
        assert_eq!(entry.level, Level::Debug);
        assert_eq!(entry.text, "界".repeat(MAX_LINE));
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
    fn dropping_subscription_interrupts_a_pending_header() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Controller {
            address: server.local_addr().unwrap(),
            secret: "test".into(),
        };
        let f = follow(&api, Level::Debug, Arc::new(|_| panic!("unexpected log"))).unwrap();
        let (socket, _) = server.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
        }
        drop(f);
        match reader.read_line(&mut line) {
            Ok(0) => {}
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            other => panic!("expected cancellation, got {other:?}"),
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
            // A sparse batch must arrive without EOF. The worker must then
            // leave its blocking read as soon as the subscription is dropped.
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut rest = Vec::new();
            match std::io::Read::read_to_end(&mut reader, &mut rest) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
                other => panic!("subscription stayed open: {other:?}"),
            }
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
