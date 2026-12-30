//! Compose JSON → service → real Concord → loopback. Keep the global session
//! singleton in a separate test process. No system proxy, VPN or public endpoint.
mod common;
use clashlite_android_ffi::api;
use common::{LocalService, call, config, listener, round_trip, serve, until};
use serde_json::{Value, json};
use std::net::TcpListener;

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

fn prepare_profiles(a: &TcpListener, b: &TcpListener) -> (Value, Value) {
    call(json!({"op":"open","page":"Files"}));
    call(json!({"op":"import","text":config("Proxy",a,b)}));
    let first = until("import A", |s| s["count"] == 1 && s["busy"] == false)["active"].clone();
    assert!(first.is_string());
    call(json!({"op":"rename","revision":common::revision(),"id":first,"name":"qa-plateau"}));
    until("rename", |s| {
        s["profile"] == "qa-plateau" && s["busy"] == false
    });
    let source = listener();
    let second = config("Alternate", a, b);
    let link = format!(
        "http://{}/qa-source#QA Network | 备注",
        source.local_addr().unwrap()
    );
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
    assert_eq!(call(json!({"op":"reveal_link","id":other}))["link"], link);
    assert!(!profiles.to_string().contains("QA Network"));
    assert_eq!(before["quota"]["used"], 90);
    assert_eq!(before["quota"]["remain"], 934);
    assert_eq!(before["quota"]["ratio"], 934.0 / 1024.0);
    assert_eq!(
        before["usage"],
        json!({"download":80,"upload":10,"expire":2090000000_u64,"total":1024})
    );
    call(json!({"op":"set_interval","revision":common::revision(),"id":other,"minutes":120}));
    until("schedule", |s| {
        s["busy"] == false && remote_row()["interval"] == 120
    });
    call(json!({"op":"update_many","revision":common::revision(),"ids":[other]}));
    serve(&source, "proxies: [\n", 1000);
    until("reject malformed update", |s| {
        s["busy"] == false && remote_row()["outcome"] == "failed"
    });
    let failed = remote_row();
    assert_eq!(failed["usage"], before["usage"]);
    assert_eq!(failed["quota"], before["quota"]);
    assert_eq!(failed["nodes"], 2);
    call(json!({"op":"retry_failed","revision":common::revision()}));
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

fn mixed_imports_are_atomic() {
    call(json!({"op":"open","page":"Files"}));
    let before = call(json!({"op":"profiles","offset":0}));
    let http = listener();
    let addr = http.local_addr().unwrap();
    let links =
        format!("http://{addr}#Local HTTP\ntrojan://demo@127.0.0.1:443#香港 [01] | A+B%20%2520");
    for bad in ["unknown://host.invalid:443", "http://127.0.0.1:65536#Bad"] {
        let packet = json!({"op":"import","text": format!("{links}\n{bad}")});
        let value: Value = serde_json::from_str(&api::exchange(&packet.to_string())).unwrap();
        assert_eq!(value["failure"], "share_list");
        assert!(!value.to_string().contains("demo@"));
        assert_eq!(
            call(json!({"op":"profiles","offset":0}))["rows"],
            before["rows"]
        );
    }
    call(json!({"op":"import","text":links}));
    until("mixed share import", |s| {
        s["count"] == 3 && s["busy"] == false
    });
    let profiles = call(json!({"op":"profiles","offset":0}));
    assert_eq!(profiles["rows"][2]["nodes"], 2);
    assert_eq!(profiles["rows"][2]["remote"], false);
    http.set_nonblocking(true).unwrap();
    assert_eq!(
        http.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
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
    let mut source_requests = Vec::new();
    for core in [true, false] {
        let query = json!({"core":core,"mask":15,"search":"","ascending":true,"collapse":false});
        let logs = call(json!({"op":"logs","query":query,"offset":0}));
        assert!(!logs["rows"].as_array().unwrap().is_empty());
        let frame = &logs["frame"];
        let copy = call(json!({"op":"log_line","query":query,"frame":frame,"index":0}));
        assert!(!copy["text"].as_str().unwrap().is_empty());
        let report = call(json!({"op":"log_report","query":query,"frame":frame}));
        assert_eq!(report["count"], logs["total"]);
        let empty_query =
            json!({"core":core,"mask":0,"search":"not-found","ascending":false,"collapse":true});
        let filtered = call(json!({"op":"logs","query":empty_query,"frame":frame,"offset":0}));
        assert_eq!(filtered["total"], 0);
        let command = json!({"op":"log_source","core":core,"ascending":true,"frame":frame});
        let source = call(command.clone());
        assert_eq!(source["count"], logs["levels"][0]);
        let eligible = source["text"].as_str().unwrap();
        let expected = if core { " core " } else { " app " };
        let rejected = if core { " app " } else { " core " };
        assert!(eligible.contains(expected) && !eligible.contains(rejected));
        source_requests.push(command);
        for item in [source, report, call(json!({"op":"diagnostic"}))] {
            let text = item["text"].as_str().unwrap();
            assert!(text.contains("service_tun=false\n"));
            assert!(text.contains("retry_limit=false\n"));
            for forbidden in ["127.0.0.1", "qa-plateau", "qa-a", "qa-b", "qa-source"] {
                assert!(!text.contains(forbidden));
            }
        }
    }
    call(json!({"op":"clear_logs","confirmed":true}));
    for packet in source_requests {
        let expired: Value = serde_json::from_str(&api::exchange(&packet.to_string())).unwrap();
        assert_eq!(expired["failure"], "log_expired");
    }
    eprintln!(
        "app and core exports independent of empty filters, redacted and invalidated on clear"
    );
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
    call(json!({"op":"select","id":first,"group":"Proxy","node":"qa-b"}));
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
    call(json!({"op":"select","id":first,"group":"GLOBAL","node":"qa-a"}));
    until("global selected", |s| s["node"] == "qa-a");
    round_trip(port, &direct, &a, 94);
    call(json!({"op":"mode","mode":"rule"}));
    until("rule still uses its own selection", |s| {
        s["mode"] == "rule" && s["node"] == "qa-b"
    });
    round_trip(port, &direct, &b, 95);
    // The scheduler can change another subscription while only Home is visible.
    call(json!({"op":"open","page":"Home"}));
    for (id, name, mark) in [(&other, "qa-other", 164), (&first, "qa-primary", 165)] {
        let generation = common::revision();
        call(json!({"op":"rename","revision":generation,"id":id,"name":name}));
        let state = until("rename on home", |state| {
            state["busy"] == false && state["results"] != generation
        });
        assert_eq!(state["last_ok"], true);
        // A manual command must still invalidate earlier policy confirmations.
        assert!(state["edit_floor"].is_number());
        assert_eq!(state["edit_floor"], state["results"]);
        assert_eq!(state["active"], first);
        assert_eq!(state["phase"], "running");
        round_trip(port, &direct, &b, mark);
        let shown = call(json!({"op":"status"}));
        assert_eq!(
            shown["node"], "qa-b",
            "a metadata update must not discard the active exit"
        );
        assert_eq!(shown["group"], "Proxy");
    }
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
    mixed_imports_are_atomic();
}
