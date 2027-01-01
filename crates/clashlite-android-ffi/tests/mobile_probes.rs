//! Node tools end to end over the mobile JSON protocol. All three peers are
//! loopback HTTP stubs. They never open an outbound socket or forward a probe.
mod common;
#[path = "common/streams.rs"]
mod streams;

use clashlite::session;
use common::{LocalService, call, config, listener, receive, round_trip, serve, until};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::Ordering,
    thread,
    time::Duration,
};
use streams::{Resolver, domain};

const A: &str = "JP slow";
const B: &str = "US fast";
const C: &str = "DE offline";
const GROUP: &str = "Proxy";

fn reject(packet: Value, why: &str) {
    assert_ne!(packet["op"], "connect");
    let v: Value =
        serde_json::from_str(&clashlite_android_ffi::api::exchange(&packet.to_string())).unwrap();
    assert_eq!(v["failure"], why, "{v}");
}

// The automatic groups also run health checks on startup. Keep those endpoints
// separate from user-requested probes, so a background check cannot satisfy one.
struct Health {
    port: u16,
    contacts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    task: Option<thread::JoinHandle<usize>>,
}
impl Health {
    fn start() -> Self {
        use std::{
            io::ErrorKind,
            sync::{Arc, atomic::AtomicBool},
        };
        let server = listener();
        let port = server.local_addr().unwrap().port();
        server.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let contacts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = contacts.clone();
        let task = thread::spawn(move || {
            let mut hits = 0;
            while !done.load(Ordering::Acquire) {
                let mut socket = match server.accept() {
                    Ok((s, _)) => s,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(e) => panic!("listen: {e}"),
                };
                seen.fetch_add(1, Ordering::Relaxed);
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = BufReader::new(&socket).lines();
                let Some(Ok(line)) = request.next() else {
                    continue;
                };
                assert!(line.starts_with("CONNECT health.qa.test:80 "), "{line}");
                if !request.any(|l| l.is_ok_and(|s| s.is_empty())) {
                    continue;
                }
                if socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").is_err() {
                    continue;
                }
                let mut headers = BufReader::new(&socket).lines();
                if headers.any(|line| line.is_ok_and(|s| s.is_empty())) {
                    let _ =
                        socket.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                    hits += 1;
                }
            }
            hits
        });
        Self {
            port,
            contacts,
            stop,
            task: Some(task),
        }
    }
}
impl Drop for Health {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let hits = self.task.take().unwrap().join();
        if !thread::panicking() {
            eprintln!("automatic checks {}", hits.unwrap());
        }
    }
}

fn tunnel_request(peer: &TcpListener) -> TcpStream {
    let socket = receive(peer);
    let mut headers = BufReader::new(&socket).lines();
    let request = headers.next().unwrap().unwrap();
    assert!(
        request.starts_with("CONNECT www.msftconnecttest.com:80 ")
            || request.starts_with("CONNECT 127.0.0.1:80 "),
        "{request}"
    );
    assert!(headers.any(|line| line.unwrap().is_empty()));
    drop(headers);
    socket
}

fn probe(peer: &TcpListener) -> TcpStream {
    let mut socket = tunnel_request(peer);
    socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
    let mut headers = BufReader::new(&socket).lines();
    let method = headers.next().unwrap().unwrap();
    assert!(method.contains(" /connecttest.txt "), "{method}");
    assert!(headers.any(|line| line.unwrap().is_empty()));
    socket
}

fn respond(mut socket: TcpStream, delay: u64) {
    thread::sleep(Duration::from_millis(delay));
    socket
        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .unwrap();
}

fn page(group: &str) -> Value {
    call(json!({"op":"nodes","group":group,"search":"","offset":0}))
}

fn node(name: &str) -> Value {
    let data = page(GROUP);
    data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name)
        .unwrap()
        .clone()
}

fn members(filters: Value) -> Vec<String> {
    let mut packet = json!({"op":"nodes","group":GROUP,"search":"","offset":0});
    packet
        .as_object_mut()
        .unwrap()
        .extend(filters.as_object().unwrap().clone());
    call(packet)["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect()
}

fn start_diagnosis(network: u64, generation: u64) -> Value {
    json!({"op":"run_diagnosis","network":network,"core_generation":generation})
}

fn diagnosis_result(ticket: &Value, network: u64) -> Value {
    let mut outcome = Value::Null;
    until("diagnostic reply", |_| {
        outcome = call(json!({"op":"diagnosis","network":network,"ticket":ticket}));
        outcome["busy"] == false
    });
    assert_eq!(&outcome["ticket"], ticket);
    let text = outcome["report"].as_str().unwrap();
    let rows = outcome["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(text.lines().count(), 2 + rows.len());
    for s in [
        A,
        B,
        "www.gstatic.com",
        "127.0.0.1",
        "qa-source",
        "http://",
        "https://",
    ] {
        assert!(!outcome.to_string().contains(s), "{s} in {outcome}");
    }
    outcome
}

fn stopped_diagnosis() {
    call(json!({"op":"open","page":"Test"}));
    let gen_id = session::status().core_generation;
    let first = call(start_diagnosis(1, gen_id));
    assert_eq!(first["busy"], true);
    reject(start_diagnosis(1, gen_id), "busy");
    let data = diagnosis_result(&first["ticket"], 1);
    assert_eq!(data["rows"][0]["level"], "fail");
    for row in [1, 3, 4] {
        assert_eq!(data["rows"][row]["level"], "skipped");
    }
    assert_eq!(session::status().phase, clashlite::service::Phase::Idle);
    reject(start_diagnosis(1, gen_id + 1), "stale");
    let mut injected = start_diagnosis(1, gen_id);
    injected["url"] = "https://example.invalid/".into();
    reject(injected, "invalid");
}

// No TLS is forwarded. Verify the requested host and path, then force an
// upstream error. A working listener and DNS query must not imply reachability.
fn live_diagnosis(peer: &TcpListener, dns: &Resolver) {
    call(json!({"op":"open","page":"Test"}));
    let generation = session::status().core_generation;
    let off = call(start_diagnosis(0, generation));
    let local = diagnosis_result(&off["ticket"], 0);
    assert_eq!(local["rows"][0]["level"], "pass");
    assert_eq!(local["rows"][1]["level"], "pass");
    assert_eq!(local["rows"][3]["level"], "skipped");
    assert_eq!(local["rows"][4]["level"], "skipped");
    assert!(!dns.saw("www.gstatic.com"));
    let run = start_diagnosis(1, generation);
    let ticket = call(run.clone())["ticket"].clone();
    let mut socket = receive(peer);
    let mut lines = BufReader::new(&socket).lines();
    let line = lines.next().unwrap().unwrap();
    assert!(
        line.starts_with("CONNECT www.gstatic.com:443 ")
            || line.starts_with("CONNECT 127.0.0.1:443 "),
        "{line}"
    );
    assert!(lines.any(|l| l.unwrap().is_empty()));
    drop(lines);
    assert!(dns.saw("www.gstatic.com"));
    let poll = json!({"op":"diagnosis","network":1,"ticket":ticket});
    assert_eq!(call(poll.clone())["busy"], true);
    reject(run.clone(), "busy");
    socket
        .write_all(b"HTTP/1.1 502 QA-canary\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .unwrap();
    drop(socket);
    let data = diagnosis_result(&ticket, 1);
    assert_eq!(data["rows"][3]["level"], "pass", "{data}");
    assert_eq!(data["rows"][4]["level"], "fail");
    assert!(!data.to_string().contains("QA-canary"));
    reject(poll, "stale");

    // A stale poll or late close must not invalidate another dialog.
    let local_run = start_diagnosis(0, generation);
    let old = call(local_run.clone())["ticket"].clone();
    let request =
        |id: &Value, network: u64| json!({"op":"diagnosis","network":network,"ticket":id});
    reject(request(&old, 1), "stale");
    let current = call(local_run.clone())["ticket"].clone();
    assert_ne!(current, old);
    call(json!({"op":"cancel_diagnosis","ticket":old}));
    reject(request(&old, 0), "stale");
    call(json!({"op":"cancel_diagnosis","ticket":current}));
    reject(request(&current, 0), "stale");
    let dismissed = call(local_run)["ticket"].clone();
    call(json!({"op":"open","page":"Proxy"}));
    reject(request(&dismissed, 0), "stale");
}

fn setup() {
    let options = call(json!({"op":"probe_options"}));
    assert_eq!(options["timeouts"], json!([2000, 3500, 5000, 8000]));
    assert_eq!(options["targets"].as_array().unwrap().len(), 4);
    reject(
        json!({"op":"probe","target":"microsoft","timeout":60000}),
        "invalid",
    );
    for target in ["google", "cloudflare", "apple", "microsoft"] {
        assert!(
            options["targets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e[0] == target)
        );
        for timeout in [8000, 5000, 3500, 2000] {
            call(json!({"op":"probe","target":target,"timeout":timeout}));
            until("probe settings", |s| {
                s["probe"] == target && s["timeout"] == timeout
            });
        }
    }
}

// Reload from the same file a process restart would read. In-memory badges
// alone cannot catch a throttled write that stopped at the first progress tick.
fn saved_delays(dir: &std::path::Path, id: &Value, names: &[&str]) {
    let now = clashlite::subscriptions::now();
    let mut cache = clashlite::delay_cache::DelayCache::load(dir, now);
    let mut restored = (*session::groups().unwrap()).clone();
    for row in restored.nodes.values_mut() {
        row.delay = None;
    }
    let profile = id.as_str().unwrap().parse().unwrap();
    let _ = cache.sync(profile, &mut restored, now, true);
    for name in names {
        assert_eq!(
            restored.nodes[*name].delay,
            node(name)["delay"].as_u64(),
            "missing final result for {name}"
        );
    }
}

fn automatic(id: &Value) {
    let labels = call(json!({"op":"node_groups","offset":0}));
    let groups = labels["rows"].as_array().unwrap();
    assert_eq!(groups.len(), 4, "{groups:?}");
    assert_eq!(groups[0]["name"], GROUP);
    assert_eq!(
        call(json!({"op":"node_groups","offset":3}))["rows"]
            .as_array()
            .unwrap(),
        &groups[3..]
    );
    for name in ["Auto", "Fallback"] {
        let clear = json!({"op":"unpin","id":id,"group":name});
        let choice = page(name);
        assert_eq!(choice["selectable"], true);
        assert_eq!(choice["fixed"], false);
        reject(clear.clone(), "busy");
        call(json!({"op":"select","id":id,"group":name,"node":"health-b"}));
        until("manual pin", |_| page(name)["fixed_target"] == "health-b");
        assert_eq!(page(name)["fixed"], true);
        call(clear);
        until("automatic choice", |_| page(name)["fixed"] == false);
        assert!(page(name)["fixed_target"].is_null());
    }
    assert_eq!(page("Balance")["selectable"], false);
    reject(
        json!({"op":"select","id":id,"group":"Balance","node":"health-b"}),
        "invalid",
    );
    reject(json!({"op":"unpin","id":id,"group":"Balance"}), "busy");
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_probes() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b, c, feed, origin) = (listener(), listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let dns = Resolver::open("probes", &["www.msftconnecttest.com", "www.gstatic.com"]);
    let background = Health::start();
    let health = background.port;
    let yaml=config(GROUP,&a,&b)
        .replace("qa-a",A).replace("qa-b",B)
        .replace("proxy-groups:", &format!("  - {{name: {C}, type: http, server: 127.0.0.1, port: {}}}
  - {{name: health-a, type: http, server: 127.0.0.1, port: {health}}}
  - {{name: health-b, type: http, server: 127.0.0.1, port: {health}}}
proxy-groups:",c.local_addr().unwrap().port()))
        .replace(&format!("[{A}, {B}]"),&format!("[{A}, {B}, {C}]"))
        .replace("rules:\n",
            "  - {name: Auto, type: url-test, proxies: [health-a, health-b], url: 'http://health.qa.test/', interval: 0, lazy: true}
  - {name: Fallback, type: fallback, proxies: [health-a, health-b], url: 'http://health.qa.test/', interval: 0, lazy: true}
  - {name: Balance, type: load-balance, proxies: [health-a, health-b], url: 'http://health.qa.test/', interval: 0, lazy: true}
rules:
  - DOMAIN,fixture.qa.test,DIRECT
");
    let _service = LocalService::start(temp.path(), port);
    until("empty", |s| s["phase"] == "idle");
    session::VISIBLE.store(true, Ordering::Release);
    stopped_diagnosis();
    let old_batch = json!({"op":"delay","id":"0","group":GROUP});
    let old_single = json!({"op":"delay_node","id":"0","node":A});
    let old_cancel = json!({"op":"cancel_delay","id":"0"});
    reject(old_batch.clone(), "offline");
    reject(old_single.clone(), "offline");
    reject(old_cancel.clone(), "offline");
    setup();
    call(
        json!({"op":"save_dns","custom":true,"nameserver":dns.address,"fallback":"","fake_ip":false}),
    );
    until("loopback DNS", |s| {
        s["custom_dns"] == true && s["busy"] == false
    });
    call(json!({"op":"import","text":format!("http://{}/qa-source",feed.local_addr().unwrap())}));
    serve(&feed, &yaml, 149);
    let status = until("import", |s| s["count"] == 1 && s["busy"] == false);
    let id = &status["active"];
    let batch = json!({"op":"delay","id":id,"group":GROUP});
    let single = |node: &str| json!({"op":"delay_node","id":id,"node":node});
    let cancel = json!({"op":"cancel_delay","id":id});
    call(json!({"op":"open","page":"Proxy"}));
    until("local preview", |s| {
        s["phase"] == "idle" && page(GROUP)["count"] == 3
    });
    assert_eq!(page(GROUP)["selectable"], true);
    assert_eq!(page("Balance")["selectable"], false);
    reject(
        json!({"op":"select","id":id,"group":"Balance","node":"health-a"}),
        "invalid",
    );
    reject(
        json!({"op":"select","id":id,"group":GROUP,"node":"health-a"}),
        "invalid",
    );
    reject(old_batch.clone(), "profile");
    call(json!({"op":"select","id":id,"group":GROUP,"node":B}));
    until("saved before core start", |s| {
        s["phase"] == "idle" && page(GROUP)["current"] == B && s["node"] == B
    });
    call(json!({"op":"select","id":id,"group":"Auto","node":"health-b"}));
    until("pin before core start", |_| {
        page("Auto")["fixed_target"] == "health-b"
    });
    call(json!({"op":"unpin","id":id,"group":"Auto"}));
    until("unpin before core start", |_| {
        page("Auto")["fixed"] == false
    });
    call(single(B));
    let hold = probe(&b);
    until("idle single running", |s| s["testing_node"] == B);
    drop(TcpListener::bind(("127.0.0.1", port)).expect("no configured listener during preview"));
    reject(batch.clone(), "busy");
    call(cancel.clone());
    until("idle cancelled", |s| s["testing"] == false);
    drop(hold);
    call(single(A));
    respond(probe(&a), 31);
    until("idle single result", |s| {
        s["testing"] == false && node(A)["delay"].as_u64().is_some_and(|ms| ms > 0)
    });
    call(batch.clone());
    thread::scope(|scope| {
        scope.spawn(|| respond(probe(&a), 242));
        scope.spawn(|| respond(probe(&b), 30));
        drop(probe(&c));
    });
    until("idle batch result", |s| {
        s["testing"] == false && node(C)["delay"] == 0
    });
    assert!(node(A)["delay"].as_u64().unwrap() > node(B)["delay"].as_u64().unwrap());
    assert!(node(B)["delay"].as_u64().unwrap() > 0);
    assert_eq!(page(GROUP)["current"], B);
    assert_eq!(session::status().phase, clashlite::service::Phase::Idle);
    assert!(session::status().http_port.is_none());
    assert!(!session::status().network.tun());
    saved_delays(temp.path(), id, &[A, B, C]);
    assert_eq!(
        background.contacts.load(Ordering::Relaxed),
        0,
        "manual probes must not start unrelated group health checks"
    );
    call(json!({"op":"refresh"}));
    // Restore the persisted selection in the real controller, not only in the preview.
    until("local core restored B", |s| {
        s["phase"] == "running" && s["node"] == B
    });
    round_trip(port, &origin, &b, 148);
    call(json!({"op":"select","id":id,"group":GROUP,"node":A}));
    until("local core", |s| s["phase"] == "running" && s["node"] == A);
    live_diagnosis(&a, &dns);
    reject(old_batch, "profile");
    reject(old_single, "profile");
    reject(old_cancel, "profile");
    reject(single("removed"), "invalid");
    reject(json!({"op":"delay","id":id,"group":"removed"}), "invalid");
    assert_eq!(page("")["group"], GROUP);
    // Confirmations must not turn into a download when the user changes sources.
    let speed = call(json!({"op":"bandwidth","group":GROUP,"offset":0}));
    assert_eq!(speed["estimate"], 3 * clashlite::bandwidth::SIZE);
    assert_eq!(speed["group"], GROUP);
    let reviewed = {
        let groups = session::groups().unwrap();
        let group = groups.groups.iter().find(|g| g.name == GROUP).unwrap();
        clashlite::bandwidth::Review::new(&session::status(), group, &groups)
    };
    assert_eq!(reviewed.key(), speed["key"]);
    let speed_request = |confirmed| {
        json!({"op":"run_bandwidth","group":GROUP,
        "auto":true, "key":speed["key"],"confirmed":confirmed})
    };
    reject(speed_request(false), "invalid");
    assert_eq!(members(json!({})), [A, B, C]);
    assert_eq!(members(json!({"country":"JP"})), [A]);
    assert_eq!(members(json!({"search":"fast"})), [B]);
    domain(port, "fixture.qa.test", &origin, None, 149);
    assert!(dns.saw("fixture.qa.test"));
    round_trip(port, &origin, &a, 150);
    automatic(id);
    call(single(A));
    let pending = probe(&a);
    until("single probe started", |s| s["testing_node"] == A);
    assert!(node(A)["delay"].is_null());
    reject(single(B), "busy");
    reject(batch.clone(), "busy");
    respond(pending, 60);
    until("single probe result", |s| {
        s["testing_node"].is_null() && node(A)["delay"].as_u64().is_some_and(|d| d > 0)
    });
    saved_delays(temp.path(), id, &[A]);
    call(batch.clone());
    thread::scope(|scope| {
        let first = scope.spawn(|| respond(probe(&a), 280));
        let second = scope.spawn(|| respond(probe(&b), 30));
        let dead = probe(&c);
        until("group in progress", |s| s["testing"] == true);
        drop(dead);
        first.join().unwrap();
        second.join().unwrap();
    });
    until("batch complete", |s| s["testing"] == false);
    eprintln!(
        "batch delays {} {} {}",
        node(A)["delay"],
        node(B)["delay"],
        node(C)["delay"]
    );
    saved_delays(temp.path(), id, &[A, B, C]);
    assert_eq!(node(C)["delay"], 0);
    assert!(node(B)["delay"].as_u64().unwrap() > 0);
    assert!(node(A)["delay"].as_u64().unwrap() > node(B)["delay"].as_u64().unwrap());
    assert_eq!(members(json!({"sort":true})), [B, A, C]);
    assert_eq!(members(json!({"sort":true,"hide":true})), [B, A]);
    assert_eq!(
        members(json!({"sort":true,"pinned":true,"hide":true})),
        [A, B]
    );
    call(single(A));
    let delayed = probe(&a);
    until("pending single", |s| s["testing_node"] == A);
    call(cancel.clone());
    until("single cancelled", |s| {
        s["testing"] == false && s["testing_node"].is_null()
    });
    call(json!({"op":"select","id":id,"group":GROUP,"node":B}));
    until("choice after cancel", |s| s["node"] == B);
    respond(delayed, 5);
    round_trip(port, &origin, &b, 151);
    call(single(B));
    respond(probe(&b), 60);
    until("rerun after cancel", |s| {
        s["testing"] == false && node(B)["delay"].as_u64().is_some_and(|d| d > 0)
    });
    assert_eq!(page(GROUP)["current"], B);
    // Selection may change while a batch is still running. A late member
    // update must not temporarily roll the group back to the pre-batch choice.
    call(batch);
    let slow = probe(&a);
    let fast = probe(&b);
    let dead = probe(&c);
    call(json!({"op":"select","id":id,"group":GROUP,"node":A}));
    until("choice during probe", |s| {
        s["node"] == A && s["testing"] == true
    });
    let start = page(GROUP)["revision"].as_u64().unwrap();
    respond(fast, 40);
    until("partial batch", |_| {
        page(GROUP)["revision"].as_u64().unwrap() > start
    });
    let during = page(GROUP);
    eprintln!("selection during partial batch: {}", during["current"]);
    call(cancel);
    until("batch cancelled", |s| s["testing"] == false);
    drop(dead);
    respond(slow, 25);
    let after = page(GROUP);
    eprintln!("selection after batch cancellation: {}", after["current"]);
    round_trip(port, &origin, &a, 152);
    call(single(C));
    let mut denied = tunnel_request(&c);
    until("single refusal active", |s| s["testing_node"] == C);
    denied
        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .unwrap();
    drop(denied);
    let failure = until("probe refused", |s| s["testing"] == false);
    assert_eq!(failure["notice_level"], 4);
    assert_eq!(
        failure["notice"],
        clashlite::i18n::t().proxy.diag_node_failed
    );
    assert_eq!(node(C)["delay"], 0);
    assert_eq!(members(json!({"hide":true})), [A, B]);
    call(single(C));
    let hung = probe(&c);
    until("single timeout active", |s| s["testing_node"] == C);
    let timeout = until("actual timeout", |s| s["testing"] == false);
    assert_eq!(timeout["notice_level"], 4);
    assert_eq!(
        timeout["notice"],
        clashlite::i18n::t().proxy.diag_node_timeout
    );
    assert!(
        session::events()
            .iter()
            .any(|(_, level, text)| level == "WARN"
                && text.contains("op=node_delay")
                && text.contains("status=504"))
    );
    drop(hung);
    let failed = node(C);
    eprintln!(
        "single timeout: {} hidden list {:?}",
        failed["delay"],
        members(json!({"hide":true}))
    );
    assert!(session::error().is_none());
    assert_eq!(members(json!({"hide":true})), [A, B]);
    let last_rev = page(GROUP)["revision"].as_u64().unwrap();
    call(json!({"op":"refresh"}));
    until("explicit refresh", |_| {
        page(GROUP)["revision"].as_u64().unwrap() > last_rev
    });
    eprintln!("single after explicit refresh: {}", node(C)["delay"]);
    assert_eq!(during["current"], A);
    assert_eq!(after["current"], A);
    assert_eq!(failed["delay"], 0);
    assert_eq!(members(json!({"hide":true})), [A, B]);
    // Two subscriptions deliberately reuse the same group and member names.
    // A post-switch action from the old UI must never affect the new one.
    let feed2 = listener();
    let second = config(GROUP, &b, &a).replace("qa-a", A).replace("qa-b", B);
    call(json!({"op":"import","text":format!("http://{}/qa-source",feed2.local_addr().unwrap())}));
    serve(&feed2, &second, 153);
    let two = until("second import", |s| s["count"] == 2 && s["busy"] == false);
    if two["active"] == *id {
        let other = call(json!({"op":"profiles","offset":0}))["rows"][1]["id"].clone();
        assert_ne!(other, *id);
        call(json!({"op":"select_profile","id":other}));
    }
    let changed = until("new subscription with same names", |s| {
        s["phase"] == "running"
            && s["active"] != *id
            && s["node"] == A
            && s["busy"] == false
            && members(json!({})) == [A, B]
    });
    reject(single(A), "profile");
    reject(json!({"op":"delay","id":id,"group":GROUP}), "profile");
    reject(json!({"op":"cancel_delay","id":id}), "profile");
    reject(
        json!({"op":"favorite","id":id,"group":GROUP,"node":B,"enabled":true}),
        "profile",
    );
    let current = &changed["active"];
    // Simulate a message accepted before the switch and dequeued after it.
    use clashlite::{proxy::Request, service::Message};
    let previous = id.as_str().unwrap().parse::<u64>().unwrap();
    let new_speed = call(json!({"op":"bandwidth","group":GROUP,"offset":0}));
    assert_eq!(new_speed["estimate"], 2 * clashlite::bandwidth::SIZE);
    assert_ne!(new_speed["key"], speed["key"]);
    reject(speed_request(true), "stale");
    session::send(Message::ReviewedBandwidth(GROUP.into(), true, reviewed));
    session::send(Message::ProfileProxy(
        previous,
        Request::Select(GROUP.into(), B.into()),
    ));
    session::send(Message::ProfileProxy(
        previous,
        Request::ToggleFavorite(B.into()),
    ));
    // A synchronous query on the same service queue is a completion barrier.
    let link = call(json!({"op":"reveal_link","id":current}));
    assert_eq!(
        link["link"],
        format!("http://{}/qa-source", feed2.local_addr().unwrap())
    );
    let snapshot = call(json!({"op":"status"}));
    assert_eq!(snapshot["node"], A);
    assert_eq!(snapshot["favorite_count"], 0);
    assert_eq!(snapshot["bandwidth"], false);
    assert_eq!(
        snapshot["notice"],
        clashlite::i18n::t().bandwidth.group_changed
    );
    assert_eq!(session::status().bandwidth.group, "");
    call(json!({"op":"delay_node","id":current,"node":A}));
    let in_flight = probe(&b);
    until("new probe started", |s| s["testing_node"] == A);
    session::send(Message::ProfileProxy(previous, Request::CancelDelay));
    reject(json!({"op":"cancel_delay","id":id}), "profile");
    respond(in_flight, 40);
    until("new probe still completed", |s| {
        s["testing"] == false && node(A)["delay"].as_u64().is_some_and(|d| d > 0)
    });
    reject(
        json!({"op":"select","id":id,"group":GROUP,"node":B}),
        "profile",
    );
    assert_eq!(page(GROUP)["current"], A);
    round_trip(port, &origin, &b, 153);
    call(json!({"op":"select","id":current,"group":GROUP,"node":B}));
    until("new selection with same names", |s| s["node"] == B);
    round_trip(port, &origin, &a, 154);
    call(json!({"op":"stop_core"}));
    until("stopped", |s| s["phase"] == "idle");
}
