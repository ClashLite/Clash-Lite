//! Service-side state, candidate preview and the isolated script worker.
//!
//! All mutation and persistence happen here. The interface only submits
//! intents and reads the sanitized snapshot. A script is evaluated in a fresh
//! child process with bounded heap accounting, a wall-clock budget, bounded
//! output and a Windows Job Object/Unix address-space backstop. No file,
//! process, network or environment API is exposed to scripts.

use super::{diff, js, merge, model, nodes};
use clashlite_common::{Diagnostic, FeatureCommand, FeatureReply, RequestEnvelope, Severity};
use model::{Candidate, Issue, Item, Kind, Limits, ScopeKind, StoredState, *};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

const STATE_FILE: &str = "enhance-state.json";
const STATE_TMP: &str = ".enhance-state.json.tmp";
const APPLIED_FILE: &str = "enhance-applied.json";
const APPLIED_TMP: &str = ".enhance-applied.json.tmp";
const MAX_STATE_BYTES: u64 = 48 * 1024 * 1024;
const WORKER_ENV: &str = "CLASH_LITE_ENHANCE_WORKER";
const WORKER_MARKER: &str = "@@CLASH-LITE-ENHANCE-WORKER@@";
const WORKER_STARTUP_GRACE_MS: u64 = 1_500;
const MAX_WORKER_FRAME: usize = 32 * 1024 * 1024;

static RUNTIME: OnceLock<Mutex<Runtime>> = OnceLock::new();
#[cfg(target_os = "android")]
static ANDROID_WORKER: OnceLock<PathBuf> = OnceLock::new();

/// The launcher and the exact runtime loaded by android/native/enhance.c must
/// both be installed in the app's read-only native library directory.
#[cfg(any(target_os = "android", test))]
fn compose_launcher(libs: &Path) -> Option<PathBuf> {
    let launcher = libs.join("libenhance.so");
    (launcher.is_absolute()
        && launcher.is_file()
        && libs.join("libclashlite_android_ffi.so").is_file())
    .then_some(launcher)
}

#[cfg(target_os = "android")]
pub fn install_android_worker(libs: &Path) {
    if let Some(launcher) = compose_launcher(libs) {
        let _ = ANDROID_WORKER.set(launcher);
        BOOTSTRAPPED.store(true, Ordering::SeqCst);
    }
}

static BOOTSTRAPPED: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
static TEST_WORKER_READY: AtomicBool = AtomicBool::new(false);

fn runtime() -> &'static Mutex<Runtime> {
    RUNTIME.get_or_init(|| Mutex::new(Runtime::default()))
}

fn lock_runtime() -> std::sync::MutexGuard<'static, Runtime> {
    runtime()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// Called once from the private process entry point before commands can run.
/// In a worker subprocess it becomes the worker loop and never returns.
pub fn worker_boot() {
    if std::env::var_os(WORKER_ENV).is_some() {
        worker_main();
    }
    BOOTSTRAPPED.store(true, Ordering::SeqCst);
}

pub fn worker_available() -> bool {
    let bootstrapped = BOOTSTRAPPED.load(Ordering::SeqCst);
    #[cfg(test)]
    {
        bootstrapped || TEST_WORKER_READY.load(Ordering::SeqCst)
    }
    #[cfg(not(test))]
    {
        bootstrapped
    }
}

#[cfg(test)]
fn enable_test_worker() {
    TEST_WORKER_READY.store(true, Ordering::SeqCst);
}

#[derive(Default)]
struct Runtime {
    dir: Option<PathBuf>,
    generation: u64,
    job_seq: u64,
    state: StoredState,
    preview: Option<Pending>,
    undo: Option<StoredState>,
    load_error: Option<String>,
    state_notice: Option<String>,
    last_event: Option<Value>,
    /// Sanitized result of the most recent successful confirm. Kept outside the
    /// pending preview so the panel can still show what was applied after the
    /// preview is consumed; any list mutation invalidates it.
    last_applied: Option<Value>,
    /// Last normal subscription snapshot observed by the host. Source-bound
    /// previews are accepted only against this process-local fence; the host
    /// refreshes it before preview, refresh and deletion.
    sources: HashMap<String, ObservedSource>,
    /// Strictly non-sensitive metadata (node names, group names, rule strings,
    /// safe scalar values) derived from `observe_source` for editor previews.
    source_metas: HashMap<String, ObservedMeta>,
    /// Redacted summary of the latest explicit one-time script dry-run.
    last_dry_run: Option<Value>,
    /// Redacted summary of the latest cross-subscription precheck run.
    last_precheck: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ObservedMeta {
    revision: u64,
    nodes: Vec<String>,
    groups: Vec<String>,
    rules: Vec<String>,
    has_fallback_rule: bool,
    group_members: HashMap<String, Vec<String>>,
    safe_scalars: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct ObservedSource {
    revision: u64,
    tree_digest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct AppliedRecord {
    value: Value,
    source: Option<SourceBinding>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct SourceBinding {
    profile_id: String,
    revision: u64,
    tree_digest: String,
}

struct Pending {
    job: u64,
    base_revision: u64,
    profile_id: String,
    chain_digest: String,
    chain: Vec<Value>,
    cancel: Arc<AtomicBool>,
    status: String,
    result: Option<Value>,
    diagnostics: Vec<Value>,
    steps: Vec<Value>,
    diff: Option<Value>,
    tree_digest: Option<String>,
    source: Option<SourceBinding>,
}

struct Outcome {
    result: Option<Value>,
    diagnostics: Vec<Value>,
    steps: Vec<Value>,
    diff: Option<Value>,
    tree_digest: Option<String>,
    cancelled: bool,
}

fn failure(code: &str, message: &str, path: &str, retryable: bool, needs_user: bool) -> Issue {
    let mut issue = Issue::new(
        issue_code(code.trim_start_matches("enhance.")),
        path,
        message,
    );
    if retryable {
        issue = issue.retryable();
    }
    if needs_user {
        issue = issue.needs_user();
    }
    issue
}

fn safe_issue_message(issue: &Issue) -> String {
    if issue.code.ends_with(".merge.op_unknown") {
        return "The merge operation is not supported.".to_owned();
    }
    if issue.code.ends_with(".nodes.op_unknown") {
        return "The node operation is not supported.".to_owned();
    }
    issue.message.clone()
}

fn safe_issue_path(path: &str) -> String {
    if path.starts_with("/definition/rename/") {
        return "/definition/rename".to_owned();
    }
    path.to_owned()
}

fn issue_to_diagnostic(issue: &Issue) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        issue.code.clone(),
        safe_issue_path(&issue.path),
        Severity::Error,
        safe_issue_message(issue),
    );
    diagnostic.retryable = issue.retryable;
    diagnostic.needs_user = issue.needs_user;
    diagnostic
}

fn diagnostic_json(
    diagnostic: &Diagnostic,
    line: Option<u32>,
    step_index: Option<usize>,
    item_id: Option<&str>,
) -> Value {
    let mut value = serde_json::to_value(diagnostic).unwrap_or_else(|_| json!({}));
    if let Some(line) = line {
        value["line"] = Value::from(line);
    }
    if let Some(index) = step_index {
        value["step_index"] = Value::from(index);
    }
    if let Some(id) = item_id {
        value["item_id"] = Value::from(id);
    }
    value
}

fn issue_json(issue: &Issue, step_index: Option<usize>, item_id: Option<&str>) -> Value {
    let diagnostic = issue_to_diagnostic(issue);
    diagnostic_json(&diagnostic, issue.line, step_index, item_id)
}

fn error_reply(envelope: RequestEnvelope, issue: &Issue) -> FeatureReply {
    let diagnostic = issue_to_diagnostic(issue);
    let mut reply = FeatureReply::error(envelope, MODULE, &diagnostic.code, &diagnostic.message);
    reply.diagnostics = vec![diagnostic];
    reply
}

fn error_reply_raw(
    envelope: RequestEnvelope,
    code: &str,
    message: &str,
    retryable: bool,
    needs_user: bool,
) -> FeatureReply {
    let issue = failure(code, message, "", retryable, needs_user);
    error_reply(envelope, &issue)
}

fn validation_reply(envelope: RequestEnvelope, issues: &[Issue]) -> FeatureReply {
    let mut reply = FeatureReply::error(
        envelope,
        MODULE,
        "enhance.validation_failed",
        "The enhancement definition is invalid.",
    );
    reply.diagnostics = issues.iter().map(issue_to_diagnostic).collect();
    reply
}

fn envelope_valid(envelope: &RequestEnvelope) -> bool {
    !envelope.request_id.trim().is_empty()
        && envelope.request_id.chars().count() <= 256
        && !envelope
            .request_id
            .chars()
            .any(|c| c.is_control() && c != ' ')
}

fn uninitialized_error(envelope: RequestEnvelope) -> FeatureReply {
    error_reply_raw(
        envelope,
        "enhance.storage.uninitialized",
        "Enhancement storage has not been initialized.",
        true,
        false,
    )
}

fn storage_blocked(rt: &Runtime, envelope: RequestEnvelope) -> Option<FeatureReply> {
    rt.load_error.as_ref().map(|code| {
        error_reply_raw(
            envelope,
            code,
            "The saved enhancement state cannot be used. Recover it to continue.",
            false,
            true,
        )
    })
}

/// The single revision gate for every action that mutates the saved list.
/// Cancellation is intentionally exempt: stopping outstanding work stays safe
/// even when the caller holds an old snapshot. Recovery repairs unreadable
/// storage, where there is no meaningful current list revision to compare.
fn mutation_revision_error(rt: &Runtime, envelope: &RequestEnvelope) -> Option<FeatureReply> {
    if envelope.base_revision == rt.state.revision {
        return None;
    }
    Some(error_reply_raw(
        envelope.clone(),
        "enhance.revision.stale",
        "The enhancement list changed. Refresh the snapshot and try again.",
        true,
        true,
    ))
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join(STATE_FILE)
}

fn next_free_id(state: &StoredState) -> String {
    let mut n = state.next_id.max(1);
    loop {
        let id = format!("enhance-{n}");
        if !state.items.iter().any(|item| item.id == id) {
            return id;
        }
        n = n.saturating_add(1);
    }
}

fn bump_next_id(next_id: &mut u64, assigned: &str) {
    if let Some((_, tail)) = assigned.rsplit_once('-')
        && let Ok(number) = tail.parse::<u64>()
    {
        *next_id = (*next_id).max(number.saturating_add(1));
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn load_state(dir: &Path) -> Result<(StoredState, Option<String>), String> {
    let path = state_path(dir);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((StoredState::default(), None));
        }
        Err(_) => return Err("enhance.storage.unreadable".to_owned()),
    };
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return Err("enhance.storage.too_large".to_owned());
    }
    let mut state: StoredState =
        serde_json::from_slice(&bytes).map_err(|_| "enhance.storage.corrupt".to_owned())?;
    if state.version != STATE_VERSION {
        return Err("enhance.storage.version".to_owned());
    }
    if state.revision == 0 || state.items.len() > MAX_ITEMS {
        return Err("enhance.storage.corrupt".to_owned());
    }
    let mut ids = HashSet::new();
    for item in &state.items {
        if !valid_id(&item.id) || !ids.insert(item.id.clone()) {
            return Err("enhance.storage.corrupt".to_owned());
        }
        bump_next_id(&mut state.next_id, &item.id);
    }
    let mut notice = None;
    let mut invalid = false;
    for item in &mut state.items {
        let saved_digest = item.digest.clone();
        let was_enabled = item.enabled;
        let was_trusted = item.is_trusted();
        let computed = item_digest(item);
        if saved_digest != computed {
            notice = Some("enhance.storage.drift".to_owned());
            item.trusted_digest = None;
            item.enabled = false;
        }
        item.refresh_digest();
        let issues = validate_item(item);
        if !issues.is_empty() {
            invalid = true;
            notice = Some("enhance.storage.invalid_item".to_owned());
            item.trusted_digest = None;
            item.enabled = false;
        } else if (was_enabled && !item.enabled)
            || (was_trusted && item.trusted_digest.is_none() && saved_digest == computed)
        {
            notice = Some("enhance.storage.drift".to_owned());
        }
    }
    if invalid && notice.is_none() {
        notice = Some("enhance.storage.invalid_item".to_owned());
    }
    Ok((state, notice))
}

fn write_state(dir: &Path, state: &StoredState) -> Result<(), String> {
    let bytes = serde_json::to_vec(state).map_err(|_| "enhance.storage.write_failed".to_owned())?;
    let temp = dir.join(STATE_TMP);
    let target = state_path(dir);
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return Err("enhance.storage.write_failed".to_owned());
    }
    Ok(())
}

fn cancel_pending(rt: &mut Runtime) {
    if let Some(pending) = rt.preview.take() {
        pending.cancel.store(true, Ordering::SeqCst);
    }
    rt.last_applied = None;
    if let Some(dir) = &rt.dir {
        let _ = fs::remove_file(dir.join(APPLIED_FILE));
        let _ = fs::remove_file(dir.join(APPLIED_TMP));
    }
}

fn reset_runtime(rt: &mut Runtime, dir: Option<PathBuf>) {
    // Initialization reloads the applied record below; do not delete it here.
    if let Some(pending) = rt.preview.take() {
        pending.cancel.store(true, Ordering::SeqCst);
    }
    rt.dir = dir;
    rt.generation = rt.generation.wrapping_add(1);
    rt.job_seq = 0;
    rt.state = StoredState::default();
    rt.undo = None;
    rt.load_error = None;
    rt.state_notice = None;
    rt.last_event = None;
    rt.last_applied = None;
    rt.last_dry_run = None;
    rt.last_precheck = None;
}

fn observed(rt: &Runtime, binding: &SourceBinding) -> bool {
    rt.sources.get(&binding.profile_id).is_some_and(|source| {
        source.revision == binding.revision && source.tree_digest == binding.tree_digest
    })
}

fn applied_current(rt: &Runtime, applied: &Value) -> bool {
    match applied.get("source_binding") {
        None | Some(Value::Null) => true,
        Some(value) => serde_json::from_value::<SourceBinding>(value.clone())
            .is_ok_and(|binding| observed(rt, &binding)),
    }
}

fn discard_invalid_applied(rt: &mut Runtime) {
    // A different source snapshot can never revive the confirmation, so drop both the
    // memory copy and the durable record. `forget_source` deliberately keeps them so a
    // cold start can still report "saved output is stale" until the same source returns.
    if rt
        .last_applied
        .as_ref()
        .is_some_and(|applied| !applied_current(rt, applied))
    {
        rt.last_applied = None;
        if let Some(dir) = &rt.dir {
            let _ = fs::remove_file(dir.join(APPLIED_FILE));
            let _ = fs::remove_file(dir.join(APPLIED_TMP));
        }
    }
}

fn binding_for(
    rt: &Runtime,
    profile_id: &str,
    revision: u64,
    digest: &str,
) -> Option<SourceBinding> {
    let source = rt.sources.get(profile_id)?;
    (source.revision == revision && source.tree_digest == digest).then(|| SourceBinding {
        profile_id: profile_id.to_owned(),
        revision,
        tree_digest: digest.to_owned(),
    })
}

fn write_applied(dir: &Path, record: &AppliedRecord) -> Result<(), String> {
    let bytes =
        serde_json::to_vec(record).map_err(|_| "enhance.applied.write_failed".to_owned())?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return Err("enhance.applied.write_failed".to_owned());
    }
    let temp = dir.join(APPLIED_TMP);
    let target = dir.join(APPLIED_FILE);
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return Err("enhance.applied.write_failed".to_owned());
    }
    Ok(())
}

fn load_applied(dir: &Path) -> Option<AppliedRecord> {
    let bytes = fs::read(dir.join(APPLIED_FILE)).ok()?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return None;
    }
    let record: AppliedRecord = serde_json::from_slice(&bytes).ok()?;
    let tree = &record.value["enhanced"];
    let profile_id = tree["profile_id"].as_str().filter(|id| !id.is_empty())?;
    if !tree["tree"].is_object() || tree_digest(&tree["tree"]) != record.value["tree_digest"] {
        return None;
    }
    if let Some(binding) = &record.source {
        let encoded = serde_json::to_value(binding).ok()?;
        if binding.profile_id != profile_id || record.value["source_binding"] != encoded {
            return None;
        }
    }
    Some(record)
}

/// Load the module slice of a subscription storage directory.
pub fn init(dir: &Path) {
    let mut rt = lock_runtime();
    reset_runtime(&mut rt, Some(dir.to_path_buf()));
    if fs::create_dir_all(dir).is_err() {
        rt.load_error = Some("enhance.storage.unavailable".to_owned());
        return;
    }
    match load_state(dir) {
        Ok((state, notice)) => {
            rt.state = state;
            rt.state_notice = notice;
            if let Some(record) = load_applied(dir) {
                rt.last_applied = Some(record.value);
                if let Some(binding) = record.source {
                    rt.last_applied.as_mut().unwrap()["source_binding"] =
                        serde_json::to_value(binding).unwrap_or(Value::Null);
                }
            }
        }
        Err(code) => {
            rt.load_error = Some(code);
        }
    }
}

fn chain_for(state: &StoredState, profile_id: &str) -> Vec<Item> {
    // The task contract fixes the phase boundary: every applicable global item
    // runs first in user order, then only this profile's items in user order.
    let mut globals = Vec::new();
    let mut local = Vec::new();
    for item in state
        .items
        .iter()
        .filter(|item| item.enabled && item.is_trusted() && item.applies_to(profile_id))
    {
        if item.scope == ScopeKind::Global {
            globals.push(item.clone());
        } else {
            local.push(item.clone());
        }
    }
    globals.extend(local);
    globals
}

fn chain_view(chain: &[Item]) -> Vec<Value> {
    chain
        .iter()
        .enumerate()
        .map(|(index, item)| {
            json!({
                "index": index,
                "id": item.id,
                "name": item.name,
                "kind": item.kind.as_str(),
                "digest": item.digest,
            })
        })
        .collect()
}

fn preview_snapshot(pending: &Pending) -> Value {
    json!({
        "job_id": pending.job,
        "base_revision": pending.base_revision,
        "profile_id": pending.profile_id,
        "chain_digest": pending.chain_digest,
        "chain": pending.chain,
        "status": pending.status,
        "diagnostics": pending.diagnostics,
        "steps": pending.steps,
        "diff": pending.diff,
        "tree_digest": pending.tree_digest,
        "source": pending.source,
        "result": pending.result,
    })
}

fn snapshot_locked(rt: &Runtime) -> Value {
    let items: Vec<Value> = rt
        .state
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let mut view = item.snapshot_json(index);
            view["trusted"] = Value::Bool(item.is_trusted());
            view["issues"] = Value::Array(
                validate_item(item)
                    .iter()
                    .map(|issue| issue_json(issue, None, Some(&item.id)))
                    .collect(),
            );
            view
        })
        .collect();
    json!({
        "initialized": rt.dir.is_some(),
        "revision": rt.state.revision,
        "next_id": rt.state.next_id,
        "items": items,
        "preview": rt.preview.as_ref().map(preview_snapshot),
        "worker_available": worker_available(),
        "limits": Limits::default().snapshot_json(),
        "storage": {
            "ok": rt.load_error.is_none(),
            "error": rt.load_error,
            "notice": rt.state_notice,
        },
        "can_undo": rt.undo.is_some(),
        "last_event": rt.last_event,
        "last_dry_run": rt.last_dry_run,
        "last_precheck": rt.last_precheck,
        "last_applied": rt.last_applied.as_ref().filter(|applied| applied_current(rt, applied)),
        "applied_stale": rt.last_applied.as_ref().is_some_and(|applied| !applied_current(rt, applied)),
        // The UI shows invalidation on the source that owns the record. Do not
        // expose the candidate tree here; the digests are enough to identify it.
        "stale_applied": rt.last_applied.as_ref().filter(|applied| !applied_current(rt, applied)).map(|applied| json!({
            "profile_id": applied["enhanced"]["profile_id"],
            "tree_digest": applied["tree_digest"],
            "chain_digest": applied["chain_digest"],
        })),
    })
}

/// Read-only in-process view for the panel. It never returns a storage path.
/// `preview.result` is the typed candidate needed by the host to confirm; the
/// panel must render only digests, structural diff metadata and static
/// diagnostics, never the candidate tree or script output values.
pub fn snapshot() -> Value {
    snapshot_locked(&lock_runtime())
}

/// A polling view for clients which cannot copy full candidate trees, history
/// and script source each time a job changes. No configuration values leave it.
pub fn panel_summary() -> Value {
    let rt = lock_runtime();
    let items: Vec<_> = rt
        .state
        .items
        .iter()
        .map(|item| {
            json!({
                "id":item.id,"name":item.name,"scope":item.scope,"profile_id":item.profile_id,
                "kind":item.kind,"enabled":item.enabled,"trusted":item.is_trusted(),
                "history_count":item.history.len()
            })
        })
        .collect();
    let preview=rt.preview.as_ref().map(|pending|{
        let diff=pending.diff.as_ref().unwrap_or(&Value::Null);
        json!({
            "job_id":pending.job,"profile_id":pending.profile_id,"base_revision":pending.base_revision,
            "status":pending.status,"tree_digest":pending.tree_digest,"steps":pending.chain.len(),
            "added":diff["added"],"removed":diff["removed"],"changed":diff["changed"],
            "error":pending.diagnostics.first().map(|d|&d["code"])
        })
    });
    let applied = rt
        .last_applied
        .as_ref()
        .filter(|v| applied_current(&rt, v))
        .map(|v| {
            json!({
                "profile_id":v["enhanced"]["profile_id"], "tree_digest":v["tree_digest"]
            })
        });
    let event = rt.last_event.as_ref().map(|e| {
        let mut event = json!({
            "request":e["request_id"],"ok":e["ok"],"error":e["diagnostics"][0]["code"]
        });
        if e["action"] == "dry_run_script"
            && e["ok"] == true
            && let Some(summary) = rt.last_dry_run.as_ref().filter(|s| s["ok"] == true)
        {
            event["trial"] = json!({"duration":summary["duration_ms"],"added":summary["added"],
                "removed":summary["removed"],"changed":summary["changed"]});
        }
        event
    });
    json!({"initialized":rt.dir.is_some(),"revision":rt.state.revision,"items":items,"preview":preview,
        "worker":worker_available(),"storage":rt.load_error.is_none(),"undo":rt.undo.is_some(),
        "applied":applied,"event":event})
}

/// Retrieve only the explicitly opened draft at a known revision. Source URLs,
/// trust records and history bodies are not part of the editor hand-off.
pub fn panel_definition(revision: u64, id: &str) -> Option<Value> {
    let rt = lock_runtime();
    if revision != rt.state.revision {
        return None;
    }
    let item = rt.state.items.iter().find(|i| i.id == id)?;
    Some(item.definition.clone())
}

/// Only return the one historical definition explicitly selected by the
/// editor, never a full state with source URLs or trust metadata.
pub fn panel_history(revision: u64, id: &str, index: usize) -> Option<Value> {
    let rt = lock_runtime();
    if revision != rt.state.revision {
        return None;
    }
    let item = rt.state.items.iter().find(|i| i.id == id)?;
    let old = item.history.get(index)?;
    if old.profile_id != item.profile_id || old.scope != item.scope {
        return None;
    }
    Some(json!({"name":old.name,"revision":old.rev,"time":old.ts,
        "kind":old.kind,"definition":old.definition}))
}

/// A scoped, completed preview only. The host converts pointers to known
/// schema keys before IPC. Values (even redacted ones) stay in the engine.
pub fn panel_changes(revision: u64, target: &str, job: u64) -> Option<Value> {
    let rt = lock_runtime();
    let pending = rt.preview.as_ref()?;
    if revision != rt.state.revision
        || revision != pending.base_revision
        || pending.job != job
        || pending.profile_id != target
        || pending.status != "ready"
    {
        return None;
    }
    let diff = pending.diff.as_ref()?;
    let rows=diff["entries"].as_array()?.iter().map(|entry|{
        json!({"path":entry["path"],"change":entry["change"],"category":entry["category"]})
    }).collect::<Vec<_>>();
    Some(json!({"entries":rows,"truncated":diff["truncated"]}))
}

fn remember_outcome(action: &str, reply: &FeatureReply) {
    let mut rt = lock_runtime();
    let diagnostics: Vec<Value> = reply
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let mut value = serde_json::to_value(diagnostic).unwrap_or_else(|_| json!({}));
            value["line"] = Value::Null;
            value
        })
        .collect();
    rt.last_event = Some(json!({
        "action": action,
        "request_id": reply.envelope.request_id,
        "ok": reply.ok,
        "revision": rt.state.revision,
        "diagnostics": diagnostics,
    }));
}

/// The single mutation boundary. The host already checked the module name.
pub fn handle(command: FeatureCommand) -> FeatureReply {
    let action = command.action.clone();
    let reply = dispatch(command);
    remember_outcome(&action, &reply);
    reply
}

fn dispatch(command: FeatureCommand) -> FeatureReply {
    if command.module != MODULE {
        return error_reply_raw(
            command.envelope,
            "enhance.module.mismatch",
            "This command is for another module.",
            false,
            false,
        );
    }
    if !envelope_valid(&command.envelope) {
        return error_reply_raw(
            command.envelope,
            "enhance.envelope.request_id",
            "A bounded request ID is required.",
            false,
            false,
        );
    }
    match command.action.as_str() {
        "state" | "snapshot" => FeatureReply::ok(
            command.envelope.clone(),
            MODULE,
            snapshot_locked(&lock_runtime()),
        ),
        "save" => action_save(command),
        "duplicate" => action_duplicate(command),
        "delete" => action_delete(command),
        "move" => action_move(command),
        "trust" => action_trust(command),
        "set_enabled" => action_enabled(command),
        "restore_version" => action_restore_version(command),
        "dry_run_script" => action_dry_run_script(command),
        "preview" => action_preview(command),
        "cancel" => action_cancel(command),
        "confirm" => action_confirm(command),
        "undo" => action_undo(command),
        "recover" => action_recover(command),
        other => {
            let mut issue = Issue::new(
                "enhance.action.unknown",
                "action",
                "The enhancement action is not supported.",
            );
            if other.len() > 64
                || !other
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                issue.code = "enhance.action.unknown".to_owned();
            }
            error_reply(command.envelope, &issue)
        }
    }
}

fn payload_id(payload: &Value) -> Option<String> {
    payload.get("id").and_then(Value::as_str).map(str::to_owned)
}

fn find_index(state: &StoredState, id: &str) -> Option<usize> {
    state.items.iter().position(|item| item.id == id)
}

fn normalise_and_validate_new(item: &mut Item) -> Vec<Issue> {
    if item.scope == ScopeKind::Global {
        item.profile_id = None;
    }
    item.refresh_digest();
    validate_item(item)
}

fn action_save(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let payload = &command.payload;
    let source_value = payload.get("item").unwrap_or(payload);
    let mut incoming: Item = match clashlite_common::from_json_value(source_value) {
        Ok(item) => item,
        Err(_) => {
            return error_reply_raw(
                envelope,
                "enhance.item.malformed",
                "The enhancement item is malformed.",
                false,
                true,
            );
        }
    };
    let existing_index = if incoming.id.is_empty() {
        None
    } else {
        find_index(&rt.state, &incoming.id)
    };
    if let Some(index) = existing_index {
        let existing = &rt.state.items[index];
        incoming.trusted_digest = existing.trusted_digest.clone();
        incoming.enabled = existing.enabled;
        incoming.digest = existing.digest.clone();
        incoming.history = existing.history.clone();
        if incoming.source_url.is_none() {
            incoming.source_url = existing.source_url.clone();
        }
        if incoming.source_digest.is_none() {
            incoming.source_digest = existing.source_digest.clone();
        }
        if incoming.source != existing.source {
            incoming.trusted_digest = None;
            incoming.enabled = false;
        }
    } else {
        if rt.state.items.len() >= MAX_ITEMS {
            return error_reply_raw(
                envelope,
                "enhance.item.limit",
                "The maximum number of enhancement items has been reached.",
                false,
                true,
            );
        }
        let old_id = incoming.id.clone();
        if !old_id.is_empty() && find_index(&rt.state, &old_id).is_some() {
            return error_reply_raw(
                envelope,
                "enhance.item.duplicate_id",
                "An enhancement with this ID already exists.",
                false,
                true,
            );
        }
        incoming.id = next_free_id(&rt.state);
        incoming.trusted_digest = None;
        incoming.enabled = false;
        incoming.source = if incoming.source.trim().is_empty() {
            "manual".to_owned()
        } else {
            incoming.source.clone()
        };
    }
    let issues = normalise_and_validate_new(&mut incoming);
    if !issues.is_empty() {
        return validation_reply(envelope, &issues);
    }
    let mut next = rt.state.clone();
    if let Some(index) = existing_index {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut prior = next.items[index].clone();
        prior.push_history(rt.state.revision, ts);
        incoming.history = prior.history;
        next.items[index] = incoming.clone();
    } else {
        bump_next_id(&mut next.next_id, &incoming.id);
        next.items.push(incoming.clone());
    }
    next.version = STATE_VERSION;
    next.revision = rt.state.revision.saturating_add(1);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    let undo = rt.state.clone();
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = Some(undo);
    rt.state_notice = None;
    let created = existing_index.is_none();
    let mut reply = FeatureReply::ok(
        envelope,
        MODULE,
        json!({
            "item": rt.state.items.iter().position(|item| item.id == incoming.id).map(|idx| {
                let mut view = rt.state.items[idx].snapshot_json(idx);
                view["trusted"] = Value::Bool(rt.state.items[idx].is_trusted());
                view["issues"] = json!([]);
                view
            }),
            "created": created,
            "revision": rt.state.revision,
        }),
    );
    reply.digest = Some(incoming.digest);
    reply
}

fn action_duplicate(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let Some(id) = payload_id(&command.payload) else {
        return error_reply_raw(
            envelope,
            "enhance.item.id_required",
            "An enhancement ID is required.",
            false,
            true,
        );
    };
    let Some(index) = find_index(&rt.state, &id) else {
        return error_reply_raw(
            envelope,
            "enhance.item.not_found",
            "The enhancement no longer exists.",
            true,
            true,
        );
    };
    if rt.state.items.len() >= MAX_ITEMS {
        return error_reply_raw(
            envelope,
            "enhance.item.limit",
            "The maximum number of enhancement items has been reached.",
            false,
            true,
        );
    }
    let mut copy = rt.state.items[index].clone();
    copy.id = next_free_id(&rt.state);
    copy.name = command
        .payload
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let mut suffix = " (copy)".to_owned();
            let base: String = copy
                .name
                .chars()
                .take(MAX_NAME_CHARS.saturating_sub(suffix.chars().count()))
                .collect();
            suffix = format!("{base}{suffix}");
            suffix
        });
    copy.trusted_digest = None;
    copy.enabled = false;
    copy.refresh_digest();
    let issues = validate_item(&copy);
    if !issues.is_empty() {
        return validation_reply(envelope, &issues);
    }
    let mut next = rt.state.clone();
    bump_next_id(&mut next.next_id, &copy.id);
    next.items.insert(index + 1, copy.clone());
    next.revision = rt.state.revision.saturating_add(1);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    let undo = rt.state.clone();
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = Some(undo);
    rt.state_notice = None;
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "id": copy.id, "revision": rt.state.revision }),
    )
}

fn action_delete(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let Some(id) = payload_id(&command.payload) else {
        return error_reply_raw(
            envelope,
            "enhance.item.id_required",
            "An enhancement ID is required.",
            false,
            true,
        );
    };
    let Some(index) = find_index(&rt.state, &id) else {
        return error_reply_raw(
            envelope,
            "enhance.item.not_found",
            "The enhancement no longer exists.",
            true,
            true,
        );
    };
    let mut next = rt.state.clone();
    next.items.remove(index);
    next.revision = rt.state.revision.saturating_add(1);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    let undo = rt.state.clone();
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = Some(undo);
    rt.state_notice = None;
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "deleted": id, "revision": rt.state.revision }),
    )
}

fn action_move(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let Some(id) = payload_id(&command.payload) else {
        return error_reply_raw(
            envelope,
            "enhance.item.id_required",
            "An enhancement ID is required.",
            false,
            true,
        );
    };
    let Some(index) = find_index(&rt.state, &id) else {
        return error_reply_raw(
            envelope,
            "enhance.item.not_found",
            "The enhancement no longer exists.",
            true,
            true,
        );
    };
    let item_scope = rt.state.items[index].scope;
    let item_profile = rt.state.items[index].profile_id.clone();
    let same_group = |other: &Item| {
        other.scope == item_scope
            && (item_scope == ScopeKind::Global || other.profile_id == item_profile)
    };
    let mut next = rt.state.clone();
    if let Some(target_id) = command.payload.get("target_id").and_then(Value::as_str) {
        let Some(target_idx) = find_index(&rt.state, target_id) else {
            return error_reply_raw(
                envelope,
                "enhance.item.not_found",
                "The target enhancement no longer exists.",
                true,
                true,
            );
        };
        if !same_group(&rt.state.items[target_idx]) {
            return error_reply_raw(
                envelope,
                "enhance.item.boundary",
                "Items can only be reordered inside the same scope group.",
                false,
                true,
            );
        }
        if index != target_idx {
            let moved = next.items.remove(index);
            next.items.insert(target_idx, moved);
        }
    } else {
        let target = match command.payload.get("direction").and_then(Value::as_str) {
            Some("up") => rt.state.items[..index].iter().rposition(same_group),
            Some("down") => rt.state.items[index + 1..]
                .iter()
                .position(same_group)
                .map(|off| index + 1 + off),
            Some(_) | None => {
                return error_reply_raw(
                    envelope,
                    "enhance.item.direction",
                    "The move direction must be up or down.",
                    false,
                    true,
                );
            }
        };
        let Some(target) = target else {
            return error_reply_raw(
                envelope,
                "enhance.item.boundary",
                "The enhancement is already at the end of its group.",
                false,
                true,
            );
        };
        next.items.swap(index, target);
    }
    next.revision = rt.state.revision.saturating_add(1);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    let undo = rt.state.clone();
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = Some(undo);
    rt.state_notice = None;
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "id": id, "revision": rt.state.revision }),
    )
}

fn action_trust(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let Some(id) = payload_id(&command.payload) else {
        return error_reply_raw(
            envelope,
            "enhance.item.id_required",
            "An enhancement ID is required.",
            false,
            true,
        );
    };
    let Some(index) = find_index(&rt.state, &id) else {
        return error_reply_raw(
            envelope,
            "enhance.item.not_found",
            "The enhancement no longer exists.",
            true,
            true,
        );
    };
    let trusted = command
        .payload
        .get("trusted")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if trusted {
        let issues = validate_item(&rt.state.items[index]);
        if !issues.is_empty() {
            return validation_reply(envelope, &issues);
        }
    }
    let mut next = rt.state.clone();
    if trusted {
        let digest = item_digest(&next.items[index]);
        next.items[index].digest = digest.clone();
        next.items[index].trusted_digest = Some(digest);
    } else {
        next.items[index].trusted_digest = None;
        next.items[index].enabled = false;
    }
    next.revision = rt.state.revision.saturating_add(1);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    let undo = rt.state.clone();
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = Some(undo);
    rt.state_notice = None;
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "id": id, "trusted": trusted, "enabled": rt.state.items[index].enabled, "revision": rt.state.revision }),
    )
}

fn action_enabled(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let Some(id) = payload_id(&command.payload) else {
        return error_reply_raw(
            envelope,
            "enhance.item.id_required",
            "An enhancement ID is required.",
            false,
            true,
        );
    };
    let Some(index) = find_index(&rt.state, &id) else {
        return error_reply_raw(
            envelope,
            "enhance.item.not_found",
            "The enhancement no longer exists.",
            true,
            true,
        );
    };
    let Some(enabled) = command.payload.get("enabled").and_then(Value::as_bool) else {
        return error_reply_raw(
            envelope,
            "enhance.item.enabled_required",
            "An enabled flag is required.",
            false,
            true,
        );
    };
    if enabled {
        if !rt.state.items[index].is_trusted() {
            return error_reply_raw(
                envelope,
                "enhance.item.untrusted",
                "Review and trust this enhancement before enabling it.",
                false,
                true,
            );
        }
        let issues = validate_item(&rt.state.items[index]);
        if !issues.is_empty() {
            return validation_reply(envelope, &issues);
        }
    }
    let mut next = rt.state.clone();
    next.items[index].enabled = enabled;
    next.revision = rt.state.revision.saturating_add(1);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    let undo = rt.state.clone();
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = Some(undo);
    rt.state_notice = None;
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "id": id, "enabled": enabled, "revision": rt.state.revision }),
    )
}

fn action_preview(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(pending) = &rt.preview
        && matches!(pending.status.as_str(), "running" | "cancelling")
    {
        return error_reply_raw(
            envelope,
            "enhance.preview.busy",
            "A preview is already running. Cancel it or wait for it to finish.",
            true,
            true,
        );
    }
    let candidate_value = command.payload.get("candidate").unwrap_or(&command.payload);
    let candidate = match Candidate::parse(candidate_value) {
        Ok(candidate) => candidate,
        Err(issue) => return error_reply(envelope, &issue),
    };
    if let Some(profile_id) = envelope.profile_id.as_deref()
        && profile_id != candidate.profile_id
    {
        return error_reply_raw(
            envelope,
            "enhance.envelope.profile_mismatch",
            "The envelope and candidate subscription IDs differ.",
            false,
            true,
        );
    }
    if envelope.base_revision != rt.state.revision {
        return error_reply_raw(
            envelope,
            "enhance.revision.stale",
            "The enhancement list changed. Refresh the snapshot and try again.",
            true,
            true,
        );
    }
    let chain = chain_for(&rt.state, &candidate.profile_id);
    for item in &chain {
        let issues = validate_item(item);
        if !issues.is_empty() {
            return validation_reply(envelope, &issues);
        }
        if item_digest(item) != item.digest || !item.is_trusted() {
            return error_reply_raw(
                envelope,
                "enhance.item.untrusted",
                "An enabled enhancement is not trusted. Review it before previewing.",
                false,
                true,
            );
        }
    }
    let source = if candidate.value.get("origin").and_then(Value::as_str) == Some("profile") {
        let digest = tree_digest(&candidate.tree);
        if candidate.value.get("tree_digest").and_then(Value::as_str) != Some(digest.as_str()) {
            return error_reply_raw(
                envelope,
                "enhance.source.digest_mismatch",
                "The preview source digest is missing or does not match the original tree.",
                true,
                true,
            );
        }
        let Some(binding) = binding_for(&rt, &candidate.profile_id, candidate.revision, &digest)
        else {
            return error_reply_raw(
                envelope,
                "enhance.source.stale",
                "The subscription changed or has not been observed. Refresh the source and preview again.",
                true,
                true,
            );
        };
        Some(binding)
    } else {
        None
    };
    let limits = Limits::from_payload(&command.payload);
    let chain_digest = chain_digest(&chain);
    let chain_summary = chain_view(&chain);
    let generation = rt.generation;
    rt.job_seq = rt.job_seq.wrapping_add(1);
    let job = rt.job_seq;
    let cancel = Arc::new(AtomicBool::new(false));
    rt.preview = Some(Pending {
        job,
        base_revision: rt.state.revision,
        profile_id: candidate.profile_id.clone(),
        chain_digest: chain_digest.clone(),
        chain: chain_summary.clone(),
        cancel: Arc::clone(&cancel),
        status: "running".to_owned(),
        result: None,
        diagnostics: Vec::new(),
        steps: Vec::new(),
        diff: None,
        tree_digest: None,
        source,
    });
    let thread_candidate = candidate.clone();
    let handle = std::thread::Builder::new()
        .name("enhance-preview".to_owned())
        .spawn(move || {
            let outcome = run_chain(
                &thread_candidate,
                &chain,
                &limits,
                &cancel,
                worker_available(),
            );
            let mut rt = lock_runtime();
            if rt.generation != generation {
                return;
            }
            let Some(pending) = rt.preview.as_mut() else {
                return;
            };
            if pending.job != job {
                return;
            }
            if outcome.cancelled || cancel.load(Ordering::SeqCst) {
                pending.status = "cancelled".to_owned();
                pending.diagnostics = vec![diagnostic_json(
                    &Diagnostic::new(
                        "enhance.preview.cancelled",
                        "",
                        Severity::Error,
                        "The preview was cancelled.",
                    ),
                    None,
                    None,
                    None,
                )];
                pending.result = None;
                pending.diff = None;
                pending.tree_digest = None;
                pending.steps = outcome.steps;
                return;
            }
            pending.steps = outcome.steps;
            pending.diagnostics = outcome.diagnostics;
            if let Some(result) = outcome.result {
                pending.status = "ready".to_owned();
                pending.diff = outcome.diff;
                pending.tree_digest = outcome.tree_digest;
                pending.result = Some(result);
            } else {
                pending.status = "failed".to_owned();
                pending.result = None;
                pending.diff = None;
                pending.tree_digest = None;
            }
        });
    if handle.is_err() {
        if let Some(pending) = rt.preview.as_mut() {
            pending.status = "failed".to_owned();
            pending.diagnostics = vec![diagnostic_json(
                &Diagnostic::new(
                    "enhance.preview.thread_unavailable",
                    "",
                    Severity::Error,
                    "The preview worker could not be started.",
                ),
                None,
                None,
                None,
            )];
        }
        return error_reply_raw(
            envelope,
            "enhance.preview.thread_unavailable",
            "The preview worker could not be started.",
            true,
            false,
        );
    }
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({
            "status": "running",
            "job_id": job,
            "base_revision": rt.state.revision,
            "profile_id": candidate.profile_id,
            "chain_digest": chain_digest,
            "chain": chain_summary,
            "limits": limits.snapshot_json(),
        }),
    )
}

fn action_cancel(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    let Some(pending) = rt.preview.as_mut() else {
        return FeatureReply::ok(
            envelope,
            MODULE,
            json!({ "status": "idle", "cancelled": false }),
        );
    };
    if matches!(pending.status.as_str(), "running" | "cancelling") {
        pending.cancel.store(true, Ordering::SeqCst);
        pending.status = "cancelling".to_owned();
        return FeatureReply::ok(
            envelope,
            MODULE,
            json!({ "status": "cancelling", "cancelled": true, "job_id": pending.job }),
        );
    }
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "status": pending.status, "cancelled": false, "job_id": pending.job }),
    )
}

fn action_confirm(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if envelope.base_revision != rt.state.revision {
        return error_reply_raw(
            envelope,
            "enhance.revision.stale",
            "The enhancement list changed. Preview again before applying.",
            true,
            true,
        );
    }
    let Some(pending) = rt.preview.as_ref() else {
        return error_reply_raw(
            envelope,
            "enhance.preview.missing",
            "There is no preview to apply.",
            false,
            true,
        );
    };
    if command
        .payload
        .get("job_id")
        .is_some_and(|job| job.as_u64() != Some(pending.job))
        || command
            .payload
            .get("digest")
            .is_some_and(|digest| digest.as_str() != pending.tree_digest.as_deref())
    {
        return error_reply_raw(
            envelope,
            "enhance.preview.stale",
            "The preview changed. Review it again before confirming.",
            true,
            true,
        );
    }
    if pending.status != "ready" {
        return error_reply_raw(
            envelope,
            "enhance.preview.not_ready",
            "The preview is not ready to apply.",
            true,
            true,
        );
    }
    if pending.base_revision != rt.state.revision {
        return error_reply_raw(
            envelope,
            "enhance.preview.stale",
            "The enhancement list changed after this preview. Preview again.",
            true,
            true,
        );
    }
    if envelope
        .profile_id
        .as_deref()
        .is_some_and(|id| id != pending.profile_id)
    {
        return error_reply_raw(
            envelope,
            "enhance.source.stale",
            "The preview source no longer matches the requested subscription.",
            true,
            true,
        );
    }
    if let Some(binding) = &pending.source
        && !observed(&rt, binding)
    {
        return error_reply_raw(
            envelope,
            "enhance.source.stale",
            "The subscription changed after this preview. Refresh the source and preview again.",
            true,
            true,
        );
    }
    let chain = chain_for(&rt.state, &pending.profile_id);
    if chain_digest(&chain) != pending.chain_digest {
        return error_reply_raw(
            envelope,
            "enhance.preview.stale",
            "The enabled chain changed after this preview. Preview again.",
            true,
            true,
        );
    }
    let Some(result) = pending.result.clone() else {
        return error_reply_raw(
            envelope,
            "enhance.preview.not_ready",
            "The preview is not ready to apply.",
            true,
            true,
        );
    };
    let data = json!({
        "enhanced": result,
        "chain_digest": pending.chain_digest,
        "tree_digest": pending.tree_digest,
        "diff": pending.diff,
        "steps": pending.steps,
        "base_revision": rt.state.revision,
    });
    let digest = pending.chain_digest.clone();
    let source_binding = pending.source.clone();
    let _ = &mut rt.preview.take();
    let mut applied = json!({
        "enhanced": data["enhanced"],
        "chain_digest": data["chain_digest"],
        "tree_digest": data["tree_digest"],
        "diff": data["diff"],
        "steps": data["steps"],
        "base_revision": data["base_revision"],
    });
    if let Some(binding) = source_binding.clone() {
        applied["source_binding"] = serde_json::to_value(&binding).unwrap_or(Value::Null);
    }
    let record = AppliedRecord {
        value: applied.clone(),
        source: source_binding,
    };
    if let Some(dir) = &rt.dir
        && write_applied(dir, &record).is_err()
    {
        rt.state_notice = Some("enhance.applied.write_failed".to_owned());
    }
    rt.last_applied = Some(applied);
    let mut reply = FeatureReply::ok(envelope, MODULE, data);
    reply.digest = Some(digest);
    reply
}

fn action_undo(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let Some(prior) = rt.undo.clone() else {
        return error_reply_raw(
            envelope,
            "enhance.undo.none",
            "There is no enhancement change to undo.",
            false,
            true,
        );
    };
    let mut next = prior;
    next.version = STATE_VERSION;
    next.revision = rt.state.revision.saturating_add(1);
    next.next_id = next.next_id.max(rt.state.next_id);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = None;
    rt.state_notice = None;
    FeatureReply::ok(envelope, MODULE, json!({ "revision": rt.state.revision }))
}

fn action_restore_version(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return uninitialized_error(envelope);
    }
    if let Some(reply) = storage_blocked(&rt, envelope.clone()) {
        return reply;
    }
    if let Some(reply) = mutation_revision_error(&rt, &envelope) {
        return reply;
    }
    let Some(id) = payload_id(&command.payload) else {
        return error_reply_raw(
            envelope,
            "enhance.item.id_required",
            "An enhancement ID is required.",
            false,
            true,
        );
    };
    let Some(index) = find_index(&rt.state, &id) else {
        return error_reply_raw(
            envelope,
            "enhance.item.not_found",
            "The enhancement no longer exists.",
            true,
            true,
        );
    };
    let hist_idx = command
        .payload
        .get("history_index")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let Some(entry) = rt.state.items[index].history.get(hist_idx).cloned() else {
        return error_reply_raw(
            envelope,
            "enhance.item.not_found",
            "The requested history version no longer exists.",
            false,
            true,
        );
    };
    let mut next = rt.state.clone();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let item = &mut next.items[index];
    item.push_history(rt.state.revision, ts);
    item.name = entry.name;
    item.kind = entry.kind;
    item.scope = entry.scope;
    item.profile_id = entry.profile_id;
    item.definition = entry.definition;
    // Restored versions NEVER inherit trust or enabled state.
    item.trusted_digest = None;
    item.enabled = false;
    item.refresh_digest();
    let issues = validate_item(item);
    if !issues.is_empty() {
        return validation_reply(envelope, &issues);
    }
    next.revision = rt.state.revision.saturating_add(1);
    let dir = rt.dir.clone().expect("checked initialized");
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    let undo = rt.state.clone();
    cancel_pending(&mut rt);
    rt.state = next;
    rt.undo = Some(undo);
    rt.state_notice = None;
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "id": id, "revision": rt.state.revision }),
    )
}

fn action_dry_run_script(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    if command.payload.get("reviewed").and_then(Value::as_bool) != Some(true) {
        return error_reply_raw(
            envelope,
            "enhance.item.untrusted",
            "Explicit one-time review is required before running an untrusted script.",
            false,
            true,
        );
    }
    let source = command
        .payload
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("");
    let def = json!({ "format": 1, "source": source });
    let syntax_issues = super::js::validate_definition(&def, FORMAT_VERSION);
    if !syntax_issues.is_empty() {
        return validation_reply(envelope, &syntax_issues);
    }
    if !worker_available() {
        return error_reply_raw(
            envelope,
            "enhance.worker.unavailable",
            "The isolated script worker is unavailable.",
            true,
            false,
        );
    }
    let input_tree = command
        .payload
        .get("tree")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| {
            json!({
                "log-level": "info",
                "proxies": [
                    {"name": "HK 01", "type": "ss"},
                    {"name": "SG 01", "type": "ss"}
                ],
                "proxy-groups": [
                    {"name": "AUTO", "type": "select", "proxies": ["HK 01", "SG 01"]}
                ],
                "rules": ["MATCH,AUTO"]
            })
        });
    let temp_item = Item {
        id: "dry-run".to_owned(),
        name: "dry-run".to_owned(),
        scope: ScopeKind::Global,
        profile_id: None,
        kind: Kind::Script,
        format_version: FORMAT_VERSION,
        enabled: false,
        trusted_digest: None,
        source: "manual".to_owned(),
        definition: def,
        digest: String::new(),
        history: Vec::new(),
        source_url: None,
        source_digest: None,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let limits = Limits::default();
    let deadline = Instant::now() + Duration::from_millis(limits.script_ms);
    let started = Instant::now();
    match run_script(
        &temp_item,
        &input_tree,
        &limits,
        deadline,
        &cancel,
        worker_available(),
    ) {
        Ok(out) => {
            let diff = diff::summary(&input_tree, &out);
            let duration_ms = started.elapsed().as_millis() as u64;
            let summary = json!({
                "ok": true,
                "duration_ms": duration_ms,
                "added": diff["added"],
                "removed": diff["removed"],
                "changed": diff["changed"],
            });
            lock_runtime().last_dry_run = Some(summary.clone());
            FeatureReply::ok(
                envelope,
                MODULE,
                json!({
                    "ok": true,
                    "duration_ms": duration_ms,
                    "diff": diff,
                }),
            )
        }
        Err(issues) => {
            let msg = issues
                .first()
                .map(|i| i.message.clone())
                .unwrap_or_else(|| "Script execution failed".to_owned());
            lock_runtime().last_dry_run = Some(json!({
                "ok": false,
                "error": msg,
                "duration_ms": started.elapsed().as_millis() as u64,
            }));
            validation_reply(envelope, &issues)
        }
    }
}

fn action_recover(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    if command.payload.get("confirm").and_then(Value::as_bool) != Some(true) {
        return error_reply_raw(
            envelope,
            "enhance.recover.confirm",
            "Explicit confirmation is required to recover storage.",
            false,
            true,
        );
    }
    let mut rt = lock_runtime();
    let Some(dir) = rt.dir.clone() else {
        return uninitialized_error(envelope);
    };
    if rt.load_error.is_none() {
        return FeatureReply::ok(
            envelope,
            MODULE,
            json!({ "recovered": false, "revision": rt.state.revision }),
        );
    }
    let path = state_path(&dir);
    if path.exists() {
        let mut suffix = 1u32;
        let backup = loop {
            let candidate = dir.join(format!(".enhance-state.corrupt.{suffix}"));
            if !candidate.exists() || suffix > 10_000 {
                break candidate;
            }
            suffix += 1;
        };
        if fs::rename(&path, &backup).is_err() {
            return error_reply_raw(
                envelope,
                "enhance.storage.recover_failed",
                "The damaged enhancement state could not be moved aside.",
                true,
                true,
            );
        }
    }
    let next = StoredState::default();
    if let Err(code) = write_state(&dir, &next) {
        return error_reply_raw(
            envelope,
            &code,
            "The enhancement state could not be saved.",
            true,
            false,
        );
    }
    rt.state = next;
    rt.undo = None;
    rt.load_error = None;
    rt.state_notice = None;
    cancel_pending(&mut rt);
    FeatureReply::ok(
        envelope,
        MODULE,
        json!({ "recovered": true, "revision": rt.state.revision }),
    )
}

fn script_error_message(code: &str) -> &'static str {
    match code {
        "timeout" => "The script exceeded the time limit.",
        "step_limit" => "The script exhausted its execution budget.",
        "memory_limit" => "The script exceeded the memory limit.",
        "output_limit" => "The script output exceeds the size limit.",
        "missing_entry" => "The script must define main(config).",
        "invalid_signature" => "The script entry signature is not supported.",
        "invalid_return" => "The script returned an unsupported value.",
        "non_finite" => "The script produced a non-finite number.",
        "syntax_error" => "The script has a syntax error.",
        "unsupported_syntax" => "The script uses unsupported syntax.",
        "reference_error" => "The script referenced an undefined name.",
        "type_error" => "The script used a value with the wrong type.",
        "range_error" => "The script used an invalid range.",
        "recursion_limit" => "The script exceeded the recursion limit.",
        "cycle" => "The script returned a cyclic value.",
        "unserializable" => "The script returned a value that cannot be serialized.",
        "thrown" => "The script threw an error.",
        "constant_assignment" => "The script tried to change a constant binding.",
        _ => "The script failed.",
    }
}

fn script_code(raw: &str) -> String {
    if raw.is_empty()
        || raw.len() > 40
        || !raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return "enhance.script.internal".to_owned();
    }
    format!("enhance.script.{raw}")
}

fn run_chain(
    candidate: &Candidate,
    chain: &[Item],
    limits: &Limits,
    cancel: &AtomicBool,
    available: bool,
) -> Outcome {
    let started = Instant::now();
    let chain_deadline = started + Duration::from_millis(limits.chain_ms);
    let mut tree = candidate.tree.clone();
    let mut steps: Vec<Value> = Vec::new();
    for (index, item) in chain.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Outcome {
                result: None,
                diagnostics: vec![],
                steps,
                diff: None,
                tree_digest: None,
                cancelled: true,
            };
        }
        if Instant::now() >= chain_deadline {
            return chain_timeout(index, item, steps);
        }
        let step_started = Instant::now();
        let prior_digest = tree_digest(&tree);
        let result: Result<Value, Vec<Issue>> = match item.kind {
            Kind::Merge => merge::apply(&tree, &item.definition).map_err(|issue| vec![issue]),
            Kind::Nodes => nodes::apply(&tree, &item.definition),
            Kind::Script => run_script(item, &tree, limits, chain_deadline, cancel, available),
        };
        match result {
            Ok(next) => {
                if cancel.load(Ordering::SeqCst) {
                    return Outcome {
                        result: None,
                        diagnostics: vec![],
                        steps,
                        diff: None,
                        tree_digest: None,
                        cancelled: true,
                    };
                }
                if Instant::now() > chain_deadline {
                    return chain_timeout(index, item, steps);
                }
                tree = next;
                steps.push(json!({
                    "index": index,
                    "id": item.id,
                    "name": item.name,
                    "kind": item.kind.as_str(),
                    "status": "ok",
                    "duration_ms": step_started.elapsed().as_millis() as u64,
                    "input_digest": prior_digest,
                    "output_digest": tree_digest(&tree),
                    "step": steps.len(),
                }));
            }
            Err(issues) => {
                if cancel.load(Ordering::SeqCst) {
                    return Outcome {
                        result: None,
                        diagnostics: vec![],
                        steps,
                        diff: None,
                        tree_digest: None,
                        cancelled: true,
                    };
                }
                if matches!(item.kind, Kind::Script)
                    && issues
                        .iter()
                        .any(|issue| issue.code == "enhance.script.cancelled")
                {
                    return Outcome {
                        result: None,
                        diagnostics: vec![],
                        steps,
                        diff: None,
                        tree_digest: None,
                        cancelled: true,
                    };
                }
                let mut diagnostics: Vec<Value> = issues
                    .iter()
                    .map(|issue| issue_json(issue, Some(index), Some(&item.id)))
                    .collect();
                if diagnostics.is_empty() {
                    diagnostics.push(diagnostic_json(
                        &Diagnostic::new(
                            "enhance.preview.failed",
                            "/",
                            Severity::Error,
                            "The enhancement step failed.",
                        ),
                        None,
                        Some(index),
                        Some(&item.id),
                    ));
                }
                return Outcome {
                    result: None,
                    diagnostics,
                    steps,
                    diff: None,
                    tree_digest: None,
                    cancelled: false,
                };
            }
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Outcome {
            result: None,
            diagnostics: vec![],
            steps,
            diff: None,
            tree_digest: None,
            cancelled: true,
        };
    }
    let result = candidate.with_tree(tree);
    let diff = diff::summary(&candidate.tree, &result["tree"]);
    let digest = tree_digest(&result["tree"]);
    Outcome {
        result: Some(result),
        diagnostics: vec![],
        steps,
        diff: Some(diff),
        tree_digest: Some(digest),
        cancelled: false,
    }
}

fn chain_timeout(index: usize, item: &Item, steps: Vec<Value>) -> Outcome {
    let mut diagnostic = Diagnostic::new(
        "enhance.chain.timeout",
        "",
        Severity::Error,
        "The enhancement chain exceeded its total time limit.",
    );
    diagnostic.retryable = false;
    diagnostic.needs_user = true;
    Outcome {
        result: None,
        diagnostics: vec![diagnostic_json(
            &diagnostic,
            None,
            Some(index),
            Some(&item.id),
        )],
        steps,
        diff: None,
        tree_digest: None,
        cancelled: false,
    }
}

fn run_script(
    item: &Item,
    tree: &Value,
    limits: &Limits,
    chain_deadline: Instant,
    cancel: &AtomicBool,
    available: bool,
) -> Result<Value, Vec<Issue>> {
    if !available {
        return Err(vec![Issue::new(
            "enhance.worker.unavailable",
            "/definition/source",
            "The isolated script worker is not available in this process.",
        )]);
    }
    let source = item
        .definition
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            vec![Issue::new(
                "enhance.script.source_missing",
                "/definition/source",
                "A script source string is required.",
            )]
        })?;
    let remaining = chain_deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(vec![Issue::new(
            "enhance.chain.timeout",
            "/definition/source",
            "The enhancement chain exceeded its total time limit.",
        )]);
    }
    let remaining_ms = (remaining.as_millis() as u64).max(1);
    let timeout_ms = limits.script_ms.min(remaining_ms);
    match run_worker(source, tree, timeout_ms, limits, cancel) {
        Ok(value) => Ok(value),
        Err(WorkerFailure::Cancelled) => Err(vec![Issue::new(
            "enhance.script.cancelled",
            "/definition/source",
            "The preview was cancelled.",
        )]),
        Err(WorkerFailure::Timeout) => Err(vec![Issue::new(
            "enhance.script.timeout",
            "/definition/source",
            script_error_message("timeout"),
        )]),
        Err(WorkerFailure::Unavailable) => Err(vec![Issue::new(
            "enhance.worker.unavailable",
            "/definition/source",
            "The isolated script worker is not available in this process.",
        )]),
        Err(WorkerFailure::Failed { code, line, column }) => {
            let issue = Issue::new(
                script_code(&code),
                "/definition/source",
                script_error_message(&code),
            )
            .with_line(line);
            if code == "timeout" {
                // Keep the same visible diagnostic shape as the hard timeout.
            }
            let _ = column;
            Err(vec![issue])
        }
        Err(WorkerFailure::Protocol) => Err(vec![Issue::new(
            "enhance.worker.protocol",
            "/definition/source",
            "The script worker returned an invalid response.",
        )]),
    }
}

enum WorkerFailure {
    Cancelled,
    Timeout,
    Unavailable,
    Failed {
        code: String,
        line: Option<u32>,
        column: Option<u32>,
    },
    Protocol,
}

#[derive(Serialize, Deserialize)]
struct WorkerRequest {
    source: String,
    tree: Value,
    timeout_ms: u64,
    heap_bytes: usize,
    output_bytes: usize,
}

#[derive(Serialize, Deserialize, Default)]
struct WorkerReply {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    column: Option<u32>,
    #[serde(default)]
    steps: u64,
    #[serde(default)]
    heap_used: usize,
}

#[cfg(windows)]
struct JobGuard(*mut core::ffi::c_void);

#[cfg(windows)]
impl Drop for JobGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an owned non-null Job Object handle created by
        // `CreateJobObjectW` and closed once on drop.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
fn constrain_child(child: &std::process::Child, limits: &Limits) -> Result<JobGuard, ()> {
    use std::mem::size_of_val;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    // SAFETY: `CreateJobObjectW` accepts null pointers for default security/name,
    // `info` is a POD Win32 struct valid when zeroed and passed with its exact byte
    // size, and `child.as_raw_handle()` remains valid for the duration of this call.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return Err(());
        }
        let guard = JobGuard(handle);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        // The interpreter accounts JS values. The operating-system cap adds
        // room for the Rust runtime and is a backstop against escape.
        let cap = limits.heap_bytes.saturating_add(192 * 1024 * 1024);
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.ProcessMemoryLimit = cap;
        info.JobMemoryLimit = cap;
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            size_of_val(&info) as u32,
        ) == 0
        {
            return Err(());
        }
        if AssignProcessToJobObject(handle, child.as_raw_handle() as _) == 0 {
            return Err(());
        }
        Ok(guard)
    }
}

#[cfg(test)]
mod tests;

fn worker_command() -> Result<std::process::Command, ()> {
    if !worker_available() {
        return Err(());
    }
    #[cfg(not(target_os = "android"))]
    let exe = std::env::current_exe().map_err(|_| ())?;
    #[cfg(target_os = "android")]
    let exe = ANDROID_WORKER.get().ok_or(())?;
    let mut command = std::process::Command::new(exe);
    #[cfg(test)]
    {
        command.args([
            "--exact",
            "runtime::tests::worker_entry",
            "--ignored",
            "--nocapture",
        ]);
    }
    command.env_clear();
    command.env(WORKER_ENV, "1");
    command.stdin(std::process::Stdio::piped());
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::null());
    // Cap virtual address space on Linux. macOS maps the multi-GiB dyld shared
    // cache and system frameworks into every binary, so a 384 MiB RLIMIT_AS
    // fails in pre_exec (EINVAL) or prevents exec; macOS relies on the JS
    // engine's heap/output budgets and the parent's wall-clock kill deadline.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let limit = 384usize.saturating_mul(1024 * 1024) as u64;
        // SAFETY: `pre_exec` closure only invokes async-signal-safe `libc::setrlimit`
        // with a stack-allocated `rlimit` struct before `exec` in the child process.
        unsafe {
            command.pre_exec(move || {
                let resource = libc::rlimit {
                    rlim_cur: limit as _,
                    rlim_max: limit as _,
                };
                if libc::setrlimit(libc::RLIMIT_AS, &resource) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    Ok(command)
}

fn read_worker_frame(stream: impl Read) -> Result<WorkerReply, String> {
    let mut reader = BufReader::new(stream);
    let mut scanned = 0usize;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|_| "worker_read".to_owned())?;
        if n == 0 {
            return Err("worker_eof".to_owned());
        }
        scanned += n;
        if scanned > 256 * 1024 {
            return Err("worker_marker".to_owned());
        }
        if line.trim_end_matches(['\r', '\n']) == WORKER_MARKER {
            break;
        }
    }
    let mut length = [0u8; 4];
    reader
        .read_exact(&mut length)
        .map_err(|_| "worker_length".to_owned())?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_WORKER_FRAME {
        return Err("worker_frame".to_owned());
    }
    let mut bytes = vec![0u8; length];
    reader
        .read_exact(&mut bytes)
        .map_err(|_| "worker_body".to_owned())?;
    serde_json::from_slice(&bytes).map_err(|_| "worker_json".to_owned())
}

fn kill_and_reap(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn run_worker(
    source: &str,
    tree: &Value,
    timeout_ms: u64,
    limits: &Limits,
    cancel: &AtomicBool,
) -> Result<Value, WorkerFailure> {
    let mut command = worker_command().map_err(|_| WorkerFailure::Unavailable)?;
    let mut child = command.spawn().map_err(|_| WorkerFailure::Unavailable)?;
    #[cfg(windows)]
    let _job = match constrain_child(&child, limits) {
        Ok(job) => job,
        Err(()) => {
            kill_and_reap(&mut child);
            return Err(WorkerFailure::Failed {
                code: "worker_constraint".to_owned(),
                line: None,
                column: None,
            });
        }
    };
    let request = WorkerRequest {
        source: source.to_owned(),
        tree: tree.clone(),
        timeout_ms,
        heap_bytes: limits.heap_bytes,
        output_bytes: limits.output_bytes,
    };
    let payload = match serde_json::to_vec(&request) {
        Ok(payload) if payload.len() <= MAX_WORKER_FRAME => payload,
        _ => {
            kill_and_reap(&mut child);
            return Err(WorkerFailure::Protocol);
        }
    };
    let mut stdin = child.stdin.take().ok_or_else(|| {
        kill_and_reap(&mut child);
        WorkerFailure::Protocol
    })?;
    let stdout = child.stdout.take().ok_or_else(|| {
        kill_and_reap(&mut child);
        WorkerFailure::Protocol
    })?;
    let writer = std::thread::spawn(move || -> Result<(), std::io::Error> {
        stdin.write_all(&(payload.len() as u32).to_be_bytes())?;
        stdin.write_all(&payload)?;
        stdin.flush()
    });
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let result = read_worker_frame(stdout);
        let _ = tx.send(result);
    });
    let hard_deadline =
        Instant::now() + Duration::from_millis(timeout_ms.saturating_add(WORKER_STARTUP_GRACE_MS));
    let reply = loop {
        if cancel.load(Ordering::SeqCst) {
            kill_and_reap(&mut child);
            let _ = writer.join();
            let _ = reader.join();
            return Err(WorkerFailure::Cancelled);
        }
        match rx.try_recv() {
            Ok(result) => break result,
            Err(mpsc::TryRecvError::Disconnected) => {
                kill_and_reap(&mut child);
                let _ = writer.join();
                let _ = reader.join();
                return Err(WorkerFailure::Protocol);
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= hard_deadline {
            kill_and_reap(&mut child);
            let _ = writer.join();
            let _ = reader.join();
            return Err(WorkerFailure::Timeout);
        }
        std::thread::sleep(Duration::from_millis(4));
    };
    let _ = writer.join();
    let _ = reader.join();
    // The worker exits after one reply. Poll briefly, then make sure no child
    // process survives even if its main thread did not terminate cleanly.
    let exit_deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            _ if Instant::now() >= exit_deadline => {
                kill_and_reap(&mut child);
                break;
            }
            _ => std::thread::sleep(Duration::from_millis(4)),
        }
    }
    let reply = reply.map_err(|_| WorkerFailure::Protocol)?;
    if !reply.ok {
        if reply.code == "timeout" {
            return Err(WorkerFailure::Timeout);
        }
        if reply.code == "worker_constraint" {
            return Err(WorkerFailure::Failed {
                code: "worker_constraint".to_owned(),
                line: None,
                column: None,
            });
        }
        let _ = (reply.message, reply.steps, reply.heap_used);
        return Err(WorkerFailure::Failed {
            code: reply.code,
            line: reply.line,
            column: reply.column,
        });
    }
    Ok(reply.value)
}

fn worker_respond(reply: &WorkerReply) {
    let bytes = serde_json::to_vec(reply)
        .unwrap_or_else(|_| b"{\"ok\":false,\"code\":\"worker_protocol\"}".to_vec());
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(WORKER_MARKER.as_bytes());
    let _ = stdout.write_all(b"\n");
    let _ = stdout.write_all(&(bytes.len() as u32).to_be_bytes());
    let _ = stdout.write_all(&bytes);
    let _ = stdout.flush();
}

fn worker_main() -> ! {
    let mut length = [0u8; 4];
    let stdin = std::io::stdin();
    let mut stdin = stdin.lock();
    if stdin.read_exact(&mut length).is_err() {
        std::process::exit(2);
    }
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_WORKER_FRAME {
        std::process::exit(2);
    }
    let mut bytes = vec![0u8; length];
    if stdin.read_exact(&mut bytes).is_err() {
        std::process::exit(2);
    }
    let request: WorkerRequest = match serde_json::from_slice(&bytes) {
        Ok(request) => request,
        Err(_) => {
            worker_respond(&WorkerReply {
                ok: false,
                code: "worker_protocol".to_owned(),
                ..WorkerReply::default()
            });
            std::process::exit(0);
        }
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let deadline = Instant::now() + Duration::from_millis(request.timeout_ms);
        js::execute(
            &request.source,
            &request.tree,
            deadline,
            request.heap_bytes,
            request.output_bytes,
        )
    }));
    let reply = match outcome {
        Ok(Ok(output)) => WorkerReply {
            ok: true,
            value: output.value,
            code: String::new(),
            message: String::new(),
            line: None,
            column: None,
            steps: output.steps,
            heap_used: output.heap_used,
        },
        Ok(Err(error)) => WorkerReply {
            ok: false,
            value: Value::Null,
            code: error.code.to_owned(),
            message: error.message.to_owned(),
            line: Some(error.line),
            column: Some(error.column),
            steps: 0,
            heap_used: 0,
        },
        Err(_) => WorkerReply {
            ok: false,
            value: Value::Null,
            code: "internal_error".to_owned(),
            message: "worker panic".to_owned(),
            line: None,
            column: None,
            steps: 0,
            heap_used: 0,
        },
    };
    worker_respond(&reply);
    std::process::exit(0);
}

/// Register the exact normal-source snapshot the host is about to preview,
/// refresh or delete. `revision` is the subscription content revision and
/// `tree` is the original, unenhanced tree. Call on every source refresh; call
/// `forget_source` on deletion. The registry is process-local and is not
/// restored from disk, so the host must populate it after startup.
fn build_observed_meta(revision: u64, tree: &Value) -> ObservedMeta {
    let nodes = tree
        .get("proxies")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.get("name").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut groups = Vec::new();
    let mut group_members = HashMap::new();
    if let Some(arr) = tree.get("proxy-groups").and_then(Value::as_array) {
        for g in arr {
            let Some(name) = g.get("name").and_then(Value::as_str) else {
                continue;
            };
            groups.push(name.to_owned());
            let members: Vec<String> = g
                .get("proxies")
                .and_then(Value::as_array)
                .map(|m| {
                    m.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            group_members.insert(name.to_owned(), members);
        }
    }
    let rules: Vec<String> = tree
        .get("rules")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .take(2000)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let has_fallback_rule = rules.iter().any(|r| {
        r.trim_start()
            .get(..6)
            .is_some_and(|p| p.eq_ignore_ascii_case("MATCH,"))
    });
    let mut safe_scalars = serde_json::Map::new();
    if let Some(obj) = tree.as_object() {
        for key in [
            "log-level",
            "mode",
            "allow-lan",
            "ipv6",
            "mixed-port",
            "port",
            "socks-port",
            "find-process-mode",
            "unified-delay",
            "tcp-concurrent",
        ] {
            if let Some(v) = obj.get(key)
                && matches!(v, Value::String(_) | Value::Bool(_) | Value::Number(_))
            {
                safe_scalars.insert(key.to_owned(), v.clone());
            }
        }
    }
    ObservedMeta {
        revision,
        nodes,
        groups,
        rules,
        has_fallback_rule,
        group_members,
        safe_scalars,
    }
}

pub fn observe_source(profile_id: &str, revision: u64, tree: &Value) -> bool {
    if profile_id.trim().is_empty() || !tree.is_object() {
        return false;
    }
    let meta = build_observed_meta(revision, tree);
    let mut rt = lock_runtime();
    rt.sources.insert(
        profile_id.to_owned(),
        ObservedSource {
            revision,
            tree_digest: tree_digest(tree),
        },
    );
    rt.source_metas.insert(profile_id.to_owned(), meta);
    // An unrelated card seen first during startup cannot invalidate a
    // confirmation that is still waiting for its own source binding.
    if rt
        .last_applied
        .as_ref()
        .is_some_and(|v| v["enhanced"]["profile_id"] == profile_id)
    {
        discard_invalid_applied(&mut rt);
    }
    true
}

/// Returns non-sensitive observed metadata (node names, group names, rules,
/// safe scalar keys) for the given source ID without exposing credentials.
pub fn source_meta(profile_id: &str) -> Value {
    let rt = lock_runtime();
    rt.source_metas
        .get(profile_id)
        .map(|m| serde_json::to_value(m).unwrap_or(Value::Null))
        .unwrap_or(Value::Null)
}

/// Preview helper for P2 dynamic node pattern replacement using the exact same
/// bounded matcher as the runtime engine.
pub fn dynamic_replace_preview(name: &str, pattern: &str, replacement: &str) -> Option<String> {
    super::nodes::dynamic_replace(name, pattern, replacement)
}

/// Runs enabled and trusted extensions without changing the preview or authorizing publication.
pub fn precheck_all(sources: Vec<(String, u64, Value)>) -> Value {
    let cancel = AtomicBool::new(false);
    let results: Vec<_> = sources
        .into_iter()
        .map(|(id, revision, tree)| precheck_one(&id, revision, tree, &cancel))
        .collect();
    json!({ "results": results })
}

/// Hosts can read one catalog entry at a time. The same cancellation flag
/// reaches the script worker, including during the final step.
pub fn precheck_one(profile_id: &str, revision: u64, tree: Value, cancel: &AtomicBool) -> Value {
    let chain = chain_for(&lock_runtime().state, profile_id);
    if chain.is_empty() {
        return json!({"profile_id":profile_id, "status":"skipped","reason":"no_enabled_items"});
    }
    let mut input = json!({"profile_id":profile_id,"revision":revision});
    input["tree"] = tree;
    let Ok(candidate) = Candidate::parse(&input) else {
        return json!({"profile_id":profile_id,"status":"failed","reason":"invalid_candidate"});
    };
    drop(input);
    let outcome = run_chain(
        &candidate,
        &chain,
        &Limits::default(),
        cancel,
        worker_available(),
    );
    if let Some(diff) = outcome.diff {
        let added = diff["added"].as_u64().unwrap_or(0);
        let removed = diff["removed"].as_u64().unwrap_or(0);
        let changed = diff["changed"].as_u64().unwrap_or(0);
        let status = if added + removed + changed == 0 {
            "no_match"
        } else {
            "ok"
        };
        json!({"profile_id":profile_id,"status":status,"added":added,
            "removed":removed,"changed":changed,"item_count":chain.len()})
    } else {
        let reason = outcome
            .diagnostics
            .first()
            .and_then(|d| d["code"].as_str())
            .unwrap_or("enhance.preview.failed");
        json!({"profile_id":profile_id,"status":"failed","reason":reason})
    }
}

/// The host rejects a report if a definition changed while it read the library.
pub fn panel_revision() -> u64 {
    lock_runtime().state.revision
}

/// Stores the latest host-driven cross-subscription precheck summary for the UI.
pub fn set_last_precheck(value: Value) {
    lock_runtime().last_precheck = Some(value);
}

/// Canonical digest of the original tree used by bound previews. Service code
/// must put this value in the candidate's `tree_digest` field.
pub fn source_tree_digest(tree: &Value) -> String {
    tree_digest(tree)
}

pub fn forget_source(profile_id: &str) {
    let mut rt = lock_runtime();
    rt.sources.remove(profile_id);
    rt.source_metas.remove(profile_id);
}

/// Re-run only the enabled and trusted chain for a freshly loaded original
/// source, then commit the result as the sole publishable applied candidate.
/// The caller must invoke `observe_source` with the new snapshot first and pass
/// the same revision/tree here. Returns `Ok(None)` when the source has no
/// enabled extensions. The host owns the actual draft-file swap: replace its
/// `enhanced:{id}` draft with the returned Draft only after Ok(Some), and
/// remove/leave the original unchanged on Err. No result is committed on any
/// error. This function is blocking (bounded by the chain timeout).
pub fn recompute_authorized(
    profile_id: &str,
    revision: u64,
    tree: &Value,
    default_name: &str,
) -> Result<Option<clashlite_common::Draft>, String> {
    let mut rt = lock_runtime();
    if rt.dir.is_none() {
        return Err("enhance.storage.uninitialized".to_owned());
    }
    if let Some(error) = &rt.load_error {
        return Err(error.clone());
    }
    if !tree.is_object() {
        return Err("enhance.source.invalid".to_owned());
    }
    let original_digest = tree_digest(tree);
    let Some(binding) = binding_for(&rt, profile_id, revision, &original_digest) else {
        return Err("enhance.source.stale".to_owned());
    };
    let chain = chain_for(&rt.state, profile_id);
    if chain.is_empty() {
        if rt
            .last_applied
            .as_ref()
            .is_some_and(|applied| applied["enhanced"]["profile_id"].as_str() == Some(profile_id))
        {
            cancel_pending(&mut rt);
        }
        return Ok(None);
    }
    let (draft, mut applied) = recompute_output(
        profile_id,
        revision,
        tree,
        default_name,
        &chain,
        rt.state.revision,
    )?;
    applied["source_binding"] = serde_json::to_value(&binding).unwrap_or(Value::Null);
    let Some(dir) = rt.dir.clone() else {
        return Err("enhance.storage.uninitialized".to_owned());
    };
    write_applied(
        &dir,
        &AppliedRecord {
            value: applied.clone(),
            source: Some(binding),
        },
    )?;
    rt.last_applied = Some(applied);
    Ok(Some(draft))
}

/// Rebuild only an existing copy after the catalog has validated new source
/// bytes. This path never changes the interactive preview or grants permission
/// to publish a different subscription. The catalog verifies the derived YAML.
pub fn refreshed_copy(
    profile_id: &str,
    revision: u64,
    tree: &Value,
    name: &str,
    version: u64,
) -> Result<Option<clashlite_common::Draft>, String> {
    let chain = {
        let rt = lock_runtime();
        if rt.dir.is_none()
            || rt.load_error.is_some()
            || rt.state.revision != version
            || !tree.is_object()
        {
            return Err("enhance.source.stale".to_owned());
        }
        chain_for(&rt.state, profile_id)
    };
    if chain.is_empty() {
        return Ok(None);
    }
    let (draft, _) = recompute_output(profile_id, revision, tree, name, &chain, version)?;
    if panel_revision() != version {
        return Err("enhance.source.stale".to_owned());
    }
    Ok(Some(draft))
}

fn recompute_output(
    profile_id: &str,
    revision: u64,
    tree: &Value,
    default_name: &str,
    chain: &[Item],
    version: u64,
) -> Result<(clashlite_common::Draft, Value), String> {
    for item in chain {
        if !validate_item(item).is_empty() || item_digest(item) != item.digest || !item.is_trusted()
        {
            return Err("enhance.item.untrusted".to_owned());
        }
    }
    let candidate = Candidate {
        value: json!({"profile_id": profile_id, "revision": revision,
            "origin": "profile", "enhanced": false}),
        tree: tree.clone(),
        profile_id: profile_id.to_owned(),
        revision,
    };
    let cancel = AtomicBool::new(false);
    let outcome = run_chain(
        &candidate,
        chain,
        &Limits::default(),
        &cancel,
        worker_available(),
    );
    let Some(result) = outcome.result else {
        return Err(outcome
            .diagnostics
            .first()
            .and_then(|diagnostic| diagnostic.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("enhance.preview.failed")
            .to_owned());
    };
    let digest = tree_digest(&result["tree"]);
    let applied = json!({
        "enhanced": result,
        "chain_digest": chain_digest(chain),
        "tree_digest": digest,
        "diff": outcome.diff,
        "steps": outcome.steps,
        "base_revision": version,
    });
    let draft = clashlite_common::Draft {
        key: format!("enhanced:{profile_id}"),
        name: default_name.to_owned(),
        yaml: serde_yaml::to_string(&result["tree"])
            .map_err(|_| "enhance.applied.write_failed".to_owned())?,
        digest,
    };
    Ok((draft, applied))
}

// Only publish the confirmed tree. A second script run could produce different output.
pub fn publication(cmd: &FeatureCommand, default_name: &str) -> Option<clashlite_common::Draft> {
    let rt = lock_runtime();
    let applied = rt.last_applied.as_ref()?;
    if !applied_current(&rt, applied) {
        return None;
    }
    let candidate = &applied["enhanced"];
    let id = candidate["profile_id"].as_str()?;
    if let Some(target) = cmd.envelope.profile_id.as_deref()
        && target != id
    {
        return None;
    }
    if let Some(target) = cmd.payload.get("profile_id").and_then(Value::as_str)
        && target != id
    {
        return None;
    }
    let digest = tree_digest(&candidate["tree"]);
    if cmd.envelope.cancelled
        || cmd.envelope.base_revision != rt.state.revision
        || applied["base_revision"] != rt.state.revision
        || applied["tree_digest"] != digest
        || cmd.payload["digest"] != digest
        || !candidate["tree"].is_object()
    {
        return None;
    }
    let yaml = serde_yaml::to_string(&candidate["tree"]).ok()?;
    Some(clashlite_common::Draft {
        key: format!("enhanced:{id}"),
        name: default_name.to_owned(),
        yaml,
        digest,
    })
}
