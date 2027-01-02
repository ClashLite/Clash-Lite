use super::source::Candidate;
use super::*;

fn serial() -> std::sync::MutexGuard<'static, ()> {
    crate::features::migration::test_lock::guard()
}

fn error_of<T>(result: Result<T, String>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(code) => code,
    }
}

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/migration")
        .join(rel)
}

#[test]
fn converts_verge_rev_flclash_lite_bundle_and_zip_directly_to_native_bundle() {
    let _serial = serial();
    let base = Files::default();
    for (rel, min_profiles) in [
        ("verge-rev", 2usize),
        ("flclash", 2),
        ("lite-bundle-v1.json", 1),
        ("generic/sample.yaml", 1),
        ("archives/bundle-in-zip.zip", 1),
    ] {
        let loaded =
            source::load(&fixture(rel)).unwrap_or_else(|e| panic!("load {rel} failed: {e}"));
        let bundle = loaded_to_bundle(&loaded, &base, true, true)
            .unwrap_or_else(|e| panic!("convert {rel} failed: {e}"));
        assert!(
            bundle.profiles.len() >= min_profiles,
            "{rel}: expected >= {min_profiles} profiles, got {}",
            bundle.profiles.len()
        );
        assert!(
            bundle.profiles.iter().filter(|p| p.active).count() <= 1,
            "{rel}: at most one active profile"
        );
        // Round-trip through native backup::from_slice validation.
        let encoded = serde_json::to_vec(&bundle).unwrap();
        let parsed = crate::backup::from_slice(&encoded).unwrap();
        assert_eq!(parsed.profiles.len(), bundle.profiles.len());
    }
}

#[test]
fn sanitizes_preferences_and_preserves_machine_vault_on_native_restore() {
    let _serial = serial();
    let mut current = Files::default();
    current.prefs.vault = Some([42; 16]);
    current.prefs.startup_proxy = true;
    let loaded = source::load(&fixture("lite-bundle-v1.json")).unwrap();
    let bundle = loaded_to_bundle(&loaded, &current, true, true).unwrap();
    let (prefs, dns) = bundle.settings(current.prefs);
    assert_eq!(prefs.vault, Some([42; 16]));
    assert!(prefs.startup_proxy);
    assert!(dns.validate().is_ok());
}

#[test]
fn rejects_traversal_and_corrupt_archives_before_bundle_creation() {
    let _serial = serial();
    for bad in [
        "archives/traversal.zip",
        "archives/bad-depth.zip",
        "archives/duplicate-entry.zip",
        "archives/truncated.zip",
        "corrupt-bundle.json",
    ] {
        assert!(
            source::load(&fixture(bad)).is_err(),
            "expected error for {bad}"
        );
    }
}

#[test]
fn native_init_scan_and_webdav_config_persist_roundtrip() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let env = crate::features::common::RequestEnvelope::new("t-scan", None, 1);
    let reply = handle(FeatureCommand::new(
        "migration",
        "scan",
        env,
        json!({"path": fixture("verge-rev").to_string_lossy()}),
    ));
    assert!(reply.ok);
    let bundle = build_native_bundle(&Files::default(), true, true).unwrap();
    assert!(bundle.profiles.len() >= 2);
    let env2 = crate::features::common::RequestEnvelope::new("t-dav", None, 2);
    let save = handle(FeatureCommand::new(
        "migration",
        "webdav_save",
        env2,
        json!({
            "endpoint": "https://example.invalid/dav",
            "username": "alice",
            "password": "secret-pass",
            "remote": "clash-lite",
            "keep": 5
        }),
    ));
    assert!(save.ok);
    // Re-initializing reloads encrypted WebDAV config without exposing password.
    init(dir.path());
    let snap = snapshot();
    assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/dav");
    assert_eq!(snap["webdav"]["has_password"], true);
    assert!(snap["webdav"].get("password").is_none());
}

#[test]
fn native_webdav_failed_save_keeps_state_and_forget_is_separate_from_remove() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let send = |seq: u64, action: &str, payload: Value| {
        handle(FeatureCommand::new(
            "migration",
            action,
            crate::features::common::RequestEnvelope::new("t-dav-flow", None, seq),
            payload,
        ))
    };
    // Validation failures neither persist credentials nor advance the saved
    // revision that clears the UI's password draft.
    let bad = send(
        1,
        "webdav_save",
        json!({
            "endpoint": "http://example.com/dav",
            "username": "alice",
            "password": "draft-secret",
            "remote": "clash-lite",
            "keep": 5
        }),
    );
    assert!(!bad.ok);
    let snap = snapshot();
    assert_eq!(snap["webdav_saved_rev"], 0);
    assert!(snap["webdav"].is_null());
    let shown = snap["error"].as_str().unwrap();
    assert!(!shown.starts_with("err.") && !shown.starts_with("diag."));

    let saved = send(
        2,
        "webdav_save",
        json!({
            "endpoint": "https://example.invalid/dav",
            "username": "alice",
            "password": "first-secret",
            "remote": "clash-lite",
            "keep": 5
        }),
    );
    assert!(saved.ok);
    let snap = snapshot();
    assert_eq!(snap["webdav_saved_rev"], 1);
    assert_eq!(snap["webdav"]["has_password"], true);
    assert_eq!(snap["webdav"]["username"], "alice");

    // Forgetting the password keeps the address, username and remote folder.
    assert!(send(3, "webdav_forget_password", json!({})).ok);
    let snap = snapshot();
    assert_eq!(snap["webdav_saved_rev"], 2);
    assert_eq!(snap["webdav"]["has_password"], false);
    assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/dav");
    assert_eq!(snap["webdav"]["username"], "alice");
    assert_eq!(snap["webdav"]["remote"], "clash-lite");
    assert!(snap["notice"].as_str().is_some_and(|s| !s.is_empty()));
    init(dir.path());
    assert_eq!(snapshot()["webdav"]["has_password"], false);

    // A blank password cannot be saved over an already-forgotten one.
    let blank = send(
        4,
        "webdav_save",
        json!({
            "endpoint": "https://example.invalid/dav",
            "username": "alice",
            "password": "",
            "remote": "clash-lite",
            "keep": 5
        }),
    );
    assert!(!blank.ok);
    assert_eq!(snapshot()["webdav_saved_rev"], 2);
    assert_eq!(snapshot()["webdav"]["has_password"], false);

    let replaced = send(
        5,
        "webdav_save",
        json!({
            "endpoint": "https://example.invalid/new",
            "username": "bob",
            "password": "second-secret",
            "remote": "backups",
            "keep": 7
        }),
    );
    assert!(replaced.ok);
    let snap = snapshot();
    assert_eq!(snap["webdav_saved_rev"], 3);
    assert_eq!(snap["webdav"]["has_password"], true);
    assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/new");

    // Removal must propagate a filesystem error and keep the live connection.
    let saved_path = dir.path().join("migration").join(WEBDAV_FILE);
    std::fs::remove_file(&saved_path).unwrap();
    std::fs::create_dir(&saved_path).unwrap();
    let failed_remove = send(6, "webdav_clear", json!({}));
    assert!(!failed_remove.ok);
    let snap = snapshot();
    assert_eq!(snap["webdav_saved_rev"], 3);
    assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/new");
    assert_eq!(snap["webdav"]["has_password"], true);
    assert!(!snap["error"].as_str().unwrap().starts_with("err."));

    std::fs::remove_dir(&saved_path).unwrap();
    assert!(send(7, "webdav_clear", json!({})).ok);
    let snap = snapshot();
    assert_eq!(snap["webdav_saved_rev"], 4);
    assert!(snap["webdav"].is_null());
    assert!(!saved_path.exists());
    init(dir.path());
    assert!(snapshot()["webdav"].is_null());
}

fn candidate(name: &str) -> Candidate {
    Candidate {
        stable: format!("synthetic-{name}"),
        origin: "synthetic".into(),
        name: name.into(),
        config: "mixed-port: 7890\nproxies: []\nrules: []\n".into(),
        active: true,
        ..Candidate::default()
    }
}

fn loaded_with(prefs: Option<Value>, dns: Option<Value>, candidates: Vec<Candidate>) -> Loaded {
    Loaded {
        candidates,
        prefs,
        dns,
        ..Loaded::default()
    }
}

#[test]
fn invalid_or_empty_bundle_fails_explicitly_without_silent_defaults() {
    let base = Files::default();
    let err = |loaded: &Loaded, prefs: bool, dns: bool| {
        convert_loaded(loaded, &base, prefs, dns, &NativeSelection::default())
            .err()
            .unwrap()
    };
    assert_eq!(err(&Loaded::default(), true, true), "nothing_selected");
    assert_eq!(
        err(&loaded_with(Some(json!({})), None, Vec::new()), true, true),
        "nothing_selected"
    );
    assert_eq!(
        err(
            &loaded_with(Some(json!("not-an-object")), None, Vec::new()),
            true,
            true
        ),
        "prefs_invalid"
    );
    assert_eq!(
        err(
            &loaded_with(Some(json!({"dark": "not-a-bool"})), None, Vec::new()),
            true,
            true
        ),
        "prefs_invalid"
    );
    // Included malformed sections must block even when other sections are valid.
    assert_eq!(
        err(
            &loaded_with(Some(json!("not-an-object")), None, vec![candidate("One")]),
            true,
            false
        ),
        "prefs_invalid"
    );
    let invalid_dns = json!({"nameserver": ["not an address !"]});
    assert_eq!(
        err(
            &loaded_with(None, Some(invalid_dns.clone()), vec![candidate("One")]),
            false,
            true
        ),
        "dns_invalid"
    );
    assert_eq!(
        err(
            &loaded_with(None, Some(json!({"garbage": 1})), vec![candidate("One")]),
            false,
            true
        ),
        "dns_invalid"
    );
    let mut invalid_candidate = candidate("Broken");
    invalid_candidate.invalid = Some("synthetic invalid config".into());
    assert_eq!(
        err(
            &loaded_with(None, None, vec![invalid_candidate]),
            false,
            false
        ),
        "config_invalid"
    );
    // A section the user did not select must not block or be applied.
    let untouched = convert_loaded(
        &loaded_with(
            Some(json!("not-an-object")),
            Some(invalid_dns),
            vec![candidate("One")],
        ),
        &base,
        false,
        false,
        &NativeSelection::default(),
    )
    .unwrap();
    assert_eq!(untouched.bundle.profiles.len(), 1);
    let same_prefs = serde_json::to_value(base.prefs.chosen()).unwrap();
    let same_dns = serde_json::to_value(base.dns.clone()).unwrap();
    assert_eq!(
        err(
            &loaded_with(Some(same_prefs), Some(same_dns), Vec::new()),
            true,
            true
        ),
        "no_changes"
    );
}

#[test]
fn native_preview_apply_restart_and_undo_require_fresh_explicit_actions() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let env = crate::features::common::RequestEnvelope::new("t-native-flow", None, 1);
    let scanned = handle(FeatureCommand::new(
        "migration",
        "scan",
        env,
        json!({"path": fixture("lite-bundle-v1.json").to_string_lossy()}),
    ));
    assert!(scanned.ok);
    let mut current = Files::default();
    current.prefs.dark = None;
    current.prefs.vault = Some([1; 16]);
    current.exe = PathBuf::from("/synthetic/clash-lite-core");

    // Applying without a preview token can never mutate or create a recovery point.
    assert_eq!(
        error_of(prepare_native_apply(&current, 0, true, true)),
        "preview_required"
    );
    assert!(snapshot()["undo"].is_null());
    let preview = preview_native(&current, true, true).unwrap();
    let token = preview["plan"]["token"].as_u64().unwrap();
    assert!(
        preview["plan"]["summary"]["profiles"]
            .as_u64()
            .is_some_and(|n| n >= 1)
    );
    assert_eq!(
        error_of(prepare_native_apply(&current, token + 99, true, true)),
        "preview_stale"
    );
    assert!(snapshot()["plan"].is_null());
    let preview = preview_native(&current, true, true).unwrap();
    let token = preview["plan"]["token"].as_u64().unwrap();
    assert_eq!(
        error_of(prepare_native_apply(&current, token, false, true)),
        "preview_stale"
    );
    let preview = preview_native(&current, true, true).unwrap();
    let token = preview["plan"]["token"].as_u64().unwrap();
    // A target change after preview invalidates the old token.
    let mut changed_before_apply = current.clone();
    changed_before_apply.prefs.dark = Some(true);
    assert_eq!(
        error_of(prepare_native_apply(
            &changed_before_apply,
            token,
            true,
            true
        )),
        "preview_stale"
    );
    let preview = preview_native(&current, true, true).unwrap();
    let token = preview["plan"]["token"].as_u64().unwrap();
    let bundle = prepare_native_apply(&current, token, true, true).unwrap();
    assert!(!bundle.profiles.is_empty());
    assert!(dir.path().join("migration").join(PENDING_FILE).is_file());
    assert_eq!(
        error_of(prepare_native_apply(&current, token, true, true)),
        "apply_in_progress"
    );

    // Simulate the service persisting the restored bundle, then commit.
    let mut after = current.clone();
    after.prefs.dark = Some(true);
    after.prefs.vault = Some([2; 16]);
    commit_native_apply(&after).unwrap();
    assert!(!dir.path().join("migration").join(PENDING_FILE).exists());
    assert!(dir.path().join("migration").join(UNDO_FILE).is_file());
    let committed = snapshot();
    assert_eq!(committed["undo"]["id"], token);
    assert_eq!(committed["undo"]["interrupted"], false);
    assert!(committed["source_path"].is_null());
    assert!(committed["plan"].is_null());

    // Restart preserves the undo point and undo still refuses a changed target.
    init(dir.path());
    let restarted = snapshot();
    assert_eq!(restarted["undo"]["id"], token);
    assert!(restarted["source_path"].is_null());
    assert_eq!(error_of(undo_native(&after, token + 1)), "stale_action");
    let mut edited = after.clone();
    edited.prefs.dark = Some(false);
    assert_eq!(error_of(undo_native(&edited, token)), "undo_stale");
    assert!(snapshot()["undo"].is_object());
    let restored = undo_native(&after, token).unwrap();
    assert_eq!(restored.prefs.dark, None);
    assert_eq!(restored.prefs.vault, Some([2; 16]));
    assert_eq!(restored.exe, current.exe);
    commit_undo().unwrap();
    assert!(snapshot()["undo"].is_null());
    assert!(!dir.path().join("migration").join(UNDO_FILE).exists());
    init(dir.path());
    assert!(snapshot()["undo"].is_null());
}

#[test]
fn native_scan_failure_clears_stale_source_and_pending_promotion_survives_restart() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("migration");
    let base = Files::default();
    // Even with an older undo checkpoint, a promoted pending point is newer
    // and must replace it instead of being ignored.
    save_recovery(
        &root,
        UNDO_FILE,
        &UndoRecord {
            id: 1,
            created: 1,
            before: base.clone(),
            after_fingerprint: Some("old".into()),
            summary: json!({}),
        },
    )
    .unwrap();
    save_recovery(
        &root,
        PENDING_FILE,
        &PendingRecovery {
            id: 7,
            created: 7,
            before: base.clone(),
            summary: json!({"profiles": 1}),
        },
    )
    .unwrap();
    init(dir.path());
    let snap = snapshot();
    assert_eq!(snap["undo"]["id"], 7);
    assert_eq!(snap["undo"]["interrupted"], true);
    assert!(!root.join(PENDING_FILE).exists());
    // An interrupted point has no known after-state; it is explicitly undoable.
    let restored = undo_native(&base, 7).unwrap();
    assert_eq!(restored.prefs.dark, base.prefs.dark);
    commit_undo().unwrap();

    let env = crate::features::common::RequestEnvelope::new("t-scan-fail", None, 1);
    let scan = |path: String, env: crate::features::common::RequestEnvelope| {
        handle(FeatureCommand::new(
            "migration",
            "scan",
            env,
            json!({"path": path}),
        ))
    };
    assert!(
        scan(
            fixture("lite-bundle-v1.json").to_string_lossy().into(),
            env.clone()
        )
        .ok
    );
    preview_native(&base, true, true).unwrap();
    assert!(snapshot()["plan"].is_object());
    let env2 = crate::features::common::RequestEnvelope::new("t-scan-fail", None, 2);
    let failed = scan(
        fixture("missing-source.json").to_string_lossy().into(),
        env2,
    );
    assert!(!failed.ok);
    let snap = snapshot();
    assert!(snap["source_path"].is_null());
    assert_eq!(snap["valid_count"], 0);
    assert!(snap["plan"].is_null());
    assert_eq!(preview_native(&base, true, true).unwrap_err(), "no_source");
    assert_eq!(
        error_of(build_native_bundle(&base, true, true)),
        "no_source"
    );
    assert!(!scan(String::new(), env).ok);
    assert!(snapshot()["source_path"].is_null());
}

#[test]
fn native_abort_removes_point_and_keeps_it_when_removal_fails() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let env = crate::features::common::RequestEnvelope::new("t-abort", None, 1);
    assert!(
        handle(FeatureCommand::new(
            "migration",
            "scan",
            env,
            json!({"path": fixture("lite-bundle-v1.json").to_string_lossy()}),
        ))
        .ok
    );
    let current = Files::default();
    let preview = preview_native(&current, true, true).unwrap();
    let token = preview["plan"]["token"].as_u64().unwrap();
    prepare_native_apply(&current, token, true, true).unwrap();
    let pending = dir.path().join("migration").join(PENDING_FILE);
    std::fs::remove_file(&pending).unwrap();
    std::fs::create_dir(&pending).unwrap();
    assert_eq!(abort_native_apply().unwrap_err(), "state_remove_failed");
    assert_eq!(
        error_of(prepare_native_apply(&current, token, true, true)),
        "apply_in_progress"
    );
    let shown = snapshot()["error"].as_str().unwrap().to_owned();
    assert!(!shown.starts_with("err.") && !shown.starts_with("diag."));
    std::fs::remove_dir(&pending).unwrap();
    abort_native_apply().unwrap();
    assert!(!pending.exists());
    // Aborting leaves the valid preview usable for an explicit retry.
    prepare_native_apply(&current, token, true, true).unwrap();
    abort_native_apply().unwrap();
}

#[test]
fn native_stale_pending_from_committed_apply_never_replaces_newer_undo() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("migration");
    let current = Files::default();
    let mut stale_before = current.clone();
    stale_before.prefs.dark = Some(true);
    save_recovery(
        &root,
        UNDO_FILE,
        &UndoRecord {
            id: 1,
            created: 10,
            before: current.clone(),
            after_fingerprint: Some(files_fingerprint(&current)),
            summary: json!({}),
        },
    )
    .unwrap();
    // Simulates a crash after the undo record was saved but before the
    // matching pending file could be removed.
    save_recovery(
        &root,
        PENDING_FILE,
        &PendingRecovery {
            id: 1,
            created: 10,
            before: stale_before,
            summary: json!({"profiles": 9}),
        },
    )
    .unwrap();
    init(dir.path());
    let snap = snapshot();
    assert_eq!(snap["undo"]["id"], 1);
    assert_eq!(snap["undo"]["interrupted"], false);
    assert_eq!(snap["undo"]["summary"], json!({}));
    let restored = undo_native(&current, 1).unwrap();
    assert_eq!(restored.prefs.dark, None);
    commit_undo().unwrap();

    let env = crate::features::common::RequestEnvelope::new("t-token", None, 1);
    assert!(
        handle(FeatureCommand::new(
            "migration",
            "scan",
            env,
            json!({"path": fixture("lite-bundle-v1.json").to_string_lossy()}),
        ))
        .ok
    );
    // Token identities must not repeat after loading persisted checkpoints.
    let next = preview_native(&current, true, true).unwrap();
    assert_eq!(next["plan"]["token"], 2);
}

#[test]
fn every_native_and_webdav_with_errors_and_notices_is_localized() {
    for raw in [
        include_str!("../../../../locales/features/migration/zh-CN.json"),
        include_str!("../../../../locales/features/migration/en.json"),
    ] {
        let catalog: Value = serde_json::from_str(raw).unwrap();
        let obj = catalog.as_object().unwrap();
        for (key, value) in obj {
            assert!(
                value.as_str().is_some_and(|s| !s.trim().is_empty()),
                "{key}"
            );
            if let Some(code) = key.strip_prefix("err.") {
                let translated = obj
                    .get(&format!("diag.{code}"))
                    .or_else(|| obj.get(key))
                    .and_then(Value::as_str);
                assert!(
                    translated.is_some_and(|s| !s.is_empty()),
                    "missing diag.{code}"
                );
            }
        }
        for code in [
            "busy",
            "not_initialized",
            "no_source",
            "nothing_selected",
            "no_changes",
            "prefs_invalid",
            "dns_invalid",
            "preview_required",
            "preview_stale",
            "apply_in_progress",
            "no_pending_apply",
            "bundle_duplicate_name",
            "disk_full",
            "recovery_write_failed",
            "state_remove_failed",
            "state_write_failed",
            "undo_unavailable",
            "undo_stale",
            "stale_action",
            "webdav_not_configured",
            "webdav_password_required",
            "webdav_invalid_name",
            "flclash_unsupported",
            "multiple_active",
        ] {
            assert!(obj.contains_key(&format!("diag.{code}")), "diag.{code}");
        }
        for notice in [
            "plan_ready",
            "plan_cleared",
            "apply_done",
            "undo_done",
            "undo_discarded",
            "webdav_uploaded",
            "webdav_saved",
            "webdav_password_forgotten",
            "webdav_removed",
            "webdav_listed",
        ] {
            assert!(
                obj.contains_key(&format!("notice.{notice}")),
                "notice.{notice}"
            );
        }
    }
}

fn ui_request(seq: u64, action: &str, payload: Value) -> FeatureCommand {
    FeatureCommand::new(
        "migration",
        action,
        crate::features::common::RequestEnvelope::new(format!("t-ui-{seq}"), None, seq),
        payload,
    )
}

#[test]
fn ui_native_requests_use_the_live_file_handle_and_undo_commits_after_restore() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let scan = handle(ui_request(
        1,
        "scan",
        json!({"path": fixture("flclash").to_string_lossy()}),
    ));
    assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
    assert_eq!(snapshot()["valid_count"], 2);

    // The plain handle has no Files: the UI's preview must be served by the
    // live-file entry instead of an internal function call.
    let no_ctx = handle(ui_request(
        2,
        "preview_native",
        json!({"include_prefs": true, "include_dns": true}),
    ));
    assert!(!no_ctx.ok);
    assert_eq!(no_ctx.diagnostics[0].code, "file_context_required");

    let mut current = Files::default();
    current.prefs.dark = None;
    current.prefs.vault = Some([1; 16]);
    current.exe = PathBuf::from("/synthetic/clash-lite-core");

    let preview = handle_with_files(
        ui_request(
            3,
            "preview_native",
            json!({"include_prefs": true, "include_dns": true}),
        ),
        &current,
    );
    assert!(preview.ok, "preview failed: {:?}", preview.diagnostics);
    assert_eq!(preview.envelope.request_id, "t-ui-3");
    assert_eq!(preview.data["plan"]["summary"]["profiles"], 2);
    let token = preview.data["plan"]["token"].as_u64().unwrap();
    assert_eq!(snapshot()["plan"]["token"], token);

    // Applying without the preview token, or with flags that differ from the
    // preview, is rejected and clears the plan so the UI must preview again.
    let no_token = handle_with_files(
        ui_request(
            4,
            "apply_native",
            json!({
                "token": 0,
                "confirm": true,
                "include_prefs": true,
                "include_dns": true
            }),
        ),
        &current,
    );
    assert!(!no_token.ok);
    assert_eq!(no_token.diagnostics[0].code, "preview_stale");
    assert!(snapshot()["plan"].is_null());
    assert!(snapshot()["undo"].is_null());

    let preview = handle_with_files(
        ui_request(
            5,
            "preview_native",
            json!({"include_prefs": true, "include_dns": true}),
        ),
        &current,
    );
    let token = preview.data["plan"]["token"].as_u64().unwrap();
    let mismatch = handle_with_files(
        ui_request(
            6,
            "apply_native",
            json!({
                "token": token,
                "confirm": true,
                "include_prefs": false,
                "include_dns": true
            }),
        ),
        &current,
    );
    assert!(!mismatch.ok);
    assert_eq!(mismatch.diagnostics[0].code, "preview_stale");

    let preview = handle_with_files(
        ui_request(
            7,
            "preview_native",
            json!({"include_prefs": true, "include_dns": true}),
        ),
        &current,
    );
    let token = preview.data["plan"]["token"].as_u64().unwrap();
    let apply = handle_with_files(
        ui_request(
            8,
            "apply_native",
            json!({
                "token": token,
                "confirm": true,
                "include_prefs": true,
                "include_dns": true
            }),
        ),
        &current,
    );
    assert!(apply.ok, "apply failed: {:?}", apply.diagnostics);
    assert!(dir.path().join("migration").join(PENDING_FILE).is_file());

    // The service restores the bundle, persists the resulting Files, then
    // commits. The recovery point survives a restart.
    let mut after = current.clone();
    after.prefs.dark = Some(true);
    after.prefs.vault = Some([2; 16]);
    commit_native_apply(&after).unwrap();
    init(dir.path());
    assert_eq!(snapshot()["undo"]["id"], token);

    let wrong = handle_with_files(
        ui_request(9, "undo_native", json!({"id": token + 1})),
        &after,
    );
    assert!(!wrong.ok);
    assert_eq!(wrong.diagnostics[0].code, "stale_action");
    assert!(snapshot()["undo"].is_object());

    // The exact undo snapshot is what the service persists; the reply only
    // mirrors the view. Committing clears the recovery point.
    let undo = ui_request(10, "undo_native", json!({"id": token}));
    let restored = undo_command(&after, &undo).unwrap();
    assert_eq!(restored.prefs.dark, None);
    assert_eq!(restored.prefs.vault, Some([2; 16]));
    assert_eq!(restored.exe, current.exe);
    let undo_reply = handle_with_files(ui_request(11, "undo_native", json!({"id": token})), &after);
    assert!(undo_reply.ok, "undo failed: {:?}", undo_reply.diagnostics);
    commit_undo().unwrap();
    assert!(snapshot()["undo"].is_null());
    init(dir.path());
    assert!(snapshot()["undo"].is_null());
}

#[test]
fn multiple_enabled_source_profiles_are_refused_before_preview() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let mut bundle: Value =
        serde_json::from_slice(&std::fs::read(fixture("lite-bundle-v1.json")).unwrap()).unwrap();
    bundle["profiles"][0]["active"] = json!(true);
    bundle["profiles"][1]["active"] = json!(true);
    let src = dir.path().join("two-active.json");
    std::fs::write(&src, serde_json::to_vec(&bundle).unwrap()).unwrap();
    let scan = handle(ui_request(
        1,
        "scan",
        json!({"path": src.to_string_lossy()}),
    ));
    assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
    assert_eq!(snapshot()["valid_count"], 2);
    let preview = handle_with_files(
        ui_request(
            2,
            "preview_native",
            json!({"include_prefs": true, "include_dns": true}),
        ),
        &Files::default(),
    );
    assert!(!preview.ok);
    assert_eq!(preview.diagnostics[0].code, "multiple_active");
    let snap = snapshot();
    assert!(snap["plan"].is_null());
    let err = snap["error"].as_str().unwrap();
    assert_eq!(err, diag_text("multiple_active"));
    assert_ne!(err, "diag.multiple_active");
}

#[test]
fn multiple_active_source_can_be_resolved_by_choosing_active_or_skipping() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let mut bundle: Value =
        serde_json::from_slice(&std::fs::read(fixture("lite-bundle-v1.json")).unwrap()).unwrap();
    bundle["profiles"][0]["active"] = json!(true);
    bundle["profiles"][1]["active"] = json!(true);
    let src = dir.path().join("two-active.json");
    std::fs::write(&src, serde_json::to_vec(&bundle).unwrap()).unwrap();
    let scan = handle(ui_request(
        1,
        "scan",
        json!({"path": src.to_string_lossy()}),
    ));
    assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
    let profiles = snapshot()["profiles"].as_array().unwrap().clone();
    assert_eq!(profiles.len(), 2);
    let first_stable = profiles[0]["stable"].as_str().unwrap().to_owned();
    let second_stable = profiles[1]["stable"].as_str().unwrap().to_owned();

    // Explicit choice of active candidate resolves the conflict.
    let preview = handle_with_files(
        ui_request(
            2,
            "preview_native",
            json!({
                "include_prefs": true,
                "include_dns": true,
                "selected_candidates": [first_stable.clone(), second_stable.clone()],
                "active_candidate": second_stable.clone(),
            }),
        ),
        &Files::default(),
    );
    assert!(
        preview.ok,
        "resolved preview failed: {:?}",
        preview.diagnostics
    );
    let token = snapshot()["plan"]["token"].as_u64().unwrap();
    let restored = apply_command(
        &Files::default(),
        &ui_request(
            3,
            "apply_native",
            json!({
                "token": token,
                "confirm": true,
                "include_prefs": true,
                "include_dns": true,
                "selected_candidates": [first_stable.clone(), second_stable.clone()],
                "active_candidate": second_stable.clone(),
            }),
        ),
    )
    .expect("resolved apply succeeds");
    assert_eq!(restored.profiles.len(), 2);
    assert_eq!(restored.profiles.iter().filter(|p| p.active).count(), 1);
    assert!(restored.profiles[1].active);
    abort_native_apply().unwrap();

    // Skipping one candidate leaves only the chosen profile.
    let preview_skip = handle_with_files(
        ui_request(
            4,
            "preview_native",
            json!({
                "include_prefs": false,
                "include_dns": false,
                "selected_candidates": [first_stable.clone()],
            }),
        ),
        &Files::default(),
    );
    assert!(
        preview_skip.ok,
        "skip preview failed: {:?}",
        preview_skip.diagnostics
    );
    assert_eq!(snapshot()["plan"]["summary"]["profiles"], 1);
    assert_eq!(snapshot()["plan"]["summary"]["skipped_by_user"], 1);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn newer_flclash_sqlite_source_imports_profiles_metadata_and_prefs() {
    use super::super::sqlite::{SqlValue, test_builder::build_db};

    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let src = dir.path().join("flclash-sqlite-real");
    std::fs::create_dir_all(src.join("profiles")).unwrap();
    std::fs::create_dir_all(src.join("scripts")).unwrap();
    std::fs::write(
        src.join("config.json"),
        br#"{"version":1,"currentProfileId":20,"theme":"dark"}"#,
    )
    .unwrap();
    let db = build_db(&[
        (
            "profiles",
            r#"CREATE TABLE "profiles" ("id" INTEGER NOT NULL, "type" TEXT NOT NULL, "label" TEXT NOT NULL, "url" TEXT NOT NULL, "auto_update_duration_millis" INTEGER NOT NULL, "auto_update" INTEGER NOT NULL, "order" INTEGER NULL, PRIMARY KEY ("id"))"#,
            vec![
                (
                    10,
                    vec![
                        SqlValue::Null,
                        SqlValue::Text("url".into()),
                        SqlValue::Text("Backup Sub".into()),
                        SqlValue::Text("https://example.test/sub.yaml".into()),
                        SqlValue::Int(3_600_000),
                        SqlValue::Int(1),
                        SqlValue::Int(2),
                    ],
                ),
                (
                    20,
                    vec![
                        SqlValue::Null,
                        SqlValue::Text("file".into()),
                        SqlValue::Text("Primary Local".into()),
                        SqlValue::Text("".into()),
                        SqlValue::Int(1_800_000),
                        SqlValue::Int(0),
                        SqlValue::Int(1),
                    ],
                ),
            ],
        ),
        (
            "scripts",
            r#"CREATE TABLE "scripts" ("id" INTEGER NOT NULL, "label" TEXT NOT NULL, "url" TEXT NULL, "order" INTEGER NULL, PRIMARY KEY ("id"))"#,
            vec![(
                7,
                vec![
                    SqlValue::Null,
                    SqlValue::Text("Custom JS".into()),
                    SqlValue::Null,
                    SqlValue::Int(0),
                ],
            )],
        ),
    ]);
    std::fs::write(src.join("database.sqlite"), &db).unwrap();
    std::fs::write(
        src.join("profiles").join("10.yaml"),
        b"proxies: []\nrules:\n  - MATCH,DIRECT\n",
    )
    .unwrap();
    std::fs::write(
        src.join("profiles").join("20.yaml"),
        b"proxies: []\nrules:\n  - MATCH,REJECT\n",
    )
    .unwrap();
    std::fs::write(
        src.join("scripts").join("7.js"),
        b"function main(c) { return c; }\n",
    )
    .unwrap();

    let loaded = source::load(&src).expect("valid FlClash sqlite loads");
    assert_eq!(loaded.head.format, "flclash");
    assert_eq!(loaded.head.version, "database.sqlite/v1");
    assert_eq!(loaded.candidates.len(), 2);
    // Ordered by `order` ASC (1 before 2).
    assert_eq!(loaded.candidates[0].name, "Primary Local");
    assert!(loaded.candidates[0].active);
    assert_eq!(loaded.candidates[0].interval, None);
    assert_eq!(loaded.candidates[1].name, "Backup Sub");
    assert!(!loaded.candidates[1].active);
    assert_eq!(
        loaded.candidates[1].link.as_deref(),
        Some("https://example.test/sub.yaml")
    );
    assert_eq!(loaded.candidates[1].interval, Some(60));
    assert_eq!(loaded.enhancements.len(), 1);
    assert_eq!(loaded.enhancements[0].name, "Custom JS");

    let scan = handle(ui_request(
        1,
        "scan",
        json!({"path": src.to_string_lossy()}),
    ));
    assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
    assert_eq!(snapshot()["valid_count"], 2);
    let preview = handle_with_files(
        ui_request(
            2,
            "preview_native",
            json!({"include_prefs": true, "include_dns": true}),
        ),
        &Files::default(),
    );
    assert!(preview.ok, "preview failed: {:?}", preview.diagnostics);
    assert_eq!(snapshot()["plan"]["summary"]["profiles"], 2);
    assert_eq!(snapshot()["plan"]["summary"]["active_profiles"], 1);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn corrupted_flclash_sqlite_source_is_refused_with_a_localized_error() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let src = dir.path().join("flclash-sqlite");
    std::fs::create_dir_all(src.join("profiles")).unwrap();
    std::fs::write(src.join("config.json"), b"{\"theme\":\"dark\"}").unwrap();
    std::fs::write(src.join("database.sqlite"), b"SQLite format 3\0synthetic").unwrap();
    std::fs::write(
        src.join("profiles").join("42.yaml"),
        b"proxies: []\nrules:\n  - MATCH,DIRECT\n",
    )
    .unwrap();
    assert_eq!(source::load(&src).err().unwrap(), "flclash_db_invalid");
    let scan = handle(ui_request(
        1,
        "scan",
        json!({"path": src.to_string_lossy()}),
    ));
    assert!(!scan.ok);
    assert_eq!(scan.diagnostics[0].code, "flclash_db_invalid");
    let snap = snapshot();
    let err = snap["error"].as_str().unwrap();
    assert_eq!(err, diag_text("flclash_db_invalid"));
    assert_ne!(err, "diag.flclash_db_invalid");
    assert!(err.contains("FlClash"), "error should name FlClash: {err}");
    assert!(snap["source"].is_null());
}

#[test]
fn picked_migration_preserves_document_identity_and_only_consumes_its_own_copy() {
    let dir = tempfile::tempdir().unwrap();
    let files = dir.path().join("files");
    let cache = dir.path().join("cache/picked");
    std::fs::create_dir_all(&cache).unwrap();
    for rel in [
        "generic/sample.yaml",
        "lite-bundle-v1.json",
        "archives/bundle-in-zip.zip",
    ] {
        let original = fixture(rel);
        let expected = source::load(&original).unwrap();
        for stamp in [1798437756066_u64, 1798437756070] {
            let staged = cache.join(format!(
                "{stamp}-{}",
                original.file_name().unwrap().to_str().unwrap()
            ));
            std::fs::copy(&original, &staged).unwrap();
            let loaded = load_picked(&staged, Some(&files)).unwrap();
            assert!(!staged.exists());
            assert_eq!(loaded.head.fingerprint, expected.head.fingerprint);
            assert_eq!(loaded.head.label, expected.head.label);
            assert!(
                !loaded_to_bundle(&loaded, &Files::default(), true, true)
                    .unwrap()
                    .profiles
                    .is_empty()
            );
        }
    }
    let bad = cache.join("1798437756066-broken.zip");
    std::fs::copy(fixture("archives/truncated.zip"), &bad).unwrap();
    assert!(load_picked(&bad, Some(&dir.path().join("other/files"))).is_err());
    assert!(bad.exists());
    assert!(load_picked(&bad, Some(&files)).is_err());
    assert!(!bad.exists());
}
