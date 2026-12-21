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

#[test]
fn service_hooks_drive_production_backend_activation_and_deactivation() {
    let _guard = engine_tests::lock();
    let calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let activated = Arc::clone(&calls);
    let deactivated = Arc::clone(&calls);
    install_service_activation(
        Arc::new(move |target: &ActivationTarget| {
            activated.lock().unwrap().push(format!(
                "activate:{}:{:?}:{}",
                target.profile_id, target.digest, target.revision
            ));
            if target.profile_id == "missing" {
                Err(HostError::new("profile_not_found", false))
            } else {
                Ok(())
            }
        }),
        Arc::new(move |profile_id: &str| {
            deactivated
                .lock()
                .unwrap()
                .push(format!("deactivate:{profile_id}"));
            Ok(())
        }),
    );
    let mut backend = SystemBackend;
    let target = ActivationTarget {
        profile_id: "p1".into(),
        digest: Some("digest-1".into()),
        revision: 2,
    };
    backend.activate(&target).unwrap();
    let missing = ActivationTarget {
        profile_id: "missing".into(),
        ..target.clone()
    };
    assert_eq!(
        backend.activate(&missing).unwrap_err().code,
        "profile_not_found"
    );
    backend.deactivate("p1").unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            "activate:p1:Some(\"digest-1\"):2".to_string(),
            "activate:missing:Some(\"digest-1\"):2".to_string(),
            "deactivate:p1".to_string(),
        ]
    );
}

fn write_yaml(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, body).unwrap();
    p
}

#[derive(Default)]
struct FakeState {
    records: Vec<Value>,
    /// Catalog draft/card keys, e.g. `profile:old`; onboarding undo must remove
    /// only the card staged by this transaction, never all `profile:*` cards.
    cards: Vec<String>,
    calls: Vec<String>,
    fail_import_once: bool,
    lose_after_import_once: bool,
    fail_activate_once: bool,
    fail_delete_once: bool,
    fail_discard_once: bool,
    url_responses: HashMap<String, Result<(String, Option<String>), String>>,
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
                if st.fail_delete_once {
                    st.fail_delete_once = false;
                    return FeatureReply::error(c.envelope, "profiles", "persist.failed", "failed");
                }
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
    fn activate(&mut self, target: &ActivationTarget) -> Result<(), HostError> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(format!("activate:{}", target.profile_id));
        if st.fail_activate_once {
            st.fail_activate_once = false;
            return Err(HostError::new("profiles_activate_failed", true));
        }
        let Some(pos) = st
            .records
            .iter()
            .position(|r| r["id"].as_str() == Some(target.profile_id.as_str()))
        else {
            return Err(HostError::new("profile_not_found", false));
        };
        for (i, record) in st.records.iter_mut().enumerate() {
            record["is_active"] = json!(i == pos);
        }
        let card = format!("profile:{}", target.profile_id);
        if !st.cards.iter().any(|c| c == &card) {
            st.cards.push(card);
        }
        Ok(())
    }
    fn deactivate(&mut self, profile_id: &str) -> Result<(), HostError> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(format!("deactivate:{profile_id}"));
        let Some(pos) = st
            .records
            .iter()
            .position(|r| r["id"].as_str() == Some(profile_id))
        else {
            return Ok(());
        };
        st.records[pos]["is_active"] = json!(false);
        Ok(())
    }
    fn discard_draft(&mut self, profile_id: &str) -> Result<(), HostError> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(format!("discard:{profile_id}"));
        if st.fail_discard_once {
            st.fail_discard_once = false;
            return Err(HostError::new("profiles_discard_failed", true));
        }
        let card = format!("profile:{profile_id}");
        st.cards.retain(|c| c != &card);
        Ok(())
    }
    fn fetch_url(&mut self, url: &str) -> Result<(String, Option<String>), HostError> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(format!("fetch_url:{url}"));
        match st.url_responses.get(url).cloned() {
            Some(Ok(val)) => Ok(val),
            Some(Err(code)) => Err(HostError::new(&code, true)),
            None => Err(HostError::new("host_url_fetch_failed", true)),
        }
    }
}

#[test]
fn production_host_imports_activates_and_undoes_it() {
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
    assert!(committed.activated);
    assert_eq!(committed.profile_id.as_deref(), Some("p1"));
    assert_eq!(backend.state.lock().unwrap().records[0]["is_active"], true);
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
            .any(|c| c.contains("confirm") || c.contains("select"))
    );
    assert!(calls.iter().any(|c| c == "activate:p1"));
    assert!(calls.iter().any(|c| c == "deactivate:p1"));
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
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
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
            input: Some("ftp://example.invalid/sub".into())
        })
        .unwrap_err()
        .code,
        "host_url_invalid"
    );
    assert_eq!(
        host.preview(&SourceRequest {
            source: SourceKind::Url,
            input: Some("https://example.invalid/sub".into())
        })
        .unwrap_err()
        .code,
        "host_url_fetch_failed"
    );

    // Valid URL fetches, parses, imports with link attached, activates, and can undo cleanly.
    let sub_url = "https://example.test/my-sub.yaml".to_string();
    backend.state.lock().unwrap().url_responses.insert(
        sub_url.clone(),
        Ok((yaml("remote-sub"), Some("Remote Sub".into()))),
    );
    let url_cand = host
        .preview(&SourceRequest {
            source: SourceKind::Url,
            input: Some(sub_url.clone()),
        })
        .expect("url preview succeeds");
    assert_eq!(url_cand.name, "Remote Sub");
    assert_eq!(url_cand.source, SourceKind::Url);
    let selected = vec![SUBSCRIPTION_CHOICE.to_string()];
    let report = host
        .validate(&url_cand, &selected, &mut |_| {})
        .expect("url validate succeeds");
    assert!(report.passed);
    let committed = host
        .commit("tx-url", &url_cand, &selected)
        .expect("url commit succeeds");
    assert_eq!(committed.imported, 1);
    assert!(backend.calls().iter().any(|c| c == "profiles:set_link"));
    let undone = host.undo("tx-url").expect("url undo succeeds");
    assert_eq!(undone.undone, 1);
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
fn production_host_undoes_active_profile_across_restart_and_rolls_back_delete_failure() {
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
    let committed = host.commit("tx-active", &candidate, &selected).unwrap();
    assert!(committed.activated);
    assert_eq!(backend.state.lock().unwrap().records[0]["is_active"], true);
    let mut restarted = ProductionHost::with_backend(Box::new(backend.clone()));
    let report = restarted.resume("tx-active").unwrap();
    assert_eq!(report.imported, 1);
    assert!(report.activated);
    assert_eq!(
        backend
            .calls()
            .iter()
            .filter(|c| c.starts_with("activate:"))
            .count(),
        1,
        "resuming an activated journal must not activate or import again"
    );
    // Deactivation succeeds, delete fails once: the rollback must reactivate the profile.
    backend.state.lock().unwrap().fail_delete_once = true;
    assert_eq!(
        restarted.undo("tx-active").unwrap_err().code,
        "host_profile_delete_failed"
    );
    assert_eq!(backend.state.lock().unwrap().records[0]["is_active"], true);
    assert_eq!(restarted.undo("tx-active").unwrap().undone, 1);
    assert!(backend.state.lock().unwrap().records.is_empty());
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

#[test]
fn activation_failure_retries_without_importing_or_creating_a_second_profile() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = write_yaml(dir.path(), "activate.yaml", &yaml("activate"));
    let backend = FakeBackend::new();
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let candidate = host
        .preview(&SourceRequest {
            source: SourceKind::GenericYaml,
            input: Some(source.to_string_lossy().to_string()),
        })
        .unwrap();
    let selected = vec!["subscription".to_string()];
    backend.state.lock().unwrap().fail_activate_once = true;
    assert_eq!(
        host.commit("tx-activate", &candidate, &selected)
            .unwrap_err()
            .code,
        "profiles_activate_failed"
    );
    {
        let st = backend.state.lock().unwrap();
        assert_eq!(st.records.len(), 1);
        assert_eq!(st.records[0]["is_active"], false);
    }
    let journal = load_journal(&host, "tx-activate").unwrap().unwrap();
    assert_eq!(journal.state, JournalState::Imported);
    assert!(!journal.activated);

    let mut restarted = ProductionHost::with_backend(Box::new(backend.clone()));
    let report = restarted.retry("tx-activate").unwrap();
    assert!(report.activated);
    assert_eq!(backend.state.lock().unwrap().records.len(), 1);
    assert_eq!(backend.state.lock().unwrap().records[0]["is_active"], true);
    let calls = backend.calls();
    assert_eq!(
        calls.iter().filter(|c| *c == "profiles:import").count(),
        1,
        "retrying activation must not import the profile again"
    );
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("activate:")).count(),
        2
    );
    assert!(restarted.resume("tx-activate").unwrap().activated);
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("activate:")).count(),
        2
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
    assert_eq!(records[0]["is_active"], false);
    assert_eq!(records[1]["is_active"], true);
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

#[test]
fn undo_removes_only_this_import_card_after_active_switches_to_old_profile() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = write_yaml(dir.path(), "synthetic.yaml", &yaml("undo-cards"));
    let backend = FakeBackend::new();
    {
        let mut st = backend.state.lock().unwrap();
        st.records
            .push(json!({"id": "old", "name": "Old", "is_active": true}));
        st.cards.push("profile:old".to_string());
    }
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let request = SourceRequest {
        source: SourceKind::GenericYaml,
        input: Some(source.to_string_lossy().to_string()),
    };
    let candidate = host.preview(&request).unwrap();
    let selected = vec!["subscription".to_string()];
    host.commit("tx-cards", &candidate, &selected).unwrap();
    let journal = load_journal(&host, "tx-cards").unwrap().unwrap();
    let imported = journal.profile_id.clone().unwrap();
    {
        let mut st = backend.state.lock().unwrap();
        // The host switched back to the old active entry after import.
        for record in &mut st.records {
            record["is_active"] = json!(record["id"].as_str() == Some("old"));
        }
        assert!(st.cards.contains(&"profile:old".to_string()));
        assert!(st.cards.contains(&format!("profile:{imported}")));
    }
    assert_eq!(host.undo("tx-cards").unwrap().undone, 1);
    let st = backend.state.lock().unwrap();
    assert_eq!(st.records.len(), 1);
    assert_eq!(st.records[0]["id"], "old");
    assert_eq!(st.records[0]["is_active"], true);
    assert_eq!(st.cards, vec!["profile:old".to_string()]);
    assert!(st.calls.contains(&format!("discard:{imported}")));
    assert!(!st.cards.iter().any(|c| c == &format!("profile:{imported}")));
}

#[test]
fn undo_discard_failure_stays_retryable_without_touching_other_cards() {
    let _guard = engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    configure(dir.path());
    let source = write_yaml(dir.path(), "synthetic.yaml", &yaml("discard-retry"));
    let backend = FakeBackend::new();
    {
        let mut st = backend.state.lock().unwrap();
        st.records
            .push(json!({"id": "old", "name": "Old", "is_active": true}));
        st.cards.push("profile:old".to_string());
    }
    let mut host = ProductionHost::with_backend(Box::new(backend.clone()));
    let request = SourceRequest {
        source: SourceKind::GenericYaml,
        input: Some(source.to_string_lossy().to_string()),
    };
    let candidate = host.preview(&request).unwrap();
    host.commit("tx-discard", &candidate, &["subscription".to_string()])
        .unwrap();
    let imported = load_journal(&host, "tx-discard")
        .unwrap()
        .unwrap()
        .profile_id
        .unwrap();
    backend.state.lock().unwrap().fail_discard_once = true;
    assert_eq!(
        host.undo("tx-discard").unwrap_err().code,
        "host_draft_cleanup_failed"
    );
    let st = backend.state.lock().unwrap();
    assert!(st.cards.contains(&"profile:old".to_string()));
    assert!(st.cards.contains(&format!("profile:{imported}")));
    drop(st);
    assert_eq!(host.undo("tx-discard").unwrap().undone, 0);
    assert_eq!(
        backend.state.lock().unwrap().cards,
        vec!["profile:old".to_string()]
    );
}
