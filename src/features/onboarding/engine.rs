//! Onboarding state machine. Backends own persistence and all optimistic writes; the UI only
//! reads Snapshot values and sends FeatureCommand intents through the service layer.
use super::super::common::{Diagnostic, FeatureCommand, FeatureReply, RequestEnvelope, Severity};
use super::store::{AppData, LoadState, inspect_app_data, load_state, save_state};
use super::types::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

#[cfg(test)]
type Observer = Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
fn observer_cell() -> &'static Mutex<Option<Observer>> {
    static CELL: OnceLock<Mutex<Option<Observer>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(None))
}

#[cfg(test)]
pub(crate) fn set_observer(observer: Option<Arc<dyn Fn() + Send + Sync>>) {
    *observer_cell().lock().unwrap_or_else(|e| e.into_inner()) = observer;
}

fn notify_observer() {
    #[cfg(test)]
    {
        let cb = observer_cell()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb();
        }
    }
}

#[cfg(test)]
fn host_cell() -> &'static Mutex<Box<dyn OnboardingHost>> {
    static CELL: OnceLock<Mutex<Box<dyn OnboardingHost>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(Box::new(super::host::NativeHost::new())))
}

#[cfg(test)]
pub(crate) fn install_host(host: Box<dyn OnboardingHost>) {
    *host_cell().lock().unwrap_or_else(|e| e.into_inner()) = host;
}

#[cfg(not(test))]
fn host_cell() -> &'static Mutex<super::host::NativeHost> {
    static CELL: OnceLock<Mutex<super::host::NativeHost>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(super::host::NativeHost::new()))
}

fn call_host<T>(
    f: impl FnOnce(&mut dyn OnboardingHost) -> Result<T, HostError>,
) -> Result<T, HostError> {
    let mut guard = host_cell().lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(test)]
    {
        f(guard.as_mut())
    }
    #[cfg(not(test))]
    {
        f(&mut *guard)
    }
}

#[derive(Clone)]
struct E {
    code: String,
    retryable: bool,
}

impl E {
    fn new(code: &str, retryable: bool) -> Self {
        Self {
            code: code.into(),
            retryable,
        }
    }
    fn from_host(h: &HostError) -> Self {
        Self {
            code: sanitize_code(&h.code),
            retryable: h.retryable,
        }
    }
}

fn sanitize_code(code: &str) -> String {
    if !code.is_empty()
        && code.len() <= 80
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        code.to_string()
    } else {
        "host_error".into()
    }
}

fn host_diag(code: &str, retryable: bool) -> Diagnostic {
    let code = sanitize_code(code);
    let mut d = Diagnostic::new(code, "", Severity::Error, "host_error");
    d.retryable = retryable;
    d
}

fn internal_diag(code: &str, severity: Severity, path: &str) -> Diagnostic {
    let mut d = Diagnostic::new(code, path, severity, code);
    d.retryable = true;
    d.needs_user = matches!(severity, Severity::Blocking);
    d
}

fn is_blocking(severity: Severity) -> bool {
    matches!(severity, Severity::Blocking | Severity::Error)
}

fn new_persisted() -> Persisted {
    Persisted {
        schema: SCHEMA,
        ..Persisted::default()
    }
}

struct Runtime {
    dir: PathBuf,
    state: Persisted,
    startup: Option<StartupKind>,
    recovery: Option<RecoveryKind>,
    candidate: Option<SourceCandidate>,
    review: Option<ReviewView>,
    validation: Option<ValidationView>,
    error: Option<ErrorView>,
    notice: Option<String>,
    auto_present: bool,
    undo_busy: bool,
    completion_pending: bool,
}

impl Runtime {
    fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            state: new_persisted(),
            startup: None,
            recovery: None,
            candidate: None,
            review: None,
            validation: None,
            error: None,
            notice: None,
            auto_present: false,
            undo_busy: false,
            completion_pending: false,
        }
    }
}

fn runtime_cell() -> &'static Mutex<Runtime> {
    static CELL: OnceLock<Mutex<Runtime>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(Runtime::new(Path::new(""))))
}

fn rt_lock() -> MutexGuard<'static, Runtime> {
    runtime_cell().lock().unwrap_or_else(|e| e.into_inner())
}

fn initialized(rt: &Runtime) -> bool {
    !rt.dir.as_os_str().is_empty()
}

fn deadline_ok(rt: &Runtime, env: &RequestEnvelope) -> Result<(), E> {
    if !initialized(rt) {
        return Err(E::new("uninitialized", false));
    }
    if env.cancelled {
        return Err(E::new("cancelled", false));
    }
    if !env.request_id.is_empty() && rt.state.seen.iter().any(|id| id == &env.request_id) {
        return Err(E::new("duplicate_request", false));
    }
    if env.base_revision != rt.state.revision {
        return Err(E::new("stale_revision", false));
    }
    Ok(())
}

fn reply_error(env: &RequestEnvelope, e: &E) -> FeatureReply {
    let code = sanitize_code(&e.code);
    let mut reply = FeatureReply::error(env.clone(), "onboarding", &code, &code);
    if let Some(d) = reply.diagnostics.first_mut() {
        d.retryable = e.retryable;
    }
    reply
}

fn remember(next: &mut Persisted, request_id: &str) {
    if request_id.is_empty() {
        return;
    }
    next.seen.push(request_id.to_string());
    if next.seen.len() > 32 {
        let drop = next.seen.len() - 32;
        next.seen.drain(0..drop);
    }
}

fn reply_ok(env: &RequestEnvelope, rt: &Runtime, digest: Option<String>) -> FeatureReply {
    let mut reply = FeatureReply::ok(
        env.clone(),
        "onboarding",
        json!({ "revision": rt.state.revision }),
    );
    reply.digest = digest;
    reply
}

fn error_view(code: &str, retryable: bool) -> ErrorView {
    ErrorView {
        code: sanitize_code(code),
        retryable,
        key: String::new(),
    }
}

fn set_error_view(rt: &mut Runtime, code: &str, retryable: bool) {
    rt.error = Some(error_view(code, retryable));
}

fn persist_error(rt: &mut Runtime, next: &mut Persisted, code: &str, retryable: bool) {
    let view = error_view(code, retryable);
    rt.error = Some(view.clone());
    next.error = Some(view);
}

fn save_or(rt: &Runtime, next: &Persisted) -> Result<(), E> {
    save_state(&rt.dir, next).map_err(|_| E::new("persist_failed", true))
}

fn default_selection(candidate: &SourceCandidate) -> BTreeSet<String> {
    let mut selected = BTreeSet::new();
    for _ in 0..=candidate.choices.len() {
        let mut changed = false;
        for choice in &candidate.choices {
            if choice.disabled || choice.takeover || choice.danger || !choice.default_selected {
                continue;
            }
            if selected.contains(&choice.id) {
                continue;
            }
            if choice.requires.iter().all(|r| selected.contains(r))
                && choice.requires.iter().all(|r| {
                    candidate
                        .choices
                        .iter()
                        .any(|c| &c.id == r && !c.disabled && !c.takeover)
                })
            {
                selected.insert(choice.id.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    selected
}

fn valid_selection(candidate: &SourceCandidate, ids: &[String]) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for id in ids {
        if candidate
            .choices
            .iter()
            .any(|c| c.id == *id && !c.disabled && !c.takeover)
        {
            set.insert(id.clone());
        }
    }
    // Persisted selection might contain a child whose parent is no longer selected.
    loop {
        let mut removed = false;
        let snapshot: Vec<String> = set.iter().cloned().collect();
        for id in snapshot {
            let needs_parent = candidate
                .choices
                .iter()
                .any(|c| c.id == id && c.requires.iter().any(|r| !set.contains(r)));
            if needs_parent {
                set.remove(&id);
                removed = true;
            }
        }
        if !removed {
            break;
        }
    }
    set
}

fn summary_rows(candidate: &SourceCandidate, selected: &BTreeSet<String>) -> Vec<SummaryRow> {
    const CATS: [Category; 5] = [
        Category::Subscription,
        Category::Group,
        Category::Enhancement,
        Category::Network,
        Category::Preference,
    ];
    let mut rows = Vec::new();
    for category in CATS {
        let total = candidate
            .choices
            .iter()
            .filter(|c| c.category == category && !c.disabled && !c.takeover)
            .count() as u32;
        if total == 0 {
            continue;
        }
        let picked = candidate
            .choices
            .iter()
            .filter(|c| c.category == category && selected.contains(&c.id))
            .count() as u32;
        rows.push(SummaryRow {
            category,
            selected: picked,
            total,
        });
    }
    rows
}

fn digest_for(candidate: &SourceCandidate, selected: &BTreeSet<String>) -> String {
    let mut text = String::from("onboarding-digest-v1\n");
    text.push_str(&format!(
        "source={:?}\nrevision={}\nfingerprint={}\n",
        candidate.source, candidate.revision, candidate.fingerprint
    ));
    for c in &candidate.choices {
        text.push_str(&format!(
            "choice={}:{}:{}\n",
            c.id.replace('\n', " "),
            c.disabled,
            c.takeover
        ));
    }
    text.push_str("selected:\n");
    for id in selected {
        text.push_str(id);
        text.push('\n');
    }
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn build_review(candidate: &SourceCandidate, selected: &BTreeSet<String>) -> ReviewView {
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    for d in &candidate.diagnostics {
        if is_blocking(d.severity) {
            blockers.push(d.clone());
        } else {
            warnings.push(d.clone());
        }
    }
    if selected.is_empty() {
        blockers.push(internal_diag("selection_empty", Severity::Blocking, ""));
    }
    if candidate.snapshot_only {
        warnings.push(internal_diag(
            "snapshot_update_limits",
            Severity::Warning,
            "",
        ));
    }
    if candidate.choices.iter().any(|c| c.takeover) {
        warnings.push(internal_diag(
            "takeover_choice_blocked",
            Severity::Warning,
            "",
        ));
    }
    for c in &candidate.choices {
        if selected.contains(&c.id) && c.danger {
            warnings.push(internal_diag(
                "danger_option_selected",
                Severity::Warning,
                &c.id,
            ));
        }
    }
    let mut seen_codes: BTreeSet<String> = BTreeSet::new();
    warnings.retain(|d| seen_codes.insert(format!("{}:{}", d.code, d.path)));
    let digest = digest_for(candidate, selected);
    ReviewView {
        digest,
        ready: blockers.is_empty(),
        blockers,
        warnings,
        rows: summary_rows(candidate, selected),
    }
}

fn build_snapshot(rt: &Runtime) -> Snapshot {
    let selected = rt
        .candidate
        .as_ref()
        .map(|c| valid_selection(c, &rt.state.selection))
        .unwrap_or_default();
    let choices = match &rt.candidate {
        Some(candidate) => candidate
            .choices
            .iter()
            .filter(|c| !c.takeover)
            .map(|c| {
                let enabled = !c.disabled && c.requires.iter().all(|r| selected.contains(r));
                ChoiceView {
                    id: c.id.clone(),
                    label: c.label.clone(),
                    detail: c.detail.clone(),
                    category: c.category,
                    selected: selected.contains(&c.id),
                    enabled,
                    danger: c.danger,
                    requires: c.requires.clone(),
                }
            })
            .collect(),
        None => Vec::new(),
    };
    let rows = rt
        .candidate
        .as_ref()
        .map(|c| summary_rows(c, &selected))
        .unwrap_or_default();
    let selected_count = choices.iter().filter(|c| c.selected).count() as u32;
    let review = rt.review.clone();
    let validation = rt.validation.clone();
    Snapshot {
        schema: rt.state.schema,
        revision: rt.state.revision,
        stage: rt.state.stage,
        startup: rt.startup,
        recovery: rt.recovery,
        auto_present: rt.auto_present,
        source: rt.state.source,
        candidate_name: rt.candidate.as_ref().map(|c| c.name.clone()),
        candidate_revision: rt.candidate.as_ref().map(|c| c.revision),
        candidate_diagnostics: rt
            .candidate
            .as_ref()
            .map(|c| c.diagnostics.clone())
            .unwrap_or_default(),
        snapshot_only: rt.candidate.as_ref().is_some_and(|c| c.snapshot_only),
        takeover_available: rt.candidate.as_ref().is_some_and(|c| c.takeover_available),
        choices,
        rows,
        selected: selected_count,
        review,
        validation,
        tx_id: rt.state.tx.as_ref().map(|t| t.id.clone()),
        tx_status: rt.state.tx.as_ref().map(|t| t.status),
        busy: rt.undo_busy
            || rt.validation.as_ref().is_some_and(|v| v.running)
            || rt.state.stage == Stage::Commit,
        result: rt.state.result.clone(),
        error: rt.error.clone(),
        notice: rt.notice.clone(),
        completion_version: rt.state.completion_version,
        skipped: rt.state.skipped,
        completion_pending: rt.completion_pending,
        data_dir: rt.dir.to_string_lossy().into_owned(),
    }
}

pub(crate) fn snapshot_typed() -> Snapshot {
    let cell = runtime_cell().lock().unwrap_or_else(|e| e.into_inner());
    build_snapshot(&cell)
}

pub(crate) fn snapshot_value() -> Value {
    serde_json::to_value(snapshot_typed()).unwrap_or(Value::Null)
}

fn complete_from_report(next: &mut Persisted, report: CommitReport) {
    let result = ImportResult::from_report(report);
    next.stage = Stage::Result;
    next.presented = true;
    next.skipped = false;
    next.error = None;
    next.completion_version = if result.restore_failed {
        0
    } else {
        COMPLETION_VERSION
    };
    if let Some(tx) = next.tx.as_mut() {
        tx.status = TxStatus::Completed;
        tx.result = Some(result.clone());
    }
    next.result = Some(result);
}

fn clear_candidate(rt: &mut Runtime) {
    rt.candidate = None;
    rt.review = None;
    rt.validation = None;
    rt.error = None;
}

fn reset_for_new_setup(next: &mut Persisted) {
    next.stage = Stage::Source;
    next.skipped = false;
    next.presented = true;
    next.source = None;
    next.selection.clear();
    next.tx = None;
    next.result = None;
    next.completion_version = 0;
}

fn new_tx_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("onb-{now:x}-{:08x}", SEQ.fetch_add(1, Ordering::Relaxed))
}

// ---------------------------------------------------------------------------
// Initialization and recovery
// ---------------------------------------------------------------------------

pub(crate) fn init_with(dir: &Path, open_window: bool) {
    super::host::configure(dir);
    let mut rt = Runtime::new(dir);
    let loaded = load_state(dir);
    let mut resume_failed: Option<E> = None;

    match loaded {
        Ok(mut state) => {
            rt.state = state.clone();
            rt.error = state.error.take();
            if state
                .tx
                .as_ref()
                .is_some_and(|t| t.status == TxStatus::Committing)
            {
                let tx_id = state.tx.as_ref().map(|t| t.id.clone()).unwrap_or_default();
                rt.startup = Some(StartupKind::Unfinished);
                rt.recovery = Some(RecoveryKind::UnfinishedTransaction);
                rt.state.stage = Stage::Recovery;
                match call_host(|h| h.resume(&tx_id)) {
                    Ok(report) => {
                        let mut next = rt.state.clone();
                        complete_from_report(&mut next, report);
                        next.revision = next.revision.saturating_add(1);
                        let save_failed = save_state(dir, &next).is_err();
                        let restore_failed = next.result.as_ref().is_some_and(|r| r.restore_failed);
                        rt.state = next;
                        rt.startup = Some(StartupKind::Unfinished);
                        rt.recovery = None;
                        rt.completion_pending = save_failed;
                        if save_failed {
                            rt.error = None;
                            rt.notice = Some("completion_pending".into());
                        } else if restore_failed {
                            set_error_view(&mut rt, "restore_failed", true);
                            rt.notice = Some("restore_failed".into());
                        } else {
                            rt.error = None;
                        }
                    }
                    Err(h) => {
                        let e = E::from_host(&h);
                        resume_failed = Some(e);
                    }
                }
            } else if state.skipped || state.stage == Stage::Skipped {
                rt.state.stage = Stage::Skipped;
                rt.startup = Some(StartupKind::Skipped);
                rt.error = None;
            } else if state.stage == Stage::Result {
                if state.result.is_none() {
                    state.result = state.tx.as_ref().and_then(|t| t.result.clone());
                }
                if state.result.is_none() {
                    rt.state.stage = Stage::Recovery;
                    rt.startup = Some(StartupKind::CorruptState);
                    rt.recovery = Some(RecoveryKind::CorruptState);
                } else {
                    rt.state = state;
                    if rt.state.result.as_ref().is_some_and(|r| r.restore_failed) {
                        rt.startup = Some(StartupKind::Unfinished);
                        rt.recovery = Some(RecoveryKind::UnfinishedTransaction);
                        set_error_view(&mut rt, "restore_failed", true);
                        rt.notice = Some("restore_failed".into());
                    } else {
                        rt.startup = Some(StartupKind::Resumed);
                        rt.error = None;
                    }
                }
            } else if state.stage == Stage::Error {
                rt.state = state;
                rt.startup = Some(StartupKind::Resumed);
                if let Some(e) = &resume_failed {
                    set_error_view(&mut rt, &e.code, e.retryable);
                }
            } else if matches!(
                state.stage,
                Stage::Select | Stage::Review | Stage::Validate | Stage::Commit
            ) {
                // Candidates and validation reports are deliberately not persisted. A crash
                // before a transaction loses only in-memory choice state, not user files.
                if state.tx.is_some() {
                    rt.state = state;
                    rt.startup = Some(StartupKind::Resumed);
                } else {
                    state.stage = Stage::Source;
                    state.selection.clear();
                    state.source = None;
                    state.revision = state.revision.saturating_add(1);
                    let _ = save_state(dir, &state);
                    rt.state = state;
                    rt.startup = Some(StartupKind::Resumed);
                    rt.notice = Some("resume_select_source".into());
                }
            } else if state.stage == Stage::Recovery {
                if state.tx.is_some() {
                    rt.state = state;
                    rt.startup = Some(StartupKind::Resumed);
                    rt.recovery = Some(RecoveryKind::UnfinishedTransaction);
                } else {
                    state.stage = Stage::Source;
                    state.revision = state.revision.saturating_add(1);
                    let _ = save_state(dir, &state);
                    rt.state = state;
                    rt.startup = Some(StartupKind::Resumed);
                }
            } else if state.stage == Stage::Welcome
                || state.stage == Stage::Source
                || state.stage == Stage::Empty
            {
                rt.state = state;
                rt.startup = Some(StartupKind::Resumed);
                if rt.state.stage == Stage::Welcome && !rt.state.presented && open_window {
                    rt.state.presented = true;
                    rt.auto_present = true;
                    rt.startup = Some(StartupKind::Resumed);
                    let _ = save_state(dir, &rt.state);
                }
            } else {
                rt.state = state;
                rt.startup = Some(StartupKind::Resumed);
            }
        }
        Err(LoadState::Missing) => match inspect_app_data(dir) {
            AppData::Empty => {
                if open_window {
                    rt.state.stage = Stage::Welcome;
                    rt.state.presented = true;
                    rt.auto_present = true;
                    rt.startup = Some(StartupKind::Fresh);
                    if save_state(dir, &rt.state).is_err() {
                        rt.notice = Some("progress_unsaved".into());
                    }
                } else {
                    rt.startup = Some(StartupKind::Silent);
                }
            }
            AppData::Existing => {
                rt.state.stage = Stage::Skipped;
                rt.state.skipped = true;
                rt.state.presented = true;
                rt.startup = Some(StartupKind::Upgraded);
            }
            AppData::CorruptPrefs => {
                rt.state.stage = Stage::Recovery;
                rt.startup = Some(StartupKind::CorruptPrefs);
                rt.recovery = Some(RecoveryKind::CorruptPrefs);
            }
            AppData::Unreadable => {
                rt.state.stage = Stage::Recovery;
                rt.startup = Some(StartupKind::Unreadable);
                rt.recovery = Some(RecoveryKind::Unreadable);
            }
        },
        Err(LoadState::Invalid) => {
            rt.state.stage = Stage::Recovery;
            rt.startup = Some(StartupKind::CorruptState);
            rt.recovery = Some(RecoveryKind::CorruptState);
        }
        Err(LoadState::Unreadable) => {
            rt.state.stage = Stage::Recovery;
            rt.startup = Some(StartupKind::Unreadable);
            rt.recovery = Some(RecoveryKind::Unreadable);
        }
    }

    if let Some(e) = resume_failed {
        set_error_view(&mut rt, &e.code, e.retryable);
    }
    *rt_lock() = rt;
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

pub(super) fn handle(command: FeatureCommand) -> FeatureReply {
    match command.action.as_str() {
        "choose_source" => choose_source(command),
        "validate" => validate(command),
        "commit" => commit(command),
        "undo" => undo(command),
        "retry" => retry(command),
        "recheck" => recheck(command),
        "retry_completion" => retry_completion(command),
        _ => simple_action(command),
    }
}

fn choose_source(command: FeatureCommand) -> FeatureReply {
    if payload_str(&command.payload, "source")
        .as_deref()
        .and_then(SourceKind::parse)
        == Some(SourceKind::Skip)
    {
        return skip_source(&command);
    }
    let env = command.envelope.clone();
    let (kind, input, expected_revision) = {
        let rt = rt_lock();
        if let Err(e) = deadline_ok(&rt, &env) {
            return reply_error(&env, &e);
        }
        if command.module != "onboarding" {
            return reply_error(&env, &E::new("invalid_module", false));
        }
        let kind = match payload_str(&command.payload, "source")
            .as_deref()
            .and_then(SourceKind::parse)
        {
            Some(k) => k,
            None => return reply_error(&env, &E::new("invalid_source", false)),
        };
        let input = match payload_opt_str(&command.payload, "input") {
            Ok(v) => v,
            Err(e) => return reply_error(&env, &e),
        };
        let input = input.unwrap_or_default();
        let input = input.trim().to_string();
        if input.is_empty() {
            return reply_error(&env, &E::new("missing_input", false));
        }
        if input.len() > 8192 {
            return reply_error(&env, &E::new("input_too_long", false));
        }
        if input.chars().any(|c| c == '\0') {
            return reply_error(&env, &E::new("invalid_input", false));
        }
        let stage = rt.state.stage;
        let allowed = matches!(
            stage,
            Stage::Welcome | Stage::Source | Stage::Select | Stage::Review | Stage::Validate
        ) && !rt.validation.as_ref().is_some_and(|v| v.running);
        if !allowed {
            return reply_error(&env, &E::new("invalid_transition", false));
        }
        (kind, input, rt.state.revision)
    };
    let request = SourceRequest {
        source: kind,
        input: Some(input),
    };
    let preview = call_host(|h| h.preview(&request));
    let mut rt = rt_lock();
    if rt.state.revision != expected_revision
        || rt.state.stage != Stage::Select
            && !matches!(
                rt.state.stage,
                Stage::Welcome | Stage::Source | Stage::Review | Stage::Validate
            )
    {
        return reply_error(&env, &E::new("stale_result", true));
    }
    match preview {
        Err(h) => {
            let e = E::from_host(&h);
            let mut next = rt.state.clone();
            persist_error(&mut rt, &mut next, &e.code, e.retryable);
            remember(&mut next, &env.request_id);
            if save_or(&rt, &next).is_ok() {
                rt.state = next;
            } else {
                rt.notice = Some("progress_unsaved".into());
            }
            reply_error(&env, &e)
        }
        Ok(mut candidate) => {
            if candidate.source != kind {
                let e = E::new("adapter_source_mismatch", false);
                let mut next = rt.state.clone();
                persist_error(&mut rt, &mut next, &e.code, e.retryable);
                remember(&mut next, &env.request_id);
                if save_or(&rt, &next).is_ok() {
                    rt.state = next;
                } else {
                    rt.notice = Some("progress_unsaved".into());
                }
                return reply_error(&env, &e);
            }
            // System takeover is never an import choice. Dropping it here keeps adapters and
            // persisted state safe even when a host accidentally returns one.
            let had_takeover = candidate.choices.iter().any(|c| c.takeover);
            candidate.choices.retain(|c| !c.takeover);
            if had_takeover {
                let mut d = internal_diag("takeover_choice_blocked", Severity::Warning, "");
                d.needs_user = false;
                candidate.diagnostics.push(d);
            }
            let defaults = default_selection(&candidate);
            let mut next = rt.state.clone();
            next.stage = Stage::Select;
            next.source = Some(kind);
            next.selection = defaults.iter().cloned().collect();
            next.skipped = false;
            next.error = None;
            next.revision = next.revision.saturating_add(1);
            next.presented = true;
            remember(&mut next, &env.request_id);
            if let Err(e) = save_or(&rt, &next) {
                set_error_view(&mut rt, &e.code, e.retryable);
                return reply_error(&env, &e);
            }
            rt.state = next;
            rt.candidate = Some(candidate);
            rt.review = None;
            rt.validation = None;
            rt.error = None;
            rt.notice = Some("choose_selection".into());
            rt.auto_present = false;
            reply_ok(&env, &rt, None)
        }
    }
}

fn payload_str(payload: &Value, key: &str) -> Option<String> {
    payload.get(key).and_then(Value::as_str).map(str::to_string)
}

fn payload_opt_str(payload: &Value, key: &str) -> Result<Option<String>, E> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(E::new("invalid_payload", false)),
    }
}

fn payload_bool(payload: &Value, key: &str) -> Result<bool, E> {
    match payload.get(key) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(E::new("invalid_payload", false)),
    }
}

fn simple_action(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let mut rt = rt_lock();
    if let Err(e) = deadline_ok(&rt, &env) {
        return reply_error(&env, &e);
    }
    if command.module != "onboarding" {
        return reply_error(&env, &E::new("invalid_module", false));
    }
    match command.action.as_str() {
        "begin" => action_begin(&mut rt, &env),
        "back" => action_back(&mut rt, &env),
        "skip" => action_skip(&mut rt, &env),
        "set_selection" => action_set_selection(&mut rt, &env, &command.payload),
        "review" => action_review(&mut rt, &env),
        "reset" => action_reset(&mut rt, &env),
        _ => reply_error(&env, &E::new("unknown_action", false)),
    }
}

fn action_begin(rt: &mut Runtime, env: &RequestEnvelope) -> FeatureReply {
    if rt.completion_pending {
        return reply_error(env, &E::new("invalid_transition", false));
    }
    let can_begin = match rt.state.stage {
        Stage::Skipped | Stage::Empty | Stage::Welcome => true,
        Stage::Result => {
            let restore_failed = rt.state.result.as_ref().is_some_and(|r| r.restore_failed);
            !restore_failed
                && rt
                    .state
                    .tx
                    .as_ref()
                    .is_none_or(|t| matches!(t.status, TxStatus::Completed | TxStatus::Undone))
        }
        _ => false,
    };
    if !can_begin {
        return reply_error(env, &E::new("invalid_transition", false));
    }
    let mut next = rt.state.clone();
    reset_for_new_setup(&mut next);
    next.error = None;
    next.revision = next.revision.saturating_add(1);
    remember(&mut next, &env.request_id);
    if let Err(e) = save_or(rt, &next) {
        return reply_error(env, &e);
    }
    rt.state = next;
    clear_candidate(rt);
    rt.error = None;
    rt.completion_pending = false;
    rt.auto_present = false;
    rt.notice = Some("choose_source".into());
    reply_ok(env, rt, None)
}

fn action_back(rt: &mut Runtime, env: &RequestEnvelope) -> FeatureReply {
    let old = rt.state.stage;
    if old == Stage::Error
        && let Err(e) = leave_failed_transaction(rt)
    {
        return reply_leave_error(rt, env, &e);
    }
    let new_stage = match old {
        Stage::Source => Stage::Welcome,
        Stage::Select => Stage::Source,
        Stage::Review => Stage::Select,
        Stage::Validate if !rt.validation.as_ref().is_some_and(|v| v.running) => Stage::Review,
        Stage::Error
            if rt
                .state
                .tx
                .as_ref()
                .is_none_or(|t| t.status == TxStatus::Failed) =>
        {
            Stage::Source
        }
        Stage::Empty => Stage::Welcome,
        _ => return reply_error(env, &E::new("invalid_transition", false)),
    };
    let mut next = rt.state.clone();
    next.stage = new_stage;
    match new_stage {
        Stage::Welcome | Stage::Source => {
            next.selection.clear();
            next.source = None;
            if new_stage == Stage::Welcome {
                next.presented = true;
            }
            if old == Stage::Error {
                next.tx = None;
                next.result = None;
                next.completion_version = 0;
            }
        }
        Stage::Select => {}
        Stage::Review => {}
        _ => {}
    }
    next.error = None;
    next.revision = next.revision.saturating_add(1);
    next.presented = true;
    remember(&mut next, &env.request_id);
    if let Err(e) = save_or(rt, &next) {
        return reply_error(env, &e);
    }
    rt.state = next;
    match new_stage {
        Stage::Welcome | Stage::Source => clear_candidate(rt),
        Stage::Select | Stage::Review => {
            if new_stage == Stage::Select {
                rt.review = None;
            }
            rt.validation = None;
            rt.error = None;
        }
        _ => {}
    }
    rt.notice = None;
    rt.error = None;
    rt.completion_pending = false;
    if new_stage == Stage::Source {
        rt.notice = Some("choose_source".into());
    }
    rt.auto_present = false;
    let digest = if matches!(new_stage, Stage::Select | Stage::Review) {
        rt.candidate.as_ref().map(|candidate| {
            digest_for(candidate, &valid_selection(candidate, &rt.state.selection))
        })
    } else {
        None
    };
    reply_ok(env, rt, digest)
}

fn action_skip(rt: &mut Runtime, env: &RequestEnvelope) -> FeatureReply {
    let stage = rt.state.stage;
    if stage == Stage::Error
        && let Err(e) = leave_failed_transaction(rt)
    {
        return reply_leave_error(rt, env, &e);
    }
    let allowed = match stage {
        Stage::Welcome | Stage::Source | Stage::Select | Stage::Review => rt.state.tx.is_none(),
        Stage::Validate => {
            rt.state.tx.is_none() && !rt.validation.as_ref().is_some_and(|v| v.running)
        }
        Stage::Error => rt
            .state
            .tx
            .as_ref()
            .is_none_or(|t| t.status == TxStatus::Failed),
        Stage::Recovery => {
            rt.recovery != Some(RecoveryKind::UnfinishedTransaction) && rt.state.tx.is_none()
        }
        _ => false,
    };
    if !allowed {
        return reply_error(env, &E::new("invalid_transition", false));
    }
    let mut next = rt.state.clone();
    next.stage = Stage::Skipped;
    next.skipped = true;
    next.presented = true;
    next.source = None;
    next.selection.clear();
    next.tx = None;
    next.result = None;
    next.completion_version = 0;
    next.error = None;
    next.revision = next.revision.saturating_add(1);
    remember(&mut next, &env.request_id);
    if let Err(e) = save_or(rt, &next) {
        return reply_error(env, &e);
    }
    rt.state = next;
    clear_candidate(rt);
    rt.recovery = None;
    rt.error = None;
    rt.completion_pending = false;
    rt.auto_present = false;
    rt.notice = Some("skipped".into());
    reply_ok(env, rt, None)
}

/// A failed transaction may already contain an imported profile or a resumable
/// journal. Leaving Error must undo it first; if cleanup fails keep the stage,
/// tx and result intact so the user can retry instead of silently losing them.
fn leave_failed_transaction(rt: &mut Runtime) -> Result<(), E> {
    let Some(tx) = rt
        .state
        .tx
        .as_ref()
        .filter(|t| t.status == TxStatus::Failed)
    else {
        return Ok(());
    };
    match call_host(|host| host.undo(&tx.id)) {
        Ok(report) if report.restore_failed => Err(E::new("restore_failed", true)),
        Ok(_) => Ok(()),
        Err(h) => {
            let e = E::from_host(&h);
            if e.code == "host_transaction_not_imported" {
                Ok(())
            } else {
                Err(e)
            }
        }
    }
}

fn reply_leave_error(rt: &mut Runtime, env: &RequestEnvelope, e: &E) -> FeatureReply {
    let mut next = rt.state.clone();
    persist_error(rt, &mut next, &e.code, e.retryable);
    next.revision = next.revision.saturating_add(1);
    remember(&mut next, &env.request_id);
    let saved = save_or(rt, &next);
    rt.state = next;
    rt.notice = Some(if saved.is_err() {
        "progress_unsaved".into()
    } else {
        "leave_cleanup_failed".into()
    });
    reply_error(env, e)
}

fn skip_source(command: &FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let mut rt = rt_lock();
    if let Err(e) = deadline_ok(&rt, &env) {
        return reply_error(&env, &e);
    }
    if command.module != "onboarding" {
        return reply_error(&env, &E::new("invalid_module", false));
    }
    action_skip(&mut rt, &env)
}

fn action_set_selection(rt: &mut Runtime, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
    if rt.state.stage != Stage::Select {
        return reply_error(env, &E::new("invalid_transition", false));
    }
    let Some(candidate) = rt.candidate.clone() else {
        return reply_error(env, &E::new("candidate_missing", false));
    };
    let id = match payload_str(payload, "id") {
        Some(id) => id,
        None => return reply_error(env, &E::new("invalid_payload", false)),
    };
    let selected = match payload_bool(payload, "selected") {
        Ok(v) => v,
        Err(e) => return reply_error(env, &e),
    };
    let Some(choice) = candidate.choices.iter().find(|c| c.id == id) else {
        return reply_error(env, &E::new("unknown_choice", false));
    };
    let mut set = valid_selection(&candidate, &rt.state.selection);
    if selected {
        if choice.disabled {
            return reply_error(env, &E::new("choice_locked", false));
        }
        if choice.requires.iter().any(|r| !set.contains(r)) {
            return reply_error(env, &E::new("requires_parent", false));
        }
        // Choices of one group answer a single question, such as which profile to
        // enable: checking one unchecks the others and what depended on them.
        if !choice.exclusive_group.is_empty() {
            let others: Vec<String> = candidate
                .choices
                .iter()
                .filter(|c| c.exclusive_group == choice.exclusive_group && c.id != choice.id)
                .map(|c| c.id.clone())
                .collect();
            for other in others {
                set.remove(&other);
            }
            prune_dependants(&candidate, &mut set);
        }
        set.insert(id);
    } else {
        set.remove(&id);
        prune_dependants(&candidate, &mut set);
    }
    let mut next = rt.state.clone();
    next.selection = set.iter().cloned().collect();
    next.error = None;
    next.revision = next.revision.saturating_add(1);
    remember(&mut next, &env.request_id);
    if let Err(e) = save_or(rt, &next) {
        return reply_error(env, &e);
    }
    rt.state = next;
    rt.review = None;
    rt.validation = None;
    rt.error = None;
    reply_ok(env, rt, None)
}

/// Drops every selected choice whose required parent is no longer selected.
fn prune_dependants(candidate: &SourceCandidate, set: &mut BTreeSet<String>) {
    loop {
        let mut removed = false;
        let snapshot: Vec<String> = set.iter().cloned().collect();
        for chosen in snapshot {
            let needs_parent = candidate
                .choices
                .iter()
                .any(|c| c.id == chosen && c.requires.iter().any(|r| !set.contains(r)));
            if needs_parent {
                set.remove(&chosen);
                removed = true;
            }
        }
        if !removed {
            break;
        }
    }
}

fn action_review(rt: &mut Runtime, env: &RequestEnvelope) -> FeatureReply {
    if rt.state.stage != Stage::Select {
        return reply_error(env, &E::new("invalid_transition", false));
    }
    let Some(candidate) = rt.candidate.clone() else {
        return reply_error(env, &E::new("candidate_missing", false));
    };
    let selected = valid_selection(&candidate, &rt.state.selection);
    let review = build_review(&candidate, &selected);
    let mut next = rt.state.clone();
    next.stage = Stage::Review;
    next.error = None;
    next.presented = true;
    next.revision = next.revision.saturating_add(1);
    remember(&mut next, &env.request_id);
    if let Err(e) = save_or(rt, &next) {
        return reply_error(env, &e);
    }
    let digest = review.digest.clone();
    rt.state = next;
    rt.review = Some(review);
    rt.validation = None;
    rt.error = None;
    reply_ok(env, rt, Some(digest))
}

fn action_reset(rt: &mut Runtime, env: &RequestEnvelope) -> FeatureReply {
    if rt.state.stage != Stage::Recovery {
        return reply_error(env, &E::new("invalid_transition", false));
    }
    if let Some(tx_id) = rt.state.tx.as_ref().map(|t| t.id.clone())
        && let Err(h) = call_host(|host| host.discard_transaction(&tx_id))
    {
        let e = E::from_host(&h);
        set_error_view(rt, &e.code, e.retryable);
        rt.notice = Some("reset_failed".into());
        return reply_error(env, &e);
    }
    let mut next = new_persisted();
    next.revision = rt.state.revision.saturating_add(1);
    next.stage = Stage::Source;
    next.presented = true;
    remember(&mut next, &env.request_id);
    if let Err(e) = save_or(rt, &next) {
        let code = e.code.clone();
        let retryable = e.retryable;
        let mut attempted = next;
        persist_error(rt, &mut attempted, &code, retryable);
        return reply_error(env, &e);
    }
    rt.state = next;
    clear_candidate(rt);
    rt.recovery = None;
    rt.notice = Some("reset_done".into());
    rt.auto_present = false;
    rt.completion_pending = false;
    reply_ok(env, rt, None)
}

fn validate(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let digest_payload = payload_opt_str(&command.payload, "digest").ok().flatten();
    let (candidate, selected, expected_revision, digest) = {
        let mut rt = rt_lock();
        if let Err(e) = deadline_ok(&rt, &env) {
            return reply_error(&env, &e);
        }
        if command.module != "onboarding" {
            return reply_error(&env, &E::new("invalid_module", false));
        }
        let Some(candidate) = rt.candidate.clone() else {
            return reply_error(&env, &E::new("candidate_missing", false));
        };
        let selected_set = valid_selection(&candidate, &rt.state.selection);
        let digest = digest_for(&candidate, &selected_set);
        match rt.state.stage {
            Stage::Review => {
                let Some(review) = rt.review.as_ref() else {
                    return reply_error(&env, &E::new("review_missing", false));
                };
                if !review.ready || review.digest != digest {
                    return reply_error(&env, &E::new("stale_confirmation", false));
                }
                if digest_payload.as_deref() != Some(digest.as_str()) {
                    return reply_error(&env, &E::new("stale_confirmation", false));
                }
            }
            Stage::Validate => {
                let Some(v) = rt.validation.as_ref() else {
                    return reply_error(&env, &E::new("validation_missing", false));
                };
                if v.running {
                    return reply_error(&env, &E::new("already_running", false));
                }
                if v.passed {
                    return reply_error(&env, &E::new("already_passed", false));
                }
                if v.digest != digest {
                    return reply_error(&env, &E::new("stale_confirmation", false));
                }
                if digest_payload
                    .as_deref()
                    .is_some_and(|d| d != digest.as_str())
                {
                    return reply_error(&env, &E::new("stale_confirmation", false));
                }
            }
            _ => return reply_error(&env, &E::new("invalid_transition", false)),
        }
        let mut next = rt.state.clone();
        next.stage = Stage::Validate;
        next.presented = true;
        next.error = None;
        next.revision = next.revision.saturating_add(1);
        remember(&mut next, &env.request_id);
        if let Err(e) = save_or(&rt, &next) {
            return reply_error(&env, &e);
        }
        rt.state = next.clone();
        rt.validation = Some(ValidationView {
            running: true,
            passed: false,
            checked: 0,
            total: None,
            phases: Vec::new(),
            diagnostics: Vec::new(),
            loopback: LoopbackStatus::NotChecked,
            digest: digest.clone(),
        });
        rt.error = None;
        rt.notice = None;
        rt.auto_present = false;
        (
            candidate,
            selected_set.into_iter().collect::<Vec<_>>(),
            next.revision,
            digest,
        )
    };

    let mut progress_cb = |p: ValidationProgress| {
        {
            let mut rt = rt_lock();
            if rt.state.revision == expected_revision
                && rt.state.stage == Stage::Validate
                && let Some(v) = rt.validation.as_mut().filter(|v| v.running)
            {
                if v.phases.len() < 256 {
                    v.phases.push(p.clone());
                }
                v.checked = p.checked;
                if let Some(total) = p.total {
                    v.total = Some(total);
                }
            }
        }
        notify_observer();
    };
    let result = call_host(|h| h.validate(&candidate, &selected, &mut progress_cb));

    let mut rt = rt_lock();
    if rt.state.revision != expected_revision || rt.state.stage != Stage::Validate {
        return reply_error(&env, &E::new("stale_result", true));
    }
    match result {
        Err(h) => {
            let e = E::from_host(&h);
            if let Some(v) = rt.validation.as_mut() {
                v.running = false;
                v.passed = false;
                v.diagnostics.push(host_diag(&e.code, e.retryable));
            }
            let mut next = rt.state.clone();
            persist_error(&mut rt, &mut next, &e.code, e.retryable);
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            if saved.is_err() {
                rt.notice = Some("progress_unsaved".into());
            }
            reply_error(&env, &e)
        }
        Ok(report) => {
            let mut passed = report.passed;
            let mut diagnostics = report.diagnostics;
            if passed && diagnostics.iter().any(|d| is_blocking(d.severity)) {
                passed = false;
                diagnostics.push(internal_diag(
                    "validation_inconsistent",
                    Severity::Error,
                    "",
                ));
            }
            let first_diag = diagnostics
                .iter()
                .find(|d| is_blocking(d.severity))
                .map(|d| (d.code.clone(), d.retryable));
            let view = ValidationView {
                running: false,
                passed,
                checked: report.checked,
                total: report.total,
                phases: if report.phases.is_empty() {
                    rt.validation
                        .as_ref()
                        .map(|v| v.phases.clone())
                        .unwrap_or_default()
                } else {
                    report.phases
                },
                diagnostics,
                loopback: report.loopback,
                digest: digest.clone(),
            };
            rt.validation = Some(view);
            let failure = if passed {
                None
            } else {
                Some(first_diag.unwrap_or_else(|| ("validation_failed".into(), true)))
            };
            let mut next = rt.state.clone();
            next.error = failure
                .as_ref()
                .map(|(code, retryable)| error_view(code, *retryable));
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            if passed {
                rt.error = None;
                rt.notice = Some("validated".into());
            } else {
                if let Some((code, retryable)) = failure {
                    set_error_view(&mut rt, &code, retryable);
                }
                rt.notice = None;
            }
            if saved.is_err() {
                rt.notice = Some("progress_unsaved".into());
            }
            reply_ok(&env, &rt, Some(digest.clone()))
        }
    }
}

fn commit(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let digest_payload = payload_opt_str(&command.payload, "digest").ok().flatten();
    let (candidate, selected, tx_id, expected_revision, digest) = {
        let mut rt = rt_lock();
        if let Err(e) = deadline_ok(&rt, &env) {
            return reply_error(&env, &e);
        }
        if command.module != "onboarding" {
            return reply_error(&env, &E::new("invalid_module", false));
        }
        if rt.state.stage != Stage::Validate {
            return reply_error(&env, &E::new("invalid_transition", false));
        }
        let Some(candidate) = rt.candidate.clone() else {
            return reply_error(&env, &E::new("candidate_missing", false));
        };
        let selected_set = valid_selection(&candidate, &rt.state.selection);
        let digest = digest_for(&candidate, &selected_set);
        let Some(v) = rt.validation.as_ref() else {
            return reply_error(&env, &E::new("validation_missing", false));
        };
        if v.running || !v.passed {
            return reply_error(&env, &E::new("validation_required", false));
        }
        if v.digest != digest {
            return reply_error(&env, &E::new("stale_confirmation", false));
        }
        if digest_payload.as_deref() != Some(digest.as_str()) {
            return reply_error(&env, &E::new("stale_confirmation", false));
        }
        if rt.state.tx.is_some() {
            return reply_error(&env, &E::new("transaction_exists", false));
        }
        let tx_id = new_tx_id();
        let mut next = rt.state.clone();
        next.stage = Stage::Commit;
        next.presented = true;
        next.error = None;
        next.tx = Some(TxRecord {
            id: tx_id.clone(),
            status: TxStatus::Committing,
            result: None,
        });
        next.revision = next.revision.saturating_add(1);
        remember(&mut next, &env.request_id);
        if let Err(e) = save_or(&rt, &next) {
            return reply_error(&env, &e);
        }
        let rev = next.revision;
        rt.state = next;
        rt.error = None;
        rt.completion_pending = false;
        rt.notice = None;
        rt.auto_present = false;
        (
            candidate,
            selected_set.into_iter().collect::<Vec<_>>(),
            tx_id,
            rev,
            digest,
        )
    };
    let result = call_host(|h| h.commit(&tx_id, &candidate, &selected[..]));
    let mut rt = rt_lock();
    if rt.state.revision != expected_revision {
        return reply_error(&env, &E::new("stale_result", true));
    }
    match result {
        Err(h) => {
            let e = E::from_host(&h);
            let mut next = rt.state.clone();
            next.stage = Stage::Error;
            persist_error(&mut rt, &mut next, &e.code, e.retryable);
            if let Some(tx) = next.tx.as_mut() {
                tx.status = TxStatus::Failed;
            }
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            rt.completion_pending = false;
            rt.notice = if saved.is_err() {
                Some("commit_error_unsaved".into())
            } else {
                Some("commit_failed".into())
            };
            reply_error(&env, &e)
        }
        Ok(report) => {
            let restore_failed = report.restore_failed;
            let mut next = rt.state.clone();
            complete_from_report(&mut next, report);
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            rt.error = None;
            rt.completion_pending = saved.is_err();
            rt.notice = Some(if saved.is_err() {
                "completion_pending".into()
            } else if restore_failed {
                "restore_failed".into()
            } else {
                "imported".into()
            });
            reply_ok(&env, &rt, Some(digest))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RetryMode {
    Retry,
    Resume,
}

fn retry(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let (tx_id, mode, expected_revision, digest) = {
        let mut rt = rt_lock();
        if let Err(e) = deadline_ok(&rt, &env) {
            return reply_error(&env, &e);
        }
        if command.module != "onboarding" {
            return reply_error(&env, &E::new("invalid_module", false));
        }
        let (mode, stage) = match rt.state.stage {
            Stage::Error => (RetryMode::Retry, Stage::Commit),
            Stage::Recovery => (RetryMode::Resume, Stage::Recovery),
            Stage::Result if rt.state.result.as_ref().is_some_and(|r| r.restore_failed) => {
                (RetryMode::Retry, Stage::Commit)
            }
            _ => return reply_error(&env, &E::new("invalid_transition", false)),
        };
        if mode == RetryMode::Resume && rt.state.tx.is_none() {
            return reply_error(&env, &E::new("invalid_transition", false));
        }
        let Some(tx) = rt.state.tx.clone() else {
            return reply_error(&env, &E::new("transaction_missing", false));
        };
        if mode == RetryMode::Retry
            && tx.status != TxStatus::Completed
            && tx.status != TxStatus::Failed
        {
            return reply_error(&env, &E::new("transaction_state", false));
        }
        if mode == RetryMode::Resume && tx.status != TxStatus::Committing {
            return reply_error(&env, &E::new("transaction_state", false));
        }
        if mode == RetryMode::Retry
            && tx.status == TxStatus::Completed
            && rt.state.result.as_ref().is_none_or(|r| !r.restore_failed)
        {
            return reply_error(&env, &E::new("invalid_transition", false));
        }
        let mut next = rt.state.clone();
        next.stage = stage;
        next.error = None;
        if let Some(t) = next.tx.as_mut() {
            t.status = TxStatus::Committing;
        }
        next.revision = next.revision.saturating_add(1);
        remember(&mut next, &env.request_id);
        if let Err(e) = save_or(&rt, &next) {
            return reply_error(&env, &e);
        }
        let rev = next.revision;
        rt.state = next;
        rt.error = None;
        rt.completion_pending = false;
        rt.notice = None;
        let digest = rt.validation.as_ref().map(|v| v.digest.clone());
        (tx.id, mode, rev, digest)
    };
    let result = call_host(|h| match mode {
        RetryMode::Retry => h.retry(&tx_id),
        RetryMode::Resume => h.resume(&tx_id),
    });
    let mut rt = rt_lock();
    if rt.state.revision != expected_revision {
        return reply_error(&env, &E::new("stale_result", true));
    }
    match result {
        Err(h) => {
            let e = E::from_host(&h);
            let mut next = rt.state.clone();
            if mode == RetryMode::Resume {
                next.stage = Stage::Recovery;
                if let Some(t) = next.tx.as_mut() {
                    t.status = TxStatus::Committing;
                }
            } else {
                next.stage = Stage::Error;
                if let Some(t) = next.tx.as_mut() {
                    t.status = TxStatus::Failed;
                }
            }
            persist_error(&mut rt, &mut next, &e.code, e.retryable);
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            rt.completion_pending = false;
            rt.notice = if saved.is_err() {
                Some("commit_error_unsaved".into())
            } else {
                Some("commit_failed".into())
            };
            reply_error(&env, &e)
        }
        Ok(report) => {
            let restore_failed = report.restore_failed;
            let mut next = rt.state.clone();
            complete_from_report(&mut next, report);
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            rt.error = None;
            rt.completion_pending = saved.is_err();
            rt.notice = Some(if saved.is_err() {
                "completion_pending".into()
            } else if restore_failed {
                "restore_failed".into()
            } else {
                "imported".into()
            });
            reply_ok(&env, &rt, digest)
        }
    }
}

fn undo(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let (tx_id, expected_revision) = {
        let rt = rt_lock();
        if let Err(e) = deadline_ok(&rt, &env) {
            return reply_error(&env, &e);
        }
        if command.module != "onboarding" {
            return reply_error(&env, &E::new("invalid_module", false));
        }
        if rt.completion_pending {
            return reply_error(&env, &E::new("invalid_transition", false));
        }
        if rt.state.stage != Stage::Result {
            return reply_error(&env, &E::new("invalid_transition", false));
        }
        if rt.undo_busy {
            return reply_error(&env, &E::new("busy", true));
        }
        let Some(result) = rt.state.result.as_ref() else {
            return reply_error(&env, &E::new("result_missing", false));
        };
        if !result.undo_available || result.undone {
            return reply_error(&env, &E::new("undo_unavailable", false));
        }
        let Some(tx) = rt.state.tx.as_ref() else {
            return reply_error(&env, &E::new("transaction_missing", false));
        };
        (tx.id.clone(), rt.state.revision)
    };
    {
        let mut rt = rt_lock();
        if rt.state.revision != expected_revision {
            return reply_error(&env, &E::new("stale_revision", false));
        }
        rt.undo_busy = true;
        rt.error = None;
    }
    let result = call_host(|h| h.undo(&tx_id));
    let mut rt = rt_lock();
    rt.undo_busy = false;
    if rt.state.revision != expected_revision {
        return reply_error(&env, &E::new("stale_result", true));
    }
    match result {
        Err(h) => {
            let e = E::from_host(&h);
            let mut next = rt.state.clone();
            persist_error(&mut rt, &mut next, &e.code, e.retryable);
            if let Some(r) = next.result.as_mut() {
                r.undo_error_code = Some(e.code.clone());
            }
            if let Some(r) = next.tx.as_mut().and_then(|t| t.result.as_mut()) {
                r.undo_error_code = Some(e.code.clone());
            }
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            rt.completion_pending = false;
            rt.notice = if saved.is_err() {
                Some("progress_unsaved".into())
            } else {
                None
            };
            reply_error(&env, &e)
        }
        Ok(report) => {
            let failed = report.restore_failed;
            let mut next = rt.state.clone();
            if failed {
                next.error = Some(error_view("restore_failed", true));
            } else {
                next.error = None;
            }
            if let Some(r) = next.result.as_mut() {
                if failed {
                    r.undo_error_code = Some("restore_failed".into());
                } else {
                    r.undone = true;
                    r.undo_available = false;
                    r.undo_error_code = None;
                }
            }
            if let Some(tx) = next.tx.as_mut() {
                if failed {
                    if let Some(r) = tx.result.as_mut() {
                        r.undo_error_code = Some("restore_failed".into());
                    }
                } else {
                    tx.status = TxStatus::Undone;
                    tx.result = next.result.clone();
                }
            }
            next.revision = next.revision.saturating_add(1);
            remember(&mut next, &env.request_id);
            let saved = save_or(&rt, &next);
            rt.state = next;
            rt.completion_pending = saved.is_err();
            if failed {
                set_error_view(&mut rt, "restore_failed", true);
                rt.notice = Some("undo_restore_failed".into());
            } else {
                rt.error = None;
                rt.notice = Some("undone".into());
            }
            if saved.is_err() {
                rt.notice = Some("progress_unsaved".into());
            }
            reply_ok(&env, &rt, None)
        }
    }
}

fn retry_completion(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let mut rt = rt_lock();
    if let Err(e) = deadline_ok(&rt, &env) {
        return reply_error(&env, &e);
    }
    if command.module != "onboarding" {
        return reply_error(&env, &E::new("invalid_module", false));
    }
    if !rt.completion_pending || rt.state.stage != Stage::Result {
        return reply_error(&env, &E::new("invalid_transition", false));
    }
    if save_state(&rt.dir, &rt.state).is_err() {
        return reply_error(&env, &E::new("persist_failed", true));
    }
    rt.completion_pending = false;
    rt.error = None;
    let undo = rt.state.result.as_ref().is_some_and(|r| r.undone);
    let restore_failed = rt.state.result.as_ref().is_some_and(|r| r.restore_failed);
    rt.notice = Some(if undo {
        "undone".into()
    } else if restore_failed {
        "restore_failed".into()
    } else {
        "imported".into()
    });
    reply_ok(&env, &rt, None)
}

fn recheck(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let dir = {
        let rt = rt_lock();
        if let Err(e) = deadline_ok(&rt, &env) {
            return reply_error(&env, &e);
        }
        if command.module != "onboarding" {
            return reply_error(&env, &E::new("invalid_module", false));
        }
        if rt.state.stage != Stage::Recovery {
            return reply_error(&env, &E::new("invalid_transition", false));
        }
        rt.dir.clone()
    };
    init_with(&dir, false);
    let mut rt = rt_lock();
    let mut reply = reply_ok(&env, &rt, None);
    if rt.state.stage == Stage::Recovery {
        rt.notice = Some("recovery_still_blocked".into());
    }
    reply.data = json!({ "revision": rt.state.revision, "stage": rt.state.stage });
    reply
}

#[cfg(test)]
pub(crate) fn test_observer_counting() -> Arc<std::sync::atomic::AtomicUsize> {
    use std::sync::atomic::AtomicUsize;
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    set_observer(Some(Arc::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
    })));
    count
}
