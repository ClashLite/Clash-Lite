use super::super::engine_tests;
use super::*;
use std::sync::Arc;

fn yaml(name: &str) -> String {
    format!("port: 7897\n# synthetic fixture {name}\n")
}

fn has_warning(diagnostics: &[Diagnostic], code: &str) -> bool {
    diagnostics
        .iter()
        .any(|d| d.code == code && matches!(d.severity, Severity::Warning | Severity::Info))
}

fn write_yaml(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, body).unwrap();
    p
}

#[derive(Default)]
struct FakeState {
    records: Vec<Value>,
    calls: Vec<String>,
    fail_import_once: bool,
    lose_after_import_once: bool,
    migration: FakeMigrationState,
}

#[derive(Default)]
struct FakeMigrationState {
    target: Option<PathBuf>,
    items: Vec<Value>,
    source_fp: String,
    revision: u64,
    applied: bool,
}

impl FakeMigrationState {
    fn digest(&self) -> String {
        let selected: Vec<&str> = self.selected_names();
        sha256_hex(format!("{}|{}", self.source_fp, selected.join(",")).as_bytes())
    }

    fn selected_names(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter(|i| i["kind"] == "profile" && i["selected"] == true)
            .filter_map(|i| i["name"].as_str())
            .collect()
    }

    fn ready(&self) -> bool {
        self.items
            .iter()
            .any(|i| i["kind"] == "profile" && i["selected"] == true && i["state"] != "blocked")
            && !self
                .items
                .iter()
                .any(|i| i["selected"] == true && i["state"] == "blocked")
    }

    fn snapshot(&self) -> Value {
        let selected: Vec<String> = self
            .items
            .iter()
            .filter(|i| i["selected"] == true)
            .filter_map(|i| i["id"].as_str().map(str::to_string))
            .collect();
        let digest = self.digest();
        json!({
            "v": 1,
            "revision": self.revision,
            "busy": false,
            "recovery_block": null,
            "target_path": self.target.as_ref().map(|p| p.to_string_lossy().to_string()),
            "source_path": null,
            "last_error": null,
            "job": null,
            "plan": {
                "digest": digest,
                "source_fp": self.source_fp,
                "items": self.items,
                "ready": self.ready(),
                "warnings": [],
            },
            "selected": selected,
            "applied": self.applied,
        })
    }
}

#[derive(Clone)]
struct FakeBackend {
    state: Arc<Mutex<FakeState>>,
}

impl FakeBackend {
    fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState::default())),
        }
    }
    fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }
}

impl Backend for FakeBackend {
    fn compat(&mut self, c: FeatureCommand) -> FeatureReply {
        let mut st = self.state.lock().unwrap();
        st.calls.push(format!("compat:{}", c.action));
        match c.action.as_str() {
            "status" => FeatureReply::ok(
                c.envelope,
                "compat",
                json!({ "initialized": true, "revision": 3, "profile_id": null, "state_error": null }),
            ),
            "parse" | "finalize" => {
                let raw = c.payload.get("yaml").and_then(Value::as_str).unwrap_or("");
                if raw.contains("BAD") {
                    let mut e = c.envelope;
                    e.phase = FeaturePhase::Failed;
                    return FeatureReply {
                        module: "compat".into(),
                        envelope: e,
                        ok: false,
                        digest: None,
                        diagnostics: vec![Diagnostic::new(
                            "yaml_invalid",
                            "port",
                            Severity::Error,
                            "bad yaml",
                        )],
                        data: json!({}),
                    };
                }
                if c.action == "finalize" && c.envelope.base_revision != 3 {
                    return FeatureReply::error(
                        c.envelope,
                        "compat",
                        "compat_stale_candidate",
                        "stale",
                    );
                }
                FeatureReply::ok(
                    c.envelope,
                    "compat",
                    json!({ "stage": "screen", "blocked": false, "needs_confirmation": [], "applied": false }),
                )
            }
            _ => FeatureReply::error(c.envelope, "compat", "unexpected", "unexpected action"),
        }
    }
    fn profiles(&mut self, c: FeatureCommand) -> FeatureReply {
        let mut st = self.state.lock().unwrap();
        st.calls.push(format!("profiles:{}", c.action));
        match c.action.as_str() {
            "snapshot" => FeatureReply::ok(
                c.envelope,
                "profiles",
                json!({ "initialized": true, "records": st.records.clone(), "active": Value::Null }),
            ),
            "import" => {
                if st.fail_import_once {
                    st.fail_import_once = false;
                    return FeatureReply::error(c.envelope, "profiles", "persist.failed", "failed");
                }
                let name = c.payload.get("name").and_then(Value::as_str).unwrap();
                let id = format!("p{}", st.records.len() + 1);
                let digest = sha256_hex(
                    c.payload
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap()
                        .as_bytes(),
                );
                st.records
                    .push(json!({ "id": id, "name": name, "digest": digest, "is_active": false }));
                if st.lose_after_import_once {
                    st.lose_after_import_once = false;
                    // Simulate the process dying before the journal records the imported id.
                    return FeatureReply::ok(
                        c.envelope,
                        "profiles",
                        json!({ "id": id, "digest": digest, "revision": 1 }),
                    );
                }
                FeatureReply::ok(
                    c.envelope,
                    "profiles",
                    json!({ "id": id, "digest": digest, "revision": 1 }),
                )
            }
            "delete" => {
                let id = c.payload.get("id").and_then(Value::as_str).unwrap();
                let Some(pos) = st.records.iter().position(|r| r["id"] == id) else {
                    return FeatureReply::error(
                        c.envelope,
                        "profiles",
                        "record.not_found",
                        "missing",
                    );
                };
                if st.records[pos]["is_active"] == true {
                    return FeatureReply::error(c.envelope, "profiles", "record.active", "active");
                }
                st.records.remove(pos);
                FeatureReply::ok(c.envelope, "profiles", json!({ "id": id }))
            }
            _ => FeatureReply::error(c.envelope, "profiles", "unexpected", "unexpected action"),
        }
    }
    fn migration(&mut self, c: FeatureCommand) -> FeatureReply {
        let mut st = self.state.lock().unwrap();
        st.calls.push(format!("migration:{}", c.action));
        match c.action.as_str() {
            "status" => FeatureReply::ok(c.envelope, "migration", st.migration.snapshot()),
            "load" => {
                if c.envelope.base_revision != st.migration.revision {
                    return FeatureReply::error(c.envelope, "migration", "stale_revision", "stale");
                }
                let source = c
                    .payload
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let target = c
                    .payload
                    .get("target")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                let Ok(raw) = fs::read_to_string(source) else {
                    return FeatureReply::error(
                        c.envelope,
                        "migration",
                        "source_unreadable",
                        "source",
                    );
                };
                let mut items = Vec::new();
                for (index, line) in raw
                    .lines()
                    .filter_map(|l| l.strip_prefix("name="))
                    .enumerate()
                {
                    let (name, blocked) = line
                        .split_once("?blocked")
                        .map_or((line, false), |(n, _)| (n, true));
                    items.push(json!({
                        "id": format!("it-p{}", index + 1), "kind": "profile", "name": name,
                        "state": if blocked { "blocked" } else { "new" }, "selected": !blocked,
                        "requires_decision": false,
                    }));
                }
                items.push(json!({
                    "id": "it-prefs", "kind": "prefs", "name": "Preferences",
                    "state": "ready", "selected": true, "requires_decision": false,
                }));
                st.migration = FakeMigrationState {
                    target,
                    items,
                    source_fp: sha256_hex(raw.as_bytes()),
                    revision: st.migration.revision + 1,
                    applied: false,
                };
                FeatureReply::ok(c.envelope, "migration", st.migration.snapshot())
            }
            "select" => {
                if c.envelope.base_revision != st.migration.revision {
                    return FeatureReply::error(c.envelope, "migration", "stale_revision", "stale");
                }
                let ids = c
                    .payload
                    .get("ids")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let selected = c
                    .payload
                    .get("selected")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                for id in &ids {
                    let Some(index) = st.migration.items.iter().position(|i| i["id"] == *id) else {
                        return FeatureReply::error(
                            c.envelope,
                            "migration",
                            "item_not_found",
                            "missing",
                        );
                    };
                    if selected
                        && (st.migration.items[index]["kind"] != "profile"
                            || st.migration.items[index]["state"] == "blocked")
                    {
                        return FeatureReply::error(
                            c.envelope,
                            "migration",
                            "item_not_selectable",
                            "blocked",
                        );
                    }
                    st.migration.items[index]["selected"] = Value::Bool(selected);
                }
                st.migration.revision += 1;
                FeatureReply::ok(c.envelope, "migration", st.migration.snapshot())
            }
            "apply" => {
                let digest = st.migration.digest();
                if c.envelope.base_revision != st.migration.revision {
                    return FeatureReply::error(c.envelope, "migration", "stale_revision", "stale");
                }
                if c.payload.get("digest").and_then(Value::as_str) != Some(digest.as_str())
                    || !st.migration.ready()
                {
                    return FeatureReply::error(c.envelope, "migration", "stale_plan", "stale");
                }
                let profiles: Vec<Value> = st
                    .migration
                    .items
                    .iter()
                    .filter(|i| i["kind"] == "profile" && i["selected"] == true)
                    .map(|i| json!({
                        "name": i["name"],
                        "config": format!("port: 7897\n# migrated {}\n", i["name"].as_str().unwrap_or("profile")),
                    }))
                    .collect();
                let Some(target) = st.migration.target.as_ref() else {
                    return FeatureReply::error(
                        c.envelope,
                        "migration",
                        "target_missing",
                        "missing",
                    );
                };
                if fs::write(
                    target,
                    serde_json::to_vec(&json!({ "profiles": profiles })).unwrap(),
                )
                .is_err()
                {
                    return FeatureReply::error(c.envelope, "migration", "persist.failed", "write");
                }
                st.migration.applied = true;
                st.migration.revision += 1;
                FeatureReply::ok(c.envelope, "migration", st.migration.snapshot())
            }
            _ => FeatureReply::error(c.envelope, "migration", "unexpected", "unexpected action"),
        }
    }
}

#[test]
fn production_host_imports_an_inactive_profile_and_undoes_it() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = write_yaml(dir.path(), "synthetic.yaml", &yaml("e2e"));
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let request = SourceRequest {
        source: SourceKind::GenericYaml,
        input: Some(source.to_string_lossy().to_string()),
    };
    let candidate = host.preview(&request).unwrap();
    assert!(candidate.snapshot_only);
    assert!(!candidate.takeover_available);
    assert!(candidate.choices[0].default_selected);
    let selected = vec!["subscription".to_string()];
    let mut progress = Vec::new();
    let report = host
        .validate(&candidate, &selected, &mut |p| progress.push(p))
        .unwrap();
    assert!(report.passed);
    assert_eq!(report.loopback, LoopbackStatus::NotChecked);
    assert_eq!(progress.len(), 2);
    let committed = host.commit("tx-1", &candidate, &selected).unwrap();
    assert_eq!(committed.imported, 1);
    assert!(!committed.loopback_validated);
    assert!(!committed.takeover_available);
    assert!(committed.undo_available);
    assert_eq!(backend.state.lock().unwrap().records.len(), 1);
    assert_eq!(backend.state.lock().unwrap().records[0]["is_active"], false);
    let again = host.retry("tx-1").unwrap();
    assert_eq!(again.imported, 1);
    assert_eq!(
        backend.state.lock().unwrap().records.len(),
        1,
        "retry must not duplicate the profile"
    );
    let undone = host.undo("tx-1").unwrap();
    assert_eq!(undone.undone, 1);
    assert!(backend.state.lock().unwrap().records.is_empty());
    let calls = backend.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("confirm") || c.contains("activate") || c.contains("select"))
    );
    assert!(calls.contains(&"compat:parse".to_string()));
    assert!(
        !calls.iter().any(|c| c.ends_with("finalize")),
        "preflight must not persist compat options or leave pending"
    );
    assert!(calls.contains(&"profiles:delete".to_string()));
    assert!(
        !dir.path()
            .join(".onboarding-host")
            .read_dir()
            .unwrap()
            .any(|e| e.unwrap().path().extension().is_some_and(|x| x == "yaml"))
    );
}

#[test]
fn production_host_rejects_blocked_yaml_and_bad_file_without_leaking_paths() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend));
    let blocked = write_yaml(dir.path(), "blocked.yaml", "port: 7897\nBAD\n");
    let candidate = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(blocked.to_string_lossy().to_string()),
        })
        .unwrap();
    assert!(!candidate.choices[0].default_selected);
    assert!(has_blocking(&candidate.diagnostics));
    let missing = dir.path().join("does-not-exist-secret-token.yaml");
    let err = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(missing.to_string_lossy().to_string()),
        })
        .unwrap_err();
    assert_eq!(err.code, "host_file_not_found");
    assert!(!err.code.contains("secret-token"));
    let dir_err = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(dir.path().to_string_lossy().to_string()),
        })
        .unwrap_err();
    assert_eq!(dir_err.code, "host_file_not_file");
    let too_big = write_yaml(
        dir.path(),
        "big.yaml",
        &"x".repeat((MAX_SOURCE_BYTES + 1) as usize),
    );
    assert_eq!(
        host.preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(too_big.to_string_lossy().to_string())
        })
        .unwrap_err()
        .code,
        "host_file_too_large"
    );
    let bad_utf8 = dir.path().join("binary.yaml");
    fs::write(&bad_utf8, [0xff, 0xfe]).unwrap();
    assert_eq!(
        host.preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(bad_utf8.to_string_lossy().to_string())
        })
        .unwrap_err()
        .code,
        "host_file_not_utf8"
    );
    assert_eq!(
        host.preview(&SourceRequest {
            source: SourceKind::Url,
            input: Some("https://example.invalid".into())
        })
        .unwrap_err()
        .code,
        "host_source_unavailable"
    );
}

#[test]
fn production_host_retries_import_failure_and_resumes_after_journal_loss() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = write_yaml(dir.path(), "failure.yaml", &yaml("failure"));
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let candidate = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(source.to_string_lossy().to_string()),
        })
        .unwrap();
    let selected = vec!["subscription".to_string()];
    backend.state.lock().unwrap().fail_import_once = true;
    assert_eq!(
        host.commit("tx-retry", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_profile_import_failed"
    );
    let ok = host.retry("tx-retry").unwrap();
    assert_eq!(ok.imported, 1);
    assert_eq!(backend.state.lock().unwrap().records.len(), 1);
    // Adopt a profile written before the journal could store its id.
    let source2 = write_yaml(dir.path(), "crash.yaml", &yaml("crash"));
    let candidate2 = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(source2.to_string_lossy().to_string()),
        })
        .unwrap();
    backend.state.lock().unwrap().lose_after_import_once = true;
    host.commit("tx-crash", &candidate2, &selected).unwrap();
    // Roll the journal back to prepared to emulate process death right after the import response.
    let mut journal = load_journal(&host, "tx-crash").unwrap().unwrap();
    journal.state = JournalState::Prepared;
    journal.profile_id = None;
    journal.imported_digest = None;
    save_journal(&host, &journal).unwrap();
    let resumed = host.resume("tx-crash").unwrap();
    assert_eq!(resumed.imported, 1);
    assert_eq!(
        backend.state.lock().unwrap().records.len(),
        2,
        "resume must adopt, not import again"
    );
    assert_eq!(
        host.retry("tx-missing").unwrap_err().code,
        "host_transaction_lost"
    );
}

#[test]
fn production_host_refuses_to_undo_active_profile_and_survives_restart() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = write_yaml(dir.path(), "active.yaml", &yaml("active"));
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let candidate = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(source.to_string_lossy().to_string()),
        })
        .unwrap();
    let selected = vec!["subscription".to_string()];
    host.commit("tx-active", &candidate, &selected).unwrap();
    backend.state.lock().unwrap().records[0]["is_active"] = json!(true);
    assert_eq!(
        host.undo("tx-active").unwrap_err().code,
        "host_undo_profile_active"
    );
    let mut restarted = ProductionHost::with_backend(Box::new(backend.clone()));
    let report = restarted.resume("tx-active").unwrap();
    assert_eq!(report.imported, 1);
    backend.state.lock().unwrap().records[0]["is_active"] = json!(false);
    assert_eq!(restarted.undo("tx-active").unwrap().undone, 1);
    assert_eq!(restarted.undo("tx-active").unwrap().undone, 0);
}

#[test]
fn production_host_rejects_stale_bridge_and_corrupt_journal() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = write_yaml(dir.path(), "stale.yaml", &yaml("stale"));
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend));
    let candidate = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(source.to_string_lossy().to_string()),
        })
        .unwrap();
    let mut tampered = candidate.clone();
    tampered.fingerprint = "different".into();
    assert_eq!(
        host.commit("tx-x", &tampered, &["subscription".into()])
            .unwrap_err()
            .code,
        "host_candidate_expired"
    );
    assert_eq!(
        host.commit("tx-x", &candidate, &[]).unwrap_err().code,
        "host_selected_mismatch"
    );
    let p = host.tx_path("tx-x").unwrap();
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, b"not-json").unwrap();
    assert_eq!(
        host.resume("tx-x").unwrap_err().code,
        "host_journal_corrupt"
    );
}

fn migration_source(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    path
}

#[test]
fn production_host_migrates_profiles_then_undoes_and_retries_idempotently() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = migration_source(
        dir.path(),
        "verge-profiles.yaml",
        "name=Alpha\nname=Beta\nname=Blocked?blocked\n",
    );
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let request = SourceRequest {
        source: SourceKind::VergeRev,
        input: Some(source.to_string_lossy().to_string()),
    };
    let candidate = host.preview(&request).unwrap();
    assert_eq!(candidate.choices.len(), 3);
    assert!(candidate.choices[0].default_selected && candidate.choices[1].default_selected);
    assert!(candidate.choices[2].disabled && !candidate.choices[2].default_selected);
    assert!(has_warning(
        &candidate.diagnostics,
        "migration_profile_unavailable"
    ));
    assert!(!has_blocking(&candidate.diagnostics));
    let alpha = candidate.choices[0].id.clone();
    let beta = candidate.choices[1].id.clone();
    let blocked = candidate.choices[2].id.clone();
    let selected = vec![alpha.clone(), beta.clone()];
    let mut seen = Vec::new();
    assert!(
        host.validate(&candidate, &selected, &mut |p| seen.push(p))
            .unwrap()
            .passed
    );
    assert_eq!(seen.len(), 2);
    assert_eq!(
        host.validate(&candidate, &[blocked], &mut |_| {})
            .unwrap_err()
            .code,
        "host_selected_mismatch"
    );
    assert!(!host.validate(&candidate, &[], &mut |_| {}).unwrap().passed);
    let committed = host.commit("tx-migrate", &candidate, &selected).unwrap();
    assert_eq!(committed.imported, 2);
    assert!(!committed.takeover_available && !committed.loopback_validated);
    assert!(committed.undo_available);
    let records = backend.state.lock().unwrap().records.clone();
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|r| r["is_active"] == false));
    assert!(
        records
            .iter()
            .all(|r| r["name"].as_str().unwrap().contains("[onboarding-"))
    );
    assert_eq!(
        host.commit("tx-migrate", &candidate, &selected)
            .unwrap()
            .imported,
        2
    );
    assert_eq!(
        backend.state.lock().unwrap().records.len(),
        2,
        "repeat commit must not duplicate profiles"
    );
    assert_eq!(host.retry("tx-migrate").unwrap().imported, 2);
    assert_eq!(backend.state.lock().unwrap().records.len(), 2);
    assert_eq!(host.undo("tx-migrate").unwrap().undone, 2);
    assert!(backend.state.lock().unwrap().records.is_empty());
    assert_eq!(host.undo("tx-migrate").unwrap().undone, 0);
    assert!(!host.tx_target("tx-migrate").unwrap().exists());
    assert!(!host.preview_target().unwrap().exists());
    let calls = backend.calls();
    assert!(
        !calls.iter().any(|c| c.starts_with("compat:")),
        "migration source types never touch compat options"
    );
    assert!(calls.contains(&"migration:apply".to_string()));
    assert!(calls.contains(&"profiles:delete".to_string()));
}

#[test]
fn production_host_resumes_migration_after_an_import_failure() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = migration_source(dir.path(), "flclash-source.txt", "name=Alpha\nname=Beta\n");
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let candidate = host
        .preview(&SourceRequest {
            source: SourceKind::FlClash,
            input: Some(source.to_string_lossy().to_string()),
        })
        .unwrap();
    let selected: Vec<String> = candidate.choices.iter().map(|c| c.id.clone()).collect();
    backend.state.lock().unwrap().fail_import_once = true;
    assert_eq!(
        host.commit("tx-mig-fail", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_profile_import_failed"
    );
    let mut journal = load_journal(&host, "tx-mig-fail").unwrap().unwrap();
    assert!(journal.migration.as_ref().unwrap().applied);
    assert!(journal.imports.iter().all(|i| i.profile_id.is_none()));
    journal.state = JournalState::Prepared;
    save_journal(&host, &journal).unwrap();
    let report = host.resume("tx-mig-fail").unwrap();
    assert_eq!(report.imported, 2);
    assert_eq!(backend.state.lock().unwrap().records.len(), 2);
    assert_eq!(
        host.commit("tx-mig-fail", &candidate, &selected)
            .unwrap()
            .imported,
        2
    );
    assert_eq!(backend.state.lock().unwrap().records.len(), 2);
    assert_eq!(host.undo("tx-mig-fail").unwrap().undone, 2);
}
