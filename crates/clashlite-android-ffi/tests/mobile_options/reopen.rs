//! The service owns process-wide session state. Reopen the actual saved
//! catalog in a new test process, without calling any import or save first.
use super::{AGENT, LocalService, NAME, call, json, list, page, read, receive, round_trip, until};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    process::Command,
    time::Duration,
};

const MARKER: &str = "CLASHLITE_TEST_REOPEN_CATALOG";
const PREFIX: &str = "clashlite-test-catalog-";

pub fn temp() -> tempfile::TempDir {
    tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap()
}

pub fn reopen(root: &Path, id: &Value, target: &TcpListener, expected: &TcpListener) {
    let ready = crate::common::listener();
    let signal = ready.local_addr().unwrap().port();
    std::thread::scope(|scope| {
        let wait = scope.spawn(move || {
            let mut socket = receive(&ready);
            let mut bytes = [0; 2];
            socket.read_exact(&mut bytes).unwrap();
            let port = u16::from_be_bytes(bytes);
            assert_ne!(port, 0);
            round_trip(port, target, expected, 163);
            socket.write_all(&[163]).unwrap();
        });
        let params = json!({"active":id,"signal":signal});
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "mobile_options",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(MARKER, params.to_string())
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        wait.join().unwrap();
    });
    eprintln!(
        "fresh process restored source, request preferences, probe, favorite and observed exit"
    );
}

pub fn child() -> bool {
    let Ok(raw) = std::env::var(MARKER) else {
        return false;
    };
    let params: Value = serde_json::from_str(&raw).unwrap();
    let root = std::env::current_dir().unwrap().canonicalize().unwrap();
    assert_eq!(
        root.parent().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    assert!(
        root.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(PREFIX)
    );
    let prefs = serde_json::from_slice::<clashlite::core::Files>(
        &std::fs::read(root.join("files.json")).unwrap(),
    )
    .unwrap()
    .prefs;
    assert!(!prefs.startup_proxy && !prefs.startup_tun && !prefs.startup_running);
    assert!(!prefs.allow_lan && !prefs.auto_update_check && !prefs.auto_restart);
    assert_eq!(prefs.geo_days, 0);
    let service = LocalService::open(&root);
    let id = &params["active"];
    let initial = until("cold catalog", |s| s["phase"] == "idle" && s["count"] == 1);
    assert_eq!(initial["active"], *id);
    assert_eq!(initial["probe"], "apple");
    assert_eq!(initial["timeout"], 5000);
    assert!(initial["removal_ticket"].is_null());
    let profiles = list();
    assert_eq!(profiles["rows"][0]["name"], NAME);
    assert_eq!(profiles["rows"][0]["interval"], 1440);
    assert!(profiles["removed"].is_null());
    let settings = read(id);
    assert_eq!(settings["via"], "proxy");
    assert_eq!(settings["agent"], AGENT);
    assert_eq!(settings["timeout"], 120);
    assert_eq!(settings["patched"], false);
    call(json!({"op":"refresh"}));
    call(json!({"op":"open","page":"Proxy"}));
    let state = until("cold selected exit", |s| {
        s["phase"] == "running" && s["node"] == "qa-b"
    });
    assert_eq!(page()["current"], "qa-b");
    let favorites =
        call(json!({"op":"nodes","group":"Proxy","search":"","offset":0,"favorites_only":true}));
    assert_eq!(favorites["count"], 1);
    assert_eq!(favorites["rows"][0]["name"], "qa-a");
    let signal = u16::try_from(params["signal"].as_u64().unwrap()).unwrap();
    let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, signal)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    let port = u16::try_from(state["port"].as_u64().unwrap()).unwrap();
    socket.write_all(&port.to_be_bytes()).unwrap();
    let mut ack = [0; 1];
    socket.read_exact(&mut ack).unwrap();
    assert_eq!(ack, [163]);
    call(json!({"op":"stop_core"}));
    until("reopened service stopped", |s| s["phase"] == "idle");
    drop(service);
    true
}
