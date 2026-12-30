//! Exercise the mobile subscription editor against the real catalog, QR codec
//! and pinned core. The only feeds and exits are private test listeners.
mod common;
#[path = "mobile_options/reopen.rs"]
mod reopen;

use clashlite::{qr, session};
use common::{LocalService, call, config, listener, receive, round_trip, serve, until};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::atomic::Ordering,
};

fn list() -> Value {
    let data = call(json!({"op":"profiles","offset":0}));
    let wire = data.to_string();
    for private in ["/qa-source", "ClashLite-fixture/", "MATCH,qa-b"] {
        assert!(!wire.contains(private));
    }
    data
}

fn reject(packet: Value, reason: &str) {
    assert_ne!(packet["op"], "connect");
    let value: Value =
        serde_json::from_str(&clashlite_android_ffi::api::exchange(&packet.to_string())).unwrap();
    assert_eq!(value["failure"], reason, "{value}");
}

fn run(packet: Value, ok: bool) -> Value {
    let rev = call(json!({"op":"status"}))["results"].clone();
    call(packet);
    let done = until("editor commit", |s| {
        s["busy"] == false && s["results"] != rev
    });
    assert_eq!(done["last_ok"], ok, "{done}");
    done
}

fn request(id: &Value, command: Value) -> Value {
    json!({"op":"profile_options","id":id,"command":command})
}

fn read(id: &Value) -> Value {
    let details = call(request(id, json!({"action":"read"})));
    assert!(details.get("link").is_none());
    assert!(!details.to_string().contains("/qa-source"));
    details
}

fn save(id: &Value, rev: &Value, options: &Value) -> Value {
    request(
        id,
        json!({"action":"save","revision":rev,"options":options}),
    )
}

fn source(feed: &TcpListener) -> String {
    format!("http://{}/qa-source", feed.local_addr().unwrap())
}

fn import(feed: &TcpListener, text: &str, num: usize) -> Value {
    call(json!({"op":"import","text":source(feed)}));
    serve(feed, text, 12);
    until("import", |s| s["busy"] == false && s["count"] == num);
    list()["rows"][num - 1]["id"].clone()
}

fn reveal_and_scan(id: &Value, expected: &str) {
    let shown = call(json!({"op":"reveal_link","id":id}));
    assert_eq!(shown["link"], expected);
    let grid = call(request(id, json!({"action":"qr"})));
    let codes = grid["rows"].as_array().unwrap();
    assert!(codes.len() >= 21);
    let side = (codes.len() + 8) * 5;
    let mut image = vec![255; side * side];
    for (y, row) in codes.iter().enumerate() {
        let modules = row.as_str().unwrap().as_bytes();
        assert_eq!(modules.len(), codes.len());
        for (x, &module) in modules.iter().enumerate() {
            if module == b'.' {
                continue;
            }
            assert_eq!(module, b'#');
            let top = (4 + y) * 5;
            let col = (4 + x) * 5;
            for scan in top..top + 5 {
                let at = scan * side + col;
                image[at..at + 5].fill(0);
            }
        }
    }
    let payload = qr::decode_luma(side, side, &image).unwrap();
    assert_eq!(payload, qr::Payload::Remote(expected.into()));
    assert!(payload.into_operation().is_ok());
    assert!(qr::decode_luma(side, side, &image[1..]).is_err());
}

fn answer(feed: &TcpListener, body: &str, agent: &str) {
    response(receive(feed), body, agent)
}
fn response(mut socket: std::net::TcpStream, body: &str, agent: &str) {
    let mut lines = BufReader::new(&socket).lines().map(Result::unwrap);
    assert!(lines.next().unwrap().starts_with("GET /qa-source "));
    let agents: Vec<_> = lines
        .take_while(|v| !v.is_empty())
        .filter_map(|v| {
            let (k, v) = v.split_once(':')?;
            k.eq_ignore_ascii_case("user-agent")
                .then(|| v.trim().to_string())
        })
        .collect();
    assert_eq!(agents, [agent]);
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

const NAME: &str = "QA 同名";
const AGENT: &str = "ClashLite-fixture/1";
const RENAMED: &str = "HK Test";
const PATCH: &str = "rules:\n  - MATCH,qa-b\n";

fn options() -> Value {
    json!({"name":NAME,"via":"direct","agent":AGENT,"timeout":5,
           "include":"","exclude":"","rename":""})
}
fn guards(id: &Value) {
    let initial = read(id);
    let rev = &initial["revision"];
    assert_eq!(initial["remote"], true);
    assert_eq!(initial["via"], "auto");
    assert_eq!(initial["index"], 0);
    assert_eq!(
        call(request(id, json!({"action":"missing","offset":0})))["count"],
        0
    );
    for (field, value, reason) in [
        ("name", json!("  "), "profile_name"),
        ("name", json!("a".repeat(65)), "profile_name"),
        ("link", json!("file:///qa-source"), "profile_link"),
        ("agent", json!("abc\r\nX-Fixture: 1"), "profile_agent"),
        ("agent", json!("x".repeat(257)), "profile_agent"),
        ("timeout", json!(4), "profile_timeout"),
        ("timeout", json!(121), "profile_timeout"),
        ("rename", json!("qa-a=>HK\nbroken"), "profile_transform"),
        ("via", json!(null), "profile"),
    ] {
        let mut invalid = options();
        invalid[field] = value;
        reject(save(id, rev, &invalid), reason);
    }
    reject(
        request(id, json!({"action":"move","direction":"up","revision":rev})),
        "invalid",
    );
    assert_eq!(read(id), initial);
    let valid = save(id, rev, &options());
    run(valid.clone(), true);
    reject(valid, "profile");
    let details = read(id);
    assert_eq!(details["agent"], AGENT);
    assert_eq!(details["timeout"], 5);
    assert_eq!(details["via"], "direct");
    assert_eq!(details["name"], NAME);
}

fn page() -> Value {
    call(json!({"op":"nodes","group":"Proxy","search":"","offset":0}))
}

fn transformed(id: &Value, feed: &TcpListener, text: &str) {
    let mut choose = options();
    choose["include"] = json!("QA-");
    choose["exclude"] = json!("qa-b");
    choose["rename"] = json!("qa-a=>HK Test");
    let update = save(id, &read(id)["revision"], &choose);
    run(update, true);
    let applied = read(id);
    assert_eq!(applied["rename"], "qa-a=>HK Test");
    assert_eq!(list()["rows"][0]["nodes"], 1);
    let member = || page()["count"] == 1 && page()["rows"][0]["name"] == RENAMED;
    until("filtered and renamed", |s| {
        s["phase"] == "running" && s["node"] == RENAMED && member()
    });
    let mut invalid = choose.clone();
    invalid["include"] = json!("missing-qa");
    invalid["name"] = json!("QA failed edit");
    invalid["agent"] = json!("ClashLite-fixture/2");
    run(save(id, &applied["revision"], &invalid), false);
    let kept = read(id);
    assert_eq!(kept["agent"], AGENT);
    assert_eq!(kept["name"], NAME);
    assert_eq!(kept["include"], "QA-");
    assert!(member());
    let result = call(json!({"op":"status"}))["results"].clone();
    call(json!({"op":"update","revision":common::revision(),"id":id}));
    answer(feed, text, AGENT);
    until("refresh with saved transform", |s| {
        s["results"] != result
            && s["last_ok"] == true
            && s["busy"] == false
            && s["node"] == RENAMED
            && member()
    });
    eprintln!("filtered, renamed, refused empty transform and refreshed with saved agent");
}

fn patch(id: &Value, port: u16, target: &TcpListener, a: &TcpListener, b: &TcpListener) {
    let get = || call(request(id, json!({"action":"read_patch"})));
    let change = |rev: &Value, p: &str, ok: bool| {
        request(
            id,
            json!({"action":"patch","value":p,"revision":rev,"confirmed":ok}),
        )
    };
    let empty = get();
    assert!(empty["value"].is_null());
    reject(change(&empty["revision"], "[]", true), "profile_patch");
    reject(change(&empty["revision"], PATCH, false), "profile");
    let enable = change(&empty["revision"], PATCH, true);
    run(enable.clone(), true);
    assert_eq!(read(id)["patched"], true);
    assert_eq!(get()["value"], PATCH);
    reject(enable, "profile");
    round_trip(port, target, b, 157);
    run(
        change(
            &get()["revision"],
            "rules:\n  - MATCH,nonexistent-qa\n",
            true,
        ),
        false,
    );
    assert_eq!(get()["value"], PATCH);
    round_trip(port, target, b, 158);
    run(change(&get()["revision"], "  ", true), true);
    assert!(get()["value"].is_null());
    assert_eq!(read(id)["patched"], false);
    round_trip(port, target, a, 159);
}

fn reorder(id: &Value, other: &Value, local: &Value) {
    let ids = || {
        list()["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(), [id, other, local].map(Clone::clone));
    let packet = |which: &Value, dir: &str| {
        request(
            which,
            json!({"action":"move","direction":dir,"revision":read(which)["revision"]}),
        )
    };
    reject(packet(local, "down"), "invalid");
    let old = packet(local, "top");
    run(packet(other, "down"), true);
    assert_eq!(ids(), [id, local, other].map(Clone::clone));
    reject(old, "profile");
    run(packet(other, "up"), true);
    run(packet(local, "top"), true);
    assert_eq!(ids(), [local, id, other].map(Clone::clone));
    run(packet(id, "top"), true);
    assert_eq!(ids(), [id, local, other].map(Clone::clone));
    assert_eq!(call(json!({"op":"status"}))["active"], *id);
    assert_eq!(read(other)["index"], 2);
}

fn answer_via_proxy(peer: &TcpListener, feed: &TcpListener, body: &str) {
    let mut socket = receive(peer);
    let mut headers = BufReader::new(&socket).lines().map(Result::unwrap);
    let line = headers.next().unwrap();
    assert!(
        line.starts_with(&format!("CONNECT {} ", feed.local_addr().unwrap())),
        "{line}"
    );
    assert!(headers.any(|s| s.is_empty()));
    socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
    response(socket, body, AGENT);
}

// An explicit proxy must reach the selected node, or fail if the engine
// isn't running. The source listener should never receive a direct fallback.
fn untouched(feed: &TcpListener) {
    feed.set_nonblocking(true).unwrap();
    assert_eq!(
        feed.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn replace_source(id: &Value, port: u16, target: &TcpListener, a: &TcpListener, b: &TcpListener) {
    let replacement = listener();
    let broken = listener();
    let mut change = options();
    change["via"] = json!("proxy");
    change["timeout"] = json!(120);
    let saved = format!("{}#QA Network | Test", source(&replacement));
    change["link"] = json!(saved);
    let update = |options: &Value| {
        let rev = read(id)["revision"].clone();
        call(save(id, &rev, options));
        rev
    };
    let rev = update(&change);
    answer_via_proxy(a, &replacement, &config("Proxy", b, a));
    until("replacement via selected proxy", |s| {
        s["results"] != rev && s["busy"] == false && s["last_ok"] == true
    });
    assert_eq!(read(id)["timeout"], 120);
    assert_eq!(read(id)["via"], "proxy");
    assert!(!list().to_string().contains("QA Network"));
    assert!(!read(id).to_string().contains("QA Network"));
    reveal_and_scan(id, &saved);
    untouched(&replacement);
    round_trip(port, target, b, 161);

    change["name"] = json!("QA refused replacement");
    change["via"] = json!("direct");
    change["link"] = json!(source(&broken));
    let rev = update(&change);
    answer(&broken, "<html><head></head>fixture</html>", AGENT);
    until("refused replacement", |s| {
        s["results"] != rev && s["busy"] == false && s["last_ok"] == false
    });
    assert_eq!(read(id)["via"], "proxy");
    assert_eq!(read(id)["name"], NAME);
    reveal_and_scan(id, &saved);
    round_trip(port, target, b, 162);
    call(json!({"op":"select","id":id,"group":"Proxy","node":"qa-b"}));
    until("choose for restart", |s| {
        s["node"] == "qa-b" && !s["save_failed"].as_bool().unwrap()
    });
    call(json!({"op":"favorite","id":id,"group":"Proxy","node":"qa-a","enabled":true}));
    until("favorite for restart", |s| s["favorite_count"] == 1);
    call(json!({"op":"probe","target":"apple","timeout":5000}));
    until("probe for restart", |s| {
        s["probe"] == "apple" && s["timeout"] == 5000
    });

    call(json!({"op":"stop_core"}));
    until("stopped", |s| s["phase"] == "idle");
    run(
        json!({"op":"update","revision":common::revision(),"id":id}),
        false,
    );
    untouched(&replacement);
    reveal_and_scan(id, &saved);
    eprintln!("replacement, rejected HTML, and offline proxy-only refresh checked");
}

fn stale_edits(id: &Value, other: &Value, source2: &TcpListener) {
    use clashlite::{service::Message, subscriptions::Operation};
    let history = call(json!({"op":"profile_history","id":id}));
    let revision = &history["revision"];
    let version = &history["rows"][0]["id"];
    assert_eq!(*revision, common::revision());
    assert!(version.is_string());
    run(
        json!({"op":"rename","revision":revision,"id":other,"name":"QA changed"}),
        true,
    );
    for mut action in [
        json!({"op":"remove","id":other}),
        json!({"op":"rename","id":other,"name":"unexpected"}),
        json!({"op":"set_interval","id":id,"minutes":10}),
        json!({"op":"merge","ids":[id,other],"name":"unexpected"}),
        json!({"op":"update_many","ids":[id,other]}),
        json!({"op":"update","id":other}),
        json!({"op":"update_all"}),
        json!({"op":"retry_failed"}),
        json!({"op":"cancel_updates"}),
        json!({"op":"restore_version","id":id,"version":version}),
        json!({"op":"copy_profile","id":id,"version":version,"name":"unexpected"}),
    ] {
        action["revision"] = revision.clone();
        reject(action, "profile");
    }
    let other_num = other.as_str().unwrap().parse::<u64>().unwrap();
    session::send(Message::MobileCatalog(
        revision.as_u64().unwrap(),
        Operation::Remove(other_num),
    ));
    reveal_and_scan(other, &source(source2));
    assert_eq!(read(other)["name"], "QA changed");
    assert_eq!(list()["rows"][0]["interval"], 1440);
    run(
        json!({"op":"rename","revision":common::revision(),"id":other,"name":NAME}),
        true,
    );
    assert_eq!(
        list()["count"],
        3,
        "old confirmation removed a changed profile"
    );
    eprintln!("11 stale changes refused, including old history and batch commands");
}

fn removals(other: &Value, local: &Value) {
    run(
        json!({"op":"remove","revision":common::revision(),"id":other}),
        true,
    );
    let first = list();
    assert_eq!(first["removed"], NAME);
    run(
        json!({"op":"remove","revision":common::revision(),"id":local}),
        true,
    );
    let second = list();
    assert_eq!(second["removed"], NAME);
    let once = &first["removal_ticket"];
    let current = &second["removal_ticket"];
    assert!(once.as_u64().is_some_and(|t| t > 0));
    assert_ne!(once, current);
    assert_eq!(call(json!({"op":"status"}))["removal_ticket"], *current);
    let undo = |t: &Value| json!({"op":"undo_remove","ticket":t});
    let dismiss = |t: &Value| json!({"op":"dismiss_removal","ticket":t});
    reject(undo(once), "profile");
    reject(dismiss(once), "profile");
    reject(dismiss(&json!(0)), "profile");
    assert_eq!(list()["count"], 1);
    assert_eq!(list()["removal_ticket"], *current);
    run(undo(current), true);
    let back = list();
    assert_eq!(back["count"], 2);
    assert_eq!(back["rows"][1]["id"], *local);
    assert_eq!(back["rows"][1]["remote"], false);
    assert!(back["removal_ticket"].is_null());
    assert!(back["removed"].is_null());
    run(
        json!({"op":"remove","revision":common::revision(),"id":local}),
        true,
    );
    let repeat = &list()["removal_ticket"];
    assert_ne!(repeat, current);
    reject(undo(current), "profile");
    reject(dismiss(current), "profile");
    call(dismiss(repeat));
    until("undo window closed", |s| {
        s["removal_ticket"].is_null() && list()["removed"].is_null()
    });
    reject(undo(repeat), "profile");
    assert_eq!(list()["count"], 1);
    eprintln!("same-name removals and repeated removal checked");
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_options() {
    if reopen::child() {
        return;
    }
    let temp = reopen::temp();
    let (a, b, feed, feed2, target) = (listener(), listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let service = LocalService::start(temp.path(), port);
    until("empty", |s| s["phase"] == "idle" && s["count"] == 0);
    session::VISIBLE.store(true, Ordering::Release);
    call(json!({"op":"open","page":"Files"}));
    let text = config("Proxy", &a, &b);
    let id = import(&feed, &text, 1);
    reveal_and_scan(&id, &source(&feed));
    run(
        json!({"op":"set_interval","id":id,"revision":common::revision(),"minutes":1440}),
        true,
    );
    guards(&id);
    assert_eq!(list()["rows"][0]["interval"], 1440);
    call(json!({"op":"refresh"}));
    call(json!({"op":"open","page":"Proxy"}));
    until("running", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &target, &a, 155);
    transformed(&id, &feed, &text);
    round_trip(port, &target, &a, 156);
    run(save(&id, &read(&id)["revision"], &options()), true);
    until("restore members", |s| {
        s["node"] == "qa-a" && page()["count"] == 2
    });
    patch(&id, port, &target, &a, &b);
    let other = import(&feed2, &text, 2);
    run(save(&other, &read(&other)["revision"], &options()), true);
    let mut duplicate = options();
    duplicate["link"] = json!(source(&feed2));
    run(save(&id, &read(&id)["revision"], &duplicate), false);
    reveal_and_scan(&id, &source(&feed));
    run(
        json!({"op":"copy_profile","revision":common::revision(),"id":id,"name":NAME}),
        true,
    );
    let local = list()["rows"][2]["id"].clone();
    let local_read = read(&local);
    assert_eq!(local_read["remote"], false);
    assert!(local_read.get("agent").is_none());
    reject(json!({"op":"reveal_link","id":local}), "profile");
    reject(request(&local, json!({"action":"qr"})), "profile");
    reject(save(&local, &local_read["revision"], &options()), "profile");
    reorder(&id, &other, &local);
    round_trip(port, &target, &a, 160);
    replace_source(&id, port, &target, &a, &b);
    stale_edits(&id, &other, &feed2);
    removals(&other, &local);
    drop(service);
    reopen::reopen(temp.path(), &id, &target, &a);
}
