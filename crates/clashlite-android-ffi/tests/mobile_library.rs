//! The Android JSON control path drives the desktop catalog, including cancellation
//! during a real request. Use two loopback sources and collision-prone node names.
mod common;
use clashlite::session;
use common::{LocalService, call, config, listener, receive, round_trip, serve, until};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

fn profiles() -> Value {
    let page = call(json!({"op":"profiles","offset":0}));
    assert!(!page.to_string().contains("qa-source"));
    page
}

fn remote(url: &TcpListener, config: &str, num: usize) -> Value {
    let link = format!("http://{}/qa-source", url.local_addr().unwrap());
    call(json!({"op":"import","text":link}));
    serve(url, config, 20);
    until("add remote", |s| s["busy"] == false && s["count"] == num);
    profiles()["rows"][num - 1]["id"].clone()
}

fn answer(socket: &mut TcpStream, text: &str) {
    let mut lines = BufReader::new(&*socket).lines();
    assert!(
        lines
            .next()
            .unwrap()
            .unwrap()
            .starts_with("GET /qa-source ")
    );
    assert!(lines.any(|v| v.unwrap().is_empty()));
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
        text.len()
    )
    .unwrap();
}

fn no_request(s: &TcpListener) {
    s.set_nonblocking(true).unwrap();
    assert_eq!(
        s.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn changes(id: &Value) -> Value {
    call(json!({"op":"profile_history","id":id}))["rows"].clone()
}

fn commit(packet: Value) -> Value {
    let revision = call(json!({"op":"status"}))["results"].clone();
    call(packet);
    let done = until("catalog commit", |s| {
        s["busy"] == false && s["results"] != revision
    });
    assert_eq!(done["last_ok"], true, "{done}");
    done
}

// A running service with no visible Activity must not rely on UI polling.
fn hidden_schedule(feed: &TcpListener, id: &Value, doc: &str) {
    commit(json!({"op":"set_interval","revision":common::revision(),"id":id,"minutes":1}));
    assert_eq!(profiles()["rows"][0]["interval"], 1);
    session::VISIBLE.store(false, Ordering::Release);
    let start = Instant::now();
    feed.set_nonblocking(true).unwrap();
    let mut result = loop {
        match feed.accept() {
            Ok((socket, _)) => break socket,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("schedule: {e}"),
        }
        assert!(
            start.elapsed() < Duration::from_secs(80),
            "no background refresh"
        );
        thread::sleep(Duration::from_millis(100));
    };
    result.set_nonblocking(false).unwrap();
    result
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    answer(&mut result, doc);
    drop(result);
    eprintln!(
        "no UI polling: refresh after {:?} seconds",
        start.elapsed().as_secs()
    );
    until("automatic refresh", |s| {
        s["busy"] == false && profiles()["rows"][0]["nodes"] == 3
    });
    session::VISIBLE.store(true, Ordering::Release);
    commit(json!({"op":"set_interval","revision":common::revision(),"id":id,"minutes":null}));
    assert!(profiles()["rows"][0]["interval"].is_null());
    session::VISIBLE.store(false, Ordering::Release);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(65) {
        no_request(feed);
        thread::sleep(Duration::from_millis(200));
    }
    session::VISIBLE.store(true, Ordering::Release);
    eprintln!("interval disabled: no requests for 65 s");
}

#[test]
#[ignore = "requires locked CLASHLITE_TEST_EXE and about 130 s for the real 1-minute scheduler"]
fn mobile_library() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b, target, first, second) =
        (listener(), listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let _service = LocalService::start(temp.path(), port);
    until("empty", |s| s["phase"] == "idle" && s["count"] == 0);
    session::VISIBLE.store(true, Ordering::Release);
    call(json!({"op":"open","page":"Files"}));
    let original = config("Proxy", &a, &b);
    let changed = config("Proxy", &b, &a);
    let id1 = remote(&first, &original, 1);
    let id2 = remote(&second, &original, 2);
    assert_ne!(id1, id2);
    call(json!({"op":"update_many","revision":common::revision(),"ids":[id1,id2]}));
    let mut waiting = receive(&first);
    until("in flight", |s| {
        s["busy"] == true && profiles()["batch"] == true
    });
    call(json!({"op":"cancel_updates","revision":common::revision()}));
    until("cancel acknowledged", |_| profiles()["cancelling"] == true);
    answer(&mut waiting, &changed);
    drop(waiting);
    until("cancel leaves one successful update", |s| {
        s["busy"] == false && profiles()["rows"][1]["outcome"] == "cancelled"
    });
    assert_eq!(profiles()["rows"][0]["outcome"], "updated");
    no_request(&second);
    assert_eq!(changes(&id1).as_array().unwrap().len(), 1);
    assert_eq!(changes(&id2), json!([]));
    let version = changes(&id1)[0]["id"].clone();
    call(json!({"op":"update_all","revision":common::revision()}));
    serve(&first, &changed, 60);
    serve(&second, "proxies: [", 40);
    until("one failed", |s| {
        s["busy"] == false && profiles()["failed"] == 1
    });
    let results = profiles();
    assert_eq!(results["rows"][0]["outcome"], "unchanged");
    assert_eq!(results["rows"][1]["outcome"], "failed");
    assert_eq!(results["rows"][1]["usage"]["download"], 20);
    call(json!({"op":"retry_failed","revision":common::revision()}));
    serve(&second, &original, 70);
    until("retry failed only", |s| {
        s["busy"] == false && profiles()["rows"][1]["usage"]["download"] == 70
    });
    no_request(&first);
    let merge = commit(
        json!({"op":"merge","revision":common::revision(),"ids":[id1,id2],"name":"QA merged"}),
    );
    assert_eq!(merge["count"], 3);
    let rows = profiles()["rows"].clone();
    assert_eq!(rows[2]["remote"], false);
    assert_eq!(rows[2]["nodes"], 4);
    assert_eq!(rows[0]["nodes"], 2);
    assert_eq!(rows[1]["nodes"], 2);
    let merged = rows[2]["id"].clone();
    let copy = commit(
        json!({"op":"copy_profile","revision":common::revision(),"id":id1,"version":version,"name":"QA restored copy"}),
    );
    assert_eq!(copy["count"], 4);
    assert_eq!(profiles()["rows"][3]["remote"], false);
    commit(json!({"op":"remove","revision":common::revision(),"id":merged}));
    let removed = profiles();
    assert_eq!(removed["removed"], "QA merged");
    commit(json!({"op":"undo_remove","ticket":removed["removal_ticket"]}));
    assert_eq!(profiles()["rows"][2]["id"], merged);
    eprintln!("merged 4 nodes, kept sources and recovered order");
    if call(json!({"op":"status"}))["active"] != id1 {
        commit(json!({"op":"select_profile","id":id1}));
    }
    call(json!({"op":"refresh"}));
    until("start updated", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &target, &b, 71);
    commit(
        json!({"op":"restore_version","revision":common::revision(),"id":id1,"version":version}),
    );
    until("apply older version", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &target, &a, 72);
    call(json!({"op":"stop_core"}));
    until("core stopped", |s| {
        s["phase"] == "idle" && s["port_locked"] == false
    });
    let expanded = original.replace(
        "proxy-groups:",
        "  - {name: third, type: http, server: 127.0.0.1, port: 9}\nproxy-groups:",
    );
    hidden_schedule(&first, &id1, &expanded);
    no_request(&second);
}
