use super::*;
use crate::features::common::{FeatureCommand, RequestEnvelope};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::Mutex as TestMutex;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

pub(super) static TEST_LOCK: TestMutex<()> = TestMutex::new(());
static SEQ: AtomicU64 = AtomicU64::new(1);

fn fx(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("migration")
        .join(rel)
}

pub(crate) fn guard() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn fresh_dir() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    init(d.path());
    d
}

fn send(action: &str, payload: Value) -> FeatureReply {
    let rev = snapshot()["revision"].as_u64().unwrap_or(0);
    send_rev(action, payload, rev)
}

fn send_rev(action: &str, payload: Value, rev: u64) -> FeatureReply {
    let env = RequestEnvelope::new(
        format!("req-{}", SEQ.fetch_add(1, AtomicOrdering::SeqCst)),
        None,
        rev,
    );
    handle(FeatureCommand::new(MODULE, action, env, payload))
}

fn ok(r: FeatureReply) -> FeatureReply {
    assert!(r.ok, "expected ok, got {:?}", r.diagnostics);
    r
}

fn err(r: FeatureReply) -> String {
    assert!(!r.ok, "expected error but command succeeded");
    r.diagnostics
        .first()
        .map(|d| d.code.clone())
        .unwrap_or_default()
}

fn wait_idle() -> Value {
    let start = Instant::now();
    loop {
        let s = snapshot();
        if s["busy"] != json!(true) {
            return s;
        }
        if start.elapsed() > Duration::from_secs(40) {
            panic!("worker timeout: {}", s["job"]);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn load_ok(source: &Path, target: &Path) -> Value {
    ok(send(
        "load",
        json!({"source": source.to_string_lossy(), "target": target.to_string_lossy()}),
    ));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "load failed: {}",
        s["last_error"]
    );
    s
}

fn apply_ok(plan: &Value) -> Value {
    let digest = plan["digest"].as_str().expect("plan digest").to_string();
    ok(send("apply", json!({"digest": digest, "confirm": true})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "apply failed: {}",
        s["last_error"]
    );
    s
}

#[test]
fn lite_flow_apply_dedupe_undo_restore_and_redaction() {
    let _g = guard();
    let dir = fresh_dir();
    let source = fx("lite-bundle-v1.json");
    let target = dir.path().join("target.json");
    let src_before = std::fs::read(&source).unwrap();

    let s = load_ok(&source, &target);
    assert_eq!(s["source_count"], 2);
    assert_eq!(s["source"]["format"], "clash-lite-backup");
    assert_eq!(
        s["plan"]["ready"], true,
        "warnings={}",
        s["plan"]["warnings"]
    );
    let snap_text = s.to_string();
    assert!(
        !snap_text.contains("fixture-only"),
        "raw config leaked into snapshot"
    );
    assert!(
        !snap_text.contains("fixture.invalid/alpha"),
        "raw link leaked into snapshot"
    );

    let digest = s["plan"]["digest"].as_str().unwrap().to_string();
    assert_eq!(
        err(send("apply", json!({"digest": digest, "confirm": false}))),
        "confirm_required"
    );
    assert_eq!(
        err(send("apply", json!({"digest": "nope", "confirm": true}))),
        "plan_changed"
    );

    let s = apply_ok(&s["plan"]);
    assert_eq!(s["job"]["phase"], "done");
    let last = s["last_apply"].clone();
    assert_eq!(last["imported"], 2);
    assert_eq!(last["before_revision"], 0);
    let loaded = plan::load_target(&target).unwrap();
    assert_eq!(loaded.doc.profiles.len(), 2);
    assert_eq!(loaded.hash, last["after_hash"].as_str().unwrap());
    assert_eq!(
        loaded
            .doc
            .profiles
            .iter()
            .filter(|p| p.get("active") == Some(&json!(true)))
            .count(),
        1
    );
    let alpha = loaded
        .doc
        .profiles
        .iter()
        .find(|p| p["name"] == "alpha")
        .unwrap();
    assert_eq!(alpha["interval"], 30);
    assert_eq!(alpha["link"], "https://fixture.invalid/alpha");
    assert_eq!(
        std::fs::read(&source).unwrap(),
        src_before,
        "source file was modified"
    );
    assert!(
        s["restore_points"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == last["restore_point"])
    );

    // Importing the same source a second time must not duplicate any profile.
    let s2 = load_ok(&source, &target);
    let items = s2["plan"]["items"].as_array().unwrap().clone();
    let profiles: Vec<&Value> = items.iter().filter(|i| i["kind"] == "profile").collect();
    assert_eq!(profiles.len(), 2);
    for i in &profiles {
        assert_eq!(i["state"], "skipped", "{:?}", i);
        assert_eq!(i["reason"], "duplicate_existing");
        assert_eq!(i["selected"], false);
    }
    assert_eq!(s2["plan"]["ready"], false);
    assert_eq!(
        err(send(
            "apply",
            json!({"digest": s2["plan"]["digest"], "confirm": true})
        )),
        "plan_not_ready"
    );
    assert_eq!(plan::load_target(&target).unwrap().doc.profiles.len(), 2);

    // Clear the new plan and undo the last apply.
    ok(send("clear_plan", json!({})));
    ok(send("undo", json!({})));
    let s3 = wait_idle();
    assert!(
        s3["last_error"].is_null(),
        "undo failed: {}",
        s3["last_error"]
    );
    assert_eq!(
        plan::load_target(&target).unwrap().hash,
        last["before_hash"].as_str().unwrap()
    );
    assert!(s3["last_apply"].is_null());

    // Dedupe was cleared by undo, so re-applying the same source works.
    let l = load_ok(&source, &target);
    assert_eq!(l["plan"]["ready"], true, "{}", l["plan"]["warnings"]);
    let s4 = apply_ok(&l["plan"]);
    let last2 = s4["last_apply"].clone();
    assert_eq!(last2["imported"], 2);
    let restored_hash = plan::load_target(&target).unwrap().hash;

    // Restore to the pre-apply snapshot (an empty target document).
    let pre = last2["restore_point"].as_str().unwrap().to_string();
    ok(send("restore_point", json!({"id": pre})));
    let s5 = wait_idle();
    assert!(
        s5["last_error"].is_null(),
        "restore failed: {}",
        s5["last_error"]
    );
    assert_eq!(
        plan::load_target(&target).unwrap().hash,
        last2["before_hash"].as_str().unwrap()
    );

    // Restoring the automatically created pre-restore point brings the data back.
    let pre_restore = s5["last_result"]["pre_restore_point"]
        .as_str()
        .unwrap()
        .to_string();
    ok(send("restore_point", json!({"id": pre_restore})));
    let s6 = wait_idle();
    assert!(
        s6["last_error"].is_null(),
        "re-restore failed: {}",
        s6["last_error"]
    );
    assert_eq!(plan::load_target(&target).unwrap().hash, restored_hash);

    let before = s6["revision"].as_u64().unwrap();
    let r = send_rev("status", json!({}), before);
    assert!(r.ok);
    let r = send_rev("restore_points", json!({}), 0);
    assert!(r.ok);
    let r = send_rev("dismiss_error", json!({}), 0);
    assert_eq!(r.diagnostics[0].code, "stale_revision");
}

#[test]
fn export_restore_roundtrip_on_fresh_profile_and_runtime_redaction() {
    let _g = guard();
    let a = tempfile::tempdir().unwrap();
    init(a.path());
    let target = a.path().join("target.json");
    // Device-local vault key and runtime flags must never be exported.
    std::fs::write(&target, serde_json::to_vec(&json!({
        "revision": 2,
        "preferences": {"vault": [7,7,7,7,7,7,7,7,7,7,7,7,7,7,7,7], "startup_running": true, "startup_tun": true, "startup_proxy": true},
        "dns": {},
        "profiles": []
    })).unwrap()).unwrap();
    let source = fx("lite-bundle-v1.json");
    let l = load_ok(&source, &target);
    let _s = apply_ok(&l["plan"]);

    let out1 = a.path().join("export.json");
    ok(send(
        "export",
        json!({"output": out1.to_string_lossy(), "links": true}),
    ));
    let e = wait_idle();
    assert!(
        e["last_error"].is_null(),
        "export failed: {}",
        e["last_error"]
    );
    assert_eq!(e["last_result"]["kind"], "export");
    assert_eq!(e["last_result"]["profiles"], 2);
    let b1: Value = serde_json::from_slice(&std::fs::read(&out1).unwrap()).unwrap();
    assert_eq!(b1["format"], "clash-lite-backup");
    assert_eq!(b1["version"], 1);
    assert_eq!(b1["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(b1["profiles"][0]["link"], "https://fixture.invalid/alpha");
    let prefs = &b1["prefs"];
    assert!(
        prefs["vault"].is_null(),
        "vault leaked into export: {}",
        prefs
    );
    assert_eq!(prefs["startup_running"], false);
    assert_eq!(prefs["startup_tun"], false);
    assert_eq!(prefs["startup_proxy"], false);

    let r = send("export", json!({"output": target.to_string_lossy()}));
    assert_eq!(r.diagnostics[0].code, "export_same_as_target");

    // A fresh state directory simulates restoring on another device.
    let b = tempfile::tempdir().unwrap();
    init(b.path());
    let target2 = b.path().join("target.json");
    let l2 = load_ok(&out1, &target2);
    assert_eq!(l2["source_count"], 2);
    assert_eq!(l2["plan"]["ready"], true, "{}", l2["plan"]["warnings"]);
    let _s2 = apply_ok(&l2["plan"]);
    let out2 = b.path().join("export2.json");
    ok(send(
        "export",
        json!({"output": out2.to_string_lossy(), "links": true}),
    ));
    let e2 = wait_idle();
    assert!(
        e2["last_error"].is_null(),
        "export2 failed: {}",
        e2["last_error"]
    );
    let mut c1 = b1.clone();
    let mut c2: Value = serde_json::from_slice(&std::fs::read(&out2).unwrap()).unwrap();
    c1.as_object_mut().unwrap().remove("created");
    c2.as_object_mut().unwrap().remove("created");
    assert_eq!(
        c1, c2,
        "export -> import -> export must be semantically stable"
    );
}

#[test]
fn adapters_cover_verge_flclash_and_generic_yaml() {
    let _g = guard();
    for (src, expected_count) in [("verge-rev", 2), ("flclash", 2), ("generic", 1)] {
        let d = tempfile::tempdir().unwrap();
        init(d.path());
        let target = d.path().join("target.json");
        let s = load_ok(&fx(src), &target);
        eprintln!(
            "ADAPTER {} sources={} warnings={} ready={}",
            src, s["sources"], s["plan"]["warnings"], s["plan"]["ready"]
        );
        assert_eq!(s["source_count"], expected_count, "adapter {}", src);
        assert!(
            s["plan"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["kind"] == "profile")
        );
        if src == "verge-rev" {
            assert!(
                s["plan"]["items"].as_array().unwrap().iter().any(
                    |i| i["kind"] == "enhancement" && i["reason"] == "enhancement_not_imported"
                ),
                "script must be reported as not imported"
            );
            let remote = s["plan"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "profile" && i["name"] == "Verge Remote")
                .expect("verge remote profile");
            assert_eq!(
                remote["summary"]["interval"], 4,
                "Verge Rev seconds must convert to 4 minutes"
            );
        }
        if src == "flclash" {
            let first = s["plan"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "profile" && i["name"] == "Fl One")
                .expect("flclash first profile");
            assert_eq!(
                first["summary"]["interval"], 15,
                "FlClash minutes must stay 15"
            );
        }
    }
}

#[test]
fn archive_guards_and_source_errors_are_reported() {
    let _g = guard();
    for (file, code) in [
        ("archives/traversal.zip", "archive_traversal"),
        ("archives/duplicate-entry.zip", "archive_duplicate"),
        ("archives/bad-depth.zip", "archive_depth"),
        ("archives/truncated.zip", "archive_corrupt"),
    ] {
        let e = source::load(&fx(file))
            .err()
            .unwrap_or_else(|| panic!("{} unexpectedly loaded", file));
        eprintln!("ARCHIVE {} -> {}", file, e);
        assert_eq!(e, code, "archive {}", file);
    }
    let zip_ok = source::load(&fx("archives/bundle-in-zip.zip")).unwrap();
    assert_eq!(zip_ok.candidates.len(), 1);

    let d = fresh_dir();
    let target = d.path().join("target.json");
    ok(send(
        "load",
        json!({"source": fx("future-bundle.json").to_string_lossy(), "target": target.to_string_lossy()}),
    ));
    let s = wait_idle();
    assert_eq!(s["job"]["phase"], "failed");
    assert_eq!(s["last_error"]["code"], "bundle_newer_version");
    assert_eq!(s["last_error"]["retryable"], false);

    ok(send(
        "load",
        json!({"source": fx("corrupt-bundle.json").to_string_lossy(), "target": target.to_string_lossy()}),
    ));
    let s = wait_idle();
    assert_eq!(s["last_error"]["code"], "bundle_invalid");

    ok(send(
        "load",
        json!({"source": fx("empty-bundle-v1.json").to_string_lossy(), "target": target.to_string_lossy()}),
    ));
    let s = wait_idle();
    assert!(s["last_error"].is_null(), "{}", s["last_error"]);
    assert_eq!(s["source_count"], 0);
    assert_eq!(s["plan"]["ready"], false);
    assert!(
        s["plan"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w == "plan_empty"),
        "{}",
        s["plan"]["warnings"]
    );
    let r = send(
        "apply",
        json!({"digest": s["plan"]["digest"], "confirm": true}),
    );
    assert_eq!(r.diagnostics[0].code, "plan_not_ready");

    let r = send(
        "load",
        json!({"source": fx("lite-bundle-v1.json").to_string_lossy(), "target": d.path().join("no-such-dir").join("out.json").to_string_lossy()}),
    );
    assert_eq!(r.diagnostics[0].code, "target_dir_missing");
    assert_eq!(snapshot()["busy"], false);

    let inside = fx("verge-rev").join("plan-out.json");
    let r = send(
        "load",
        json!({"source": fx("verge-rev").to_string_lossy(), "target": inside.to_string_lossy()}),
    );
    assert_eq!(r.diagnostics[0].code, "target_in_source");
    assert!(!inside.exists());

    let r = send_rev("dismiss_error", json!({}), 0);
    assert_eq!(r.diagnostics[0].code, "stale_revision");
}

#[test]
fn rejected_mixed_selection_leaves_plan_digest_and_snapshot_unchanged() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let s = load_ok(&fx("lite-bundle-v1.json"), &target);
    let profile_ids: Vec<String> = s["plan"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "profile" && i["selected"] == json!(true))
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        profile_ids.len(),
        2,
        "fixture should have two selected profiles"
    );
    ok(send(
        "select",
        json!({"selected": false, "ids": [profile_ids[1].clone()]}),
    ));
    let before = snapshot();
    assert_eq!(
        before["plan"]["ready"], true,
        "the remaining profile should keep a valid plan"
    );
    let items_before = before["plan"]["items"].as_array().unwrap();
    let valid_id = profile_ids[1].clone();
    assert!(
        items_before
            .iter()
            .any(|i| i["id"] == json!(valid_id) && i["selected"] == json!(false))
    );
    let child_id = items_before
        .iter()
        .find(|i| {
            (i["kind"] == "group" || i["kind"] == "rule") && i["depends_on"][0] == json!(valid_id)
        })
        .expect("the chosen profile must have a non-selectable child item")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let rev = before["revision"].as_u64().unwrap();
    let digest = before["plan"]["digest"].as_str().unwrap().to_string();
    // The valid id precedes its child in plan order. A rejection after partially mutating
    // would change snapshot.selected/digest without bumping revision or saving.
    let r = send(
        "select",
        json!({"selected": true, "ids": [valid_id.clone(), child_id]}),
    );
    assert_eq!(err(r), "child_not_selectable");
    let after = snapshot();
    assert_eq!(
        after, before,
        "a rejected selection must leave the whole snapshot, including digest and selections, unchanged"
    );
    assert_eq!(after["revision"].as_u64().unwrap(), rev);
    assert_eq!(after["plan"]["digest"].as_str().unwrap(), digest);
    let expected_selected = after["plan"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "profile" && i["selected"] == json!(true))
        .count();
    assert_eq!(expected_selected, 1);
    // The old digest may still apply the unchanged selection, never the rejected profile.
    let s = apply_ok(&after["plan"]);
    assert_eq!(s["last_apply"]["imported"], expected_selected);
    let loaded = plan::load_target(&target).unwrap();
    assert_eq!(loaded.doc.profiles.len(), expected_selected);
    assert!(
        !loaded
            .doc
            .profiles
            .iter()
            .any(|p| p["name"] == json!("beta")),
        "rejected beta must not be imported"
    );
}

#[test]
fn two_hundred_profiles_select_all_partial_and_apply() {
    let _g = guard();
    let d = fresh_dir();
    let src = d.path().join("many.json");
    let mut profiles = Vec::new();
    for i in 0..200 {
        profiles.push(json!({
            "name": format!("many-{i:03}"),
            "config": format!("proxies:\n  - name: n{i}\n    type: ss\n    server: 127.0.0.1\n    port: 1\n    cipher: aes-128-gcm\n    password: fixture-only\nrules:\n  - MATCH,DIRECT\n"),
            "active": false,
            "routes": {},
            "choices": {}
        }));
    }
    let bundle = json!({"format": "clash-lite-backup", "version": 1, "created": 1, "prefs": {}, "dns": {}, "profiles": profiles});
    std::fs::write(&src, serde_json::to_vec(&bundle).unwrap()).unwrap();
    let target = d.path().join("target.json");
    let s = load_ok(&src, &target);
    eprintln!(
        "MANY items={} ready={} warnings={}",
        s["plan"]["items"].as_array().unwrap().len(),
        s["plan"]["ready"],
        s["plan"]["warnings"]
    );
    assert_eq!(s["source_count"], 200);
    assert_eq!(s["plan"]["ready"], true);

    let r = ok(send("select", json!({"selected": false, "scope": "all"})));
    assert!(r.data["touched"].as_array().unwrap().len() >= 200);
    let s = snapshot();
    assert_eq!(s["plan"]["ready"], false);
    let r = send(
        "apply",
        json!({"digest": s["plan"]["digest"], "confirm": true}),
    );
    assert_eq!(r.diagnostics[0].code, "plan_not_ready");

    let ids: Vec<String> = s["plan"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "profile")
        .take(5)
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    let r = ok(send("select", json!({"selected": true, "ids": ids})));
    assert_eq!(r.data["touched"].as_array().unwrap().len(), 5);
    let s = snapshot();
    assert_eq!(s["plan"]["ready"], true);
    let _ = apply_ok(&s["plan"]);
    let l = plan::load_target(&target).unwrap();
    assert_eq!(l.doc.profiles.len(), 5);
    let s = snapshot();
    assert_eq!(s["last_apply"]["imported"], 5);
}

#[test]
fn conflict_resolution_replace_and_active_choice() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let s = apply_ok(&l["plan"]);
    assert_eq!(s["last_apply"]["imported"], 2);

    // Same link/stable identity, changed config: must ask for an explicit decision.
    let original: Value =
        serde_json::from_slice(&std::fs::read(fx("lite-bundle-v1.json")).unwrap()).unwrap();
    let mut changed = original.clone();
    let cfg = changed["profiles"][0]["config"]
        .as_str()
        .unwrap()
        .to_string()
        + "# changed\n";
    changed["profiles"][0]["config"] = json!(cfg);
    let src2 = d.path().join("changed.json");
    std::fs::write(&src2, serde_json::to_vec(&changed).unwrap()).unwrap();
    let s = load_ok(&src2, &target);
    let items = s["plan"]["items"].as_array().unwrap();
    eprintln!("CONFLICT items={}", s["plan"]["items"]);
    let alpha = items
        .iter()
        .find(|i| i["kind"] == "profile" && i["name"] == "alpha")
        .expect("alpha item");
    assert_eq!(alpha["state"], "review");
    assert_eq!(alpha["reason"], "same_source_changed");
    assert_eq!(s["plan"]["ready"], false);
    let id = alpha["id"].as_str().unwrap().to_string();
    ok(send("resolve", json!({"item_id": id, "value": "replace"})));
    let s = snapshot();
    assert_eq!(s["plan"]["ready"], false, "active choice still required");
    ok(send(
        "resolve",
        json!({"item_id": id, "value": "use_imported"}),
    ));
    let s = snapshot();
    assert_eq!(s["plan"]["ready"], true, "{}", s["plan"]["items"]);
    let _ = apply_ok(&s["plan"]);
    let doc = plan::load_target(&target).unwrap().doc;
    assert_eq!(doc.profiles.len(), 2, "replace must not append a duplicate");
    let alpha = doc.profiles.iter().find(|p| p["name"] == "alpha").unwrap();
    assert!(alpha["config"].as_str().unwrap().ends_with("# changed\n"));
    assert_eq!(alpha["active"], true);
    assert_eq!(
        doc.profiles.iter().filter(|p| p["active"] == true).count(),
        1
    );
    let beta = doc.profiles.iter().find(|p| p["name"] == "beta").unwrap();
    assert_eq!(beta["active"], false);
}

#[test]
fn cancel_transition_and_restart_keep_durable_state() {
    let _g = guard();
    let d = fresh_dir();
    let source = fx("lite-bundle-v1.json");
    let target = d.path().join("target.json");
    let root = d.path().join("migration");
    let s = load_ok(&source, &target);
    assert_eq!(s["plan"]["ready"], true);

    // A real worker on a small fixture can finish before cancel is delivered, so
    // deterministically place a cancellable job in the store to exercise the
    // cancel intent, the cancellation checkpoint, and the cancelled terminal state.
    {
        let mut g = STORE.lock().unwrap();
        let st = g.as_mut().unwrap();
        st.state.job = Some(Job {
            id: "test-job".into(),
            kind: "load".into(),
            stage: "reading".into(),
            phase: FeaturePhase::Parse,
            done: 0,
            total: 3,
            started: 0,
            updated: 0,
            finished: None,
            cancellable: true,
            cancel_requested: false,
            error: None,
            result: None,
        });
        st.state.revision += 1;
    }
    let rev = snapshot()["revision"].as_u64().unwrap();
    let r = send_rev("cancel", json!({}), rev);
    assert!(r.ok);
    assert_eq!(snapshot()["job"]["cancel_requested"], true);
    assert!(CANCEL.load(AtomicOrdering::Acquire));
    assert_eq!(
        checkpoint("reading", FeaturePhase::Parse, 0, 3)
            .err()
            .as_deref(),
        Some("cancelled")
    );
    fail_job("cancelled").unwrap();
    let s = snapshot();
    assert_eq!(s["job"]["phase"], "cancelled");
    assert_eq!(s["busy"], false);
    assert!(!CANCEL.load(AtomicOrdering::Acquire));

    // Retry after cancellation works.
    let s = load_ok(&source, &target);
    assert_eq!(s["plan"]["ready"], true);
    let s = apply_ok(&s["plan"]);
    let last = s["last_apply"].clone();

    // Persist an active job (a worker thread cannot survive a restart) and re-init.
    {
        let mut g = STORE.lock().unwrap();
        let st = g.as_mut().unwrap();
        st.state.job = Some(Job {
            id: "crash".into(),
            kind: "apply".into(),
            stage: "stage".into(),
            phase: FeaturePhase::Apply,
            done: 2,
            total: 5,
            started: 0,
            updated: 0,
            finished: None,
            cancellable: true,
            cancel_requested: false,
            error: None,
            result: None,
        });
        st.state.revision += 1;
        let copy = st.state.clone();
        drop(g);
        save_state(&root, &copy).unwrap();
    }
    init(d.path());
    let s = snapshot();
    assert_eq!(s["job"]["phase"], "failed");
    assert_eq!(s["job"]["error"]["code"], "job_interrupted");
    assert_eq!(s["job"]["cancellable"], false);
    assert_eq!(s["last_apply"], last);
    assert_eq!(
        s["target_path"].as_str(),
        Some(target.to_string_lossy().as_ref())
    );
    assert_eq!(plan::load_target(&target).unwrap().doc.profiles.len(), 2);
}

// --- Synthetic loopback WebDAV stub (no external network) -----------------
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DavMode {
    Normal,
    Unauthorized,
    Timeout,
    Disconnect,
    ParentMissing,
    PreconditionOnMove,
    NoMove,
    DigestMismatch,
}

struct DavShared {
    files: BTreeMap<String, Vec<u8>>,
    mode: DavMode,
    requests: Vec<(String, String)>,
}

struct TestDav {
    base: String,
    shared: Arc<TestMutex<DavShared>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

fn dav_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

impl TestDav {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let shared = Arc::new(TestMutex::new(DavShared {
            files: BTreeMap::new(),
            mode: DavMode::Normal,
            requests: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = shared.clone();
        let stop2 = stop.clone();
        let handle = std::thread::spawn(move || {
            loop {
                if stop2.load(AtomicOrdering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let shared = s2.clone();
                        // A timed-out request sleeps in its handler; serving it inline would block later retries.
                        std::thread::spawn(move || {
                            let _ = handle_dav(stream, &shared);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
        });
        TestDav {
            base: format!("http://{addr}/dav/"),
            shared,
            stop,
            handle: Some(handle),
        }
    }
    fn set_mode(&self, mode: DavMode) {
        self.shared.lock().unwrap().mode = mode;
    }
    fn has_file(&self, name: &str) -> bool {
        self.shared.lock().unwrap().files.contains_key(name)
    }
    fn file_count(&self) -> usize {
        self.shared.lock().unwrap().files.len()
    }
    fn file_names(&self) -> Vec<String> {
        self.shared.lock().unwrap().files.keys().cloned().collect()
    }
    fn requests(&self) -> Vec<(String, String)> {
        self.shared.lock().unwrap().requests.clone()
    }
}

impl Drop for TestDav {
    fn drop(&mut self) {
        self.stop.store(true, AtomicOrdering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn dav_respond(
    reader: &mut BufReader<TcpStream>,
    status: u16,
    headers: &[(&str, String)],
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        207 => "Multi-Status",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        412 => "Precondition Failed",
        501 => "Not Implemented",
        _ => "Status",
    };
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        out.push_str(k);
        out.push_str(": ");
        out.push_str(v);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    let s = reader.get_mut();
    s.write_all(out.as_bytes())?;
    s.write_all(body)?;
    s.flush()
}

fn handle_dav(stream: TcpStream, shared: &TestMutex<DavShared>) -> std::io::Result<()> {
    type DavReply = (u16, Vec<(&'static str, String)>, Vec<u8>);
    // Windows accepted sockets can inherit the listener's nonblocking flag; the handler needs blocking reads.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(6)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let mut it = line.split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let target = it.next().unwrap_or("").to_string();
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h)?;
        if n == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    if headers
        .get("expect")
        .map(|v| v.to_ascii_lowercase().contains("100-continue"))
        .unwrap_or(false)
    {
        reader
            .get_mut()
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        reader.get_mut().flush()?;
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut body)?;
    }
    let path = target.split('?').next().unwrap_or("").to_string();
    let name = dav_name(&path);
    let mode;
    let reply: Option<DavReply>;
    {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        st.requests.push((method.clone(), path.clone()));
        mode = st.mode;
        if mode == DavMode::Timeout {
            drop(st);
            std::thread::sleep(Duration::from_millis(3200));
            return Ok(());
        }
        if mode == DavMode::Disconnect {
            return Ok(());
        }
        if mode == DavMode::Unauthorized {
            reply = Some((
                401,
                vec![("WWW-Authenticate", "Basic realm=\"test\"".to_string())],
                b"no".to_vec(),
            ));
        } else if mode == DavMode::ParentMissing {
            reply = Some((409, vec![], b"missing parent".to_vec()));
        } else if method == "MOVE" && mode == DavMode::PreconditionOnMove {
            reply = Some((412, vec![], b"precondition".to_vec()));
        } else if method == "MOVE" && mode == DavMode::NoMove {
            reply = Some((501, vec![], b"no move".to_vec()));
        } else {
            match method.as_str() {
                "PROPFIND" => {
                    let mut entries = String::new();
                    for (k, v) in st.files.iter() {
                        entries.push_str(&format!("<d:response><d:href>/dav/{k}</d:href><d:propstat><d:prop><d:getcontentlength>{}</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>", v.len()));
                    }
                    let xml = format!(
                        "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">{entries}</d:multistatus>"
                    );
                    reply = Some((
                        207,
                        vec![("Content-Type", "application/xml".to_string())],
                        xml.into_bytes(),
                    ));
                }
                "PUT" => {
                    st.files.insert(name.clone(), body.clone());
                    reply = Some((201, vec![], vec![]));
                }
                "MOVE" => {
                    let dest = headers
                        .get("destination")
                        .map(|d| dav_name(d))
                        .unwrap_or_default();
                    if dest.is_empty() {
                        reply = Some((400, vec![], vec![]));
                    } else if let Some(v) = st.files.remove(&name) {
                        st.files.insert(dest, v);
                        reply = Some((201, vec![], vec![]));
                    } else {
                        reply = Some((404, vec![], vec![]));
                    }
                }
                "GET" => {
                    if let Some(v) = st.files.get(&name) {
                        let mut out = v.clone();
                        if mode == DavMode::DigestMismatch && !out.is_empty() {
                            out[0] ^= 0xFF;
                        }
                        reply = Some((200, vec![], out));
                    } else {
                        reply = Some((404, vec![], vec![]));
                    }
                }
                "DELETE" => {
                    st.files.remove(&name);
                    reply = Some((204, vec![], vec![]));
                }
                _ => {
                    reply = Some((405, vec![], vec![]));
                }
            }
        }
    }
    let (status, hdrs, out) = reply.unwrap_or((405, vec![], vec![]));
    dav_respond(&mut reader, status, &hdrs, &out)
}

#[test]
fn webdav_backup_restore_list_prune_against_loopback_stub() {
    let _g = guard();
    let dav = TestDav::start();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let _ = apply_ok(&l["plan"]);
    ok(send(
        "webdav_config",
        json!({"endpoint": dav.base, "username": "fixture-user", "password": "fixture-secret-pw", "remote": "", "keep": 2}),
    ));
    let s = snapshot();
    assert!(
        !s.to_string().contains("fixture-secret-pw"),
        "webdav password leaked into snapshot"
    );
    let state_text =
        std::fs::read_to_string(d.path().join("migration").join("state.json")).unwrap();
    assert!(
        !state_text.contains("fixture-secret-pw"),
        "webdav password stored in plaintext state"
    );
    ok(send("webdav_test", json!({})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "webdav_test failed: {}",
        s["last_error"]
    );
    assert_eq!(s["last_result"]["kind"], "webdav_test");
    assert!(dav.requests().iter().any(|(m, _)| m == "PROPFIND"));

    ok(send("webdav_backup", json!({})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "backup1 failed: {}",
        s["last_error"]
    );
    let b1 = s["last_result"]["name"].as_str().unwrap().to_string();
    assert!(
        dav.has_file(&b1),
        "backup not on stub: {:?}",
        dav.file_names()
    );
    assert_eq!(
        dav.requests().iter().filter(|(m, _)| m == "MOVE").count(),
        1,
        "upload must use MOVE"
    );

    std::thread::sleep(Duration::from_millis(1100));
    let mut doc: Value = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
    doc["profiles"].as_array_mut().unwrap().push(json!({"name": "webdav-extra", "config": "proxies: []\nrules:\n  - MATCH,DIRECT\n", "active": false, "routes": {}, "choices": {}}));
    doc["revision"] = json!(doc["revision"].as_u64().unwrap() + 1);
    std::fs::write(&target, serde_json::to_vec(&doc).unwrap()).unwrap();
    ok(send("webdav_backup", json!({})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "backup2 failed: {}",
        s["last_error"]
    );
    let b2 = s["last_result"]["name"].as_str().unwrap().to_string();
    assert_ne!(b1, b2);
    ok(send("webdav_list", json!({})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "list failed: {}",
        s["last_error"]
    );
    assert_eq!(s["last_result"]["count"], 2);
    assert_eq!(s["webdav"]["versions"].as_array().unwrap().len(), 2);

    // Restore the older history version; the newer one stays on the server.
    ok(send("webdav_restore", json!({"name": b1})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "restore failed: {}",
        s["last_error"]
    );
    assert_eq!(s["last_result"]["kind"], "webdav_restore");
    assert_eq!(plan::load_target(&target).unwrap().doc.profiles.len(), 2);
    assert!(
        dav.has_file(&b2),
        "restoring an old version must not delete history"
    );
    assert!(
        s["restore_points"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == s["last_result"]["pre_restore_point"])
    );

    // Keep only one version and clean up the rest via a confirmed cleanup.
    ok(send(
        "webdav_config",
        json!({"endpoint": dav.base, "username": "fixture-user", "remote": "", "keep": 1}),
    ));
    ok(send("webdav_cleanup", json!({"confirm": true})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "cleanup failed: {}",
        s["last_error"]
    );
    assert!(s["last_result"]["removed"].as_u64().unwrap() >= 1);
    assert_eq!(dav.file_count(), 1);
}

#[test]
fn webdav_error_modes_map_to_stable_codes() {
    let _g = guard();
    let dav = TestDav::start();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let _ = apply_ok(&l["plan"]);
    ok(send(
        "webdav_config",
        json!({"endpoint": dav.base, "username": "fixture-user", "password": "fixture-secret-pw", "remote": "", "keep": 5}),
    ));

    for (mode, action, expected) in [
        (DavMode::Unauthorized, "webdav_test", "webdav_unauthorized"),
        (
            DavMode::ParentMissing,
            "webdav_test",
            "webdav_parent_missing",
        ),
        (DavMode::Timeout, "webdav_test", "webdav_timeout"),
        (DavMode::Disconnect, "webdav_test", "webdav_network"),
        (
            DavMode::PreconditionOnMove,
            "webdav_backup",
            "webdav_precondition_failed",
        ),
        (DavMode::NoMove, "webdav_backup", "webdav_move_unsupported"),
        (
            DavMode::DigestMismatch,
            "webdav_backup",
            "webdav_digest_mismatch",
        ),
    ] {
        dav.set_mode(mode);
        ok(send(action, json!({})));
        let s = wait_idle();
        assert_eq!(
            s["job"]["phase"], "failed",
            "mode expected failure for {expected}: {}",
            s["job"]
        );
        assert_eq!(
            s["last_error"]["code"], expected,
            "unexpected error for {expected}: {}",
            s["last_error"]
        );
        assert!(
            !s["last_error"]["message"]
                .as_str()
                .map(|m| m.starts_with("err."))
                .unwrap_or(false),
            "message should be localized, not raw key"
        );
        assert_eq!(s["busy"], false);
        if expected == "webdav_timeout" {
            dav.set_mode(DavMode::Normal);
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    // After a failed upload the temporary upload object should not masquerade as a backup.
    assert_eq!(
        dav.file_count(),
        0,
        "failed uploads left files behind: {:?}",
        dav.file_names()
    );
    dav.set_mode(DavMode::Normal);
    ok(send("webdav_test", json!({})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "retry after errors failed: {}",
        s["last_error"]
    );
}

#[test]
fn undo_refuses_after_external_edit_and_keeps_target() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let _ = apply_ok(&l["plan"]);
    let mut doc: Value = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
    doc["profiles"][0]["name"] = json!("external-edit");
    let edited = serde_json::to_vec(&doc).unwrap();
    std::fs::write(&target, &edited).unwrap();
    ok(send("undo", json!({})));
    let s = wait_idle();
    assert_eq!(
        s["last_error"]["code"], "undo_conflict",
        "{}",
        s["last_error"]
    );
    assert_eq!(s["job"]["phase"], "failed");
    assert_eq!(
        std::fs::read(&target).unwrap(),
        edited,
        "conflicting undo must not overwrite edits"
    );
    assert!(
        s["last_apply"].is_object(),
        "failed undo must leave last_apply retryable/reviewable"
    );
    assert!(
        s["plan"].is_null(),
        "undo must not start applying a new plan"
    );
}

#[test]
fn corrupted_restore_point_is_flagged_and_rejected_for_restore_and_undo() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let s = apply_ok(&l["plan"]);
    let rp = s["last_apply"]["restore_point"]
        .as_str()
        .unwrap()
        .to_string();
    let before = std::fs::read(&target).unwrap();
    let rp_path = d
        .path()
        .join("migration")
        .join("restore_points")
        .join(format!("{rp}.json"));
    let mut rp_doc: Value = serde_json::from_slice(&std::fs::read(&rp_path).unwrap()).unwrap();
    rp_doc["target_hash"] =
        json!("0000000000000000000000000000000000000000000000000000000000000000");
    std::fs::write(&rp_path, serde_json::to_vec(&rp_doc).unwrap()).unwrap();
    let s = snapshot();
    assert!(
        s["restore_points"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == rp.as_str() && r["corrupt"] == true),
        "snapshot must flag corrupt restore point"
    );
    let r = send("restore_point", json!({"id": rp}));
    assert_eq!(
        r.diagnostics.first().map(|d| d.code.as_str()),
        Some("restore_point_corrupt")
    );
    assert_eq!(
        snapshot()["busy"],
        false,
        "corrupt restore point is rejected before a job starts"
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        before,
        "corrupt restore point must not modify the target"
    );
    ok(send("undo", json!({})));
    let s = wait_idle();
    assert_eq!(s["last_error"]["code"], "restore_point_corrupt");
    assert_eq!(
        std::fs::read(&target).unwrap(),
        before,
        "failed undo must not modify the target"
    );
}

#[test]
fn target_changed_and_simulated_disk_full_leave_no_partial_apply_then_retry_succeeds() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let external = b"{\"revision\":1}\n".to_vec();
    std::fs::write(&target, &external).unwrap();
    ok(send(
        "apply",
        json!({"digest": l["plan"]["digest"], "confirm": true}),
    ));
    let s = wait_idle();
    assert_eq!(
        s["last_error"]["code"], "target_changed",
        "{}",
        s["last_error"]
    );
    assert_eq!(s["plan"]["stale"], true);
    assert_eq!(
        std::fs::read(&target).unwrap(),
        external,
        "stale plan must not overwrite a concurrently edited target"
    );

    // Reload against the edited target, then fail exactly at the staging write.
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    assert_eq!(
        l["plan"]["ready"], true,
        "warnings={}",
        l["plan"]["warnings"]
    );
    txn::FAIL_STAGE_WRITE.store(true, AtomicOrdering::SeqCst);
    ok(send(
        "apply",
        json!({"digest": l["plan"]["digest"], "confirm": true}),
    ));
    let s = wait_idle();
    assert_eq!(s["last_error"]["code"], "disk_full", "{}", s["last_error"]);
    assert_eq!(s["last_error"]["retryable"], true);
    assert_eq!(s["job"]["phase"], "failed");
    assert_eq!(
        std::fs::read(&target).unwrap(),
        external,
        "disk-full stage must leave the original target untouched"
    );
    assert!(!txn::FAIL_STAGE_WRITE.load(AtomicOrdering::SeqCst));
    assert!(
        s["plan"].is_object(),
        "failed apply must keep the reviewed plan for retry"
    );
    assert!(
        s["last_apply"].is_null(),
        "failed first apply must not be recorded as applied"
    );
    assert!(!txn::list_restore_points(&d.path().join("migration")).is_empty());
    // Journal/stage leftovers must not exist after a pre-journal staging failure.
    assert!(!d.path().join("migration").join("journal.json").exists());
    assert!(std::fs::read_dir(d.path()).unwrap().flatten().all(|e| {
        !e.file_name()
            .to_string_lossy()
            .starts_with(".clashlite-migration-")
    }));

    // Retrying the same plan without the injected failure completes normally.
    let s = apply_ok(&s["plan"]);
    assert_eq!(plan::load_target(&target).unwrap().doc.profiles.len(), 2);
    assert!(s["last_error"].is_null());
}

#[test]
fn cancellation_after_commit_does_not_turn_committed_transaction_into_cancelled() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let root = d.path().join("migration");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let digest = l["plan"]["digest"].as_str().unwrap().to_string();
    assert!(!INJECT_CANCEL_AFTER_COMMIT.load(AtomicOrdering::SeqCst));
    INJECT_CANCEL_AFTER_COMMIT.store(true, AtomicOrdering::SeqCst);
    ok(send("apply", json!({"digest": digest, "confirm": true})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "post-commit cancellation leaked: {}",
        s["last_error"]
    );
    assert_eq!(s["job"]["phase"], "done");
    assert_eq!(s["job"]["cancellable"], false);
    assert_eq!(s["last_notice"], "apply_done");
    assert_eq!(s["recovery_block"], Value::Null);
    let applied_hash = plan::load_target(&target).unwrap().hash;
    assert_eq!(
        applied_hash,
        s["last_apply"]["after_hash"].as_str().unwrap()
    );
    assert!(
        !root.join("journal.json").exists(),
        "committed apply must finish and remove its journal"
    );
    assert!(!INJECT_CANCEL_AFTER_COMMIT.load(AtomicOrdering::SeqCst));

    INJECT_CANCEL_AFTER_COMMIT.store(true, AtomicOrdering::SeqCst);
    ok(send("undo", json!({})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "undo post-commit cancellation: {}",
        s["last_error"]
    );
    assert_eq!(s["job"]["phase"], "done");
    assert_eq!(s["last_notice"], "undo_done");
    assert!(s["last_apply"].is_null());
    let pre_id = s["last_result"]["pre_undo_restore_point"]
        .as_str()
        .unwrap()
        .to_string();
    let undone_hash = plan::load_target(&target).unwrap().hash;
    assert_ne!(undone_hash, applied_hash);
    assert!(!root.join("journal.json").exists());

    INJECT_CANCEL_AFTER_COMMIT.store(true, AtomicOrdering::SeqCst);
    ok(send("restore_point", json!({"id": pre_id})));
    let s = wait_idle();
    assert!(
        s["last_error"].is_null(),
        "restore_point post-commit cancellation: {}",
        s["last_error"]
    );
    assert_eq!(s["job"]["phase"], "done");
    assert_eq!(s["last_notice"], "restore_point_done");
    assert_eq!(plan::load_target(&target).unwrap().hash, applied_hash);
    assert_eq!(s["last_error"], Value::Null);
    assert_eq!(s["recovery_block"], Value::Null);
    assert!(!root.join("journal.json").exists());
}

#[test]
fn complete_job_save_failure_is_reported_and_survives_restart() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    FAIL_COMPLETE_SAVE.store(true, AtomicOrdering::SeqCst);
    ok(send(
        "load",
        json!({"source": fx("lite-bundle-v1.json").to_string_lossy(), "target": target.to_string_lossy()}),
    ));
    let s = wait_idle();
    assert!(!FAIL_COMPLETE_SAVE.load(AtomicOrdering::SeqCst));
    assert_eq!(
        s["last_error"]["code"], "state_write_failed",
        "{}",
        s["last_error"]
    );
    assert_eq!(s["last_error"]["retryable"], true);
    assert_eq!(s["job"]["phase"], "failed");
    assert_eq!(s["job"]["error"]["code"], "state_write_failed");
    assert_eq!(s["busy"], false);
    init(d.path());
    let after = snapshot();
    assert_eq!(
        after["last_error"]["code"], "state_write_failed",
        "failure must be persisted, not swallowed"
    );
    assert_eq!(after["job"]["phase"], "failed");
    assert_eq!(after["job"]["error"]["code"], "state_write_failed");
}

#[test]
fn corrupt_journal_persists_recovery_block_and_blocks_destructive_actions() {
    let _g = guard();
    let d = fresh_dir();
    let target = d.path().join("target.json");
    let l = load_ok(&fx("lite-bundle-v1.json"), &target);
    let _s = apply_ok(&l["plan"]);
    let applied = std::fs::read(&target).unwrap();
    let root = d.path().join("migration");
    let journal = root.join("journal.json");
    std::fs::write(&journal, b"{broken").unwrap();
    init(d.path());
    let s = snapshot();
    assert_eq!(s["recovery_block"], "txn_journal_corrupt", "{}", s);
    assert_eq!(s["last_error"]["code"], "txn_journal_corrupt");
    assert_eq!(s["busy"], false);
    for (action, payload) in [
        ("apply", json!({"digest": "x", "confirm": true})),
        ("undo", json!({})),
        ("restore_point", json!({"id": "missing"})),
        ("webdav_restore", json!({"name": "missing"})),
    ] {
        assert_eq!(
            err(send(action, payload)),
            "txn_recovery_blocked",
            "action {action}"
        );
        assert_eq!(snapshot()["busy"], false);
    }
    assert_eq!(std::fs::read(&target).unwrap(), applied);
    assert_eq!(std::fs::read(&journal).unwrap(), b"{broken");
    assert_eq!(snapshot()["recovery_block"], "txn_journal_corrupt");
}
