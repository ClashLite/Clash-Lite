//! One private service per integration-test process, loopback endpoints only.
use clashlite::{core::Files, delay_cache, service, session};
use clashlite_android_ffi::api;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(12);

pub struct LocalService;

impl LocalService {
    pub fn start(data: &Path, port: u16) -> Self {
        let mut files = Files::default();
        files.prefs.startup_proxy = false;
        files.prefs.startup_tun = false;
        files.prefs.startup_running = false;
        files.prefs.auto_update_check = false;
        files.prefs.auto_restart = false;
        files.prefs.allow_lan = false;
        files.prefs.geo_days = 0;
        files.prefs.mixed_port = port.try_into().ok();
        fs::write(data.join("files.json"), serde_json::to_vec(&files).unwrap()).unwrap();
        Self::open(data)
    }
    pub fn open(data: &Path) -> Self {
        let exe = std::env::var_os("CLASHLITE_TEST_EXE").expect("set CLASHLITE_TEST_EXE");
        delay_cache::init(data);
        session::install(data.to_owned(), true, true);
        let tx = service::start_with_paths(
            data.to_owned(),
            exe.into(),
            data.join("geo"),
            None,
            session::note_status,
            session::note_groups,
            session::note_flows,
            session::note_core_logs,
            session::note_quit,
        );
        session::bind_commands(tx);
        Self
    }
}

impl Drop for LocalService {
    fn drop(&mut self) {
        session::send(service::Message::Quit);
        if !session::wait_quit(WAIT) && !thread::panicking() {
            panic!("service did not exit");
        }
    }
}

pub fn call(packet: Value) -> Value {
    assert_ne!(packet["op"], "connect");
    let value: Value = serde_json::from_str(&api::exchange(&packet.to_string())).unwrap();
    assert!(value.get("failure").is_none(), "{}: {value}", packet["op"]);
    value
}

/// Read the catalog generation a fresh list or confirmation is based on.
#[allow(dead_code)]
pub fn revision() -> Value {
    call(json!({"op":"status"}))["results"].clone()
}

pub fn until(step: &str, mut ready: impl FnMut(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let s = call(json!({"op":"status"}));
        assert_eq!(s["connected"], false);
        if ready(&s) {
            eprintln!("{step} ok");
            return s;
        }
        assert!(start.elapsed() < WAIT, "{step}: {s}");
        thread::sleep(Duration::from_millis(40));
    }
}

pub fn listener() -> TcpListener {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
}

pub fn config(group: &str, a: &TcpListener, b: &TcpListener) -> String {
    let a = a.local_addr().unwrap().port();
    let b = b.local_addr().unwrap().port();
    format!(
        "mode: rule
proxies:
  - {{name: qa-a, type: http, server: 127.0.0.1, port: {a}}}
  - {{name: qa-b, type: http, server: 127.0.0.1, port: {b}}}
proxy-groups:
  - {{name: {group}, type: select, proxies: [qa-a, qa-b]}}
rules:
  - MATCH,{group}
"
    )
}

pub fn receive(listener: &TcpListener) -> TcpStream {
    let limit = Instant::now() + WAIT;
    listener.set_nonblocking(true).unwrap();
    let socket = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("loopback accept: {e}"),
        }
        assert!(
            Instant::now() < limit,
            "missed local port {}",
            listener.local_addr().unwrap().port()
        );
        thread::sleep(Duration::from_millis(10));
    };
    socket.set_nonblocking(false).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    socket.set_write_timeout(Some(WAIT)).unwrap();
    socket
}

pub fn serve(source: &TcpListener, config: &str, download: u64) {
    let mut socket = receive(source);
    let mut req = BufReader::new(&socket).lines();
    assert!(req.next().unwrap().unwrap().starts_with("GET /qa-source "));
    assert!(req.any(|line| line.unwrap().is_empty()));
    write!(socket, "HTTP/1.1 200 OK\r\nsubscription-userinfo: upload=10; download={download}; total=1024; expire=2090000000\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{config}",config.len()).unwrap();
}

// Check the observed egress independently of the selected label. Even if a
// rule unexpectedly goes direct the destination is another loopback socket.
pub fn round_trip(port: u16, direct: &TcpListener, expected: &TcpListener, mark: u8) {
    let target = direct.local_addr().unwrap();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"
    )
    .unwrap();
    let mut exit = receive(expected);
    if expected.local_addr().unwrap() != target {
        let mut request = BufReader::new(&exit).lines();
        let first = request.next().unwrap().unwrap();
        assert!(first.starts_with(&format!("CONNECT {target} ")));
        assert!(request.any(|line| line.unwrap().is_empty()));
        exit.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
    }
    let mut client = BufReader::new(stream);
    let mut reply = String::new();
    client.read_line(&mut reply).unwrap();
    assert!(reply.contains(" 200 "), "{reply}");
    while {
        reply.clear();
        client.read_line(&mut reply).unwrap() > 2
    } {}
    client.get_mut().write_all(&[1; 512]).unwrap();
    let mut body = [0; 512];
    exit.read_exact(&mut body).unwrap();
    assert_eq!(body, [1; 512]);
    exit.write_all(&[mark; 512]).unwrap();
    client.read_exact(&mut body).unwrap();
    assert_eq!(body, [mark; 512]);
    eprintln!("loopback {mark} verified");
}
