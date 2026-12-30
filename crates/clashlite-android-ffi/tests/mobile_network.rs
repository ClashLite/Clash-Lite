//! Same JSON commands as Compose. Never enable the system proxy or a tunnel.
mod common;
use clashlite::{core::Files, session};
use clashlite_android_ffi::api;
use common::{LocalService, call, config, listener, round_trip, serve, until};
use serde_json::{Value, json};
use std::{fs, sync::atomic::Ordering};

fn rejected(packet: Value, reason: &str) {
    let v: Value = serde_json::from_str(&api::exchange(&packet.to_string())).unwrap();
    assert_eq!(v["failure"], reason, "{v}");
}
fn preview(action: &str) -> Value {
    let plan = call(json!({"op":"maintenance","action":action}));
    assert!(plan["revision"].is_u64());
    assert!(plan.get("accepted").is_none());
    plan
}
fn approve(action: &str, plan: &Value) -> Value {
    json!({"op":"maintenance","action":action,"confirm":plan["revision"]})
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_network() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b, direct) = (listener(), listener(), listener());
    let hold = listener();
    let port = hold.local_addr().unwrap().port();
    let _svc = LocalService::start(temp.path(), port);
    let stopped = until("initial", |s| s["phase"] == "idle" && s["count"] == 0);
    assert_eq!(stopped["can_repair"], false);
    assert_eq!(stopped["can_reset"], true);
    assert_eq!(stopped["listeners"], "");
    rejected(json!({"op":"maintenance","action":"repair"}), "busy");
    session::VISIBLE.store(true, Ordering::Release);
    call(json!({"op":"open","page":"Files"}));
    let socks = listener().local_addr().unwrap().port();
    drop(hold);
    let yaml = format!("socks-port: {socks}\n{}", config("Proxy", &a, &b));
    call(json!({"op":"import","text":yaml}));
    let imported = until("local profile", |s| {
        s["count"] == 1 && s["busy"] == false && s["can_repair"] == true
    });
    let id = &imported["active"];
    assert_eq!(imported["phase"], "idle");
    let previous_profile = preview("repair");
    let remote = listener();
    let url = format!("http://{}/qa-source", remote.local_addr().unwrap());
    call(json!({"op":"import","text":url}));
    serve(&remote, &config("Backup", &b, &a), 27);
    until("second profile", |s| s["count"] == 2 && s["busy"] == false);
    let other = call(json!({"op":"profiles","offset":0}))["rows"][1]["id"].clone();
    call(json!({"op":"select_profile","id":other}));
    until("changed target", |s| {
        s["active"] == other && s["busy"] == false
    });
    rejected(approve("repair", &previous_profile), "maintenance_stale");
    call(json!({"op":"select_profile","id":id}));
    until("selected local again", |s| {
        s["active"] == *id && s["busy"] == false
    });
    let old = preview("repair");
    assert_eq!(old["restart"], false);
    assert_eq!(old["reset_dns"], false);
    call(json!({"op":"secure_dns","enabled":true}));
    call(json!({"op":"auto_restart","enabled":true}));
    until("secure preset", |s| {
        s["secure_dns"] == true && s["auto_restart"] == true
    });
    rejected(approve("repair", &old), "maintenance_stale");
    let form = call(json!({"op":"dns"}));
    call(
        json!({"op":"save_dns","custom":true,"nameserver":"tcp://127.0.0.1:19284","fallback":"",
        "revision":form["revision"],"policy":"+.qa.test=192.0.2.12","fake_ip":true}),
    );
    until("custom overrides the preset", |s| {
        s["custom_dns"] == true && s["secure_dns"] == true
    });
    rejected(json!({"op":"secure_dns","enabled":false}), "dns_stale");
    let form = call(json!({"op":"dns"}));
    assert_eq!(form["nameserver"], "tcp://127.0.0.1:19284");
    call(
        json!({"op":"save_dns","revision":form["revision"],"custom":false,"nameserver":"","fallback":""}),
    );
    until("secure preset resumed", |s| {
        s["custom_dns"] == false && s["secure_dns"] == true
    });
    let start = preview("repair");
    assert_eq!(start["restart"], false);
    assert_eq!(start["reset_dns"], true);
    rejected(approve("reset", &start), "maintenance_stale");
    assert_eq!(call(approve("repair", &start))["accepted"], true);
    let running = until("repair starts local core", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    assert_eq!(running["active"], *id);
    assert_eq!(running["secure_dns"], false);
    assert_eq!(running["can_reset"], false);
    assert_eq!(running["port"], port);
    let listeners = running["listeners"].as_str().unwrap();
    assert!(listeners.contains(&format!("127.0.0.1:{port}")));
    assert!(listeners.contains(&format!("SOCKS 127.0.0.1:{socks}")));
    assert_eq!(call(json!({"op":"dns"}))["nameserver"], "");
    rejected(approve("repair", &start), "maintenance_stale");
    rejected(json!({"op":"maintenance","action":"reset"}), "busy");
    round_trip(port, &direct, &a, 81);
    call(json!({"op":"auto_restart","enabled":false}));
    until("disable retries", |s| s["auto_restart"] == false);
    let restart = preview("repair");
    assert_eq!(restart["restart"], true);
    assert_eq!(restart["reset_dns"], false);
    call(approve("repair", &restart));
    // A subsequent FIFO command makes the asynchronous repair observable.
    call(json!({"op":"auto_restart","enabled":true}));
    until("local core restarted", |s| {
        s["auto_restart"] == true && s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &direct, &a, 82);
    call(json!({"op":"stop_core"}));
    until("local core stopped", |s| {
        s["phase"] == "idle" && s["can_reset"] == true
    });
    call(json!({"op":"sniffer","enabled":true}));
    call(json!({"op":"ipv6","enabled":true}));
    call(json!({"op":"auto_restart","enabled":false}));
    call(json!({"op":"secure_dns","enabled":true}));
    until("non-default settings", |s| {
        s["sniffer"] == true
            && s["ipv6"] == true
            && s["auto_restart"] == false
            && s["secure_dns"] == true
    });
    let reset = preview("reset");
    call(approve("reset", &reset));
    let after = until("reset only network options", |s| {
        s["saved_port"].is_null() && s["secure_dns"] == false && s["auto_restart"] == true
    });
    assert_eq!(after["sniffer"], false);
    assert_eq!(after["ipv6"], false);
    assert_eq!(after["phase"], "idle");
    assert_eq!(after["active"], *id);
    assert_eq!(after["count"], 2);
    rejected(approve("reset", &reset), "maintenance_stale");
    let files: Files =
        serde_json::from_slice(&fs::read(temp.path().join("files.json")).unwrap()).unwrap();
    assert_eq!(files.prefs.geo_days, 0);
    assert!(
        !files.prefs.auto_update_check
            && !files.prefs.startup_running
            && !files.prefs.startup_proxy
            && !files.prefs.startup_tun
    );
    assert!(
        files.prefs.auto_restart && !files.prefs.secure_dns && files.prefs.mixed_port.is_none()
    );
    assert!(files.yaml.is_file());
}
