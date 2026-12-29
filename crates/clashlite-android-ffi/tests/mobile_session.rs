//! Compose JSON → service → real Concord → loopback. Keep the global session
//! singleton in a separate test process. No system proxy, VPN or public endpoint.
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

struct LocalService;

impl LocalService {
    fn start(data: &Path, port: u16) -> Self {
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

fn call(packet: Value) -> Value {
    assert_ne!(packet["op"], "connect");
    let value: Value = serde_json::from_str(&api::exchange(&packet.to_string())).unwrap();
    assert!(value.get("failure").is_none(), "{}: {value}", packet["op"]);
    value
}

fn until(step: &str, mut ready: impl FnMut(&Value) -> bool) -> Value {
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

fn listener() -> TcpListener {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
}

fn config(group: &str, a: &TcpListener, b: &TcpListener) -> String {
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

fn receive(listener: &TcpListener) -> TcpStream {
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

fn serve(source: &TcpListener, config: &str, download: u64) {
    let mut socket = receive(source);
    let mut req = BufReader::new(&socket).lines();
    assert!(req.next().unwrap().unwrap().starts_with("GET /qa-source "));
    assert!(req.any(|line| line.unwrap().is_empty()));
    write!(socket, "HTTP/1.1 200 OK\r\nsubscription-userinfo: upload=10; download={download}; total=1024; expire=2090000000\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{config}",config.len()).unwrap();
}

fn remote_row() -> Value {
    let data = call(json!({"op":"profiles","offset":0}));
    assert_eq!(data["remote"], 1);
    assert!(!data.to_string().contains("qa-source"));
    data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["remote"] == true)
        .unwrap()
        .clone()
}

// Check the observed egress independently of the selected label. Even if a
// rule unexpectedly goes direct the destination is another loopback socket.
fn round_trip(port: u16, direct: &TcpListener, expected: &TcpListener, mark: u8) {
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

fn prepare_profiles(a: &TcpListener, b: &TcpListener) -> (Value, Value) {
    call(json!({"op":"open","page":"Files"}));
    call(json!({"op":"import","text":config("Proxy",a,b)}));
    let first = until("import A", |s| s["count"] == 1 && s["busy"] == false)["active"].clone();
    assert!(first.is_string());
    call(json!({"op":"rename","id":first,"name":"qa-plateau"}));
    until("rename", |s| {
        s["profile"] == "qa-plateau" && s["busy"] == false
    });
    let source = listener();
    let second = config("Alternate", a, b);
    let link = format!("http://{}/qa-source", source.local_addr().unwrap());
    call(json!({"op":"import","text":link}));
    serve(&source, &second, 80);
    until("import B", |s| s["count"] == 2 && s["busy"] == false);
    let profiles = call(json!({"op":"profiles","offset":0}));
    let rows = profiles["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["nodes"] == 2));
    let other = &rows.iter().find(|r| r["id"] != first).unwrap()["id"];
    let before = remote_row();
    assert_eq!(&before["id"], other);
    assert_eq!(before["quota"]["used"], 90);
    assert_eq!(before["quota"]["remain"], 934);
    assert_eq!(before["quota"]["ratio"], 934.0 / 1024.0);
    assert_eq!(
        before["usage"],
        json!({"download":80,"upload":10,"expire":2090000000_u64,"total":1024})
    );
    call(json!({"op":"set_interval","id":other,"minutes":120}));
    until("schedule", |s| {
        s["busy"] == false && remote_row()["interval"] == 120
    });
    call(json!({"op":"update_many","ids":[other]}));
    serve(&source, "proxies: [\n", 1000);
    until("reject malformed update", |s| {
        s["busy"] == false && remote_row()["outcome"] == "failed"
    });
    let failed = remote_row();
    assert_eq!(failed["usage"], before["usage"]);
    assert_eq!(failed["quota"], before["quota"]);
    assert_eq!(failed["nodes"], 2);
    call(json!({"op":"retry_failed"}));
    serve(&source, &second, 120);
    until("retry", |s| {
        s["busy"] == false && remote_row()["usage"]["download"] == 120
    });
    assert_eq!(remote_row()["interval"], 120);
    assert_eq!(remote_row()["quota"]["used"], 130);
    assert_eq!(remote_row()["quota"]["remain"], 894);
    assert_eq!(call(json!({"op":"profiles","offset":0}))["failed"], 0);
    for id in [other, &first] {
        if call(json!({"op":"status"}))["active"] != *id {
            call(json!({"op":"select_profile","id":id}));
            until("switch", |s| s["active"] == *id && s["busy"] == false);
        }
    }
    (first, other.clone())
}

fn verify_reports(day: &Value) {
    until("traffic", |_| {
        let usage = call(json!({"op":"status","traffic":true, "cached_day": day}));
        let t = &usage["traffic"];
        assert!(t["day"] != *day || t.get("previous").is_none());
        t["today"]
            .as_array()
            .is_some_and(|v| v.iter().all(|n| n.as_u64().is_some_and(|n| n > 0)))
    });
    call(json!({"op":"open","page":"Logs"}));
    for core in [true, false] {
        let query = json!({"core":core,"mask":15,"search":"","ascending":true,"collapse":false});
        let logs = call(json!({"op":"logs","query":query,"offset":0}));
        assert!(!logs["rows"].as_array().unwrap().is_empty());
        let frame = &logs["frame"];
        let copy = call(json!({"op":"log_line","query":query,"frame":frame,"index":0}));
        assert!(!copy["text"].as_str().unwrap().is_empty());
        let report = call(json!({"op":"log_report","query":query,"frame":frame}));
        assert_eq!(report["count"], logs["total"]);
        for item in [report, call(json!({"op":"diagnostic"}))] {
            let text = item["text"].as_str().unwrap();
            assert!(!text.is_empty());
            for forbidden in ["127.0.0.1", "qa-plateau", "qa-a", "qa-b", "qa-source"] {
                assert!(!text.contains(forbidden));
            }
        }
    }
    call(json!({"op":"clear_logs","confirmed":true}));
    eprintln!("both log sources verified");
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn compose_session() {
    let temp = tempfile::tempdir().unwrap();
    let (direct, a, b) = (listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let _service = LocalService::start(temp.path(), port);
    let s = until("empty", |s| s["phase"] == "idle");
    assert_eq!(s["count"], 0);
    assert!(s.get("traffic").is_none());
    let initial = call(json!({"op":"status","traffic":true}));
    let day = &initial["traffic"]["day"];
    assert!(day.is_number());
    assert_eq!(initial["traffic"]["previous"].as_array().unwrap().len(), 29);
    let (first, other) = prepare_profiles(&a, &b);
    call(json!({"op":"refresh"}));
    call(json!({"op":"open","page":"Proxy"}));
    let s = until("local core", |s| {
        s["phase"] == "running" && s["group"] == "Proxy" && s["node"] == "qa-a"
    });
    assert_eq!(s["port"], port);
    assert_eq!(s["port_locked"], true);
    let rejected: Value =
        serde_json::from_str(&api::exchange(r#"{"op":"port","value":12345}"#)).unwrap();
    assert_eq!(rejected["failure"], "busy");
    let page = call(json!({"op":"nodes","group":"Proxy","search":"qa","offset":0}));
    assert_eq!(page["count"], 2);
    assert_eq!(page["current"], "qa-a");
    round_trip(port, &direct, &a, 90);
    call(json!({"op":"select","group":"Proxy","node":"qa-b"}));
    until("selected", |s| s["node"] == "qa-b");
    round_trip(port, &direct, &b, 91);
    call(json!({"op":"mode","mode":"direct"}));
    until("direct", |s| s["mode"] == "direct");
    round_trip(port, &direct, &direct, 92);
    call(json!({"op":"mode","mode":"rule"}));
    until("restore rule", |s| {
        s["mode"] == "rule" && s["node"] == "qa-b"
    });
    round_trip(port, &direct, &b, 93);
    call(json!({"op":"favorite","id":first,"group":"Proxy","node":"qa-b","enabled":true}));
    until("favorite", |s| s["favorite_count"] == 1);
    let favorites =
        call(json!({"op":"nodes","group":"Proxy","favorites_only":true,"search":"","offset":0}));
    assert_eq!(favorites["count"], 1);
    assert_eq!(favorites["rows"][0]["name"], "qa-b");
    call(json!({"op":"mode","mode":"global"}));
    until("global", |s| {
        s["mode"] == "global"
            && call(json!({"op":"nodes","group":"GLOBAL","search":"","offset":0}))["group"]
                == "GLOBAL"
    });
    call(json!({"op":"select","group":"GLOBAL","node":"qa-a"}));
    until("global selected", |s| s["node"] == "qa-a");
    round_trip(port, &direct, &a, 94);
    call(json!({"op":"mode","mode":"rule"}));
    until("rule still uses its own selection", |s| {
        s["mode"] == "rule" && s["node"] == "qa-b"
    });
    round_trip(port, &direct, &b, 95);
    for (id, group, node, count, exit, mark) in [
        (&other, "Alternate", "qa-a", 0, &a, 96),
        (&first, "Proxy", "qa-b", 1, &b, 97),
    ] {
        call(json!({"op":"select_profile","id":id}));
        let status = until("live switch", |s| {
            s["active"] == *id
                && s["busy"] == false
                && s["phase"] == "running"
                && s["group"] == group
                && s["node"] == node
        });
        assert_eq!(status["favorite_count"], count);
        round_trip(port, &direct, exit, mark);
    }
    verify_reports(day);
    call(json!({"op":"stop_core"}));
    until("normal shutdown", |s| {
        s["phase"] == "idle" && s["port_locked"] == false
    });
    call(json!({"op":"refresh"}));
    until("restart with saved node", |s| {
        s["phase"] == "running" && s["node"] == "qa-b" && s["favorite_count"] == 1
    });
    round_trip(port, &direct, &b, 98);
    call(json!({"op":"stop_core"}));
    until("stopped", |s| {
        s["phase"] == "idle" && s["port_locked"] == false
    });
}
