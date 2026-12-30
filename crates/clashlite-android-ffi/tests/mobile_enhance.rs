//! Mobile extension operations against an isolated catalog and real Concord.
//! Use only a deterministic synthetic function in a separate script worker.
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

fn packet(profile: &Value, revision: &Value, command: Value) -> Value {
    json!({"op":"enhance","profile":profile,"revision":revision,"command":command})
}
fn status(profile: &Value) -> Value {
    let view = call(packet(
        profile,
        &Value::Null,
        json!({"action":"status","offset":0}),
    ));
    // Single-target preview uses the same display label as the subscription list.
    // A remote source without a title falls back to the host (never the URL).
    let mut summary = view.clone();
    if summary["target_name"] == "127.0.0.1" {
        summary["target_name"] = Value::Null;
    }
    private(&summary);
    view
}
fn private(data: &Value) {
    let text = data.to_string();
    for value in [
        "secret-qa",
        "127.0.0.1",
        "hidden.invalid",
        "candidate",
        "qa-source",
        "function main(",
        "MATCH,qa-b",
        "source_url",
    ] {
        assert!(!text.contains(value), "private value in report: {value}");
    }
}
fn request(profile: &Value, command: Value) -> Value {
    call(packet(profile, &status(profile)["revision"], command))
}
fn rejected(profile: &Value, command: Value) {
    let data = packet(profile, &status(profile)["revision"], command);
    let answer: Value = serde_json::from_str(&api::exchange(&data.to_string())).unwrap();
    assert!(
        answer["failure"].is_string() && answer.get("body").is_none(),
        "{answer}"
    );
}
fn wait_panel(profile: &Value, ready: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let s = status(profile);
        if ready(&s) {
            return s;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "panel: {s}");
        thread::sleep(Duration::from_millis(40));
    }
}
fn change(profile: &Value, command: Value) -> Value {
    let result = request(profile, command);
    assert!(result["request"].is_string());
    let data = wait_panel(profile, |s| s["event"]["request"] == result["request"]);
    assert_eq!(data["event"]["ok"], true, "{data}");
    data
}
fn toggle(profile: &Value, id: &Value) {
    change(
        profile,
        json!({"action":"trust","id":id,"trusted":true,"confirmed":true}),
    );
    change(profile, json!({"action":"enable","id":id,"enabled":true}));
}
fn start() -> Value {
    request(&Value::Null, json!({"action":"precheck","confirmed":true}))["ticket"].clone()
}
fn page(ticket: &Value) -> Value {
    json!({"action":"precheck_page","ticket":ticket,"offset":0})
}
fn poll(ticket: &Value) -> Value {
    let since = Instant::now();
    loop {
        let answer = request(&Value::Null, page(ticket));
        private(&answer);
        if answer["busy"] != true {
            return answer;
        }
        assert!(since.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(30));
    }
}

// The production worker runs the current executable with an empty argv.
// Only this bootstrap test runs in that child, never the ignored service test.
#[test]
fn worker_entry() {
    if std::env::var_os("CLASH_LITE_ENHANCE_WORKER").is_some() {
        use std::io::Write;
        std::io::stdout().write_all(b"\n").unwrap();
        clashlite::features::enhance::worker_boot();
        unreachable!();
    }
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_enhance() {
    clashlite::features::enhance::worker_boot();
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("enhance-state.json"), b"broken-catalog").unwrap();
    let (a, b, direct, remote) = (listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let _svc = LocalService::start(temp.path(), port);
    until("initial", |s| s["phase"] == "idle" && s["count"] == 0);
    session::VISIBLE.store(true, Ordering::Release);
    call(json!({"op":"open","page":"Files"}));
    let global = &Value::Null;
    assert_eq!(status(global)["storage"], false);
    rejected(global, json!({"action":"recover","confirmed":false}));
    assert_eq!(
        change(global, json!({"action":"recover","confirmed":true}))["storage"],
        true
    );
    assert_eq!(
        std::fs::read(temp.path().join(".enhance-state.corrupt.1")).unwrap(),
        b"broken-catalog"
    );
    rejected(global, json!({"action":"recover","confirmed":true}));
    let trial = "function main(c) { c['log-level']='warning'; return c; }";
    rejected(
        global,
        json!({"action":"dry_run","source":trial,"reviewed":false}),
    );
    rejected(
        global,
        json!({"action":"dry_run","source":trial,"tree":{},"reviewed":true}),
    );
    let dry = change(
        global,
        json!({"action":"dry_run","source":trial,"reviewed":true}),
    );
    assert_eq!(dry["event"]["trial"]["changed"], 1, "{dry}");
    assert_eq!(dry["count"], 0);
    assert!(dry["preview"].is_null());
    eprintln!("recovery and isolated script trial ok");
    rejected(global, json!({"action":"precheck","confirmed":true}));
    call(json!({"op":"import","text":config("Proxy",&a,&b)}));
    let local = until("local", |s| s["count"] == 1 && s["busy"] == false)["active"].clone();
    let remote_url = format!("http://{}/qa-source", remote.local_addr().unwrap());
    call(json!({"op":"import","text":remote_url}));
    serve(&remote, &config("Remote", &b, &a), 10);
    let imported = until("remote", |s| s["count"] == 2 && s["busy"] == false);
    let other = &call(json!({"op":"profiles","offset":0}))["rows"][1]["id"];
    if imported["active"] != local {
        call(json!({"op":"select_profile","id":local}));
        until("local again", |s| {
            s["active"] == local && s["busy"] == false
        });
    }
    call(json!({"op":"refresh"}));
    until("running", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &direct, &a, 85);
    let baseline = call(json!({"op":"status"}))["results"].clone();

    rejected(global, json!({"action":"precheck","confirmed":false}));
    rejected(&local, json!({"action":"precheck","confirmed":true}));
    let js = change(
        global,
        json!({"action":"save","name":"JS","kind":"script",
        "body":"function main(c) { c.note='secret-qa'; return c; }"}),
    )["rows"][0]["id"]
        .clone();
    rejected(global, json!({"action":"enable","id":js,"enabled":true}));
    let first = start();
    let skipped = poll(&first);
    assert_eq!(skipped["count"], 2);
    assert!(
        skipped["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] == "skipped")
    );
    let cancel = start();
    request(global, json!({"action":"close_precheck","ticket":cancel}));
    rejected(global, page(&cancel));
    rejected(global, page(&first));

    let yaml = "format: 1\nops:\n  - {op: merge, path: [], value: {log-level: warning, hidden.invalid: secret-qa}}";
    let merge = change(
        global,
        json!({"action":"save","name":"Everywhere","kind":"merge","body":yaml}),
    )["rows"][1]["id"]
        .clone();
    toggle(global, &merge);
    let old = start();
    let impact = poll(&old);
    assert!(
        impact["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] == "ok" && r["steps"] == 1),
        "{impact}"
    );
    let broken = "format: 1\nops: [{op: replace, path: [missing], value: false}]";
    let saved = change(
        &local,
        json!({"action":"save","name":"Local","kind":"merge","body":broken}),
    );
    let key = saved["rows"][0]["id"].clone();
    toggle(&local, &key);
    rejected(global, page(&old));
    let failed = poll(&start());
    assert_eq!(failed["failed"], 1, "{failed}");
    assert_eq!(failed["rows"][0]["status"], "failed");
    assert_eq!(failed["rows"][1]["status"], "ok");
    assert_eq!(call(json!({"op":"status"}))["results"], baseline);
    round_trip(port, &direct, &a, 86);

    let body = "format: 1\nops: [{op: replace, path: [rules], value: ['MATCH,qa-b']}]";
    let save = json!({"action":"save","name":"Exit","kind":"merge","id":key,"body":body});
    let edited = change(&local, save);
    let last = &edited["rows"][0];
    assert_eq!(last["trusted"], false);
    assert_eq!(last["enabled"], false);
    let history = json!({"action":"history","id":key,"index":0});
    rejected(other, history.clone());
    rejected(global, history.clone());
    let previous = request(&local, history);
    assert_eq!(previous["name"], "Local");
    assert!(previous["body"].as_str().unwrap().contains("missing"));
    assert!(previous["time"].as_u64().unwrap() > 0);
    let restored = change(
        &local,
        json!({"action":"restore","id":key,"index":0,"confirmed":true}),
    );
    assert_eq!(restored["rows"][0]["trusted"], false);
    assert_eq!(restored["rows"][0]["enabled"], false);
    let back = change(&local, json!({"action":"undo","confirmed":true}));
    assert_eq!(back["rows"][0]["name"], "Exit");
    toggle(&local, &key);
    let ticket = start();
    let ready = poll(&ticket);
    assert_eq!(ready["failed"], 0);
    assert_eq!(ready["rows"][0]["steps"], 2);
    assert_eq!(ready["rows"][1]["steps"], 1);
    request(global, json!({"action":"close_precheck","ticket":old}));
    assert_eq!(poll(&ticket), ready);
    change(&local, json!({"action":"preview"}));
    let data = wait_panel(&local, |s| s["preview"]["status"] == "ready");
    let job = &data["preview"]["job_id"];
    let digest = &data["preview"]["tree_digest"];
    assert!(job.is_number() && digest.is_string());
    let changes = json!({"action":"changes","job":job,"offset":0});
    rejected(other, changes.clone());
    let diff = request(&local, changes);
    private(&diff);
    assert!(
        diff["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["category"] == "rule"),
        "{diff}"
    );
    rejected(
        &local,
        json!({"action":"confirm","job":job,"digest":"wrong","confirmed":true}),
    );
    let approved = change(
        &local,
        json!({"action":"confirm","job":job,"digest":digest,"confirmed":true}),
    );
    assert_eq!(&approved["approved"], digest);
    assert_eq!(call(json!({"op":"status"}))["active"], local);
    rejected(
        other,
        json!({"action":"activate","digest":digest,"confirmed":true}),
    );
    request(
        &local,
        json!({"action":"activate","digest":digest,"confirmed":true}),
    );
    let copy = until("separate enhanced copy", |s| {
        s["count"] == 3 && s["active"] != local && s["busy"] == false && s["phase"] == "running"
    })["active"]
        .clone();
    assert_ne!(&copy, other);
    rejected(global, page(&ticket));
    round_trip(port, &direct, &b, 87);
    let final_ticket = start();
    assert_eq!(poll(&final_ticket)["count"], 2);
    call(json!({"op":"open","page":"Home"}));
    rejected(global, page(&final_ticket));
    call(json!({"op":"select_profile","id":local}));
    until("original selected", |s| {
        s["active"] == local && s["busy"] == false && s["phase"] == "running"
    });
    round_trip(port, &direct, &a, 88);
    call(json!({"op":"open","page":"Files"}));
    let edit_local = |text: String| {
        let doc = |command: Value| call(json!({"op":"document","id":local,"command":command}));
        let opened = doc(json!({"action":"open"}));
        let token = &opened["token"];
        doc(json!({"action":"edit","token":token,"index":0,"text":text}));
        let before = doc(json!({"action":"save","token":token}))["before"].clone();
        let settled = until("save original with derived copy", |s| {
            s["results"] != before && s["busy"] == false
        });
        assert_eq!(settled["count"], 3);
        assert_eq!(settled["active"], local);
        assert_eq!(settled["last_ok"], true);
        assert_eq!(
            doc(json!({"action":"verify","token":token}))["committed"],
            true
        );
        doc(json!({"action":"close","token":token}));
    };
    let select = |id: &Value| {
        call(json!({"op":"select_profile","id":id}));
        let selected = until("explicit selection", |s| {
            &s["active"] == id && s["busy"] == false && s["phase"] == "running"
        });
        assert_eq!(selected["count"], 3);
    };
    // Swap endpoint ports. The original must stay selected; only the copy's bytes change.
    edit_local(config("Proxy", &b, &a));
    round_trip(port, &direct, &b, 89);
    select(&copy);
    round_trip(port, &direct, &a, 90);
    select(&local);
    // A failed chain must keep the last validated copy, without rolling back the source.
    change(
        &local,
        json!({"action":"save","name":"Broken","kind":"merge","id":key,"body":broken}),
    );
    toggle(&local, &key);
    let c = listener();
    edit_local(config("Proxy", &c, &b));
    round_trip(port, &direct, &c, 91);
    select(&copy);
    round_trip(port, &direct, &a, 92);
    select(other);
    round_trip(port, &direct, &b, 93);
    let rev = call(json!({"op":"status"}))["results"].clone();
    call(json!({"op":"update","revision":common::revision(),"id":other}));
    serve(&remote, &config("Remote", &a, &b), 19);
    let after = until("remote refresh without creation", |s| {
        s["results"] != rev && s["busy"] == false && s["phase"] == "running"
    });
    assert_eq!(&after["active"], other);
    assert_eq!(after["count"], 3);
    assert_eq!(after["last_ok"], true);
    round_trip(port, &direct, &a, 94);
    call(json!({"op":"stop_core"}));
    until("local core stopped", |s| s["phase"] == "idle");
}
