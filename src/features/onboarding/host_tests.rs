//! The native adapter against a scripted service port. Sources, the migration store and
//! the journal are real; only the service loop is replaced.
use super::super::engine_tests;
use super::*;
use crate::features::onboarding::SourceKind;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const ALPHA: &str = "proxies:\n  - {name: alpha-node, type: ss, server: 127.0.0.1, port: 443, cipher: aes-128-gcm, password: demo}\nrules: ['MATCH,DIRECT']\n";
const BETA: &str = "proxies:\n  - {name: beta-node, type: ss, server: 127.0.0.1, port: 443, cipher: aes-128-gcm, password: demo}\nrules: ['MATCH,DIRECT']\n";

/// A synthetic Lite backup: `alpha` is a linked, enabled profile and `beta` a local one.
fn backup(root: &Path, with_prefs: bool, with_dns: bool) -> PathBuf {
    let path = root.join("synthetic-backup.json");
    let value = json!({
        "format": "clash-lite-backup",
        "version": 1,
        "created": 1,
        "prefs": if with_prefs { json!({"dark": true}) } else { json!(null) },
        "dns": if with_dns { json!({"enable": true}) } else { json!(null) },
        "profiles": [
            { "name": "alpha", "config": ALPHA, "active": true, "link": "https://fixture.invalid/alpha", "interval": 30 },
            { "name": "beta", "config": BETA, "active": false }
        ]
    });
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    path
}

/// What the scripted service has done and will answer.
#[derive(Clone)]
struct PortState {
    library: Library,
    names: std::collections::HashMap<String, String>,
    kernel: KernelState,
    /// Profiles whose text contains this are rejected by the scripted kernel.
    reject_contains: Option<String>,
    /// How many profiles an apply accepts.
    accept: usize,
    token: u64,
    recovery: Option<u64>,
    applying_now: bool,
    offline: bool,
    refuse_preview: Option<&'static str>,
    /// `Some("host_apply_timeout")` saves and then loses the answer.
    refuse_apply: Option<&'static str>,
    refuse_undo: Option<&'static str>,
    previews: u32,
    applies: Vec<(u64, Selection, bool)>,
    undos: Vec<u64>,
    selects: Vec<u64>,
}

#[derive(Clone)]
struct FakePort(Arc<Mutex<PortState>>);

impl FakePort {
    fn new(library: Library) -> Self {
        Self(Arc::new(Mutex::new(PortState {
            library,
            names: [
                ("bundle:alpha".to_owned(), "alpha".to_owned()),
                ("bundle:beta".to_owned(), "beta".to_owned()),
            ]
            .into_iter()
            .collect(),
            kernel: KernelState::Verified,
            reject_contains: None,
            accept: usize::MAX,
            token: 0,
            recovery: None,
            applying_now: false,
            offline: false,
            refuse_preview: None,
            refuse_apply: None,
            refuse_undo: None,
            previews: 0,
            applies: Vec::new(),
            undos: Vec::new(),
            selects: Vec::new(),
        })))
    }
    fn empty() -> Self {
        Self::new(Library {
            kernel: true,
            ..Default::default()
        })
    }
    fn edit(&self, change: impl FnOnce(&mut PortState)) {
        change(&mut self.0.lock().unwrap());
    }
    fn state(&self) -> PortState {
        self.0.lock().unwrap().clone()
    }
}

impl ServicePort for FakePort {
    fn preview(&mut self, _selection: &Selection) -> Result<u64, HostError> {
        let mut state = self.0.lock().unwrap();
        state.previews += 1;
        match state.refuse_preview {
            Some(code) => Err(service_error(code)),
            None => {
                state.token += 1;
                Ok(state.token)
            }
        }
    }

    fn apply(
        &mut self,
        token: u64,
        selection: &Selection,
        unverified: bool,
    ) -> Result<Applied, HostError> {
        let mut state = self.0.lock().unwrap();
        state.applies.push((token, selection.clone(), unverified));
        let first = state
            .library
            .cards
            .iter()
            .map(|card| card.id)
            .max()
            .unwrap_or(0);
        let accepted: Vec<Card> = selection
            .included
            .iter()
            .take(state.accept)
            .enumerate()
            .map(|(index, stable)| Card {
                id: first + index as u64 + 1,
                name: state.names.get(stable).cloned().unwrap_or_default(),
                active: false,
            })
            .collect();
        let added = accepted.len() as u32;
        state.library.cards.extend(accepted);
        // The native restore enables the requested profile only in an empty library.
        if !unverified
            && !state.library.has_active()
            && let Some(stable) = &selection.activate
            && let Some(name) = state.names.get(stable).cloned()
            && let Some(card) = state
                .library
                .cards
                .iter_mut()
                .find(|card| card.name == name)
        {
            card.active = true;
        }
        state.recovery = Some(token);
        // A lost answer: the save happened, only the reply went missing.
        if state.refuse_apply == Some("host_apply_timeout") {
            return Err(HostError::new("host_apply_timeout", true));
        }
        if let Some(code) = state.refuse_apply {
            let kept = state.library.cards.len() - added as usize;
            state.library.cards.truncate(kept);
            state.recovery = None;
            return Err(service_error(code));
        }
        if added == 0 {
            state.recovery = None;
            return Err(HostError::new("host_nothing_imported", false));
        }
        Ok(Applied {
            undo_id: Some(token),
            added,
        })
    }

    fn undo(&mut self, id: u64) -> Result<(), HostError> {
        let mut state = self.0.lock().unwrap();
        state.undos.push(id);
        match state.refuse_undo {
            Some(code) => Err(service_error(code)),
            None => {
                state.recovery = None;
                Ok(())
            }
        }
    }

    fn kernel(&mut self, yaml: &str) -> KernelState {
        let state = self.0.lock().unwrap();
        if state
            .reject_contains
            .as_deref()
            .is_some_and(|needle| yaml.contains(needle))
        {
            KernelState::Failed
        } else {
            state.kernel
        }
    }

    fn library(&mut self) -> Result<Library, HostError> {
        let state = self.0.lock().unwrap();
        if state.offline {
            Err(HostError::new("host_backend_unavailable", true))
        } else {
            Ok(state.library.clone())
        }
    }

    fn select(&mut self, id: u64) -> Result<(), HostError> {
        let mut state = self.0.lock().unwrap();
        state.selects.push(id);
        for card in &mut state.library.cards {
            card.active = card.id == id;
        }
        Ok(())
    }

    fn recovery_point(&mut self) -> Option<u64> {
        self.0.lock().unwrap().recovery
    }

    fn applying(&mut self) -> bool {
        self.0.lock().unwrap().applying_now
    }
}

/// Serializes the test with every other user of the engine and of the migration store,
/// then points both at a fresh directory.
struct Fixture {
    _engine: std::sync::MutexGuard<'static, ()>,
    _migration: std::sync::MutexGuard<'static, ()>,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let engine = engine_tests::lock();
    let migration = crate::features::migration::test_lock::guard();
    let dir = tempfile::tempdir().unwrap();
    native::init(&dir.path().join("app"));
    configure(dir.path());
    Fixture {
        _engine: engine,
        _migration: migration,
        dir,
    }
}

fn source(path: &Path) -> SourceRequest {
    SourceRequest {
        source: SourceKind::LiteBackup,
        input: Some(path.to_string_lossy().into_owned()),
    }
}

fn preview(host: &mut NativeHost, path: &Path) -> SourceCandidate {
    host.preview(&source(path))
        .expect("the synthetic backup previews")
}

fn selected_of(candidate: &SourceCandidate) -> Vec<String> {
    candidate
        .choices
        .iter()
        .filter(|c| c.default_selected)
        .map(|c| c.id.clone())
        .collect()
}

fn without(selected: &[String], id: &str) -> Vec<String> {
    selected
        .iter()
        .filter(|s| s.as_str() != id)
        .cloned()
        .collect()
}

fn with(selected: &[String], id: &str) -> Vec<String> {
    let mut next = selected.to_vec();
    next.push(id.to_owned());
    next
}

fn has_code(diagnostics: &[Diagnostic], code: &str) -> bool {
    diagnostics.iter().any(|d| d.code == code)
}

fn journal_of(tx_id: &str) -> String {
    std::fs::read_to_string(
        data_dir()
            .unwrap()
            .join(HOST_DIR)
            .join(format!("{tx_id}.json")),
    )
    .unwrap()
}

#[test]
fn preview_offers_profiles_one_activation_and_opt_in_settings() {
    let fx = fixture();
    let mut host = NativeHost::with_port(Box::new(FakePort::empty()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), true, true));
    let ids: Vec<&str> = candidate.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "profile:bundle:alpha",
            "activate:bundle:alpha",
            "profile:bundle:beta",
            "activate:bundle:beta",
            "prefs",
            "dns"
        ],
        "every profile, one enabling choice each, then the settings"
    );
    assert_eq!(
        selected_of(&candidate),
        [
            "profile:bundle:alpha",
            "activate:bundle:alpha",
            "profile:bundle:beta"
        ]
    );
    let dns = candidate.choices.iter().find(|c| c.id == "dns").unwrap();
    assert!(
        dns.danger && !dns.default_selected,
        "DNS never starts checked"
    );
    assert!(candidate.snapshot_only, "a backup is a snapshot");
    assert_eq!(candidate.name, "synthetic-backup.json");
    let activate = &candidate.choices[1];
    assert_eq!(activate.exclusive_group, ACTIVATE_GROUP);
    assert_eq!(activate.requires, ["profile:bundle:alpha"]);
    assert_eq!(candidate.fingerprint.len(), 64);
}

#[test]
fn an_enabled_library_leaves_enabling_unchecked_and_names_collisions() {
    let fx = fixture();
    let port = FakePort::new(Library {
        cards: vec![Card {
            id: 7,
            name: "alpha".into(),
            active: true,
        }],
        kernel: true,
        ipv6: false,
    });
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    assert_eq!(
        selected_of(&candidate),
        ["profile:bundle:alpha", "profile:bundle:beta"]
    );
    let collision = candidate
        .choices
        .iter()
        .find(|c| c.id == "profile:bundle:alpha")
        .unwrap();
    assert_eq!(collision.detail, text("choice.duplicate_name"));
    assert!(has_code(&candidate.diagnostics, "host_duplicate_name"));
}

#[test]
fn unusable_profiles_are_listed_with_a_reason_and_cannot_be_chosen() {
    let fx = fixture();
    let path = fx.dir.path().join("broken-profile.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&json!({
            "format": "clash-lite-backup",
            "version": 1,
            "profiles": [
                { "name": "alpha", "config": ALPHA, "active": true },
                { "name": "no-text", "config": "   " },
                { "name": "", "config": BETA }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let mut host = NativeHost::with_port(Box::new(FakePort::empty()));
    let candidate = preview(&mut host, &path);
    let ids: Vec<&str> = candidate.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "invalid:0",
            "profile:bundle:alpha",
            "activate:bundle:alpha",
            // The loader names a nameless profile itself; only empty text is unusable.
            "profile:bundle:profile-3",
            "activate:bundle:profile-3"
        ]
    );
    assert!(candidate.choices[0].disabled);
    assert!(
        !candidate.choices[0].detail.is_empty(),
        "the reason is shown"
    );
    assert_eq!(
        selected_of(&candidate),
        [
            "profile:bundle:alpha",
            "activate:bundle:alpha",
            "profile:bundle:profile-3"
        ]
    );
}

#[test]
fn commit_previews_and_applies_once_then_reports_what_was_added() {
    let fx = fixture();
    let port = FakePort::empty();
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), true, true));
    let selected = with(&selected_of(&candidate), "prefs");
    let report = host.commit("onb-1", &candidate, &selected).unwrap();
    let state = port.state();
    assert_eq!(
        state.previews, 1,
        "the plan is previewed right before it is applied"
    );
    let [(token, selection, unverified)] = state.applies.as_slice() else {
        panic!("exactly one apply");
    };
    assert_eq!(selection.included, ["bundle:alpha", "bundle:beta"]);
    assert_eq!(selection.activate.as_deref(), Some("bundle:alpha"));
    assert!(selection.prefs && !selection.dns);
    assert!(!unverified);
    assert_eq!((report.imported, report.skipped), (2, 0));
    assert!(report.undo_available && !report.restore_failed);
    assert!(
        report.activated,
        "the empty library enabled the requested profile"
    );
    assert!(
        state.selects.is_empty(),
        "nothing to switch: the restore enabled it"
    );
    assert_eq!(state.recovery, Some(*token));
}

#[test]
fn enabling_in_a_lived_in_library_switches_only_the_new_card() {
    let fx = fixture();
    let port = FakePort::new(Library {
        cards: vec![Card {
            id: 4,
            name: "old".into(),
            active: true,
        }],
        kernel: true,
        ipv6: false,
    });
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = with(&selected_of(&candidate), "activate:bundle:beta");
    let report = host.commit("onb-2", &candidate, &selected).unwrap();
    assert_eq!(report.imported, 2);
    assert!(report.activated);
    let state = port.state();
    assert_eq!(
        state.selects,
        [6],
        "beta is the second card the import added"
    );
    assert!(state.library.cards.iter().any(|c| c.id == 6 && c.active));
    assert!(!state.library.cards.iter().any(|c| c.id == 4 && c.active));
}

#[test]
fn a_failing_activation_is_reported_and_retried_on_its_own() {
    let fx = fixture();
    let port = FakePort::new(Library {
        cards: vec![Card {
            id: 4,
            name: "old".into(),
            active: true,
        }],
        kernel: true,
        ipv6: false,
    });
    // The imported card cannot be found under its name, so enabling has nothing to select.
    port.edit(|state| state.names.clear());
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = with(&selected_of(&candidate), "activate:bundle:beta");
    let report = host.commit("onb-3", &candidate, &selected).unwrap();
    assert_eq!(report.imported, 2, "the import itself was saved");
    assert!(report.restore_failed);
    assert_eq!(
        report.restore_error_code.as_deref(),
        Some("host_activation_failed")
    );
    assert!(!report.activated);
    port.edit(|state| {
        state.names.insert("bundle:beta".into(), "beta".into());
        state.library.cards[2].name = "beta".into();
    });
    let report = host.retry("onb-3").unwrap();
    assert!(report.activated && !report.restore_failed);
    let state = port.state();
    assert_eq!(
        (state.previews, state.applies.len()),
        (1, 1),
        "only enabling is retried"
    );
    assert_eq!(state.selects, [6]);
}

#[test]
fn a_refused_apply_is_retried_through_a_new_preview() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.accept = 0);
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    let error = host.commit("onb-4", &candidate, &selected).unwrap_err();
    assert_eq!(error.code, "host_nothing_imported");
    assert!(!error.retryable);
    assert!(
        journal_of("onb-4").contains("\"previewing\""),
        "a refusal leaves nothing to resume"
    );
    port.edit(|state| state.accept = usize::MAX);
    let report = host.retry("onb-4").unwrap();
    assert_eq!(report.imported, 2);
    let state = port.state();
    assert_eq!((state.previews, state.applies.len()), (2, 2));
}

#[test]
fn a_lost_answer_is_reconciled_from_the_recovery_point_without_a_second_import() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.refuse_apply = Some("host_apply_timeout"));
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    let error = host.commit("onb-5", &candidate, &selected).unwrap_err();
    assert_eq!(error.code, "host_apply_timeout");
    assert!(error.retryable);
    assert!(
        journal_of("onb-5").contains("\"applying\""),
        "the outcome stays open until reconciled"
    );

    // A new process only has the journal and the service.
    let mut restarted = NativeHost::with_port(Box::new(port.clone()));
    let report = restarted.resume("onb-5").unwrap();
    assert_eq!(
        report.imported, 2,
        "the saved cards are counted from the library"
    );
    assert!(report.undo_available);
    let state = port.state();
    assert_eq!(
        (state.previews, state.applies.len()),
        (1, 1),
        "the saved import is not repeated"
    );
}

#[test]
fn a_saved_import_whose_recovery_point_is_gone_is_recognized_by_its_cards() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.refuse_apply = Some("host_apply_timeout"));
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    assert_eq!(
        host.commit("onb-6", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_apply_timeout"
    );
    // A later migration replaced the recovery point; the imported cards remain.
    port.edit(|state| {
        state.recovery = Some(99);
        state.library.cards.push(Card {
            id: 3,
            name: "added later".into(),
            active: false,
        });
    });
    let mut restarted = NativeHost::with_port(Box::new(port.clone()));
    let report = restarted.resume("onb-6").unwrap();
    assert_eq!(report.imported, 2);
    assert!(
        !report.undo_available,
        "nothing is claimed undoable without a recovery point"
    );
    assert!(
        port.state().applies.len() == 1,
        "the profiles are not imported a second time"
    );
}

#[test]
fn a_partly_present_import_is_a_conflict_instead_of_a_guess() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.refuse_apply = Some("host_apply_timeout"));
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    assert_eq!(
        host.commit("onb-7", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_apply_timeout"
    );
    // One of the two imported cards was removed afterwards: neither answer is certain.
    port.edit(|state| {
        state.recovery = Some(99);
        state.library.cards.truncate(1);
    });
    let mut restarted = NativeHost::with_port(Box::new(port.clone()));
    let error = restarted.resume("onb-7").unwrap_err();
    assert_eq!(error.code, "host_transaction_conflict");
    assert!(!error.retryable);
    assert!(port.state().applies.len() == 1);
}

#[test]
fn a_plan_still_being_applied_is_not_started_a_second_time() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.applying_now = true);
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    let error = host.commit("onb-8", &candidate, &selected).unwrap_err();
    assert_eq!(error.code, "host_source_migration_busy");
    assert!(error.retryable);
    let state = port.state();
    assert_eq!((state.previews, state.applies.len()), (0, 0));
}

#[test]
fn undo_goes_through_the_recovery_point_and_repeats_as_a_no_op() {
    let fx = fixture();
    let port = FakePort::empty();
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    host.commit("onb-9", &candidate, &selected).unwrap();
    let report = host.undo("onb-9").unwrap();
    assert_eq!(report.undone, 2);
    assert!(!report.restore_failed);
    assert_eq!(
        host.undo("onb-9").unwrap().undone,
        0,
        "a second undo changes nothing"
    );
    assert_eq!(
        host.commit("onb-9", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_transaction_undone"
    );
    assert_eq!(port.state().undos, [1]);
}

#[test]
fn a_stale_recovery_point_is_reported_and_never_forced() {
    let fx = fixture();
    let port = FakePort::empty();
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    host.commit("onb-10", &candidate, &selected).unwrap();
    port.edit(|state| state.refuse_undo = Some("undo_stale"));
    let error = host.undo("onb-10").unwrap_err();
    assert_eq!(error.code, "host_undo_stale");
    assert!(
        !error.retryable,
        "later changes are not overwritten by a retry"
    );
    port.edit(|state| state.refuse_undo = None);
    assert_eq!(
        host.undo("onb-10").unwrap().undone,
        2,
        "still undoable once the point is fresh"
    );
}

#[test]
fn undo_of_a_transaction_that_never_wrote_claims_nothing() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.refuse_preview = Some("preview_stale"));
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    assert_eq!(
        host.commit("onb-11", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_preview_stale"
    );
    assert_eq!(host.undo("onb-11").unwrap().undone, 0);
    assert_eq!(
        host.undo("onb-missing").unwrap_err().code,
        "host_transaction_not_imported"
    );
    // Resetting forgets the adapter's record and nothing else.
    host.discard_transaction("onb-11").unwrap();
    assert!(
        !data_dir()
            .unwrap()
            .join(HOST_DIR)
            .join("onb-11.json")
            .exists()
    );
    assert_eq!(
        host.undo("onb-11").unwrap_err().code,
        "host_transaction_not_imported"
    );
}

#[test]
fn validation_blocks_what_the_kernel_rejects_and_passes_once_deselected() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.reject_contains = Some("alpha-node".into()));
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    let mut seen = Vec::new();
    let report = host
        .validate(&candidate, &selected, &mut |p| seen.push(p))
        .unwrap();
    assert!(!report.passed);
    let rejected = report
        .diagnostics
        .iter()
        .find(|d| d.code == "host_kernel_rejected")
        .expect("the kernel verdict is listed");
    assert_eq!(rejected.path, "profile:bundle:alpha");
    assert!(rejected.needs_user);
    assert_eq!(report.loopback, LoopbackStatus::NotChecked);
    assert_eq!((report.checked, report.total), (5, Some(5)));
    assert_eq!(
        seen.last().map(|p| p.checked),
        Some(5),
        "progress reaches the end"
    );

    let narrowed = without(
        &without(&selected, "profile:bundle:alpha"),
        "activate:bundle:alpha",
    );
    let report = host.validate(&candidate, &narrowed, &mut |_| {}).unwrap();
    assert!(report.passed, "{:?}", report.diagnostics);
}

#[test]
fn a_profile_the_check_wants_confirmed_is_not_imported_silently() {
    let fx = fixture();
    let mut host = NativeHost::with_port(Box::new(FakePort::empty()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    let report = host.validate(&candidate, &selected, &mut |_| {}).unwrap();
    assert!(
        report.passed,
        "an ordinary profile passes: {:?}",
        report.diagnostics
    );

    // A group bound to a named interface is only kept after an explicit confirmation,
    // which the wizard has no place to collect.
    let odd = fx.dir.path().join("odd.json");
    std::fs::write(
        &odd,
        serde_json::to_vec(&json!({
            "format": "clash-lite-backup",
            "version": 1,
            "profiles": [
                { "name": "alpha", "config": "proxies:\n  - {name: s, type: ss, server: 127.0.0.1, port: 443, cipher: aes-128-gcm, password: demo}\nproxy-groups:\n  - {name: Auto, type: select, proxies: [s], interface-name: eth0}\nrules: ['MATCH,DIRECT']\n", "active": true },
                { "name": "beta", "config": BETA }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let candidate = preview(&mut host, &odd);
    let selected = selected_of(&candidate);
    let report = host.validate(&candidate, &selected, &mut |_| {}).unwrap();
    assert!(!report.passed, "{:?}", report.diagnostics);
    let required = report
        .diagnostics
        .iter()
        .find(|d| d.code == "host_confirmation_required")
        .expect("the profile that needs confirming is named");
    assert_eq!(required.path, "profile:bundle:alpha");
    let narrowed = without(
        &without(&selected, "profile:bundle:alpha"),
        "activate:bundle:alpha",
    );
    assert!(
        host.validate(&candidate, &narrowed, &mut |_| {})
            .unwrap()
            .passed
    );
}

#[test]
fn without_a_kernel_the_import_stays_unenabled_and_says_so() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| {
        state.kernel = KernelState::Unavailable;
        state.library.kernel = false;
    });
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    let report = host.validate(&candidate, &selected, &mut |_| {}).unwrap();
    assert!(!report.passed, "enabling needs a kernel verdict");
    assert!(has_code(&report.diagnostics, "host_kernel_unavailable"));
    assert!(has_code(&report.diagnostics, "host_kernel_unverified"));

    let unenabled = without(&selected, "activate:bundle:alpha");
    let report = host.validate(&candidate, &unenabled, &mut |_| {}).unwrap();
    assert!(report.passed, "{:?}", report.diagnostics);
    let committed = host.commit("onb-12", &candidate, &unenabled).unwrap();
    assert_eq!(committed.imported, 2);
    assert!(
        !committed.activated,
        "nothing claims to run without a kernel"
    );
    let state = port.state();
    assert!(
        state.applies[0].2,
        "the service is told to store the profiles unverified"
    );
    assert_eq!(
        host.commit("onb-13", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_kernel_unavailable"
    );
}

#[test]
fn bad_sources_are_refused_with_a_code_and_nothing_else() {
    let fx = fixture();
    let mut host = NativeHost::with_port(Box::new(FakePort::empty()));
    let request = |source: SourceKind, input: &str| SourceRequest {
        source,
        input: Some(input.to_owned()),
    };
    let secret = fx.dir.path().join("missing-private-name.yaml");
    let error = host
        .preview(&request(SourceKind::GenericYaml, &secret.to_string_lossy()))
        .unwrap_err();
    assert_eq!(error.code, "host_file_not_found");
    let error = host
        .preview(&request(
            SourceKind::GenericYaml,
            &fx.dir.path().to_string_lossy(),
        ))
        .unwrap_err();
    assert_eq!(error.code, "host_file_not_file");
    let error = host
        .preview(&request(SourceKind::Url, "https://example.invalid/a b"))
        .unwrap_err();
    assert_eq!(error.code, "host_url_invalid");
    let broken = fx.dir.path().join("broken.json");
    std::fs::write(&broken, "{\"format\": \"clash-lite-backup\"").unwrap();
    let error = host
        .preview(&request(SourceKind::LiteBackup, &broken.to_string_lossy()))
        .unwrap_err();
    assert_eq!(
        error.code, "host_bundle_invalid",
        "the loader's own reason is kept"
    );
    assert!(
        !fx.dir.path().join(HOST_DIR).exists(),
        "nothing is journaled for a source that was refused"
    );
}

#[test]
fn unknown_choices_and_stale_candidates_are_refused_before_any_write() {
    let fx = fixture();
    let port = FakePort::empty();
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    let error = host
        .commit(
            "onb-14",
            &candidate,
            &with(&selected, "profile:not-in-source"),
        )
        .unwrap_err();
    assert_eq!(error.code, "host_selected_mismatch");
    assert_eq!(
        host.validate(
            &candidate,
            &with(&selected, "activate:bundle:beta"),
            &mut |_| {}
        )
        .unwrap_err()
        .code,
        "host_selected_mismatch",
        "two profiles cannot be enabled at once"
    );
    let mut forged = candidate.clone();
    forged.bridge = json!({ "token": "src-not-remembered" });
    assert_eq!(
        host.commit("onb-15", &forged, &selected).unwrap_err().code,
        "host_candidate_expired"
    );
    assert_eq!(
        host.commit("../escape", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_transaction_lost"
    );
    let state = port.state();
    assert_eq!((state.previews, state.applies.len()), (0, 0));
}

#[test]
fn another_selection_cannot_reuse_a_transactions_journal() {
    let fx = fixture();
    let mut host = NativeHost::with_port(Box::new(FakePort::empty()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let selected = selected_of(&candidate);
    host.commit("onb-16", &candidate, &selected).unwrap();
    let other = without(&selected, "profile:bundle:beta");
    assert_eq!(
        host.commit("onb-16", &candidate, &other).unwrap_err().code,
        "host_transaction_conflict"
    );
    let mut other_source = candidate.clone();
    other_source.fingerprint = "0".repeat(64);
    assert_eq!(
        host.commit("onb-17", &other_source, &selected)
            .unwrap_err()
            .code,
        "host_candidate_expired"
    );
}

#[test]
fn without_a_service_nothing_is_claimed() {
    let fx = fixture();
    let port = FakePort::empty();
    port.edit(|state| state.offline = true);
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    // Without an answer nothing is preselected for enabling.
    assert_eq!(
        selected_of(&candidate),
        ["profile:bundle:alpha", "profile:bundle:beta"]
    );
    let selected = with(&selected_of(&candidate), "activate:bundle:alpha");
    let error = host
        .validate(&candidate, &selected, &mut |_| {})
        .unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.retryable),
        ("host_backend_unavailable", true)
    );
    assert_eq!(
        host.commit("onb-18", &candidate, &selected)
            .unwrap_err()
            .code,
        "host_backend_unavailable"
    );
}

/// One HTTP response on a random loopback port; the link carries a secret token.
fn serve_once(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/sub?token=secret-token-123",
        listener.local_addr().unwrap()
    );
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/yaml\r\nprofile-title: airport\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    });
    url
}

#[test]
fn a_subscription_link_becomes_one_remote_profile_and_never_reaches_the_journal() {
    let _fx = fixture();
    let url = serve_once(
        "proxies:\n  - {name: u, type: ss, server: 127.0.0.1, port: 443, cipher: aes-128-gcm, password: demo}\nrules: ['MATCH,DIRECT']\n",
    );
    let port = FakePort::empty();
    port.edit(|state| {
        state.names.insert("subscription".into(), "airport".into());
    });
    let mut host = NativeHost::with_port(Box::new(port.clone()));
    let candidate = host
        .preview(&SourceRequest {
            source: SourceKind::Url,
            input: Some(url.clone()),
        })
        .unwrap();
    let ids: Vec<&str> = candidate.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["profile:subscription", "activate:subscription"]);
    assert!(
        !candidate.snapshot_only,
        "a link stays a subscription, not a snapshot"
    );
    assert_eq!(
        candidate.choices[0].label, "airport",
        "the title names the profile"
    );
    let report = host
        .commit("onb-19", &candidate, &selected_of(&candidate))
        .unwrap();
    assert_eq!((report.imported, report.activated), (1, true));
    let journal = journal_of("onb-19");
    assert!(
        !journal.contains("secret-token-123") && !journal.contains("127.0.0.1"),
        "{journal}"
    );
    // The link lives in the native store only, which never shows it in a snapshot.
    let snapshot = native::snapshot();
    assert_eq!(snapshot["profiles"][0]["has_link"], true);
    assert!(!snapshot.to_string().contains("secret-token-123"));
}

#[test]
fn the_engine_keeps_enabling_a_single_choice() {
    let fx = fixture();
    crate::features::onboarding::set_observer(None);
    crate::features::onboarding::install_host(Box::new(NativeHost::with_port(Box::new(
        FakePort::empty(),
    ))));
    crate::features::onboarding::init(fx.dir.path());
    let path = backup(fx.dir.path(), false, false);
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let handle = |action: &'static str, payload: Value| {
        let revision = crate::features::onboarding::snapshot_typed().revision;
        crate::features::onboarding::handle(FeatureCommand::new(
            "onboarding",
            action,
            RequestEnvelope::new(
                format!("engine-{action}-{}", SEQ.fetch_add(1, Ordering::Relaxed)),
                None,
                revision,
            ),
            payload,
        ))
    };
    let reply = handle("begin", json!({}));
    assert!(reply.ok, "{:?}", reply.diagnostics);
    let reply = handle(
        "choose_source",
        json!({ "source": "lite_backup", "input": path.to_string_lossy() }),
    );
    assert!(reply.ok, "{:?}", reply.diagnostics);
    // The snapshot lists choices in no particular order; compare as sets.
    let chosen = || -> Vec<String> {
        let mut ids: Vec<String> = crate::features::onboarding::snapshot_typed()
            .choices
            .iter()
            .filter(|c| c.selected)
            .map(|c| c.id.clone())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(
        chosen(),
        [
            "activate:bundle:alpha",
            "profile:bundle:alpha",
            "profile:bundle:beta"
        ]
    );
    let reply = handle(
        "set_selection",
        json!({ "id": "activate:bundle:beta", "selected": true }),
    );
    assert!(reply.ok, "{:?}", reply.diagnostics);
    assert_eq!(
        chosen(),
        [
            "activate:bundle:beta",
            "profile:bundle:alpha",
            "profile:bundle:beta"
        ]
    );
    let reply = handle(
        "set_selection",
        json!({ "id": "profile:bundle:beta", "selected": false }),
    );
    assert!(reply.ok, "{:?}", reply.diagnostics);
    assert_eq!(
        chosen(),
        ["profile:bundle:alpha"],
        "enabling beta left with beta"
    );
}

/// The path production takes, with nothing scripted: the live port, the service loop,
/// the catalog and the packaged kernel.
#[test]
#[ignore = "requires packaged Concord"]
fn live_service_imports_and_undoes_through_the_real_loop() {
    use crate::features::onboarding::OnboardingHost;
    use crate::service::{Message, Phase};
    let fx = fixture();
    let kernel: std::path::PathBuf = std::env::var_os("CLASHLITE_TEST_EXE")
        .expect("CLASHLITE_TEST_EXE")
        .into();
    let mut files = crate::core::Files::default();
    files.prefs.auto_update_check = false;
    files.prefs.startup_proxy = false;
    files.prefs.startup_running = false;
    std::fs::write(
        fx.dir.path().join("files.json"),
        serde_json::to_vec(&files).unwrap(),
    )
    .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (done, wait) = std::sync::mpsc::channel();
    let svc = crate::service::serve(
        fx.dir.path().into(),
        kernel,
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let until = |cards: usize| loop {
        let s = rx.recv_timeout(Duration::from_secs(60)).unwrap();
        assert_eq!(s.phase, Phase::Idle);
        if s.library.cards.len() == cards && !s.library.busy {
            while rx.try_recv().is_ok() {}
            break s;
        }
    };
    let empty = until(0);
    assert!(empty.library.removed.is_none());

    let mut host = NativeHost::new();
    let library = super::ServicePort::library(&mut LivePort).unwrap();
    assert!(library.kernel, "the packaged kernel is what the loop sees");
    assert!(library.cards.is_empty());
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    let report = host
        .commit("live-1", &candidate, &selected_of(&candidate))
        .unwrap();
    assert_eq!(report.imported, 2);
    assert!(report.activated && report.undo_available && !report.restore_failed);
    let imported = until(2);
    assert_eq!(
        imported.library.cards.iter().filter(|c| c.active).count(),
        1
    );
    assert_eq!(imported.yaml, "alpha");
    assert!(crate::features::migration::native::undo_id().is_some());
    assert!(fx.dir.path().join(HOST_DIR).join("live-1.json").is_file());

    // Undo goes through the loop too and restores the catalog as it was.
    assert!(!host.undo("live-1").unwrap().restore_failed);
    assert!(until(0).library.cards.is_empty());
    assert!(crate::features::migration::native::undo_id().is_none());
    // Undoing again changes nothing.
    assert_eq!(host.undo("live-1").unwrap().undone, 0);

    // A change made after the import is never overwritten by an undo.
    let candidate = preview(&mut host, &backup(fx.dir.path(), false, false));
    host.commit("live-2", &candidate, &selected_of(&candidate))
        .unwrap();
    until(2);
    let mine = fx.dir.path().join("mine.yaml");
    std::fs::write(&mine, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
    svc.send(Message::Pick(mine)).unwrap();
    until(3);
    let error = host.undo("live-2").unwrap_err();
    assert_eq!(error.code, "host_undo_stale");
    assert_eq!(until(3).library.cards.len(), 3);
    assert!(crate::features::migration::native::undo_id().is_some());

    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
}
