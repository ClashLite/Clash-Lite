//! End-to-end runtime tests. They use a temporary state directory, a real child
//! worker process and only synthetic JSON candidates.
use super::*;
use clashlite_common::FeatureCommand;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tempfile::TempDir;

static SERIAL: Mutex<()> = Mutex::new(());
static REQUEST: AtomicU64 = AtomicU64::new(1);

#[test]
#[ignore]
fn worker_entry() {
    if std::env::var_os(WORKER_ENV).is_some() {
        worker_boot();
    }
}

fn setup() -> (std::sync::MutexGuard<'static, ()>, TempDir) {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    enable_test_worker();
    let dir = tempfile::tempdir().expect("tempdir");
    init(dir.path());
    (guard, dir)
}

fn send(action: &str, payload: Value, profile: Option<&str>, revision: u64) -> FeatureReply {
    let id = format!("test-{}", REQUEST.fetch_add(1, Ordering::SeqCst));
    let envelope = RequestEnvelope::new(id, profile.map(str::to_owned), revision);
    handle(FeatureCommand::new(MODULE, action, envelope, payload))
}

fn rev() -> u64 {
    snapshot()["revision"].as_u64().unwrap()
}

fn save(kind: &str, name: &str, def: Value, profile: Option<&str>) -> FeatureReply {
    let scope = if profile.is_some() {
        "profile"
    } else {
        "global"
    };
    let payload = json!({"item": {
        "name": name, "scope": scope, "profile_id": profile, "kind": kind,
        "format_version": 1, "source": "manual", "definition": def
    }});
    send("save", payload, profile, rev())
}

fn item_id(reply: &FeatureReply) -> String {
    assert!(
        reply.ok,
        "expected save to succeed: {:?}",
        reply.diagnostics
    );
    reply.data["item"]["id"].as_str().unwrap().to_owned()
}

fn trust_and_enable(id: &str, profile: Option<&str>) {
    let trusted = send("trust", json!({"id": id, "trusted": true}), profile, rev());
    assert!(trusted.ok, "{:?}", trusted.diagnostics);
    let enabled = send(
        "set_enabled",
        json!({"id": id, "enabled": true}),
        profile,
        rev(),
    );
    assert!(enabled.ok, "{:?}", enabled.diagnostics);
}

fn candidate(profile: &str, revision: u64) -> Value {
    json!({"profile_id": profile, "revision": revision, "origin": "manual",
        "tree": {"proxies": [{"name": "Old", "type": "ss"}], "value": "initial", "list": ["a"]},
        "enhanced": false})
}

fn wait_preview() -> Value {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let snap = snapshot();
        if let Some(preview) = snap.get("preview") {
            let status = preview["status"].as_str().unwrap_or("");
            if matches!(status, "ready" | "failed" | "cancelled") {
                return preview.clone();
            }
        }
        assert!(Instant::now() < deadline, "preview did not finish: {snap}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn save_validation_trust_gate_and_tamper_invalidates_digest() {
    let (_guard, _dir) = setup();
    let bad = save(
        "merge",
        "bad",
        json!({"format": 1, "ops": [{"op": "replace", "path": [], "value": []}]}),
        None,
    );
    assert!(!bad.ok);
    assert!(
        bad.diagnostics[0].code.starts_with("enhance.issue."),
        "{:?}",
        bad.diagnostics
    );
    assert!(!bad.diagnostics[0].code.contains("bad"));
    assert_eq!(snapshot()["items"].as_array().unwrap().len(), 0);
    let good = save(
        "merge",
        "Base",
        json!({"format": 1, "ops": [{"op": "merge", "path": [], "value": {"x": 1}}]}),
        None,
    );
    let id = item_id(&good);
    let first_digest = good.digest.clone().expect("digest");
    assert_eq!(first_digest.len(), 64);
    let snap_item = snapshot()["items"][0].clone();
    assert_eq!(snap_item["trusted"], false);
    assert_eq!(snap_item["enabled"], false);
    // Editing keyed by a fresh id, not trusted by a UI checkbox.
    let gate = send(
        "set_enabled",
        json!({"id": id, "enabled": true}),
        None,
        rev(),
    );
    assert!(!gate.ok);
    assert_eq!(gate.diagnostics[0].code, "enhance.item.untrusted");
    trust_and_enable(&id, None);
    let mut edited = snapshot()["items"][0].clone();
    edited["definition"]["ops"][0]["value"]["x"] = json!(2);
    let update = send("save", json!({"item": edited}), None, rev());
    assert!(update.ok, "{:?}", update.diagnostics);
    let new_digest = update.digest.clone().expect("digest");
    assert_ne!(new_digest, first_digest);
    assert_eq!(update.data["item"]["trusted"], false);
    assert_eq!(update.data["item"]["enabled"], false);
    let gate_again = send(
        "set_enabled",
        json!({"id": id, "enabled": true}),
        None,
        rev(),
    );
    assert!(!gate_again.ok);
    assert_eq!(gate_again.diagnostics[0].code, "enhance.item.untrusted");
    trust_and_enable(&id, None);
}

#[test]
fn ordered_chain_runs_each_script_once_and_confirms() {
    let (_guard, _dir) = setup();
    let m1 = save(
        "merge",
        "First",
        json!({"format": 1, "ops": [
        {"op": "merge", "path": [], "value": {"value": "first", "list": ["a"]}}]}),
        Some("p1"),
    );
    let sc = save(
        "script",
        "Middle",
        json!({"format": 1, "source":
        "function main(config) { config.seen = config.value; config.value = config.value + \"-script\"; config.list.push(\"c\"); return config; }"}),
        Some("p1"),
    );
    let nd = save(
        "nodes",
        "Rename",
        json!({"format": 1, "op": "rename", "rename": {"Old": "New"}}),
        Some("p1"),
    );
    let m2 = save(
        "merge",
        "Last",
        json!({"format": 1, "ops": [
        {"op": "merge", "path": [], "value": {"value": "last"}},
        {"op": "append", "path": ["list"], "value": ["b"]}]}),
        Some("p1"),
    );
    let ids = [item_id(&m1), item_id(&sc), item_id(&nd), item_id(&m2)];
    for id in &ids {
        trust_and_enable(id, Some("p1"));
    }
    let cand = candidate("p1", 7);
    let started = send("preview", json!({"candidate": cand}), Some("p1"), rev());
    assert!(started.ok, "{:?}", started.diagnostics);
    assert_eq!(started.data["chain"].as_array().unwrap().len(), 4);
    let preview = wait_preview();
    assert_eq!(preview["status"], "ready", "{preview}");
    let steps = preview["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);
    for (i, step) in steps.iter().enumerate() {
        assert_eq!(step["id"], ids[i]);
        assert_eq!(step["index"], i);
        assert_eq!(step["status"], "ok");
    }
    let result = &preview["result"];
    let tree = &result["tree"];
    assert_eq!(tree["value"], "last");
    assert_eq!(tree["seen"], "first");
    assert_eq!(tree["list"], json!(["a", "c", "b"]));
    assert_eq!(tree["proxies"][0]["name"], "New");
    assert_eq!(result["enhanced"], true);
    assert_eq!(result["revision"], 8);
    assert_eq!(result["base_revision"], 7);
    assert_eq!(result["stage"], "enhanced");
    assert_eq!(
        tree["list"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| **v == "c")
            .count(),
        1
    );
    let before = rev();
    let applied = send("confirm", json!({}), Some("p1"), before);
    assert!(applied.ok, "{:?}", applied.diagnostics);
    assert_eq!(applied.data["enhanced"], *result);
    let mut cmd = FeatureCommand::new(
        "enhance",
        "activate",
        RequestEnvelope::new("publish", None, before),
        json!({"digest":applied.data["tree_digest"]}),
    );
    let draft = publication(&cmd, "Enhance").expect("confirmed output");
    assert_eq!(
        serde_yaml::from_str::<Value>(&draft.yaml).unwrap(),
        result["tree"]
    );
    cmd.payload["digest"] = json!("stale");
    assert!(publication(&cmd, "Enhance").is_none());
    assert!(applied.digest.as_deref().unwrap().len() == 64);
    let snap = snapshot();
    assert!(snap["preview"].is_null());
    assert_eq!(snap["last_applied"]["enhanced"]["tree"]["value"], "last");
    // Applying exactly once: the pending preview is consumed.
    let again = send("confirm", json!({}), Some("p1"), rev());
    assert!(!again.ok);
    assert_eq!(again.diagnostics[0].code, "enhance.preview.missing");
    // A later undo restores the previous item list, not the applied candidate.
    let undo = send("undo", json!({}), None, rev());
    assert!(undo.ok, "{:?}", undo.diagnostics);
}

#[test]
fn script_timeout_cancel_and_output_limit_are_reported() {
    let (_guard, _dir) = setup();
    let id = item_id(&save(
        "script",
        "Loop",
        json!({"format": 1, "source":
        "function main(config) { while (true) {} }"}),
        Some("p1"),
    ));
    trust_and_enable(&id, Some("p1"));
    let started = send(
        "preview",
        json!({"candidate": candidate("p1", 1),
        "limits": {"script_ms": 30, "chain_ms": 500, "heap_bytes": 1048576, "output_bytes": 4096}}),
        Some("p1"),
        rev(),
    );
    assert!(started.ok, "{:?}", started.diagnostics);
    let preview = wait_preview();
    assert_eq!(preview["status"], "failed", "{preview}");
    assert!(
        preview["diagnostics"]
            .to_string()
            .contains("enhance.script.timeout"),
        "{preview}"
    );
    // Cancellation of a long-running script leaves a cancelled preview, never a result.
    let started = send(
        "preview",
        json!({"candidate": candidate("p1", 1),
        "limits": {"script_ms": 5000, "chain_ms": 6000}}),
        Some("p1"),
        rev(),
    );
    assert!(started.ok, "{:?}", started.diagnostics);
    let cancelled = send("cancel", json!({}), None, rev());
    assert!(cancelled.ok, "{:?}", cancelled.diagnostics);
    let preview = wait_preview();
    assert_eq!(preview["status"], "cancelled", "{preview}");
    assert!(preview["result"].is_null());
    assert_eq!(
        preview["diagnostics"][0]["code"],
        "enhance.preview.cancelled"
    );
    // The next preview after cancellation still works; then swap the script for one that makes a large result.
    let snapshot_item = snapshot()["items"][0].clone();
    let mut changed = snapshot_item.clone();
    changed["definition"]["source"] = json!(
        "function main(config) { var s = \"\"; while (s.length < 5000) { s = s + \"xxxxxxxxxx\"; } return { text: s }; }"
    );
    changed["id"] = json!(id);
    let update = send("save", json!({"item": changed}), Some("p1"), rev());
    assert!(update.ok, "{:?}", update.diagnostics);
    trust_and_enable(&id, Some("p1"));
    let started = send(
        "preview",
        json!({"candidate": candidate("p1", 1),
        "limits": {"script_ms": 1000, "chain_ms": 3000, "output_bytes": 1024}}),
        Some("p1"),
        rev(),
    );
    assert!(started.ok, "{:?}", started.diagnostics);
    let preview = wait_preview();
    assert_eq!(preview["status"], "failed", "{preview}");
    assert!(
        preview["diagnostics"]
            .to_string()
            .contains("enhance.script.output_limit"),
        "{preview}"
    );
}

#[test]
fn stale_previews_and_storage_corruption_need_explicit_recovery() {
    let (_guard, dir) = setup();
    let id = item_id(&save(
        "merge",
        "M",
        json!({"format": 1, "ops": [
        {"op": "merge", "path": [], "value": {"value": "v1"}}]}),
        Some("p1"),
    ));
    trust_and_enable(&id, Some("p1"));
    let started = send(
        "preview",
        json!({"candidate": candidate("p1", 1)}),
        Some("p1"),
        rev(),
    );
    assert!(started.ok, "{:?}", started.diagnostics);
    let preview = wait_preview();
    assert_eq!(preview["status"], "ready");
    // Envelope revision is checked before anything else.
    let stale = send("confirm", json!({}), Some("p1"), rev() - 1);
    assert!(!stale.ok);
    assert_eq!(stale.diagnostics[0].code, "enhance.revision.stale");
    // A list mutation cancels the pending preview and its stale result.
    let changed = send(
        "save",
        json!({"item": {
        "id": id, "name": "M2", "scope": "profile", "profile_id": "p1", "kind": "merge",
        "format_version": 1, "source": "manual", "definition": {"format": 1, "ops": [
        {"op": "merge", "path": [], "value": {"value": "v2"}}]}}}),
        Some("p1"),
        rev(),
    );
    assert!(changed.ok, "{:?}", changed.diagnostics);
    assert!(snapshot()["preview"].is_null());
    let missing = send("confirm", json!({}), Some("p1"), rev());
    assert!(!missing.ok);
    assert_eq!(missing.diagnostics[0].code, "enhance.preview.missing");
    // Digest drift on disk removes trust rather than silently running the bytes.
    let state_file = dir.path().join(STATE_FILE);
    let mut raw: Value = serde_json::from_slice(&fs::read(&state_file).unwrap()).unwrap();
    raw["items"][0]["definition"]["ops"][0]["value"]["value"] = json!("tampered");
    fs::write(&state_file, serde_json::to_vec(&raw).unwrap()).unwrap();
    init(dir.path());
    let snap = snapshot();
    assert_eq!(snap["storage"]["ok"], true);
    assert_eq!(snap["storage"]["notice"], "enhance.storage.drift");
    assert_eq!(snap["items"][0]["trusted"], false);
    assert_eq!(snap["items"][0]["enabled"], false);
    // Corrupt JSON blocks mutations until explicitly recovered (a backup is kept).
    fs::write(&state_file, b"{not json").unwrap();
    init(dir.path());
    let snap = snapshot();
    assert_eq!(snap["storage"]["ok"], false);
    assert_eq!(snap["storage"]["error"], "enhance.storage.corrupt");
    let blocked = save("merge", "Blocked", json!({"format": 1, "ops": []}), None);
    assert!(!blocked.ok);
    assert_eq!(blocked.diagnostics[0].code, "enhance.storage.corrupt");
    let recover = send("recover", json!({"confirm": true}), None, rev());
    assert!(recover.ok, "{:?}", recover.diagnostics);
    assert_eq!(recover.data["recovered"], true);
    let snap = snapshot();
    assert_eq!(snap["storage"]["ok"], true);
    let backups: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("corrupt"))
        .collect();
    assert_eq!(backups.len(), 1);
}

#[test]
fn thirty_previews_on_five_thousand_nodes_leave_one_copy_and_restart_cleanly() {
    let (_guard, dir) = setup();
    let id = item_id(&save(
        "merge",
        "Append once",
        json!({"format": 1, "ops": [
        {"op": "append", "path": ["list"], "value": ["once"]}]}),
        Some("p1"),
    ));
    trust_and_enable(&id, Some("p1"));
    let mut tree = json!({"proxies": [], "list": []});
    for i in 0..5000 {
        tree["proxies"].as_array_mut().unwrap().push(json!({
            "name": format!("node-{i}"), "type": "ss", "server": "127.0.0.1", "port": 1080 + (i % 1000)
        }));
    }
    let started = Instant::now();
    for round in 0..30 {
        let mut cand = candidate("p1", rev());
        cand["tree"] = tree.clone();
        let reply = send("preview", json!({"candidate": cand}), Some("p1"), rev());
        assert!(reply.ok, "round {round}: {:?}", reply.diagnostics);
        let preview = wait_preview();
        assert_eq!(preview["status"], "ready", "round {round}: {preview}");
        assert_eq!(preview["steps"].as_array().unwrap().len(), 1);
        assert_eq!(preview["result"]["tree"]["list"], json!(["once"]));
        let applied = send("confirm", json!({}), Some("p1"), rev());
        assert!(applied.ok, "round {round}: {:?}", applied.diagnostics);
        assert_eq!(snapshot()["preview"], Value::Null);
    }
    eprintln!(
        "E05_SYNTHETIC_30_PREVIEWS_5000_NODES_MS={}",
        started.elapsed().as_millis()
    );
    // Reopening the state preserves only the last applied result and item list.
    init(dir.path());
    let snap = snapshot();
    assert_eq!(snap["items"].as_array().unwrap().len(), 1);
    assert_eq!(snap["items"][0]["enabled"], true);
    // The pending preview is transient; the confirmed result survives restart.
    assert!(!snap["last_applied"].is_null());
    assert_eq!(snap["preview"], Value::Null);
}

#[test]
fn all_global_items_run_before_profile_items_in_user_order() {
    let (_guard, _dir) = setup();
    let no_op = || json!({"format": 1, "ops": [{"op": "merge", "path": [], "value": {}}]});
    let p_first = item_id(&save("merge", "profile first", no_op(), Some("p1")));
    let g1 = item_id(&save("merge", "global one", no_op(), None));
    let g2 = item_id(&save("merge", "global two", no_op(), None));
    let p_last = item_id(&save("merge", "profile last", no_op(), Some("p1")));
    let other = item_id(&save("merge", "other profile", no_op(), Some("p2")));
    for id in [&p_first, &p_last] {
        trust_and_enable(id, Some("p1"));
    }
    for id in [&g1, &g2] {
        trust_and_enable(id, None);
    }
    trust_and_enable(&other, Some("p2"));
    let reply = send(
        "preview",
        json!({"candidate": candidate("p1", 1)}),
        Some("p1"),
        rev(),
    );
    assert!(reply.ok, "{:?}", reply.diagnostics);
    let ids: Vec<_> = reply.data["chain"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, vec![g1, g2, p_first, p_last]);
    let preview = wait_preview();
    assert_eq!(preview["status"], "ready");
    let chain_ids: Vec<_> = preview["chain"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(chain_ids, ids);
}

#[test]
fn late_mutations_from_an_old_revision_are_rejected_without_changing_state() {
    let (_guard, dir) = setup();
    let merge = json!({"format": 1, "ops": [{"op": "merge", "path": [], "value": {"x": 1}}]});
    let first = item_id(&save("merge", "First", merge.clone(), None));
    let second = item_id(&save("merge", "Second", merge.clone(), None));
    let trusted = send("trust", json!({"id": first, "trusted": true}), None, rev());
    assert!(trusted.ok, "{:?}", trusted.diagnostics);
    let enabled = send(
        "set_enabled",
        json!({"id": first, "enabled": true}),
        None,
        rev(),
    );
    assert!(enabled.ok, "{:?}", enabled.diagnostics);
    let before = snapshot();
    let before_revision = before["revision"].as_u64().unwrap();
    assert_eq!(before["can_undo"], true);
    let stale = before_revision - 1;
    let disk_path = dir.path().join("enhance-state.json");
    let disk_before = std::fs::read(&disk_path).expect("persisted state");
    let stale_save = json!({"item": {"name": "Stale save", "scope": "global", "profile_id": null,
        "kind": "merge", "format_version": 1, "source": "manual", "definition": merge}});
    let requests: Vec<(&str, Value)> = vec![
        ("save", stale_save),
        ("duplicate", json!({"id": first})),
        ("delete", json!({"id": first})),
        ("move", json!({"id": second, "direction": "up"})),
        ("trust", json!({"id": first, "trusted": false})),
        ("set_enabled", json!({"id": first, "enabled": false})),
        ("undo", json!({})),
    ];
    for (action, payload) in requests {
        let reply = send(action, payload, None, stale);
        assert!(!reply.ok, "{action} accepted a stale revision");
        assert_eq!(
            reply.diagnostics[0].code, "enhance.revision.stale",
            "{action}: {:?}",
            reply.diagnostics
        );
        let now = snapshot();
        assert_eq!(
            now["revision"], before["revision"],
            "{action} changed the revision"
        );
        assert_eq!(now["items"], before["items"], "{action} changed the list");
        assert_eq!(now["can_undo"], before["can_undo"], "{action} changed undo");
        assert!(now["preview"].is_null(), "{action} created a preview");
        assert_eq!(
            std::fs::read(&disk_path).expect("persisted state"),
            disk_before,
            "{action} wrote the disk"
        );
    }
    // The fresh caller can still undo; stale requests did not consume or replace the undo slot.
    let undo = send("undo", json!({}), None, before_revision);
    assert!(undo.ok, "{:?}", undo.diagnostics);
    assert_eq!(snapshot()["revision"], before_revision + 1);
}

#[test]
fn preview_and_confirm_drop_yaml_that_described_the_unenhanced_tree() {
    let (_guard, _dir) = setup();
    let id = item_id(&save(
        "merge",
        "Update",
        json!({"format": 1, "ops": [{"op": "merge", "path": [], "value": {"value": "enhanced"}}]}),
        Some("p1"),
    ));
    trust_and_enable(&id, Some("p1"));
    let mut cand = candidate("p1", 7);
    cand["raw_yaml"] = json!("proxies: []\nvalue: old");
    let started = send("preview", json!({"candidate": cand}), Some("p1"), rev());
    assert!(started.ok, "{:?}", started.diagnostics);
    let preview = wait_preview();
    assert_eq!(preview["status"], "ready", "{preview}");
    let result = preview["result"].clone();
    assert_eq!(result["tree"]["value"], "enhanced");
    assert!(
        result.get("raw_yaml").is_none(),
        "stale serialization survived preview: {result}"
    );
    let applied = send("confirm", json!({}), Some("p1"), rev());
    assert!(applied.ok, "{:?}", applied.diagnostics);
    assert_eq!(applied.data["enhanced"], result);
    assert!(applied.data["enhanced"].get("raw_yaml").is_none());
    let snap = snapshot();
    assert!(snap["last_applied"]["enhanced"].get("raw_yaml").is_none());
    assert_eq!(
        snap["last_applied"]["enhanced"]["tree"]["value"],
        "enhanced"
    );
}

fn bound_candidate(profile: &str, revision: u64, tree: &Value) -> Value {
    json!({"profile_id": profile, "revision": revision, "origin": "profile",
        "tree_digest": tree_digest(tree), "tree": tree, "enhanced": false})
}

fn publish_cmd(profile: &str, digest: &str) -> FeatureCommand {
    FeatureCommand::new(
        MODULE,
        "activate",
        RequestEnvelope::new("publish-test", Some(profile.to_owned()), rev()),
        json!({"digest": digest, "profile_id": profile}),
    )
}

#[test]
fn source_bound_preview_rejects_changed_source_and_cannot_target_another_profile() {
    let (_guard, dir) = setup();
    let id = item_id(&save(
        "merge",
        "Bound",
        json!({"format":1,"ops":[{"op":"append","path":["list"],"value":["once"]}]}),
        Some("p1"),
    ));
    trust_and_enable(&id, Some("p1"));
    let tree = candidate("p1", 1)["tree"].clone();
    assert!(observe_source("p1", 10, &tree));
    let started = send(
        "preview",
        json!({"candidate": bound_candidate("p1", 10, &tree)}),
        Some("p1"),
        rev(),
    );
    assert!(started.ok, "{:?}", started.diagnostics);
    assert_eq!(wait_preview()["status"], "ready");
    // Same bytes at a new subscription revision invalidate the ready result.
    observe_source("p1", 11, &tree);
    let stale = send("confirm", json!({}), Some("p1"), rev());
    assert_eq!(stale.diagnostics[0].code, "enhance.source.stale");
    assert!(snapshot()["last_applied"].is_null());
    // Refresh observation back to the previewed snapshot, then apply and persist.
    observe_source("p1", 10, &tree);
    let started = send(
        "preview",
        json!({"candidate": bound_candidate("p1", 10, &tree)}),
        Some("p1"),
        rev(),
    );
    assert!(started.ok, "{:?}", started.diagnostics);
    assert_eq!(wait_preview()["status"], "ready");
    let applied = send("confirm", json!({}), Some("p1"), rev());
    assert!(applied.ok, "{:?}", applied.diagnostics);
    let digest = snapshot()["last_applied"]["tree_digest"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(publication(&publish_cmd("p1", &digest), "Enhance").is_some());
    assert!(publication(&publish_cmd("p2", &digest), "Enhance").is_none());
    // A cold start must re-observe the source; stale saved output is not publishable.
    forget_source("p1");
    init(dir.path());
    assert!(snapshot()["last_applied"].is_null());
    assert_eq!(snapshot()["applied_stale"], true);
    assert_eq!(snapshot()["stale_applied"]["profile_id"], "p1");
    assert_eq!(snapshot()["stale_applied"]["tree_digest"], digest.as_str());
    // A catalog observes entries in display order; the confirmed one may come last.
    assert!(observe_source("p2", 1, &tree));
    assert!(dir.path().join(APPLIED_FILE).is_file());
    assert!(publication(&publish_cmd("p1", &digest), "Enhance").is_none());
    observe_source("p1", 10, &tree);
    assert!(snapshot()["last_applied"].is_object());
    assert!(snapshot()["stale_applied"].is_null());
    assert!(publication(&publish_cmd("p1", &digest), "Enhance").is_some());
    // Content change with the same revision is also rejected.
    let mut changed = tree.clone();
    changed["value"] = json!("different");
    observe_source("p1", 10, &changed);
    assert!(snapshot()["last_applied"].is_null());
    assert!(publication(&publish_cmd("p1", &digest), "Enhance").is_none());
    assert!(!dir.path().join(APPLIED_FILE).exists());
    // Reverting to an old snapshot without a fresh confirmation cannot revive it.
    observe_source("p1", 10, &tree);
    assert!(snapshot()["last_applied"].is_null());
    assert!(publication(&publish_cmd("p1", &digest), "Enhance").is_none());
}

#[test]
fn successful_list_mutation_and_undo_invalidate_applied_and_remove_persisted_record() {
    let (_guard, dir) = setup();
    let make = |name: &str| {
        item_id(&save(
            "merge",
            name,
            json!({"format":1,"ops":[{"op":"append","path":["list"],"value":["x"]}]}),
            Some("p1"),
        ))
    };
    let id = make("One");
    trust_and_enable(&id, Some("p1"));
    let tree = candidate("p1", 1)["tree"].clone();
    observe_source("p1", 1, &tree);
    let apply = || {
        let started = send(
            "preview",
            json!({"candidate": bound_candidate("p1", 1, &tree)}),
            Some("p1"),
            rev(),
        );
        assert!(started.ok, "{:?}", started.diagnostics);
        assert_eq!(wait_preview()["status"], "ready");
        let reply = send("confirm", json!({}), Some("p1"), rev());
        assert!(reply.ok, "{:?}", reply.diagnostics);
        snapshot()["last_applied"]["tree_digest"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = apply();
    assert!(dir.path().join(APPLIED_FILE).exists());
    let duplicate = send("duplicate", json!({"id": id}), Some("p1"), rev());
    assert!(duplicate.ok, "{:?}", duplicate.diagnostics);
    assert!(snapshot()["last_applied"].is_null());
    assert!(!dir.path().join(APPLIED_FILE).exists());
    assert!(publication(&publish_cmd("p1", &first), "Enhance").is_none());
    let second = apply();
    let undo = send("undo", json!({}), Some("p1"), rev());
    assert!(undo.ok, "{:?}", undo.diagnostics);
    assert!(snapshot()["last_applied"].is_null());
    assert!(!dir.path().join(APPLIED_FILE).exists());
    assert!(publication(&publish_cmd("p1", &second), "Enhance").is_none());
}

#[test]
fn compose_launcher_requires_the_compose_runtime_not_the_old_nsh_library() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = dir.path().join("libenhance.so");
    let engine = dir.path().join("libclashlite_android_ffi.so");
    fs::write(&launcher, []).unwrap();
    assert!(compose_launcher(dir.path()).is_none());
    fs::write(&engine, []).unwrap();
    assert_eq!(compose_launcher(dir.path()), Some(launcher.clone()));
    assert!(compose_launcher(Path::new(".")).is_none());
    fs::remove_file(&engine).unwrap();
    fs::write(dir.path().join("libnsh.so"), []).unwrap();
    assert!(compose_launcher(dir.path()).is_none());
    fs::remove_file(launcher).unwrap();
    fs::write(&engine, []).unwrap();
    assert!(compose_launcher(dir.path()).is_none());
}

#[test]
fn authorized_recompute_follows_refresh_and_rejects_stale_publish() {
    let (_guard, _dir) = setup();
    let id = item_id(&save(
        "merge",
        "Refresh",
        json!({"format":1,"ops":[{"op":"append","path":["list"],"value":["extra"]}]}),
        Some("p1"),
    ));
    // Disabled chain is authorized to do nothing.
    let tree1 = candidate("p1", 1)["tree"].clone();
    assert!(observe_source("p1", 1, &tree1));
    assert!(
        recompute_authorized("p1", 1, &tree1, "Enhance")
            .unwrap()
            .is_none()
    );
    trust_and_enable(&id, Some("p1"));
    let draft1 = recompute_authorized("p1", 1, &tree1, "Enhance")
        .unwrap()
        .expect("draft");
    assert_eq!(draft1.key, "enhanced:p1");
    assert!(draft1.yaml.contains("extra"));
    let digest1 = draft1.digest.clone();
    assert!(publication(&publish_cmd("p1", &digest1), "Enhance").is_some());
    let mut tree2 = tree1.clone();
    tree2["value"] = json!("refreshed");
    assert!(observe_source("p1", 2, &tree2));
    assert!(publication(&publish_cmd("p1", &digest1), "Enhance").is_none());
    let draft2 = recompute_authorized("p1", 2, &tree2, "Enhance")
        .unwrap()
        .expect("draft");
    assert!(draft2.yaml.contains("refreshed"));
    assert!(publication(&publish_cmd("p1", &draft2.digest), "Enhance").is_some());
    // Caller passing a snapshot that was not observed cannot commit anything.
    assert!(matches!(
        recompute_authorized("p1", 3, &tree2, "Enhance"),
        Err(ref code) if code == "enhance.source.stale"
    ));
}

#[test]
fn move_stays_inside_scope_and_history_restore_clears_trust() {
    let (_guard, _dir) = setup();
    let g1 = item_id(&save(
        "merge",
        "Global 1",
        json!({"format":1,"ops":[{"op":"replace","path":["log-level"],"value":"info"}]}),
        None,
    ));
    let p1 = item_id(&save(
        "merge",
        "Profile A 1",
        json!({"format":1,"ops":[{"op":"replace","path":["log-level"],"value":"warn"}]}),
        Some("pA"),
    ));
    let g2 = item_id(&save(
        "merge",
        "Global 2",
        json!({"format":1,"ops":[{"op":"replace","path":["log-level"],"value":"error"}]}),
        None,
    ));
    let rev = snapshot()["revision"].as_u64().unwrap();
    // Moving g2 up swaps with g1 (NOT p1), preserving p1's isolation.
    let reply = handle(FeatureCommand::new(
        "enhance",
        "move",
        RequestEnvelope::new("mv1", None, rev),
        json!({"id": g2, "direction": "up"}),
    ));
    assert!(reply.ok);
    let ids: Vec<String> = snapshot()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, vec![g2.clone(), p1.clone(), g1.clone()]);

    // Cannot drag across scope groups.
    let rev = snapshot()["revision"].as_u64().unwrap();
    let cross = handle(FeatureCommand::new(
        "enhance",
        "move",
        RequestEnvelope::new("mv2", None, rev),
        json!({"id": g2, "target_id": p1}),
    ));
    assert!(!cross.ok);

    // Trust and enable g1, then edit it -> history records prior version; restore clears trust & enabled.
    trust_and_enable(&g1, None);
    let rev = snapshot()["revision"].as_u64().unwrap();
    let edit_reply = handle(FeatureCommand::new(
        "enhance",
        "save",
        RequestEnvelope::new("edit1", None, rev),
        json!({"item": {
            "id": g1, "name": "Global 1 edited", "kind": "merge", "scope": "global",
            "format_version": 1, "definition": {"format":1,"ops":[{"op":"replace","path":["log-level"],"value":"debug"}]}
        }}),
    ));
    assert!(edit_reply.ok);
    let rev = snapshot()["revision"].as_u64().unwrap();
    let restore = handle(FeatureCommand::new(
        "enhance",
        "restore_version",
        RequestEnvelope::new("rst1", None, rev),
        json!({"id": g1, "history_index": 0}),
    ));
    assert!(restore.ok);
    let item = snapshot()["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["id"] == g1)
        .unwrap()
        .clone();
    assert_eq!(item["name"], "Global 1");
    assert_eq!(item["trusted"], false);
    assert_eq!(item["enabled"], false);
}

#[test]
fn dry_run_script_requires_review_and_precheck_all_reports_per_profile() {
    let (_guard, _dir) = setup();
    let unreviewed = handle(FeatureCommand::new(
        "enhance",
        "dry_run_script",
        RequestEnvelope::new("dr1", None, 1),
        json!({"source": "function main(input) { return input; }"}),
    ));
    assert!(!unreviewed.ok);

    let g = item_id(&save(
        "merge",
        "Set Info",
        json!({"format":1,"ops":[{"op":"replace","path":["log-level"],"value":"info"}]}),
        None,
    ));
    trust_and_enable(&g, None);
    let report = precheck_all(vec![
        (
            "p1".into(),
            1,
            json!({"log-level": "debug", "proxies": [], "rules": []}),
        ),
        (
            "p2".into(),
            1,
            json!({"log-level": "info", "proxies": [], "rules": []}),
        ),
        ("p3".into(), 1, json!({"proxies": [], "rules": []})),
    ]);
    let arr = report["results"].as_array().unwrap();
    assert_eq!(arr[0]["status"], "ok");
    assert_eq!(arr[1]["status"], "no_match");
    assert_eq!(arr[2]["status"], "failed");
}

#[test]
fn global_and_local_merges_are_scoped_and_reversible() {
    let (_guard, _dir) = setup();
    let patch =
        |value: Value| json!({"format": 1, "ops": [{"op": "merge", "path": [], "value": value}]});
    let global = item_id(&save(
        "merge",
        "shared",
        patch(json!({"value": "shared"})),
        None,
    ));
    let local = item_id(&save(
        "merge",
        "personal",
        patch(json!({"local": true})),
        Some("p1"),
    ));
    trust_and_enable(&global, None);
    trust_and_enable(&local, Some("p1"));
    let preview = |profile: &str| {
        let r = send(
            "preview",
            json!({"candidate": candidate(profile, 1)}),
            Some(profile),
            rev(),
        );
        assert!(r.ok, "{:?}", r.diagnostics);
        let out = wait_preview();
        assert_eq!(out["status"], "ready", "{out}");
        out["result"]["tree"].clone()
    };
    let a = preview("p1");
    let b = preview("p2");
    assert_eq!(a["value"], "shared");
    assert_eq!(a["local"], true);
    assert_eq!(b["value"], "shared");
    assert!(b.get("local").is_none());
    for (id, scope) in [(&local, Some("p1")), (&global, None)] {
        let r = send(
            "set_enabled",
            json!({"id":id,"enabled":false}),
            scope,
            rev(),
        );
        assert!(r.ok, "{:?}", r.diagnostics);
    }
    for profile in ["p1", "p2"] {
        let r = send(
            "preview",
            json!({"candidate":candidate(profile, 1)}),
            Some(profile),
            rev(),
        );
        assert!(chain_for(&lock_runtime().state, profile).is_empty());
        assert!(r.ok, "{:?}", r.diagnostics);
        let out = wait_preview();
        assert_eq!(out["result"]["tree"], candidate(profile, 1)["tree"]);
    }
}

#[test]
fn compact_panel_keeps_profile_data_private_and_confirms_only_the_reviewed_job() {
    let (_guard, _dir) = setup();
    let definition =
        json!({"format":1,"ops":[{"op":"merge","path":[],"value":{"value":"hidden-body"}}]});
    let id = item_id(&save("merge", "mobile", definition.clone(), None));
    let initial = rev();
    assert_eq!(panel_definition(initial, &id), Some(definition));
    trust_and_enable(&id, None);
    assert!(panel_definition(initial, &id).is_none());
    let profile = Some("native-2");
    let mut candidate = candidate("native-2", 1);
    candidate["tree"]["private"] = json!("fixture-only-no-output");
    let response = send("preview", json!({"candidate":candidate}), profile, rev());
    assert!(response.ok);
    assert_eq!(wait_preview()["status"], "ready");
    let summary = panel_summary();
    assert!(!summary.to_string().contains("hidden-body"));
    assert!(!summary.to_string().contains("fixture-only-no-output"));
    assert_eq!(summary["items"][0]["id"], id);
    assert_eq!(summary["items"][0]["trusted"], true);
    assert_eq!(summary["preview"]["steps"], 1);
    let job = summary["preview"]["job_id"].as_u64().unwrap();
    let digest = summary["preview"]["tree_digest"].as_str().unwrap();
    assert!(
        !send(
            "confirm",
            json!({"job_id":job+1,"digest":digest}),
            profile,
            rev()
        )
        .ok
    );
    assert!(
        !send(
            "confirm",
            json!({"job_id":job,"digest":"different"}),
            profile,
            rev()
        )
        .ok
    );
    assert!(panel_summary()["applied"].is_null());
    assert!(
        send(
            "confirm",
            json!({"job_id":job,"digest":digest}),
            profile,
            rev()
        )
        .ok
    );
    assert_eq!(panel_summary()["applied"]["tree_digest"], digest);
    assert!(
        !panel_summary()
            .to_string()
            .contains("fixture-only-no-output")
    );
}
