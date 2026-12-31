//! Android's staged document commands, including a real core restart and error rollback.
mod common;
use clashlite::session;
use clashlite_android_ffi::api;
use common::{LocalService, call, config, listener, round_trip, serve, until};
use serde_json::{Value, json};
use std::{fs, sync::atomic::Ordering};

fn command(id: &Value, args: Value) -> Value {
    json!({"op":"document","id":id,"command":args})
}
fn doc(id: &Value, args: Value) -> Value {
    call(command(id, args))
}
fn reject(id: &Value, args: Value) {
    let v: Value = serde_json::from_str(&api::exchange(&command(id, args).to_string())).unwrap();
    assert!(v["failure"].is_string(), "{v}");
    assert!(v.get("text").is_none());
}
fn save(id: &Value, token: &Value, name: Option<&str>, success: bool) -> Value {
    let rev = call(json!({"op":"status"}))["results"].clone();
    let ack = doc(id, json!({"action":"save","token":token,"name":name}));
    assert_eq!(ack["accepted"], true, "{ack}");
    assert_eq!(
        ack["before"], rev,
        "save must capture its own completion counter"
    );
    let v = until("save result", |v| v["results"] != rev && v["busy"] == false);
    assert_eq!(v["last_ok"], success, "{v}");
    let checked = doc(id, json!({"action":"verify","token":token}));
    assert_eq!(checked["committed"], success, "{checked}");
    v
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_document() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b, direct, remote) = (listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let _svc = LocalService::start(temp.path(), port);
    until("empty and stopped", |s| {
        s["count"] == 0 && s["phase"] == "idle"
    });
    session::VISIBLE.store(true, Ordering::Release);
    call(json!({"op":"open","page":"Files"}));
    let raw = config("Proxy", &a, &b);
    let changed = config("Proxy", &b, &a);
    let text =
        format!("{}\n{}# document-end\n", raw, "# 订阅🙂\n".repeat(2000)).replace('\n', "\r\n");
    call(json!({"op":"import","text":text}));
    let id = until("import multiline", |s| {
        s["count"] == 1 && s["busy"] == false
    })["active"]
        .clone();
    let source = session::status().library.cards[0].local.clone().unwrap();
    let original = fs::read_to_string(&source).unwrap();
    assert!(original.contains("\r\n"));
    let url = format!("http://{}/qa-source", remote.local_addr().unwrap());
    call(json!({"op":"import","text":url}));
    serve(&remote, &raw, 10);
    let other =
        until("remote profile", |s| s["count"] == 2 && s["busy"] == false)["active"].clone();
    let remote_id = call(json!({"op":"profiles","offset":0}))["rows"][1]["id"].clone();
    reject(&remote_id, json!({"action":"open"}));
    if other != id {
        call(json!({"op":"select_profile","id":id}));
        until("active local", |s| s["active"] == id && s["busy"] == false);
    }
    call(json!({"op":"refresh"}));
    until("live before edit", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &direct, &a, 61);

    let first = doc(&id, json!({"action":"open"}));
    assert!(!first.to_string().contains("shared-"));
    let token = &first["token"];
    let part = first["text"].as_str().unwrap();
    let count = first["pages"].as_u64().unwrap();
    assert!(count > 1 && !part.contains('\r'));
    let last = doc(
        &id,
        json!({"action":"find","token":token,"index":0,"query":"document-end"}),
    );
    assert_eq!(last["index"], count - 1);
    assert!(last["text"].as_str().unwrap().contains("document-end"));
    reject(&remote_id, json!({"action":"page","token":token,"index":0}));
    reject(&id, json!({"action":"page","token":token,"index":count}));
    doc(
        &id,
        json!({"action":"edit","token":token,"index":0,"text":"proxies: ["}),
    );
    save(&id, token, None, false);
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert_eq!(
        doc(&id, json!({"action":"page","token":token,"index":0}))["text"],
        "proxies: ["
    );
    round_trip(port, &direct, &a, 62);
    let edited = part.replace(&raw, &changed);
    assert_ne!(edited, part);
    doc(
        &id,
        json!({"action":"edit","token":token,"index":0,"text":edited}),
    );
    let diff = doc(&id, json!({"action":"compare","token":token,"offset":0}));
    assert!(diff["count"].as_u64().unwrap() > 0);
    save(&id, token, None, true);
    let current = session::status().library.cards[0].local.clone().unwrap();
    let stored = fs::read_to_string(&current).unwrap();
    assert_eq!(
        stored,
        original.replace(&raw.replace('\n', "\r\n"), &changed.replace('\n', "\r\n"))
    );
    until("reloaded new document", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &direct, &b, 63);
    assert_eq!(
        call(json!({"op":"profile_history","id":id}))["rows"][0]["kind"],
        "edit"
    );
    call(json!({"op":"stop_core"}));
    until("stopped", |s| s["phase"] == "idle");
    // A later change to the same document must not be acknowledged as our own.
    let altered = format!("{stored}\r\n# external change\r\n");
    fs::write(&current, &altered).unwrap();
    assert_eq!(
        doc(&id, json!({"action":"verify","token":token}))["committed"],
        false
    );
    fs::write(&current, &stored).unwrap();
    let hash = call(json!({"op":"profile_history","id":id}))["rows"][0]["id"].clone();
    reject(&id, json!({"action":"history","version":"0".repeat(64)}));
    reject(&remote_id, json!({"action":"history","version":hash}));
    reject(&remote_id, json!({"action":"effective"}));
    for (action, expected) in [
        (
            json!({"action":"history","version":hash}),
            a.local_addr().unwrap().port(),
        ),
        (
            json!({"action":"effective"}),
            b.local_addr().unwrap().port(),
        ),
    ] {
        let preview = doc(&id, action);
        let view = preview["text"].as_str().unwrap();
        assert!(
            !view.contains("127.0.0.1") && view.contains("<REDACTED>"),
            "sensitive local endpoint"
        );
        let token = &preview["token"];
        let found = doc(
            &id,
            json!({"action":"find","token":token,"index":0,"query":format!("port: {expected}")}),
        );
        assert_eq!(found["found"], true);
        reject(
            &id,
            json!({"action":"edit","token":token,"index":0,"text":"mode: direct"}),
        );
        reject(
            &id,
            json!({"action":"save","token":token,"name":"invalid copy"}),
        );
        reject(&id, json!({"action":"compare","token":token,"offset":0}));
        doc(&id, json!({"action":"close","token":token}));
    }
    eprintln!("redacted historical and effective previews verified");
    let reopened = doc(&id, json!({"action":"open"}));
    reject(&id, json!({"action":"page","token":token,"index":0}));
    // A disposal posted by the previous screen cannot close the newer one.
    doc(&id, json!({"action":"close","token":token}));
    let token = &reopened["token"];
    doc(
        &id,
        json!({"action":"edit","token":token,"index":0,"text":part}),
    );
    let newer = format!("{stored}\r\n# externally modified\r\n");
    fs::write(&current, &newer).unwrap();
    let conflict = doc(&id, json!({"action":"save","token":token}));
    assert_eq!(conflict["conflict"], true);
    assert_eq!(fs::read_to_string(&current).unwrap(), newer);
    assert_eq!(save(&id, token, Some("QA document copy"), true)["count"], 3);
    assert_eq!(fs::read_to_string(&current).unwrap(), newer);
    let copy = session::status().library.cards[2].clone();
    assert_eq!(copy.name, "QA document copy");
    assert_eq!(fs::read_to_string(copy.local.unwrap()).unwrap(), original);
    doc(&id, json!({"action":"close","token":token}));
    reject(&id, json!({"action":"page","token":token,"index":0}));
    let token = doc(&id, json!({"action":"open"}))["token"].clone();
    call(json!({"op":"open","page":"Home"}));
    reject(&id, json!({"action":"page","token":token,"index":0}));
    wide_json_document();
    session::VISIBLE.store(false, Ordering::Release);
    reject(&id, json!({"action":"open"}));
    eprintln!("conflict, save as and release verified");
}

fn wide_json_document() {
    call(json!({"op":"open","page":"Files"}));
    let path = session::data_dir().join("pasted").join("large.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let source = json!({
        "rules":(0..20000).map(|i|format!("DOMAIN,qa-{i}.example.invalid,DIRECT"))
            .chain(["MATCH,REJECT".to_string()]).collect::<Vec<_>>(),
        "mode":"rule"
    })
    .to_string();
    assert!(source.len() > 512 * 1024);
    fs::write(&path, &source).unwrap();
    // The Android document picker streams to private storage, never to one IPC buffer.
    session::send(clashlite::service::Message::Pick(path.clone()));
    until("large JSON via shared catalog", |s| {
        s["count"] == 4 && s["busy"] == false
    });
    let id = call(json!({"op":"profiles","offset":0}))["rows"][3]["id"].clone();
    let start = doc(&id, json!({"action":"open"}));
    let token = &start["token"];
    let pages = start["pages"].as_u64().unwrap();
    assert!(pages > 80);
    let found = doc(
        &id,
        json!({"action":"find","token":token,"index":0,"query":"qa-19999."}),
    );
    assert_eq!(found["found"], true);
    let last = doc(&id, json!({"action":"page","token":token,"index":pages-1}));
    let end = last["text"].as_str().unwrap();
    assert!(end.contains("MATCH,REJECT"));
    doc(
        &id,
        json!({"action":"edit","token":token,"index":pages-1,"text":"}["}),
    );
    save(&id, token, None, false);
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    let edited = end.replace("MATCH,REJECT", "MATCH,DIRECT");
    doc(
        &id,
        json!({"action":"edit","token":token,"index":pages-1,"text":edited}),
    );
    save(&id, token, None, true);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        source.replace("MATCH,REJECT", "MATCH,DIRECT")
    );
    doc(&id, json!({"action":"close","token":token}));
    let hash = call(json!({"op":"profile_history","id":id}))["rows"][0]["id"].clone();
    let view = doc(&id, json!({"action":"history","version":hash}));
    let token = &view["token"];
    let history_pages = view["pages"].as_u64().unwrap();
    assert!(history_pages > 80);
    let hit = doc(
        &id,
        json!({"action":"find","token":token,"index":0,"query":"MATCH,REJECT"}),
    );
    assert_eq!(hit["found"], true);
    assert_eq!(hit["index"], history_pages - 1);
    let end = doc(
        &id,
        json!({"action":"page","token":token,"index":history_pages-1}),
    );
    assert_eq!(hit["text"], end["text"]);
    doc(&id, json!({"action":"close","token":token}));
    eprintln!(
        "JSON bytes={} pages={} history_pages={} rules=20001",
        source.len(),
        pages,
        history_pages
    );
}
