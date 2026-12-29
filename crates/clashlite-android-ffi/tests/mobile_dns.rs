//! Only loopback sockets and synthetic .test domains. Observe queries at
//! independent resolvers as well as the HTTP tunnel selected by Concord.
mod common;
use clashlite::session;
use common::{LocalService, call, config, listener, receive, round_trip, serve, until};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

struct Resolver {
    address: String,
    queries: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    task: Option<thread::JoinHandle<()>>,
}

impl Drop for Resolver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

impl Resolver {
    fn open(label: &'static str) -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = socket.local_addr().unwrap().to_string();
        let queries = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let running = stop.clone();
        let log = queries.clone();
        let task = thread::spawn(move || {
            let mut buf = [0; 4096];
            while !running.load(Ordering::Acquire) {
                let Ok((n, peer)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                if n < 17 || !peer.ip().is_loopback() {
                    continue;
                }
                let Some(end) = buf[12..n].iter().position(|b| *b == 0).map(|i| i + 17) else {
                    continue;
                };
                if end > n {
                    continue;
                }
                let mut labels = Vec::new();
                let mut i = 12;
                while i + 1 < end - 4 {
                    let len = buf[i] as usize;
                    if i + 1 + len > end - 5 {
                        break;
                    }
                    labels.push(String::from_utf8_lossy(&buf[i + 1..i + 1 + len]).into_owned());
                    i += 1 + len;
                }
                let name = labels.join(".").to_ascii_lowercase();
                let ok = name.ends_with(".test");
                if ok {
                    eprintln!("resolver {label} {name} type {}", buf[end - 3]);
                    log.lock().unwrap().push(name);
                }
                let has_answer = ok && buf[end - 3] == 1;
                let mut answer = buf[..end].to_vec();
                answer[2..12].copy_from_slice(&[
                    0x81,
                    if ok { 0x80 } else { 0x83 },
                    0,
                    1,
                    0,
                    u8::from(has_answer),
                    0,
                    0,
                    0,
                    0,
                ]);
                if has_answer {
                    answer.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 127, 0, 0, 1]);
                }
                let _ = socket.send_to(&answer, peer);
            }
        });
        Self {
            address,
            queries,
            stop,
            task: Some(task),
        }
    }
    fn saw(&self, name: &str) -> bool {
        self.queries.lock().unwrap().iter().any(|s| s == name)
    }
}

fn domain(port: u16, name: &str, server: &TcpListener, proxy: Option<&TcpListener>, marker: u8) {
    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let target = format!("{name}:{}", server.local_addr().unwrap().port());
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"
    )
    .unwrap();
    let mut exit = receive(proxy.unwrap_or(server));
    if proxy.is_some() {
        let mut headers = BufReader::new(&exit).lines();
        let first = headers.next().unwrap().unwrap();
        assert!(first.starts_with("CONNECT "));
        assert!(headers.any(|line| line.unwrap().is_empty()));
        exit.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
    }
    let mut reply = BufReader::new(client);
    let mut first = String::new();
    reply.read_line(&mut first).unwrap();
    assert!(first.contains(" 200 "), "{first}");
    while {
        first.clear();
        reply.read_line(&mut first).unwrap() > 2
    } {}
    reply.get_mut().write_all(&[marker; 512]).unwrap();
    let mut data = [0; 512];
    exit.read_exact(&mut data).unwrap();
    assert_eq!(data, [marker; 512]);
    exit.write_all(&[marker + 1; 512]).unwrap();
    reply.read_exact(&mut data).unwrap();
    assert_eq!(data, [marker + 1; 512]);
    eprintln!("loopback {name} {marker} ok");
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_dns() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b, origin, remote) = (listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let [primary, backup, proxy, direct, split] =
        ["main", "fallback", "proxy", "direct", "policy"].map(Resolver::open);
    let _service = LocalService::start(dir.path(), port);
    until("initial", |s| s["phase"] == "idle");
    session::VISIBLE.store(true, Ordering::Release);
    let yaml=config("Proxy",&a,&b)
        .replacen("server: 127.0.0.1","server: gateway.qa.test",1)
        .replace("  - MATCH,Proxy", "  - NETWORK,udp,DIRECT\n  - DOMAIN-SUFFIX,direct.test,DIRECT\n  - DOMAIN-SUFFIX,policy.test,DIRECT\n  - IP-CIDR,127.0.0.0/8,Proxy\n  - MATCH,REJECT");
    call(json!({"op":"import","text":format!("http://{}/qa-source",remote.local_addr().unwrap())}));
    serve(&remote, &yaml, 100);
    until("test source", |s| s["count"] == 1 && s["busy"] == false);
    let form = call(json!({"op":"dns"}));
    let mut request = json!({"op":"preview_dns","revision":form["revision"],"custom":true,
        "nameserver":primary.address,"fallback":backup.address,"policy":format!("+.policy.test={}",split.address),
        "fake_ip":true,"fake_ip_filter":"+.direct.test, +.policy.test",
        "advanced":{"bootstrap":primary.address,"proxy":proxy.address,"direct":direct.address,
            "respect_rules":false,"fake_range":"198.19.0.1/16","geoip":false,"country":"CN",
            "domains":"+.fallback.test","cidr":""}});
    let view = call(request.clone());
    assert_eq!(view["mode"], "fake-ip");
    assert_eq!(view["follow"], true);
    assert!(!view.to_string().contains("127.0.0.1"));
    assert_eq!(form, call(json!({"op":"dns"})));
    request["op"] = "save_dns".into();
    call(request.clone());
    until("saved advanced DNS", |s| {
        s["custom_dns"] == true && s["busy"] == false
    });
    assert_eq!(call(json!({"op":"dns"}))["advanced"], request["advanced"]);
    call(json!({"op":"refresh"}));
    until("core accepts DNS", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &origin, &a, 102);
    assert!(proxy.saw("gateway.qa.test"));
    domain(port, "site.direct.test", &origin, None, 103);
    assert!(direct.saw("site.direct.test"));
    domain(port, "site.policy.test", &origin, None, 104);
    assert!(split.saw("site.policy.test"));
    assert!(!direct.saw("site.policy.test"));
    domain(port, "site.main.test", &origin, Some(&a), 105);
    assert!(primary.saw("site.main.test"));
    domain(port, "site.fallback.test", &origin, Some(&a), 106);
    assert!(backup.saw("site.fallback.test"));
    for host in [
        "gateway.qa.test",
        "site.direct.test",
        "site.policy.test",
        "site.fallback.test",
    ] {
        assert!(!primary.saw(host), "{host} reached the default resolver");
    }
    // Switch from Fake-IP to real addresses with rule-aware upstreams. An
    // outdated form must not put the old resolver back over the new one.
    request["revision"] = call(json!({"op":"dns"}))["revision"].clone();
    request["advanced"]["respect_rules"] = true.into();
    request["fake_ip"] = false.into();
    let mut preview = request.clone();
    preview["op"] = "preview_dns".into();
    let view = call(preview);
    assert_eq!(view["mode"], "redir-host");
    assert_eq!(view["respect"], true);
    assert_eq!(view["filter"], 0);
    call(request.clone());
    until("hot switch DNS", |s| {
        s["phase"] == "running"
            && !s["busy"].as_bool().unwrap()
            && call(json!({"op":"dns"}))["advanced"]["respect_rules"] == true
    });
    let stale: Value =
        serde_json::from_str(&clashlite_android_ffi::api::exchange(&request.to_string())).unwrap();
    assert_eq!(stale["failure"], "dns_stale");
    domain(port, "edited.main.test", &origin, Some(&a), 107);
    assert!(primary.saw("edited.main.test"));
    domain(port, "edited.policy.test", &origin, None, 108);
    assert!(split.saw("edited.policy.test"));
    call(json!({"op":"stop_core"}));
    until("stopped", |s| s["phase"] == "idle");
    let saved: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("files.json")).unwrap()).unwrap();
    assert_eq!(
        saved["dns"]["advanced"]["dns"]["direct_nameserver"][0],
        direct.address
    );
    assert_eq!(
        saved["dns"]["advanced"]["dns"]["fake_ip_range"],
        "198.19.0.1/16"
    );
}
