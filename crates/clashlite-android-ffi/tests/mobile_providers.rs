//! Local provider servers send distinct node and rule generations. Verify the
//! exact Android protocol, also when group refresh races a failed update.
mod common;
#[path = "common/streams.rs"]
mod streams;

use clashlite::session;
use common::{LocalService, call, listener, serve, until};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};
use streams::{Resolver, domain};

const FIRST: &str = "one.qa.test";
const SECOND: &str = "two.qa.test";
const NAME: &str = "same-qa";

struct Source {
    addr: SocketAddr,
    answer: Arc<Mutex<(u16, String)>>,
    count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    task: Option<thread::JoinHandle<()>>,
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.task.take().unwrap().join().is_err() && !thread::panicking() {
            panic!("provider server failed");
        }
    }
}

impl Source {
    fn new(text: String) -> Self {
        let server = listener();
        server.set_nonblocking(true).unwrap();
        let addr = server.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let answer = Arc::new(Mutex::new((200, text)));
        let data = answer.clone();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let task = thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let mut socket = match server.accept() {
                    Ok((socket, _)) => socket,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(e) => panic!("provider accept: {e}"),
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut lines = BufReader::new(&socket).lines();
                assert!(lines.next().unwrap().unwrap().starts_with("GET /fixture "));
                assert!(lines.any(|l| l.unwrap().is_empty()));
                seen.fetch_add(1, Ordering::Release);
                let (code, body) = data.lock().unwrap().clone();
                write!(socket,"HTTP/1.1 {code} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        Self {
            addr,
            stop,
            answer,
            count,
            task: Some(task),
        }
    }

    fn change(&self, code: u16, text: String) -> usize {
        *self.answer.lock().unwrap() = (code, text);
        self.seen()
    }

    fn seen(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }
}

fn nodes(names: &[&str], endpoint: &TcpListener) -> String {
    let mut text = "proxies:\n".to_owned();
    let port = endpoint.local_addr().unwrap().port();
    for name in names {
        text += &format!("  - {{name: {name}, type: http, server: 127.0.0.1, port: {port}}}\n");
    }
    text
}

fn rules(host: &str) -> String {
    format!("payload:\n  - DOMAIN,{host}\n")
}

fn reject(packet: Value, why: &str) {
    assert_ne!(packet["op"], "connect");
    let r: Value =
        serde_json::from_str(&clashlite_android_ffi::api::exchange(&packet.to_string())).unwrap();
    assert_eq!(r["failure"], why, "{r}");
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_providers() {
    let temp = tempfile::tempdir().unwrap();
    let (origin, feed, base, first, second) =
        (listener(), listener(), listener(), listener(), listener());
    let remote = Source::new(nodes(&["remote-a"], &first));
    let rule = Source::new(rules(FIRST));
    let dns = Resolver::open("providers", &[]);
    let port = listener().local_addr().unwrap().port();
    let document = format!(
        "{}proxy-providers:
  {NAME}: {{type: http, url: 'http://{}/fixture', interval: 86400}}
rule-providers:
  {NAME}: {{type: http, behavior: classical, url: 'http://{}/fixture', interval: 86400}}
proxy-groups:
  - {{name: Select, type: select, use: [{NAME}]}}
rules:
  - IP-CIDR,127.0.0.0/8,DIRECT,no-resolve
  - DOMAIN,fixture.qa.test,DIRECT
  - RULE-SET,{NAME},base
  - MATCH,Select
",
        nodes(&["base"], &base),
        remote.addr,
        rule.addr
    );

    let _service = LocalService::start(temp.path(), port);
    until("idle", |s| s["phase"] == "idle");
    session::VISIBLE.store(true, Ordering::Release);
    call(
        json!({"op":"save_dns","custom":true,"nameserver":dns.address,"fallback":"","fake_ip":false}),
    );
    until("loopback DNS", |s| {
        s["custom_dns"] == true && s["busy"] == false
    });
    call(json!({"op":"import","text":format!("http://{}/qa-source",feed.local_addr().unwrap())}));
    serve(&feed, &document, 111);
    let imported = until("provider profile", |s| {
        s["count"] == 1 && s["busy"] == false
    });
    let id = &imported["active"];
    let request = json!({"op":"providers","id":id,"offset":0});
    let list = || call(request.clone());
    let refresh = json!({"op":"reload_providers","id":id});
    let update = |kind: &str| json!({"op":"update_provider","id":id,"kind":kind,"name":NAME});
    let group = || call(json!({"op":"nodes","group":"Select","search":"remote-","offset":0}));
    let row = |value: &Value, kind: &str| {
        value["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == NAME && p["kind"] == kind)
            .unwrap()
            .clone()
    };

    reject(request.clone(), "offline");
    call(json!({"op":"refresh"}));
    call(json!({"op":"open","page":"Proxy"}));
    until("rule + proxy sources", |s| {
        s["phase"] == "running" && list()["pending"] == false
    });
    let old = list();
    assert_eq!(old["count"], 2, "{old}");
    for kind in ["Proxy", "Rule"] {
        let item = row(&old, kind);
        assert_eq!(item["count"], 1);
        assert_eq!(item["vehicle"], "HTTP");
    }
    assert!(remote.seen() > 0 && rule.seen() > 0);
    reject(
        json!({"op":"update_provider","id":id,"kind":"Rule","name":"removed"}),
        "invalid",
    );
    until("first group", |_| group()["current"] == "remote-a");
    domain(port, "fixture.qa.test", &origin, None, 142);
    assert!(dns.saw("fixture.qa.test"));
    domain(port, FIRST, &origin, Some(&base), 136);
    domain(port, SECOND, &origin, Some(&first), 137);

    let old_hits = remote.change(503, "intentionally offline; keep previous choices".into());
    let other_hits = rule.seen();
    let hold = remote.answer.lock().unwrap();
    let failed = call(update("Proxy"))["ticket"].as_u64().unwrap();
    until("pending proxy response", |_| remote.seen() > old_hits);
    let pending = list();
    assert_eq!(pending["busy"], NAME);
    assert_eq!(pending["busy_kind"], "Proxy");
    assert_eq!(pending["ticket"], failed);
    reject(update("Rule"), "busy");
    reject(refresh.clone(), "busy");
    drop(hold);
    until("failed provider", |_| list()["busy"].is_null());
    eprintln!(
        "source requests proxy {old_hits}->{}, rule {other_hits}->{}, error {}",
        remote.seen(),
        rule.seen(),
        list()["error"]
    );
    assert!(remote.seen() > old_hits);
    assert_eq!(other_hits, rule.seen());
    let before = list();
    assert_eq!(before["ticket"], failed);
    assert!(
        before["error"].as_str().is_some_and(|s| !s.is_empty()),
        "{before}"
    );
    assert!(!before.to_string().contains("offline;"));
    // Refresh the groups before Compose observes the reply. A later successful
    // group read must not convert the earlier failed source update into success.
    let rev = group()["revision"].as_u64().unwrap();
    call(json!({"op":"refresh"}));
    until("unrelated group refresh", |_| {
        group()["revision"].as_u64().unwrap() > rev
    });
    assert_eq!(list()["error"], before["error"]);
    assert_eq!(row(&list(), "Proxy")["count"], 1);
    domain(port, SECOND, &origin, Some(&first), 138);

    let reject_payload = |source: &Source, kind: &str, text: &str, expected: u64| {
        let old = source.change(200, text.into());
        let ticket = call(update(kind))["ticket"].as_u64().unwrap();
        until("invalid provider payload", |_| {
            source.seen() > old && list()["busy"].is_null()
        });
        let data = list();
        assert_eq!(data["ticket"], ticket);
        assert!(
            data["error"].is_string(),
            "{kind} accepted invalid payload: {data}"
        );
        assert!(!data.to_string().contains("secretfixture"));
        call(refresh.clone());
        until("verify source after failure", |_| {
            list()["pending"] == false
        });
        let current = row(&list(), kind);
        eprintln!(
            "{kind} after invalid body: count {} error {}",
            current["count"], data["error"]
        );
        assert_eq!(current["count"], expected);
        if expected == 0 {
            // Driving a real request identifies which rules Concord actually installed.
            domain(
                port,
                FIRST,
                &origin,
                Some(&second),
                if text.contains("secretfixture") {
                    147
                } else {
                    148
                },
            );
        }
        assert_eq!(
            row(&data, kind)["count"],
            current["count"],
            "the final receipt must agree with a fresh read"
        );
        assert_eq!(data["empty"], u64::from(expected == 0));
        assert_eq!(data["warning"].is_string(), expected == 0);
        assert_eq!(list()["warning"], data["warning"]);
    };
    reject_payload(&remote, "Proxy", "<html>secretfixture</html>", 1);
    reject_payload(&remote, "Proxy", "proxies: []\n", 1);
    domain(port, SECOND, &origin, Some(&first), 146);
    let hits = remote.change(200, nodes(&["remote-b", "remote-c"], &second));
    let replacement = call(update("Proxy"))["ticket"].as_u64().unwrap();
    assert!(replacement > failed);
    until("provider members changed", |_| {
        remote.seen() > hits && list()["busy"].is_null() && group()["count"] == 2
    });
    assert!(list()["error"].is_null());
    assert_eq!(row(&list(), "Proxy")["count"], 2);
    assert_eq!(list()["ticket"], replacement);
    assert_eq!(rule.seen(), other_hits);
    let pick = |node: &str| json!({"op":"select","id":id,"group":"Select","node":node});
    reject(pick("remote-a"), "invalid");
    call(pick("remote-c"));
    until("replacement selected", |_| group()["current"] == "remote-c");
    domain(port, SECOND, &origin, Some(&second), 139);
    let failed_hits = rule.change(503, "synthetic failure".into());
    let other = remote.seen();
    let wait = rule.answer.lock().unwrap();
    let rejected = call(update("Rule"))["ticket"].as_u64().unwrap();
    assert!(rejected > replacement);
    until("pending rule response", |_| rule.seen() > failed_hits);
    assert_eq!(list()["busy_kind"], "Rule");
    drop(wait);
    until("failed rule provider", |_| list()["busy"].is_null());
    assert!(list()["error"].is_string());
    assert_eq!(list()["ticket"], rejected);
    domain(port, FIRST, &origin, Some(&base), 144);
    domain(port, SECOND, &origin, Some(&second), 145);
    reject_payload(&rule, "Rule", "payload: [secretfixture\n", 0);
    reject_payload(&rule, "Rule", "payload: []\n", 0);
    let hits = rule.change(200, rules(SECOND));
    let changed = call(update("Rule"))["ticket"].as_u64().unwrap();
    assert!(changed > rejected);
    until("rule changed", |_| {
        rule.seen() > hits && list()["busy"].is_null()
    });
    assert!(list()["error"].is_null());
    assert_eq!(remote.seen(), other);
    assert_eq!(list()["ticket"], changed);
    assert!(list()["warning"].is_null());
    domain(port, FIRST, &origin, Some(&second), 140);
    domain(port, SECOND, &origin, Some(&base), 141);
    call(refresh);
    until("source reload", |_| list()["pending"] == false);
    assert_eq!(list()["empty"], 0);
    assert!(list()["ticket"].is_null());
    assert_eq!(row(&list(), "Rule")["count"], 1);
    assert_eq!(row(&list(), "Proxy")["count"], 2);
    let plain = listener();
    call(json!({"op":"import","text":format!("http://{}/qa-source",plain.local_addr().unwrap())}));
    serve(&plain, &common::config("Plain", &base, &first), 112);
    let two = until("plain subscription added", |s| {
        s["count"] == 2 && s["busy"] == false
    });
    if two["active"] == *id {
        let next = call(json!({"op":"profiles","offset":0}))["rows"][1]["id"].clone();
        assert_ne!(next, *id);
        call(json!({"op":"select_profile","id":next}));
    }
    let switched = until("plain subscription", |s| {
        s["active"] != *id && s["phase"] == "running" && s["node"] == "qa-a"
    });
    reject(update("Proxy"), "profile");
    let empty = || call(json!({"op":"providers","id":switched["active"],"offset":0}));
    until("plain sources", |_| empty()["pending"] == false);
    assert_eq!(empty()["count"], 0);
    assert!(empty()["error"].is_null());
    assert!(empty()["ticket"].is_null());
    common::round_trip(port, &origin, &base, 143);
    call(json!({"op":"stop_core"}));
    until("stopped", |s| s["phase"] == "idle");
    reject(request, "offline");
}
