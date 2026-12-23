//! State-machine, persistence, recovery and adapter boundary tests.
//! They use a synthetic host only and never touch the network or real user files.
use super::engine;
use super::store::{self, FAIL_NEXT_SAVE};
use super::types::{Persisted, TxRecord};
use super::*;
use crate::features::common::{
    Diagnostic, FeatureCommand, FeaturePhase, FeatureReply, RequestEnvelope, Severity,
};
use serde_json::{Value, json};
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tempfile::tempdir;

static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
pub(crate) fn lock() -> MutexGuard<'static, ()> {
    TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
struct MockHost {
    state: Arc<Mutex<MockState>>,
}

#[derive(Clone)]
struct MockState {
    candidate: SourceCandidate,
    preview_error: Option<HostError>,
    validation: ValidationReport,
    validation_error: Option<HostError>,
    commit: CommitReport,
    commit_error: Option<HostError>,
    resume: CommitReport,
    resume_error: Option<HostError>,
    retry: CommitReport,
    retry_error: Option<HostError>,
    undo: UndoReport,
    undo_error: Option<HostError>,
    calls: Vec<String>,
    previews: Vec<(SourceKind, String)>,
    panic_commit: bool,
    fail_completion_save: bool,
}

fn choice(id: &str, category: Category, default_selected: bool) -> Choice {
    Choice {
        exclusive_group: String::new(),
        id: id.into(),
        label: format!("Label {id}"),
        detail: format!("Detail {id}"),
        category,
        default_selected,
        danger: false,
        disabled: false,
        requires: Vec::new(),
        takeover: false,
    }
}

fn candidate() -> SourceCandidate {
    let mut profile = choice("profile", Category::Subscription, true);
    profile.detail = "synthetic detail".into();
    let mut routing = choice("routing", Category::Group, true);
    routing.requires = vec!["profile".into()];
    let mut danger = choice("danger", Category::Preference, false);
    danger.danger = true;
    let mut locked = choice("locked", Category::Network, true);
    locked.disabled = true;
    let mut takeover = choice("takeover", Category::Network, true);
    takeover.takeover = true;
    SourceCandidate {
        name: "fixture-source-name".into(),
        source: SourceKind::GenericYaml,
        bridge: json!({ "bridge_secret": "bridge-secret-sentinel" }),
        revision: 7,
        fingerprint: "fingerprint-sentinel".into(),
        choices: vec![
            profile,
            routing,
            choice("extra", Category::Enhancement, false),
            danger,
            locked,
            takeover,
        ],
        diagnostics: vec![Diagnostic::new(
            "fixture_warning",
            "profile",
            Severity::Warning,
            "fixture warning",
        )],
        snapshot_only: false,
        takeover_available: false,
    }
}

impl MockHost {
    fn new() -> Self {
        let report = ValidationReport {
            passed: true,
            checked: 2,
            total: Some(2),
            phases: Vec::new(),
            diagnostics: Vec::new(),
            loopback: LoopbackStatus::Passed,
        };
        let commit = CommitReport {
            imported: 2,
            skipped: 0,
            loopback_validated: true,
            restore_failed: false,
            restore_error_code: None,
            takeover_available: false,
            undo_available: true,
            activated: true,
            profile_id: Some("fixture-profile".into()),
            profile_digest: Some("fixture-digest".into()),
            profile_revision: 1,
        };
        Self {
            state: Arc::new(Mutex::new(MockState {
                candidate: candidate(),
                preview_error: None,
                validation: report,
                validation_error: None,
                commit: commit.clone(),
                commit_error: None,
                resume: commit.clone(),
                resume_error: None,
                retry: commit,
                retry_error: None,
                undo: UndoReport {
                    undone: 1,
                    restore_failed: false,
                },
                undo_error: None,
                calls: Vec::new(),
                previews: Vec::new(),
                panic_commit: false,
                fail_completion_save: false,
            })),
        }
    }
    fn with<R>(&self, f: impl FnOnce(&mut MockState) -> R) -> R {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn calls(&self) -> Vec<String> {
        self.with(|s| s.calls.clone())
    }
}

impl OnboardingHost for MockHost {
    fn preview(&mut self, request: &SourceRequest) -> Result<SourceCandidate, HostError> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.push("preview".into());
        s.previews
            .push((request.source, request.input.clone().unwrap_or_default()));
        if let Some(e) = s.preview_error.clone() {
            return Err(e);
        }
        Ok(s.candidate.clone())
    }
    fn validate(
        &mut self,
        _: &SourceCandidate,
        _: &[String],
        progress: &mut dyn FnMut(ValidationProgress),
    ) -> Result<ValidationReport, HostError> {
        let report = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.calls.push("validate".into());
            if let Some(e) = s.validation_error.clone() {
                return Err(e);
            }
            s.validation.clone()
        };
        progress(ValidationProgress {
            phase: FeaturePhase::Fetch,
            label: "fixture fetch".into(),
            checked: 1,
            total: Some(2),
        });
        progress(ValidationProgress {
            phase: FeaturePhase::Validate,
            label: "fixture validate".into(),
            checked: 2,
            total: Some(2),
        });
        Ok(report)
    }
    fn commit(
        &mut self,
        tx_id: &str,
        _: &SourceCandidate,
        _: &[String],
    ) -> Result<CommitReport, HostError> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.push(format!("commit:{tx_id}"));
        if s.panic_commit {
            drop(s);
            panic!("synthetic interruption after write-ahead marker");
        }
        if let Some(e) = s.commit_error.clone() {
            return Err(e);
        }
        if s.fail_completion_save {
            s.fail_completion_save = false;
            FAIL_NEXT_SAVE.store(true, Ordering::SeqCst);
        }
        Ok(s.commit.clone())
    }
    fn resume(&mut self, tx_id: &str) -> Result<CommitReport, HostError> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.push(format!("resume:{tx_id}"));
        if let Some(e) = s.resume_error.clone() {
            return Err(e);
        }
        Ok(s.resume.clone())
    }
    fn retry(&mut self, tx_id: &str) -> Result<CommitReport, HostError> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.push(format!("retry:{tx_id}"));
        if let Some(e) = s.retry_error.clone() {
            return Err(e);
        }
        Ok(s.retry.clone())
    }
    fn undo(&mut self, tx_id: &str) -> Result<UndoReport, HostError> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.push(format!("undo:{tx_id}"));
        if let Some(e) = s.undo_error.clone() {
            return Err(e);
        }
        Ok(s.undo.clone())
    }
    fn discard_transaction(&mut self, tx_id: &str) -> Result<(), HostError> {
        self.with(|s| s.calls.push(format!("discard:{tx_id}")));
        Ok(())
    }
}

fn snapshot_value() -> Snapshot {
    serde_json::from_value(super::snapshot()).expect("snapshot must decode")
}

fn start(dir: &Path, host: &MockHost, open: bool) {
    engine::set_observer(None);
    super::install_host(Box::new(host.clone()));
    engine::init_with(dir, open);
}

fn send_with(id: &str, base: u64, action: &str, payload: Value) -> FeatureReply {
    super::handle(FeatureCommand::new(
        "onboarding",
        action,
        RequestEnvelope::new(id, Some("fixture-profile".into()), base),
        payload,
    ))
}
fn send(action: &str, payload: Value) -> FeatureReply {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    send_with(
        &format!("fixture-request-{id}"),
        snapshot_value().revision,
        action,
        payload,
    )
}
fn code(reply: &FeatureReply) -> String {
    reply
        .diagnostics
        .first()
        .map(|d| d.code.clone())
        .unwrap_or_default()
}
fn assert_code(reply: &FeatureReply, expected: &str) {
    assert!(!reply.ok, "expected failure {expected}");
    assert_eq!(
        code(reply),
        expected,
        "unexpected error code; diagnostics={:?}",
        reply.diagnostics
    );
}
fn write_state(dir: &Path, state: &Persisted) {
    std::fs::write(
        store::state_path(dir),
        serde_json::to_vec_pretty(state).unwrap(),
    )
    .unwrap();
}
fn choose_default() {
    let r = send(
        "choose_source",
        json!({ "source": "generic_yaml", "input": "fixture-input" }),
    );
    assert!(r.ok, "choose_source failed: {}", code(&r));
}
fn review_default() -> String {
    choose_default();
    let r = send("review", json!({}));
    assert!(r.ok, "review failed: {}", code(&r));
    let s = snapshot_value();
    let view = s.review.expect("review view");
    assert!(
        view.ready,
        "fixture review must be ready: {:?}",
        view.blockers
    );
    view.digest
}
fn validate_default() -> String {
    let digest = review_default();
    let r = send("validate", json!({ "digest": digest }));
    assert!(r.ok, "validate failed: {}", code(&r));
    assert!(snapshot_value().validation.expect("validation view").passed);
    digest
}

#[test]
fn startup_fresh_is_auto_presented_and_reopening_does_not_repeat() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.startup, s.auto_present, s.revision),
        (Stage::Welcome, Some(StartupKind::Fresh), true, 0)
    );
    assert!(host.calls().is_empty());
    let text = std::fs::read_to_string(store::state_path(tmp.path())).unwrap();
    let disk: Persisted = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (disk.stage, disk.presented, disk.revision),
        (Stage::Welcome, true, 0)
    );
    assert!(text.contains("\"presented\":true") || text.contains("\"presented\": true"));
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.startup, s.auto_present),
        (Stage::Welcome, Some(StartupKind::Resumed), false)
    );
}

#[test]
fn startup_silent_does_not_claim_fresh_until_window_opens() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, false);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.startup, s.auto_present),
        (Stage::Welcome, Some(StartupKind::Silent), false)
    );
    assert!(
        !store::state_path(tmp.path()).exists(),
        "silent startup must not create marker"
    );
    start(tmp.path(), &host, true);
    assert_eq!(snapshot_value().startup, Some(StartupKind::Fresh));
    assert!(store::state_path(tmp.path()).exists());
}

#[test]
fn existing_user_is_upgraded_without_any_onboarding_write() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    std::fs::write(tmp.path().join("files.json"), r#"{ "profiles": [] }"#).unwrap();
    let before = std::fs::read(tmp.path().join("files.json")).unwrap();
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.startup, s.skipped, s.auto_present),
        (Stage::Skipped, Some(StartupKind::Upgraded), true, false)
    );
    assert!(!store::state_path(tmp.path()).exists());
    assert_eq!(
        std::fs::read(tmp.path().join("files.json")).unwrap(),
        before
    );
    assert!(host.calls().is_empty());
}

#[test]
fn corrupt_preferences_are_not_rewritten_and_allow_only_recovery_actions() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    let prefs = tmp.path().join("files.json");
    std::fs::write(&prefs, b"{not valid").unwrap();
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Recovery);
    assert_eq!(s.startup, Some(StartupKind::CorruptPrefs));
    assert_eq!(s.recovery, Some(RecoveryKind::CorruptPrefs));
    assert_eq!(std::fs::read(&prefs).unwrap(), b"{not valid");
    assert!(!store::state_path(tmp.path()).exists());
    assert_code(&send("begin", json!({})), "invalid_transition");
    assert_code(
        &send(
            "choose_source",
            json!({ "source": "generic_yaml", "input": "x" }),
        ),
        "invalid_transition",
    );
    assert_eq!(std::fs::read(&prefs).unwrap(), b"{not valid");
    let r = send("skip", json!({}));
    assert!(r.ok);
    assert_eq!(snapshot_value().stage, Stage::Skipped);
    start(tmp.path(), &host, true);
    assert_eq!(snapshot_value().startup, Some(StartupKind::Skipped));
    assert_eq!(std::fs::read(&prefs).unwrap(), b"{not valid");
}

#[test]
fn corrupt_or_unsupported_state_recovers_without_side_effects() {
    let _g = lock();
    for bad in [
        b"{broken".as_slice(),
        br#"{"schema":99,"stage":"welcome"}"#.as_slice(),
    ] {
        let tmp = tempdir().unwrap();
        let host = MockHost::new();
        std::fs::write(store::state_path(tmp.path()), bad).unwrap();
        start(tmp.path(), &host, true);
        let s = snapshot_value();
        assert_eq!(
            (s.stage, s.startup, s.recovery),
            (
                Stage::Recovery,
                Some(StartupKind::CorruptState),
                Some(RecoveryKind::CorruptState)
            )
        );
        assert_eq!(std::fs::read(store::state_path(tmp.path())).unwrap(), bad);
        assert_code(
            &send(
                "choose_source",
                json!({ "source": "generic_yaml", "input": "x" }),
            ),
            "invalid_transition",
        );
        assert_code(&send("retry", json!({})), "invalid_transition");
        assert!(send("recheck", json!({})).ok);
        assert_eq!(std::fs::read(store::state_path(tmp.path())).unwrap(), bad);
    }
}

#[test]
fn unreadable_state_path_becomes_unreadable_recovery() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    std::fs::create_dir(store::state_path(tmp.path())).unwrap();
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Recovery);
    assert_eq!(s.startup, Some(StartupKind::Unreadable));
    assert_eq!(s.recovery, Some(RecoveryKind::Unreadable));
    assert!(store::state_path(tmp.path()).is_dir());
}

#[test]
fn interrupted_setup_resumes_at_source_and_clears_stale_selection() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    let p = Persisted {
        schema: types::SCHEMA,
        revision: 9,
        stage: Stage::Review,
        presented: true,
        skipped: false,
        completion_version: 0,
        source: Some(SourceKind::Url),
        selection: vec!["profile".into()],
        tx: None,
        result: None,
        seen: vec!["old".into()],
        error: None,
    };
    write_state(tmp.path(), &p);
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.revision, s.startup),
        (Stage::Source, 10, Some(StartupKind::Resumed))
    );
    assert_eq!(s.notice.as_deref(), Some("resume_select_source"));
    assert!(s.source.is_none() && s.choices.is_empty() && s.selected == 0);
    assert!(host.calls().is_empty());
    let disk: Persisted =
        serde_json::from_slice(&std::fs::read(store::state_path(tmp.path())).unwrap()).unwrap();
    assert_eq!(disk.stage, Stage::Source);
    assert!(disk.selection.is_empty());
    assert!(disk.seen.contains(&"old".into()));
}

#[test]
fn source_input_validation_never_calls_adapter_and_cancel_changes_nothing() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let before = std::fs::read(store::state_path(tmp.path())).unwrap();
    assert_code(
        &send(
            "choose_source",
            json!({ "source": "not_a_source", "input": "x" }),
        ),
        "invalid_source",
    );
    assert_code(
        &send("choose_source", json!({ "source": "generic_yaml" })),
        "missing_input",
    );
    assert_code(
        &send(
            "choose_source",
            json!({ "source": "generic_yaml", "input": "   " }),
        ),
        "missing_input",
    );
    assert_code(
        &send(
            "choose_source",
            json!({ "source": "generic_yaml", "input": 42 }),
        ),
        "invalid_payload",
    );
    assert_code(
        &send(
            "choose_source",
            json!({ "source": "generic_yaml", "input": "ok\u{0}bad" }),
        ),
        "invalid_input",
    );
    assert_code(
        &send(
            "choose_source",
            json!({ "source": "generic_yaml", "input": "x".repeat(8193) }),
        ),
        "input_too_long",
    );
    let mut command = FeatureCommand::new(
        "onboarding",
        "choose_source",
        RequestEnvelope::new("cancel-envelope", None, 0),
        json!({ "source": "generic_yaml", "input": "x" }),
    );
    command.envelope.cancelled = true;
    assert_code(&super::handle(command), "cancelled");
    assert_code(
        &send_with(
            "stale-one",
            999,
            "choose_source",
            json!({ "source": "generic_yaml", "input": "x" }),
        ),
        "stale_revision",
    );
    let wrong = super::handle(FeatureCommand::new(
        "other",
        "choose_source",
        RequestEnvelope::new("wrong-module", None, 0),
        json!({ "source": "generic_yaml", "input": "x" }),
    ));
    assert_code(&wrong, "invalid_module");
    assert!(host.calls().is_empty());
    assert_eq!(snapshot_value().revision, 0);
    assert_eq!(
        std::fs::read(store::state_path(tmp.path())).unwrap(),
        before
    );
}

#[test]
fn source_preview_can_retry_and_mismatched_source_is_rejected() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    host.with(|s| s.preview_error = Some(HostError::new("fixture_unavailable", true)));
    let r = send(
        "choose_source",
        json!({ "source": "generic_yaml", "input": "bad-first" }),
    );
    assert_code(&r, "fixture_unavailable");
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.revision, s.error.as_ref().unwrap().retryable),
        (Stage::Welcome, 0, true)
    );
    assert_eq!(s.error.unwrap().code, "fixture_unavailable");
    host.with(|s| s.preview_error = None);
    let r = send(
        "choose_source",
        json!({ "source": "generic_yaml", "input": "  fixture retry  " }),
    );
    assert!(r.ok, "{}", code(&r));
    assert_eq!(
        host.with(|s| s.previews.last().cloned().unwrap()).1,
        "fixture retry"
    );
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Select);
    assert!(s.error.is_none());
    host.with(|s| s.candidate.source = SourceKind::FlClash);
    let r = send(
        "choose_source",
        json!({ "source": "generic_yaml", "input": "second" }),
    );
    assert_code(&r, "adapter_source_mismatch");
    let s = snapshot_value();
    assert_eq!(
        s.stage,
        Stage::Select,
        "a failed replacement leaves the current selection in place"
    );
    assert_eq!(s.error.unwrap().code, "adapter_source_mismatch");
}

#[test]
fn defaults_drop_takeover_and_warn_while_danger_needs_explicit_opt_in() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    choose_default();
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.selected, s.source),
        (Stage::Select, 2, Some(SourceKind::GenericYaml))
    );
    assert_eq!(s.candidate_name.as_deref(), Some("fixture-source-name"));
    assert!(!s.choices.iter().any(|c| c.id == "takeover"));
    assert!(
        s.candidate_diagnostics
            .iter()
            .any(|d| d.code == "takeover_choice_blocked")
    );
    assert!(
        s.choices
            .iter()
            .find(|c| c.id == "locked")
            .is_some_and(|c| !c.enabled)
    );
    assert!(
        s.choices
            .iter()
            .find(|c| c.id == "danger")
            .is_some_and(|c| !c.selected && c.danger)
    );
    assert!(
        s.choices
            .iter()
            .find(|c| c.id == "profile")
            .is_some_and(|c| c.selected)
    );
    let disk = std::fs::read_to_string(store::state_path(tmp.path())).unwrap();
    assert!(!disk.contains("fixture-source-name"));
    assert!(!disk.contains("fingerprint-sentinel"));
    assert!(!disk.contains("bridge-secret-sentinel"));
    assert!(!disk.contains("fixture-input"));
}

#[test]
fn selection_dependencies_cascade_and_review_digest_invalidates_on_change() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    choose_default();
    let first = review_default();
    assert_eq!(first.len(), 64);
    assert!(
        snapshot_value()
            .review
            .unwrap()
            .warnings
            .iter()
            .any(|d| d.code == "fixture_warning")
    );
    // Return to Select, uncheck the parent, then check that the dependant is off and disabled.
    assert!(send("back", json!({})).ok);
    let r = send(
        "set_selection",
        json!({ "id": "profile", "selected": false }),
    );
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!(s.selected, 0);
    let routing = s.choices.iter().find(|c| c.id == "routing").unwrap();
    assert!(!routing.selected && !routing.enabled);
    assert_code(
        &send(
            "set_selection",
            json!({ "id": "routing", "selected": true }),
        ),
        "requires_parent",
    );
    assert_code(
        &send("set_selection", json!({ "id": "locked", "selected": true })),
        "choice_locked",
    );
    assert_code(
        &send("set_selection", json!({ "id": "nope", "selected": true })),
        "unknown_choice",
    );
    assert_code(
        &send(
            "set_selection",
            json!({ "id": "profile", "selected": "yes" }),
        ),
        "invalid_payload",
    );
    let r = send("review", json!({}));
    assert!(r.ok);
    let s = snapshot_value();
    let view = s.review.unwrap();
    assert!(!view.ready && view.blockers.iter().any(|d| d.code == "selection_empty"));
    assert_code(
        &send("validate", json!({ "digest": view.digest })),
        "stale_confirmation",
    );
    assert!(send("back", json!({})).ok);
    assert!(
        send(
            "set_selection",
            json!({ "id": "profile", "selected": true })
        )
        .ok
    );
    assert!(
        send(
            "set_selection",
            json!({ "id": "routing", "selected": true })
        )
        .ok
    );
    let r = send("set_selection", json!({ "id": "danger", "selected": true }));
    assert!(r.ok);
    let r = send("review", json!({}));
    assert!(r.ok, "{}", code(&r));
    let second = snapshot_value().review.unwrap().digest;
    assert_ne!(first, second, "digest must cover selected ids");
    let view = snapshot_value().review.unwrap();
    assert!(
        view.warnings
            .iter()
            .any(|d| d.code == "danger_option_selected")
    );
    assert_code(
        &send("validate", json!({ "digest": first })),
        "stale_confirmation",
    );
    assert!(send("validate", json!({ "digest": second })).ok);
    assert!(snapshot_value().validation.unwrap().passed);
    assert!(send("back", json!({})).ok);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Review);
    assert!(s.validation.is_none());
    assert_code(
        &send("commit", json!({ "digest": second })),
        "invalid_transition",
    );
}

#[test]
fn snapshot_limited_candidate_warns_but_can_still_be_reviewed() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    host.with(|s| s.candidate.snapshot_only = true);
    start(tmp.path(), &host, true);
    let _ = review_default();
    let s = snapshot_value();
    let view = s.review.unwrap();
    assert!(view.ready);
    assert!(
        view.warnings
            .iter()
            .any(|d| d.code == "snapshot_update_limits")
    );
    assert!(s.snapshot_only);
}

#[test]
fn blocking_diagnostic_makes_review_not_ready_and_inconsistent_pass_is_rejected() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    host.with(|s| {
        s.candidate.diagnostics.push(Diagnostic::new(
            "fixture_blocking",
            "profile",
            Severity::Blocking,
            "fix this",
        ))
    });
    choose_default();
    assert!(send("review", json!({})).ok);
    let view = snapshot_value().review.unwrap();
    assert!(!view.ready);
    assert!(view.blockers.iter().any(|d| d.code == "fixture_blocking"));
    assert_code(
        &send("validate", json!({ "digest": view.digest })),
        "stale_confirmation",
    );
    // A clean review with a host report that contradicts its own blocking diagnostic is rejected.
    host.with(|s| {
        s.candidate = candidate();
        s.validation.diagnostics.push(Diagnostic::new(
            "fixture_blocking",
            "profile",
            Severity::Blocking,
            "fix this",
        ));
    });
    assert!(send("back", json!({})).ok);
    choose_default();
    let digest = review_default();
    let r = send("validate", json!({ "digest": digest }));
    assert!(r.ok);
    let s = snapshot_value();
    let v = s.validation.unwrap();
    assert!(
        !v.passed
            && v.diagnostics
                .iter()
                .any(|d| d.code == "validation_inconsistent")
    );
    assert_eq!(s.error.unwrap().code, "fixture_blocking");
    assert_code(
        &send("commit", json!({ "digest": digest })),
        "validation_required",
    );
    host.with(|s| s.validation.diagnostics.clear());
    let r = send("validate", json!({ "digest": digest }));
    assert!(r.ok, "{}", code(&r));
    assert!(snapshot_value().validation.unwrap().passed);
}

#[test]
fn failed_validation_can_retry_without_returning_to_review() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    host.with(|s| {
        s.validation.passed = false;
        s.validation.checked = 1;
        s.validation.total = Some(4);
        s.validation.loopback = LoopbackStatus::Failed;
        let mut d = Diagnostic::new(
            "fixture_loopback",
            "loopback",
            Severity::Error,
            "fixture probe failed",
        );
        d.retryable = true;
        s.validation.diagnostics.push(d);
    });
    start(tmp.path(), &host, true);
    let digest = review_default();
    let r = send("validate", json!({ "digest": digest }));
    assert!(r.ok);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Validate);
    let v = s.validation.unwrap();
    assert!(!v.passed && v.loopback == LoopbackStatus::Failed && v.checked == 1);
    assert_eq!(s.error.as_ref().unwrap().code, "fixture_loopback");
    assert!(s.error.unwrap().retryable);
    assert_code(
        &send("commit", json!({ "digest": digest })),
        "validation_required",
    );
    host.with(|s| {
        s.validation = ValidationReport {
            passed: true,
            checked: 2,
            total: Some(2),
            phases: Vec::new(),
            diagnostics: Vec::new(),
            loopback: LoopbackStatus::Passed,
        };
    });
    assert_code(
        &send("validate", json!({ "digest": "wrong" })),
        "stale_confirmation",
    );
    let r = send("validate", json!({ "digest": digest }));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert!(s.validation.unwrap().passed && s.error.is_none());
    assert_eq!(s.notice.as_deref(), Some("validated"));
}

#[test]
fn validation_host_error_is_retryable_and_observer_sees_progress() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = review_default();
    host.with(|s| s.validation_error = Some(HostError::new("fixture_validation_busy", true)));
    let r = send("validate", json!({ "digest": digest }));
    assert_code(&r, "fixture_validation_busy");
    let s = snapshot_value();
    let v = s.validation.unwrap();
    assert!(!v.running && !v.passed);
    assert!(
        v.diagnostics
            .iter()
            .any(|d| d.code == "fixture_validation_busy" && d.retryable)
    );
    assert_eq!(s.error.unwrap().code, "fixture_validation_busy");
    host.with(|s| s.validation_error = None);
    let count = engine::test_observer_counting();
    let r = send("validate", json!({ "digest": digest }));
    assert!(r.ok, "{}", code(&r));
    assert_eq!(count.load(Ordering::SeqCst), 2);
    engine::set_observer(None);
    let s = snapshot_value();
    let v = s.validation.unwrap();
    assert!(v.passed && v.phases.len() == 2 && v.checked == 2 && v.total == Some(2));
}

#[test]
fn commit_is_single_use_persists_minimal_state_and_undoes_once() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    let before_commit = snapshot_value().revision;
    let cmd = FeatureCommand::new(
        "onboarding",
        "commit",
        RequestEnvelope::new("commit-once", None, before_commit),
        json!({ "digest": digest }),
    );
    let r = super::handle(cmd.clone());
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_status, s.completion_version),
        (Stage::Result, Some(TxStatus::Completed), 1)
    );
    let tx = s.tx_id.clone().expect("tx id");
    let result = s.result.clone().expect("result");
    assert_eq!(
        (result.imported, result.undo_available, result.undone),
        (2, true, false)
    );
    assert_eq!(s.notice.as_deref(), Some("imported"));
    let calls = host.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("commit:")).count(), 1);
    assert!(calls.contains(&format!("commit:{tx}")));
    assert_code(&super::handle(cmd), "duplicate_request");
    assert_code(
        &send("commit", json!({ "digest": digest })),
        "invalid_transition",
    );
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c.starts_with("commit:"))
            .count(),
        1
    );
    let text = std::fs::read_to_string(store::state_path(tmp.path())).unwrap();
    for secret in [
        "fixture-source-name",
        "fingerprint-sentinel",
        "bridge-secret-sentinel",
        "fixture-input",
        "fixture fetch",
    ] {
        assert!(
            !text.contains(secret),
            "sensitive or transient text persisted: {secret}"
        );
    }
    let disk: Persisted = serde_json::from_str(&text).unwrap();
    assert_eq!(disk.stage, Stage::Result);
    assert_eq!(disk.tx.as_ref().unwrap().id, tx);
    let r = send("undo", json!({}));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!(s.tx_status, Some(TxStatus::Undone));
    let result = s.result.unwrap();
    assert!(result.undone && !result.undo_available);
    assert_eq!(s.notice.as_deref(), Some("undone"));
    assert_code(&send("undo", json!({})), "undo_unavailable");
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c.starts_with("undo:"))
            .count(),
        1
    );
    // A user can deliberately start over after a completed import; the new pass clears the old result.
    assert!(send("begin", json!({})).ok);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_id, s.completion_version),
        (Stage::Source, None, 0)
    );
    assert!(s.result.is_none());
}

#[test]
fn undo_failure_keeps_result_and_can_be_retried() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    assert!(send("commit", json!({ "digest": digest })).ok);
    host.with(|s| s.undo_error = Some(HostError::new("fixture_undo_busy", true)));
    let r = send("undo", json!({}));
    assert_code(&r, "fixture_undo_busy");
    let s = snapshot_value();
    let result = s.result.clone().unwrap();
    assert!(!result.undone && result.undo_available);
    assert_eq!(result.undo_error_code.as_deref(), Some("fixture_undo_busy"));
    assert_eq!(s.error.unwrap().code, "fixture_undo_busy");
    host.with(|s| {
        s.undo_error = None;
        s.undo = UndoReport {
            undone: 0,
            restore_failed: true,
        };
    });
    let r = send("undo", json!({}));
    assert!(r.ok);
    let s = snapshot_value();
    assert_eq!(s.notice.as_deref(), Some("undo_restore_failed"));
    let result = s.result.clone().unwrap();
    assert!(!result.undone && result.undo_available);
    assert_eq!(result.undo_error_code.as_deref(), Some("restore_failed"));
    assert_eq!(s.error.unwrap().code, "restore_failed");
    host.with(|s| {
        s.undo = UndoReport {
            undone: 1,
            restore_failed: false,
        }
    });
    let r = send("undo", json!({}));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert!(s.result.unwrap().undone);
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c.starts_with("undo:"))
            .count(),
        3
    );
}

#[test]
fn failed_commit_is_retried_with_the_same_transaction_id() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| s.commit_error = Some(HostError::new("fixture_commit_busy", true)));
    let r = send("commit", json!({ "digest": digest }));
    assert_code(&r, "fixture_commit_busy");
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_status),
        (Stage::Error, Some(TxStatus::Failed))
    );
    assert_eq!(s.notice.as_deref(), Some("commit_failed"));
    let tx = s.tx_id.clone().unwrap();
    host.with(|s| s.commit_error = None);
    let r = send("retry", json!({}));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!(
        (
            s.stage,
            s.tx_status,
            s.tx_id.as_deref(),
            s.notice.as_deref()
        ),
        (
            Stage::Result,
            Some(TxStatus::Completed),
            Some(tx.as_str()),
            Some("imported")
        )
    );
    let calls = host.calls();
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("commit:")).count(),
        1,
        "retry must never start a new commit"
    );
    assert_eq!(
        calls
            .iter()
            .filter(|c| **c == format!("retry:{tx}"))
            .count(),
        1
    );
}

#[test]
fn restart_after_failed_commit_keeps_the_transaction_for_retry() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| s.commit_error = Some(HostError::new("fixture_commit_busy", true)));
    assert_code(
        &send("commit", json!({ "digest": digest })),
        "fixture_commit_busy",
    );
    let tx = snapshot_value().tx_id.unwrap();
    host.with(|s| s.commit_error = None);
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_status.as_ref()),
        (Stage::Error, Some(&TxStatus::Failed))
    );
    assert_eq!(s.tx_id.as_deref(), Some(tx.as_str()));
    assert!(s.candidate_name.is_none() && s.choices.is_empty());
    let r = send("retry", json!({}));
    assert!(r.ok, "{}", code(&r));
    assert_eq!(snapshot_value().tx_status, Some(TxStatus::Completed));
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c.starts_with("retry:"))
            .count(),
        1
    );
}

#[test]
fn crash_between_write_ahead_marker_and_commit_resumes_same_transaction() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| s.panic_commit = true);
    let rev = snapshot_value().revision;
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        super::handle(FeatureCommand::new(
            "onboarding",
            "commit",
            RequestEnvelope::new("crash-commit", None, rev),
            json!({ "digest": digest }),
        ));
    }));
    assert!(result.is_err(), "synthetic commit must interrupt");
    let tx = snapshot_value().tx_id.unwrap();
    assert_eq!(snapshot_value().stage, Stage::Commit);
    assert!(snapshot_value().busy);
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c.starts_with("commit:"))
            .count(),
        1
    );
    host.with(|s| s.panic_commit = false);
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.startup, s.recovery, s.tx_status),
        (
            Stage::Result,
            Some(StartupKind::Unfinished),
            None,
            Some(TxStatus::Completed)
        )
    );
    assert_eq!(s.tx_id.as_deref(), Some(tx.as_str()));
    let calls = host.calls();
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("commit:")).count(),
        1,
        "resume must not commit again"
    );
    assert_eq!(
        calls
            .iter()
            .filter(|c| **c == format!("resume:{tx}"))
            .count(),
        1
    );
}

#[test]
fn resume_failure_keeps_commit_marker_and_can_be_resumed_again() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let tx_state = Persisted {
        schema: types::SCHEMA,
        revision: 20,
        stage: Stage::Commit,
        presented: true,
        skipped: false,
        completion_version: 0,
        source: None,
        selection: Vec::new(),
        tx: Some(TxRecord {
            id: "tx-resume-fixture".into(),
            status: TxStatus::Committing,
            result: None,
        }),
        result: None,
        seen: Vec::new(),
        error: None,
    };
    write_state(tmp.path(), &tx_state);
    host.with(|s| s.resume_error = Some(HostError::new("fixture_resume_busy", true)));
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.startup, s.recovery, s.tx_status),
        (
            Stage::Recovery,
            Some(StartupKind::Unfinished),
            Some(RecoveryKind::UnfinishedTransaction),
            Some(TxStatus::Committing)
        )
    );
    assert_eq!(s.error.as_ref().unwrap().code, "fixture_resume_busy");
    let rev = s.revision;
    host.with(|s| s.resume_error = None);
    let r = send("retry", json!({}));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_status, s.tx_id.as_deref()),
        (
            Stage::Result,
            Some(TxStatus::Completed),
            Some("tx-resume-fixture")
        )
    );
    assert!(s.revision > rev);
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c == &"resume:tx-resume-fixture")
            .count(),
        2
    );
    assert!(host.calls().iter().all(|c| !c.starts_with("commit:")));
}

#[test]
fn missing_completion_marker_save_resumes_from_durable_commit_marker() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| s.fail_completion_save = true);
    let r = send("commit", json!({ "digest": digest }));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!(s.notice.as_deref(), Some("completion_pending"));
    assert_eq!(s.stage, Stage::Result);
    assert_eq!(s.tx_status, Some(TxStatus::Completed));
    let tx = s.tx_id.unwrap();
    let disk: Persisted =
        serde_json::from_slice(&std::fs::read(store::state_path(tmp.path())).unwrap()).unwrap();
    assert_eq!(disk.stage, Stage::Commit);
    assert_eq!(disk.tx.as_ref().unwrap().status, TxStatus::Committing);
    assert!(disk.result.is_none());
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_status, s.tx_id.as_deref()),
        (Stage::Result, Some(TxStatus::Completed), Some(tx.as_str()))
    );
    assert_eq!(s.startup, Some(StartupKind::Unfinished));
    let calls = host.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("commit:")).count(), 1);
    assert_eq!(
        calls
            .iter()
            .filter(|c| **c == format!("resume:{tx}"))
            .count(),
        1
    );
}

#[test]
fn restore_failure_is_reported_and_retry_finishes_the_same_transaction() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| {
        s.commit.restore_failed = true;
        s.commit.restore_error_code = Some("fixture_restore".into());
    });
    let r = send("commit", json!({ "digest": digest }));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!((s.stage, s.completion_version), (Stage::Result, 0));
    assert_eq!(s.notice.as_deref(), Some("restore_failed"));
    let result = s.result.clone().unwrap();
    assert!(result.restore_failed && result.undo_available);
    let tx = s.tx_id.unwrap();
    assert_code(&send("begin", json!({})), "invalid_transition");
    let r = send("retry", json!({}));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert_eq!(
        (
            s.completion_version,
            s.tx_status.as_ref(),
            s.tx_id.as_deref(),
            s.notice.as_deref()
        ),
        (
            1,
            Some(&TxStatus::Completed),
            Some(tx.as_str()),
            Some("imported")
        )
    );
    assert!(!s.result.unwrap().restore_failed);
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| **c == format!("retry:{tx}"))
            .count(),
        1
    );
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c.starts_with("commit:"))
            .count(),
        1
    );
}

#[test]
fn skipping_is_persisted_and_begin_only_reopens_after_completion_or_skip() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let r = send("skip", json!({}));
    assert!(r.ok);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.skipped, s.notice.as_deref()),
        (Stage::Skipped, true, Some("skipped"))
    );
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.startup, s.stage, s.skipped),
        (Some(StartupKind::Skipped), Stage::Skipped, true)
    );
    assert_code(
        &send(
            "choose_source",
            json!({ "source": "generic_yaml", "input": "x" }),
        ),
        "invalid_transition",
    );
    assert!(send("begin", json!({})).ok);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.skipped, s.tx_id, s.notice.as_deref()),
        (Stage::Source, false, None, Some("choose_source"))
    );
    assert!(send("choose_source", json!({ "source": "skip" })).ok);
    assert_eq!(snapshot_value().stage, Stage::Skipped);
}

#[test]
fn back_navigation_only_moves_one_completed_step_at_a_time() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    assert_code(&send("back", json!({})), "invalid_transition");
    assert!(send("begin", json!({})).ok);
    assert_eq!(snapshot_value().stage, Stage::Source);
    assert!(send("back", json!({})).ok);
    assert_eq!(snapshot_value().stage, Stage::Welcome);
    choose_default();
    assert!(send("back", json!({})).ok);
    assert_eq!(snapshot_value().stage, Stage::Source);
    let _ = review_default();
    assert!(send("back", json!({})).ok);
    assert_eq!(snapshot_value().stage, Stage::Select);
    let digest = snapshot_value().review.map(|r| r.digest);
    assert!(digest.is_none());
}

#[test]
fn failed_commit_error_survives_restart_and_error_can_leave_to_source() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| s.commit_error = Some(HostError::new("fixture_commit_busy", true)));
    assert_code(
        &send("commit", json!({ "digest": digest })),
        "fixture_commit_busy",
    );
    assert_eq!(
        snapshot_value().error.as_ref().map(|e| e.code.as_str()),
        Some("fixture_commit_busy")
    );
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_status),
        (Stage::Error, Some(TxStatus::Failed))
    );
    assert_eq!(s.error.as_ref().unwrap().code, "fixture_commit_busy");
    assert!(s.error.as_ref().unwrap().retryable);
    let tx = s.tx_id.clone();
    // Leaving Error is allowed only after leaving the failed transaction; no new commit happens.
    assert!(send("back", json!({})).ok);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Source);
    assert!(s.tx_id.is_none() && s.error.is_none());
    let calls = host.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("commit:")).count(), 1);
    assert_eq!(calls.iter().filter(|c| c.starts_with("retry:")).count(), 0);
    assert!(tx.is_some());
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!((s.stage, s.error.is_none()), (Stage::Source, true));
}

#[test]
fn completion_pending_can_save_again_without_repeating_import_or_resume() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| s.fail_completion_save = true);
    assert!(send("commit", json!({ "digest": digest })).ok);
    let s = snapshot_value();
    assert_eq!(s.notice.as_deref(), Some("completion_pending"));
    assert!(s.completion_pending);
    let disk: Persisted =
        serde_json::from_slice(&std::fs::read(store::state_path(tmp.path())).unwrap()).unwrap();
    assert_eq!(disk.stage, Stage::Commit);
    assert_code(&send("begin", json!({})), "invalid_transition");
    assert_code(&send("undo", json!({})), "invalid_transition");
    let r = send("retry_completion", json!({}));
    assert!(r.ok, "{}", code(&r));
    let s = snapshot_value();
    assert!(!s.completion_pending);
    assert_eq!(s.notice.as_deref(), Some("imported"));
    let disk: Persisted =
        serde_json::from_slice(&std::fs::read(store::state_path(tmp.path())).unwrap()).unwrap();
    assert_eq!(disk.stage, Stage::Result);
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Result);
    assert_eq!(s.startup, Some(StartupKind::Resumed));
    let calls = host.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("commit:")).count(), 1);
    assert_eq!(calls.iter().filter(|c| c.starts_with("resume:")).count(), 0);
    assert_code(&send("retry_completion", json!({})), "invalid_transition");
}

#[test]
fn recovery_reset_only_resets_onboarding_state_and_preserves_broken_preferences() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    let prefs = tmp.path().join("files.json");
    std::fs::write(&prefs, b"{not valid").unwrap();
    start(tmp.path(), &host, true);
    assert_eq!(snapshot_value().stage, Stage::Recovery);
    assert_eq!(
        snapshot_value().data_dir,
        tmp.path().to_string_lossy().to_string()
    );
    assert!(send("reset", json!({})).ok);
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.recovery, s.notice.as_deref()),
        (Stage::Source, None, Some("reset_done"))
    );
    assert_eq!(std::fs::read(&prefs).unwrap(), b"{not valid");
    let disk: Persisted =
        serde_json::from_slice(&std::fs::read(store::state_path(tmp.path())).unwrap()).unwrap();
    assert_eq!(disk.stage, Stage::Source);
    start(tmp.path(), &host, true);
    assert_eq!(snapshot_value().stage, Stage::Source);
    // Broken state bytes can be replaced because only onboarding-owned state is reset.
    std::fs::write(store::state_path(tmp.path()), b"{broken").unwrap();
    start(tmp.path(), &host, true);
    assert_eq!(snapshot_value().stage, Stage::Recovery);
    assert!(send("reset", json!({})).ok);
    assert_eq!(snapshot_value().stage, Stage::Source);
    assert_eq!(std::fs::read(&prefs).unwrap(), b"{not valid");
}

#[test]
fn unfinished_recovery_resets_only_own_journal_and_skip_stays_blocked() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    let tx_state = Persisted {
        schema: types::SCHEMA,
        revision: 20,
        stage: Stage::Commit,
        presented: true,
        skipped: false,
        completion_version: 0,
        source: None,
        selection: Vec::new(),
        tx: Some(TxRecord {
            id: "tx-reset-guard".into(),
            status: TxStatus::Committing,
            result: None,
        }),
        result: None,
        seen: Vec::new(),
        error: None,
    };
    write_state(tmp.path(), &tx_state);
    host.with(|s| s.resume_error = Some(HostError::new("fixture_resume_busy", true)));
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(s.recovery, Some(RecoveryKind::UnfinishedTransaction));
    assert!(s.error.is_some());
    assert_code(&send("skip", json!({})), "invalid_transition");
    assert!(send("recheck", json!({})).ok);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Recovery);
    assert_eq!(s.notice.as_deref(), Some("recovery_still_blocked"));
    let disk: Persisted =
        serde_json::from_slice(&std::fs::read(store::state_path(tmp.path())).unwrap()).unwrap();
    assert_eq!(disk.tx.as_ref().unwrap().status, TxStatus::Committing);
    assert!(send("reset", json!({})).ok);
    let s = snapshot_value();
    assert_eq!((s.stage, s.recovery), (Stage::Source, None));
    assert_eq!(s.notice.as_deref(), Some("reset_done"));
    assert!(host.calls().iter().any(|c| c == "discard:tx-reset-guard"));
    let disk: Persisted =
        serde_json::from_slice(&std::fs::read(store::state_path(tmp.path())).unwrap()).unwrap();
    assert!(disk.tx.is_none() && disk.stage == Stage::Source);
    start(tmp.path(), &host, true);
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Source);
    assert!(s.tx_id.is_none());
}

#[test]
fn leaving_error_undoes_failed_transaction_and_keeps_handle_when_undo_fails() {
    let _g = lock();
    let tmp = tempdir().unwrap();
    let host = MockHost::new();
    start(tmp.path(), &host, true);
    let digest = validate_default();
    host.with(|s| s.commit_error = Some(HostError::new("fixture_commit_busy", true)));
    assert_code(
        &send("commit", json!({ "digest": digest })),
        "fixture_commit_busy",
    );
    let tx_id = snapshot_value().tx_id.expect("failed tx survives");
    host.with(|s| s.undo_error = Some(HostError::new("fixture_undo_busy", true)));
    assert_code(&send("skip", json!({})), "fixture_undo_busy");
    let s = snapshot_value();
    assert_eq!(
        (s.stage, s.tx_id.as_deref()),
        (Stage::Error, Some(tx_id.as_str()))
    );
    assert_eq!(s.notice.as_deref(), Some("leave_cleanup_failed"));
    assert!(s.error.is_some());
    host.with(|s| s.undo_error = None);
    assert!(send("skip", json!({})).ok);
    let calls = host.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.as_str() == format!("undo:{tx_id}"))
            .count(),
        2
    );
    let s = snapshot_value();
    assert_eq!(s.stage, Stage::Skipped);
    assert!(s.tx_id.is_none());
    start(tmp.path(), &host, true);
    assert_eq!(snapshot_value().stage, Stage::Skipped);
}
