//! Check stored and unsaved documents through the actual mobile command path.
mod common;
use clashlite::session;
use clashlite_android_ffi::api;
use common::{LocalService, call, config, listener, round_trip, serve, until};
use serde_json::{Value, json};
use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

fn packet(id: &Value, command: Value) -> Value {
    json!({"op":"config_check","id":id,"command":command})
}
fn request(id: &Value, command: Value) -> Value {
    call(packet(id, command))
}
fn rejected(id: &Value, command: Value) {
    let result: Value =
        serde_json::from_str(&api::exchange(&packet(id, command).to_string())).unwrap();
    assert!(
        result.get("failure").is_some() && result.get("rows").is_none(),
        "{result}"
    );
}
fn document(id: &Value, command: Value) -> Value {
    call(json!({"op":"document","id":id,"command":command}))
}
fn poll(id: &Value, ticket: &Value) -> Value {
    let start = Instant::now();
    loop {
        let result = request(id, json!({"action":"page","ticket":ticket,"offset":0}));
        if result["busy"] != true {
            for private in [
                "secret-qa",
                "private.invalid",
                "node-private",
                "127.0.0.1",
                "192.0.2.",
                "abc-legacy",
            ] {
                assert!(!result.to_string().contains(private), "unsafe report");
            }
            assert!(result.get("original").is_none() && result.get("fingerprint").is_none());
            return result;
        }
        assert!(start.elapsed() < Duration::from_secs(40), "check stalled");
        thread::sleep(Duration::from_millis(30));
    }
}
fn begin(id: &Value, token: Option<&Value>) -> (Value, Value) {
    let ticket = request(id, json!({"action":"start","draft":token}))["ticket"].clone();
    let result = poll(id, &ticket);
    (ticket, result)
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_check() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b, direct, remote) = (listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let _svc = LocalService::start(temp.path(), port);
    until("initial", |s| s["phase"] == "idle" && s["count"] == 0);
    session::VISIBLE.store(true, Ordering::Release);
    call(json!({"op":"open","page":"Files"}));
    let raw = config("Proxy", &a, &b);
    call(json!({"op":"import","text":raw}));
    let id = until("local profile", |s| s["count"] == 1 && s["busy"] == false)["active"].clone();
    let url = format!("http://{}/qa-source", remote.local_addr().unwrap());
    call(json!({"op":"import","text":url}));
    serve(&remote, &config("Remote", &b, &a), 10);
    let imported = until("remote profile", |s| s["count"] == 2 && s["busy"] == false);
    let other = call(json!({"op":"profiles","offset":0}))["rows"][1]["id"].clone();
    if imported["active"] != id {
        call(json!({"op":"select_profile","id":id}));
        until("selected again", |s| {
            s["active"] == id && s["busy"] == false
        });
    }
    rejected(&id, json!({"action":"start","yaml":"secret-qa"}));
    let (old, stored) = begin(&other, None);
    assert_eq!(stored["passed"], true, "{stored}");
    rejected(&id, json!({"action":"page","ticket":old,"offset":0}));
    let (_, local) = begin(&id, None);
    assert_eq!(local["passed"], true, "{local}");
    rejected(&other, json!({"action":"page","ticket":old,"offset":0}));
    call(json!({"op":"refresh"}));
    until("live before unsaved checks", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    let before = call(json!({"op":"status"}))["results"].clone();
    round_trip(port, &direct, &a, 83);
    let doc = document(&id, json!({"action":"open"}));
    let token = &doc["token"];
    rejected(&other, json!({"action":"start","draft":token}));
    let edit = |text: &str| {
        document(
            &id,
            json!({"action":"edit","token":token,"index":0,"text":text}),
        );
    };
    edit("proxies: [\nsecret: secret-qa\n");
    let (bad, syntax) = begin(&id, Some(token));
    assert_eq!(syntax["syntax"], false);
    assert_eq!(syntax["kernel"], "skipped");
    assert_eq!(syntax["passed"], false);
    edit("mode: rule\nrules: ['MATCH,node-private']\n");
    rejected(&id, json!({"action":"page","ticket":bad,"offset":0}));
    let (_, broken) = begin(&id, Some(token));
    assert_eq!(broken["syntax"], true, "{broken}");
    assert_eq!(broken["kernel"], "failed", "{broken}");
    let ack = "mode: rule\nsecret: secret-qa\nproxy-groups: [{name: node-private, type: select, proxies: [DIRECT], interface-name: en0}]\nrules: ['MATCH,DIRECT']\n";
    edit(ack);
    let (first, report) = begin(&id, Some(token));
    assert_eq!(report["pending"], 1, "{report}");
    assert_eq!(report["passed"], false);
    rejected(&id, json!({"action":"accept","ticket":first,"index":10}));
    let next = request(&id, json!({"action":"accept","ticket":first,"index":0}))["ticket"].clone();
    let approved = poll(&id, &next);
    assert_eq!(approved["pending"], 0, "{approved}");
    assert_eq!(approved["kernel"], report["kernel"]);
    rejected(&id, json!({"action":"accept","ticket":first,"index":0}));
    request(&id, json!({"action":"close","ticket":first}));
    assert_eq!(poll(&id, &next), approved);
    request(&id, json!({"action":"close","ticket":next}));
    rejected(&id, json!({"action":"page","ticket":next,"offset":0}));
    let (_, again) = begin(&id, Some(token));
    assert_eq!(again["pending"], 1);
    assert_eq!(
        document(&id, json!({"action":"page","token":token,"index":0}))["text"],
        ack
    );
    let after = call(json!({"op":"status"}));
    assert_eq!(after["active"], id);
    assert_eq!(after["results"], before);
    assert_eq!(after["phase"], "running");
    round_trip(port, &direct, &a, 84);
    let (ticket, _) = begin(&id, None);
    call(json!({"op":"open","page":"Home"}));
    rejected(&id, json!({"action":"page","ticket":ticket,"offset":0}));
    session::VISIBLE.store(false, Ordering::Release);
    rejected(&id, json!({"action":"start"}));
    call(json!({"op":"stop_core"}));
    until("local core stopped", |s| s["phase"] == "idle");
}
