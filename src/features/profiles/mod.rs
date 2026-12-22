//! Profiles: subscription sources, scheduling, cache, editable drafts and persistence.
//!
//! All state mutation happens behind one runtime mutex.  Handlers build a candidate
//! ShellState, persist it atomically, and only then publish it in memory.  Network
//! workers re-check a per-record generation before committing a result so stale
//! responses can never overwrite a newer edit, import or activation.

pub(crate) mod core;
mod gzip;
#[cfg(test)]
mod tests;
pub(crate) mod transfer;
mod worker;

use super::common::{Diagnostic, FeatureCommand, FeatureReply, Severity};
use core::{HistEntry, Preview, ProxyMode, Record, ShellState};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use transfer::{CurlTransport, TransferError, Transport};
use worker::{spawn_ready_locked, start_update_locked, tick_locked};

// ---------------------------------------------------------------------------
// Localisation
// ---------------------------------------------------------------------------

/// Translate a module key using the current UI locale, falling back to English.
pub(crate) fn tr(key: &str) -> String {
    crate::i18n::feature_tr(crate::i18n::feature_locales::PROFILES, key)
        .unwrap_or(key)
        .to_owned()
}

pub(crate) fn tr_args(key: &str, args: &[(&str, String)]) -> String {
    let mut out = tr(key);
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

fn err_text(code: &str) -> String {
    let key = format!("err.{code}");
    let value = tr(&key);
    if value == key {
        tr_args("err.unknown", &[("code", code.to_string())])
    } else {
        value
    }
}

// ---------------------------------------------------------------------------
// Clock and application adapter
// ---------------------------------------------------------------------------

/// Testable clock.  Sleeping must observe cancellation so a cancelled retry
/// does not wait for the backoff to expire.
pub(crate) trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
    fn sleep(&self, ms: u64, cancel: &AtomicBool) -> bool;
}

#[derive(Default)]
struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn sleep(&self, ms: u64, cancel: &AtomicBool) -> bool {
        let deadline = self.now_ms().saturating_add(ms);
        loop {
            if cancel.load(Ordering::SeqCst) {
                return false;
            }
            let now = self.now_ms();
            if now >= deadline {
                return true;
            }
            std::thread::sleep(Duration::from_millis((deadline - now).min(20)));
        }
    }
}

/// Service boundary for applying an active profile.  The host must install an
/// implementation with real kernel loading before activation is allowed.  The
/// built-in default is [`UnavailableApply`], which always fails; returning Err
/// must leave the previous active config untouched.
pub(crate) trait ApplyAdapter: Send + Sync {
    fn apply(&self, id: &str, digest: Option<&str>, previous: Option<&str>) -> Result<(), String>;
}

#[cfg(test)]
pub(crate) struct AcceptApply;

#[cfg(test)]
impl ApplyAdapter for AcceptApply {
    fn apply(
        &self,
        _id: &str,
        _digest: Option<&str>,
        _previous: Option<&str>,
    ) -> Result<(), String> {
        Ok(())
    }
}

/// Reserved adapter failure meaning that the host never installed an apply
/// bridge.  It is mapped to a localized, user-visible error instead of being
/// treated as a success.
pub(super) const APPLY_UNAVAILABLE: &str = "apply.unavailable";

pub(crate) struct UnavailableApply;

impl ApplyAdapter for UnavailableApply {
    fn apply(
        &self,
        _id: &str,
        _digest: Option<&str>,
        _previous: Option<&str>,
    ) -> Result<(), String> {
        Err(APPLY_UNAVAILABLE.to_string())
    }
}

/// Production adapter created by [`install_apply_bridge`].  The closure is the
/// host-owned transaction: publish the active record's committed draft, load
/// its `digest`, and return `Err` only after leaving the previous kernel config
/// in place.  The module never treats an uninstalled bridge as a success.
type ApplyBridge =
    Arc<dyn Fn(&str, Option<&str>, Option<&str>) -> Result<(), String> + Send + Sync>;

pub(crate) struct HostApplyAdapter {
    apply: ApplyBridge,
}

impl HostApplyAdapter {
    pub(crate) fn new(apply: ApplyBridge) -> Self {
        Self { apply }
    }
}

impl ApplyAdapter for HostApplyAdapter {
    fn apply(&self, id: &str, digest: Option<&str>, previous: Option<&str>) -> Result<(), String> {
        (self.apply)(id, digest, previous)
    }
}

fn default_apply_adapter() -> Arc<dyn ApplyAdapter> {
    Arc::new(UnavailableApply)
}

static APPLY_ADAPTER: OnceLock<Mutex<Arc<dyn ApplyAdapter>>> = OnceLock::new();

fn global_apply_slot() -> &'static Mutex<Arc<dyn ApplyAdapter>> {
    APPLY_ADAPTER.get_or_init(|| Mutex::new(default_apply_adapter()))
}

/// Install the host's apply adapter.  Can be called before or after `init`.
/// This is the integration entry point; production wiring is owned by the host.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn set_apply_adapter(adapter: Arc<dyn ApplyAdapter>) {
    *global_apply_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = adapter;
    let mut rt = lock_runtime();
    if rt.initialized {
        rt.apply = global_apply_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
    }
}

/// Install the service-owned publish/reload transaction.  `service.rs` calls
/// this once during startup (after it owns the catalog/kernel mutex and before
/// any activation); without it the safe [`UnavailableApply`] fallback rejects
/// every activation instead of letting the module claim a config is live.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn install_apply_bridge(apply: ApplyBridge) {
    set_apply_adapter(Arc::new(HostApplyAdapter::new(apply)));
}

/// Read the active record last committed from the host catalog.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn host_active() -> Option<String> {
    lock_runtime().state.active.clone()
}

/// Atomic host -> module active-state hook.  Call after the service has
/// committed/activated catalog profile `active` (and rolled back its own
/// activation on error).  `None` clears active.  The state file is committed
/// before memory changes, so a persistence failure keeps the previous value
/// and the caller can restore the catalog to it.  Restart reloads it verbatim.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn sync_host_active(active: Option<&str>) -> Result<(), String> {
    let mut rt = lock_runtime();
    if !rt.initialized {
        return Err("not.initialized".into());
    }
    if let Some(id) = active
        && rt.state.record(id).is_none()
    {
        return Err("record.not_found".into());
    }
    if rt.state.active.as_deref() == active {
        return Ok(());
    }
    let mut candidate = rt.state.clone();
    candidate.active = active.map(str::to_owned);
    commit_state(&mut rt, candidate).map_err(|e| e.code)
}

// ---------------------------------------------------------------------------
// Test fault injection (cfg(test) only)
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(super) static FAIL_STATE_WRITE: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
pub(super) static FAIL_BLOB_WRITE: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
pub(super) static FAIL_BLOB_RENAME: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Runtime
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct TaskState {
    id: String,
    record_id: String,
    kind: String,
    batch: Option<String>,
    phase: String,
    attempt: u32,
    max_attempts: u32,
    cancel: Arc<AtomicBool>,
    started_at: u64,
    finished_at: Option<u64>,
    retry_at: Option<u64>,
    error: Option<String>,
    // In-memory scheduling guard: a queued/retrying worker thread exists once this is true.
    spawned: bool,
}

impl TaskState {
    fn json(&self) -> Value {
        json!({
            "id": self.id, "record_id": self.record_id, "kind": self.kind, "batch_id": self.batch,
            "phase": self.phase, "attempt": self.attempt, "max_attempts": self.max_attempts,
            "started_at": self.started_at, "finished_at": self.finished_at,
            "retry_at": self.retry_at, "error": self.error,
            "cancel_requested": self.cancel.load(Ordering::SeqCst),
        })
    }

    fn terminal(&self) -> bool {
        matches!(self.phase.as_str(), "done" | "failed" | "cancelled")
    }
}

#[derive(Clone)]
struct Draft {
    id: String,
    base_revision: u64,
    text: String,
    original: String,
    undo: Vec<String>,
    redo: Vec<String>,
    dirty: bool,
    preview: Preview,
    override_sha: String,
}

#[derive(Clone, Default)]
struct Reveals {
    text: bool,
    link: bool,
    auth: bool,
    override_yaml: bool,
}

struct DetailCache {
    key: String,
    preview: Preview,
}

#[derive(Clone)]
struct DeletedProfile {
    record: Record,
    blobs: Vec<(String, Vec<u8>)>,
    was_active: bool,
}

struct Runtime {
    initialized: bool,
    dir: PathBuf,
    state: ShellState,
    epoch: u64,
    transport: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
    apply: Arc<dyn ApplyAdapter>,
    tasks: HashMap<String, TaskState>,
    task_order: Vec<String>,
    active_tasks: HashMap<String, String>,
    generations: HashMap<String, u64>,
    next_task: u64,
    next_batch: u64,
    drafts: HashMap<String, Draft>,
    selected: Option<String>,
    reveals: Reveals,
    detail_cache: Option<DetailCache>,
    last_deleted: Option<DeletedProfile>,
    last_error: Option<Value>,
    persist_error: Option<String>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            initialized: false,
            dir: PathBuf::new(),
            state: ShellState::default(),
            epoch: 0,
            transport: Arc::new(CurlTransport),
            clock: Arc::new(SystemClock),
            apply: default_apply_adapter(),
            tasks: HashMap::new(),
            task_order: Vec::new(),
            active_tasks: HashMap::new(),
            generations: HashMap::new(),
            next_task: 0,
            next_batch: 0,
            drafts: HashMap::new(),
            selected: None,
            reveals: Reveals::default(),
            detail_cache: None,
            last_deleted: None,
            last_error: None,
            persist_error: None,
        }
    }
}

static APPLY_STAGING: OnceLock<Mutex<Vec<super::Draft>>> = OnceLock::new();

fn apply_staging() -> &'static Mutex<Vec<super::Draft>> {
    APPLY_STAGING.get_or_init(|| Mutex::new(Vec::new()))
}

/// Called by the host bridge while the profiles mutex is held. Only the
/// separate staging queue is locked here, never the runtime.
pub(crate) fn take_staged(id: &str, digest: &str) -> Option<super::Draft> {
    let mut queue = apply_staging().lock().unwrap_or_else(|e| e.into_inner());
    let index = queue
        .iter()
        .position(|d| d.key == format!("profile:{id}") && d.digest == digest)?;
    Some(queue.remove(index))
}

fn publication_locked(rt: &Runtime, id: &str, digest: &str) -> Option<super::Draft> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        || digest.len() != 64
        || !digest.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    let rec = rt.state.record(id)?;
    if rec.needs_user {
        return None;
    }
    let yaml = fs::read_to_string(blob_path(&rt.dir, id, digest)).ok()?;
    if core::sha256_hex(yaml.as_bytes()) != digest {
        return None;
    }
    Some(super::Draft {
        key: format!("profile:{id}"),
        name: rec.name.clone(),
        yaml,
        digest: digest.to_owned(),
    })
}

/// Publish the committed draft to the host, staging it where the host bridge
/// runs synchronously on this call stack. The bridge cannot re-enter the
/// runtime mutex, so the snapshot is handed over out of band.
fn apply_tx(
    rt: &Runtime,
    id: &str,
    digest: Option<&str>,
    previous: Option<&str>,
) -> Result<(), String> {
    let staged = digest.and_then(|d| publication_locked(rt, id, d));
    if let Some(draft) = staged.clone() {
        apply_staging()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(draft);
    }
    let result = rt.apply.apply(id, digest, previous); // already staged above
    if let Some(draft) = staged {
        let mut queue = apply_staging().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(index) = queue
            .iter()
            .position(|d| d.key == draft.key && d.digest == draft.digest)
        {
            queue.remove(index);
        }
    }
    result
}

/// Revision-bound snapshot for the onboarding activation hook, which is not
/// called while the profiles mutex is held.
pub(crate) fn staged_draft(id: &str, digest: &str, revision: Option<u64>) -> Option<super::Draft> {
    let rt = lock_runtime();
    if revision.is_some_and(|r| rt.state.record(id).map(|rec| rec.revision) != Some(r)) {
        return None;
    }
    publication_locked(&rt, id, digest)
}

static RUNTIME: OnceLock<Mutex<Runtime>> = OnceLock::new();
static EPOCH_COUNTER: AtomicU64 = AtomicU64::new(1);

fn runtime_cell() -> &'static Mutex<Runtime> {
    RUNTIME.get_or_init(|| Mutex::new(Runtime::default()))
}

fn lock_runtime() -> MutexGuard<'static, Runtime> {
    runtime_cell().lock().unwrap_or_else(|e| e.into_inner())
}

fn next_epoch() -> u64 {
    EPOCH_COUNTER.fetch_add(1, Ordering::SeqCst)
}

// ---------------------------------------------------------------------------
// Paths and atomic persistence
// ---------------------------------------------------------------------------

fn feature_dir(app_dir: &Path) -> PathBuf {
    app_dir.join("feature-profiles")
}

fn state_path(root: &Path) -> PathBuf {
    root.join("state.json")
}

fn tmp_dir(root: &Path) -> PathBuf {
    root.join("tmp")
}

fn blob_path(root: &Path, id: &str, name: &str) -> PathBuf {
    root.join("blobs").join(id).join(format!("{name}.yaml"))
}

fn cleanup_tmp(root: &Path) {
    let dir = tmp_dir(root);
    let _ = fs::create_dir_all(&dir);
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn save_state_file(root: &Path, state: &ShellState) -> Result<(), String> {
    #[cfg(test)]
    if FAIL_STATE_WRITE.load(Ordering::SeqCst) {
        return Err("state.write_failed".into());
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("state.encode:{e}"))?;
    let tmp = tmp_dir(root);
    fs::create_dir_all(&tmp).map_err(|e| format!("state.tmp:{}", e.kind()))?;
    let mut file =
        tempfile::NamedTempFile::new_in(&tmp).map_err(|e| format!("state.tmp:{}", e.kind()))?;
    file.write_all(&bytes)
        .map_err(|e| format!("state.write:{}", e.kind()))?;
    file.as_file()
        .sync_all()
        .map_err(|e| format!("state.sync:{}", e.kind()))?;
    file.persist(state_path(root))
        .map_err(|e| format!("state.rename:{}", e.error.kind()))?;
    Ok(())
}

fn write_blob(root: &Path, id: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    #[cfg(test)]
    if FAIL_BLOB_WRITE.load(Ordering::SeqCst) {
        return Err("blob.write_failed".into());
    }
    let target = blob_path(root, id, name);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("blob.dir:{}", e.kind()))?;
    }
    let tmp = tmp_dir(root);
    fs::create_dir_all(&tmp).map_err(|e| format!("blob.tmp:{}", e.kind()))?;
    let mut file =
        tempfile::NamedTempFile::new_in(&tmp).map_err(|e| format!("blob.tmp:{}", e.kind()))?;
    file.write_all(bytes)
        .map_err(|e| format!("blob.write:{}", e.kind()))?;
    file.as_file()
        .sync_all()
        .map_err(|e| format!("blob.sync:{}", e.kind()))?;
    #[cfg(test)]
    if FAIL_BLOB_RENAME.load(Ordering::SeqCst) {
        return Err("blob.rename_blocked".into());
    }
    file.persist(&target)
        .map_err(|e| format!("blob.rename:{}", e.error.kind()))?;
    Ok(())
}

fn load_state_file(root: &Path, clock: &dyn Clock) -> (ShellState, Option<String>) {
    let path = state_path(root);
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<ShellState>(&bytes) {
            Ok(s) => (s, None),
            Err(_) => {
                let backup = root.join(format!("state.json.corrupt-{}", clock.now_ms()));
                let _ = fs::rename(&path, &backup);
                (ShellState::default(), Some("state.corrupt".into()))
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (ShellState::default(), None),
        Err(e) => (
            ShellState::default(),
            Some(format!("state.read:{}", e.kind())),
        ),
    }
}

fn raw_blob_name(raw_digest: &str) -> String {
    format!("raw-{raw_digest}")
}

/// Read the imported raw document.  Older records only have the final blob, so
/// fall back to that; this keeps legacy/migrated state viewable after upgrade.
fn load_raw_text(root: &Path, rec: &Record) -> Result<String, String> {
    if let Some(raw_d) = rec.cache.raw_digest.as_deref() {
        let path = blob_path(root, &rec.id, &raw_blob_name(raw_d));
        if let Ok(s) = fs::read_to_string(&path) {
            return Ok(s);
        }
    }
    let digest = rec
        .current_digest
        .as_deref()
        .ok_or_else(|| "content.missing".to_string())?;
    fs::read_to_string(blob_path(root, &rec.id, digest)).map_err(|_| "content.missing".to_string())
}

fn override_sha(override_yaml: Option<&str>) -> String {
    core::sha256_hex(override_yaml.unwrap_or("").as_bytes())
}

fn fetch_fingerprint(link: &str, s: &core::DownloadSettings) -> String {
    let mut secret = String::new();
    if let Some(sealed) = s.auth_header.as_deref() {
        if let Ok(raw) = core::unseal(sealed) {
            secret = core::sha256_hex(raw.as_bytes());
        } else {
            secret = "unseal".into();
        }
    }
    core::sha256_hex(
        format!(
            "{link}|{:?}|{:?}|{}|{secret}",
            s.user_agent, s.proxy, s.timeout_secs
        )
        .as_bytes(),
    )
}

fn status_failure(
    status: u16,
    headers: &[(String, String)],
    now: u64,
) -> (String, bool, bool, Option<u64>) {
    // (code, retryable, needs_user, retry_after_ms)
    match status {
        401 | 403 => ("auth.rejected".into(), false, true, None),
        429 => {
            // HTTP dates and Retry-After are seconds based; runtime time is millis.
            let remaining = transfer::parse_retry_after(headers, now / 1000)
                .map(|at| at.saturating_sub(now / 1000).saturating_mul(1000));
            ("http.rate_limited".into(), true, false, remaining)
        }
        408 => ("http.timeout_status".into(), true, false, None),
        500..=599 => ("http.server".into(), true, false, None),
        400..=499 => ("http.client".into(), false, false, None),
        300..=399 => ("http.unexpected_redirect".into(), false, false, None),
        _ => (format!("http.status_{status}"), false, false, None),
    }
}

fn transfer_failure(e: &TransferError, _now: u64) -> (String, bool, bool, Option<u64>) {
    let code = e.kind();
    (code.to_string(), e.retryable(), false, None)
}

fn retry_delay_ms(attempt: u32, retry_after_ms: Option<u64>) -> u64 {
    if let Some(ms) = retry_after_ms {
        return ms.min(24 * 60 * 60 * 1000);
    }
    let base = 200u64.saturating_mul(1u64 << (attempt.saturating_sub(1).min(8)));
    base.min(30_000)
}

fn mask_tree(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, val) in map {
                let low = key.to_ascii_lowercase();
                let sensitive = [
                    "password",
                    "passwd",
                    "uuid",
                    "secret",
                    "token",
                    "private-key",
                    "private_key",
                    "pre-shared-key",
                    "psk",
                    "username",
                    "auth",
                    "authorization",
                    "url",
                ]
                .iter()
                .any(|w| low.contains(w));
                if sensitive {
                    out.insert(key.clone(), Value::String(core::MASK.to_string()));
                } else {
                    out.insert(key.clone(), mask_tree(val));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(mask_tree).collect()),
        other => other.clone(),
    }
}

fn preview_json(p: &Preview, reveal: bool) -> Value {
    let mut diagnostics = serde_json::to_value(&p.diagnostics).unwrap_or_else(|_| json!([]));
    if let (Some(line), Some(items)) = (p.syntax_line, diagnostics.as_array_mut()) {
        for item in items {
            if let Some(obj) = item.as_object_mut() {
                obj.insert("syntax_line".into(), json!(line));
            }
        }
    }
    let (enhanced, final_yaml, diff, tree) = if reveal {
        (
            p.enhanced_yaml.clone(),
            p.final_yaml.clone(),
            p.diff.clone(),
            p.tree.clone(),
        )
    } else {
        (
            core::mask_yaml(&p.enhanced_yaml),
            core::mask_yaml(&p.final_yaml),
            core::mask_yaml(&p.diff),
            mask_tree(&p.tree),
        )
    };
    let rule_count = p
        .tree
        .get("rules")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    json!({
        "valid": p.valid,
        "digest": p.digest,
        "diagnostics": diagnostics,
        "syntax_line": p.syntax_line,
        "enhanced_yaml": enhanced,
        "final_yaml": final_yaml,
        "diff": diff,
        "tree": tree,
        "rule_count": rule_count,
    })
}

fn draft_json(d: &Draft, reveal: bool) -> Value {
    let text = if reveal {
        d.text.clone()
    } else {
        core::mask_yaml(&d.text)
    };
    json!({
        "id": d.id,
        "open": true,
        "dirty": d.dirty,
        "base_revision": d.base_revision,
        "text": text,
        "can_undo": !d.undo.is_empty(),
        "can_redo": !d.redo.is_empty(),
        "undo_count": d.undo.len(),
        "redo_count": d.redo.len(),
        "preview": preview_json(&d.preview, reveal),
    })
}

fn initial_detail_snapshot(rt: &mut Runtime, id: &str) -> Value {
    let rec = match rt.state.record(id) {
        Some(r) => r.clone(),
        None => return Value::Null,
    };
    let reveals = rt.reveals.clone();
    let raw = load_raw_text(&rt.dir, &rec).ok();
    let mut detail = Map::new();
    detail.insert("id".into(), json!(rec.id));
    detail.insert("has_content".into(), json!(raw.is_some()));
    if let Some(raw_text) = raw.as_deref() {
        let current_override = override_sha(rt.state.settings.override_yaml.as_deref());
        let key = format!("{}|{}|{}", rec.id, rec.revision, current_override);
        let hit = rt
            .detail_cache
            .as_ref()
            .map(|c| c.key == key)
            .unwrap_or(false);
        if !hit {
            let p = core::preview(raw_text, rt.state.settings.override_yaml.as_deref(), false);
            rt.detail_cache = Some(DetailCache { key, preview: p });
        }
        detail.insert(
            "raw_text".into(),
            json!(if reveals.text {
                raw_text.to_string()
            } else {
                core::mask_yaml(raw_text)
            }),
        );
        detail.insert(
            "raw_digest".into(),
            json!(core::sha256_hex(raw_text.as_bytes())),
        );
        if let Some(cache) = rt.detail_cache.as_ref() {
            detail.insert("preview".into(), preview_json(&cache.preview, reveals.text));
        }
    }
    if let Some(draft) = rt.drafts.get(id) {
        detail.insert("draft".into(), draft_json(draft, reveals.text));
    }
    detail.insert("revealed_text".into(), json!(reveals.text));
    detail.insert("link_locked".into(), json!(rec.link_locked));
    detail.insert("has_link".into(), json!(rec.link.is_some()));
    detail.insert("link_revealed".into(), json!(reveals.link));
    if reveals.link {
        detail.insert(
            "link".into(),
            json!(rec.link.as_deref().and_then(|s| core::unseal(s).ok())),
        );
    }
    if reveals.auth {
        detail.insert(
            "auth_header".into(),
            json!(
                rec.settings
                    .auth_header
                    .as_deref()
                    .and_then(|s| core::unseal(s).ok())
            ),
        );
    }
    detail.insert("origin".into(), json!(rec.origin));
    detail.insert("custom_user_agent".into(), json!(rec.settings.user_agent));
    detail.insert("timeout_secs".into(), json!(rec.settings.timeout_secs));
    detail.insert("proxy_mode".into(), json!(rec.settings.proxy.as_str()));
    detail.insert("has_auth".into(), json!(rec.settings.auth_header.is_some()));
    detail.insert("auth_invalid".into(), json!(rec.settings.auth_invalid));
    Value::Object(detail)
}

fn batches_json(rt: &Runtime) -> Value {
    let mut ids: Vec<String> = rt.tasks.values().filter_map(|t| t.batch.clone()).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut out = Vec::new();
    for bid in ids {
        let tasks: Vec<&TaskState> = rt
            .tasks
            .values()
            .filter(|t| t.batch.as_deref() == Some(bid.as_str()))
            .collect();
        let total = tasks.len();
        let success = tasks.iter().filter(|t| t.phase == "done").count();
        let failed = tasks.iter().filter(|t| t.phase == "failed").count();
        let cancelled = tasks.iter().filter(|t| t.phase == "cancelled").count();
        let running = tasks.iter().filter(|t| !t.terminal()).count();
        out.push(json!({
            "id": bid, "total": total, "running": running, "success": success,
            "failed": failed, "cancelled": cancelled, "finished": running == 0,
        }));
    }
    Value::Array(out)
}

fn records_json(rt: &Runtime) -> Value {
    let mut out = Vec::with_capacity(rt.state.records.len());
    for rec in &rt.state.records {
        let mut v = core::summary_json(rec);
        if let Some(tid) = rt.active_tasks.get(&rec.id)
            && let Some(task) = rt.tasks.get(tid)
        {
            v["phase"] = json!(task.phase);
            v["attempts"] = json!(task.attempt);
        }
        v["has_active_task"] = json!(rt.active_tasks.contains_key(&rec.id));
        v["has_draft"] = json!(rt.drafts.contains_key(&rec.id));
        v["is_active"] = json!(rt.state.active.as_deref() == Some(rec.id.as_str()));
        v["archive_count"] = json!(rec.history.len());
        out.push(v);
    }
    Value::Array(out)
}

fn snapshot_locked(rt: &mut Runtime) -> Value {
    if !rt.initialized {
        return json!({
            "initialized": false, "now": rt.clock.now_ms(), "records": [], "selected": null,
            "active": null, "tasks": [], "batches": [], "settings": null, "detail": null,
            "reveals": {"text": false, "link": false, "auth": false, "override_yaml": false},
            "last_error": null, "persist_error": null, "version": 1,
        });
    }
    let selected = rt.selected.clone();
    let detail = match selected.as_deref() {
        Some(id) => initial_detail_snapshot(rt, id),
        None => Value::Null,
    };
    let override_display = rt.state.settings.override_yaml.as_deref().map(|s| {
        if rt.reveals.override_yaml {
            s.to_string()
        } else {
            core::mask_yaml(s)
        }
    });
    let settings = json!({
        "override_yaml": override_display,
        "has_override": rt.state.settings.override_yaml.is_some(),
        "override_sha": override_sha(rt.state.settings.override_yaml.as_deref()),
        "current_proxy": rt.state.settings.current_proxy,
        "max_concurrency": rt.state.settings.max_concurrency,
        "max_attempts": rt.state.settings.max_attempts,
    });
    let tasks: Vec<Value> = rt
        .task_order
        .iter()
        .filter_map(|id| rt.tasks.get(id))
        .map(TaskState::json)
        .collect();
    let now = rt.clock.now_ms();
    json!({
        "initialized": true,
        "now": now,
        "version": 1,
        "active": rt.state.active,
        "selected": rt.selected,
        "records": records_json(rt),
        "settings": settings,
        "detail": detail,
        "tasks": tasks,
        "batches": batches_json(rt),
        "reveals": {
            "text": rt.reveals.text, "link": rt.reveals.link,
            "auth": rt.reveals.auth, "override_yaml": rt.reveals.override_yaml,
        },
        "last_error": rt.last_error,
        "persist_error": rt.persist_error,
        "undo_delete": rt.last_deleted.as_ref().map(|d| json!({
            "id": d.record.id,
            "name": d.record.name,
        })),
        "draft_open": rt.selected.as_ref().map(|s| rt.drafts.contains_key(s)).unwrap_or(false),
    })
}

/// Only the service may consume this unredacted, revision-bound snapshot.
pub(crate) fn publication(cmd: &FeatureCommand) -> Option<super::Draft> {
    let rt = lock_runtime();
    let id = cmd.envelope.profile_id.as_deref()?;
    let rec = rt.state.record(id)?;
    let digest = rec.current_digest.as_deref()?;
    if cmd.envelope.cancelled
        || id.is_empty()
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        || digest.len() != 64
        || !digest.bytes().all(|c| c.is_ascii_hexdigit())
        || cmd.envelope.base_revision != rec.revision
        || cmd.payload["digest"].as_str() != Some(digest)
        || rt.active_tasks.contains_key(id)
        || rt.drafts.contains_key(id)
        || rec.needs_user
    {
        return None;
    }
    let yaml = fs::read_to_string(blob_path(&rt.dir, id, digest)).ok()?;
    if core::sha256_hex(yaml.as_bytes()) != digest {
        return None;
    }
    Some(super::Draft {
        key: format!("profile:{id}"),
        name: rec.name.clone(),
        yaml,
        digest: digest.to_owned(),
    })
}

pub(crate) fn snapshot() -> Value {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("profiles") {
        return snapshot;
    }
    let mut rt = lock_runtime();
    snapshot_locked(&mut rt)
}

// ---------------------------------------------------------------------------
// Initialisation
// ---------------------------------------------------------------------------

fn init_impl(
    app_dir: &Path,
    transport: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
    scheduler: bool,
) {
    let root = feature_dir(app_dir);
    let _ = fs::create_dir_all(root.join("blobs"));
    let _ = fs::create_dir_all(tmp_dir(&root));
    cleanup_tmp(&root);
    let (mut state, load_error) = load_state_file(&root, clock.as_ref());
    let now = clock.now_ms();
    // Keep the host-synchronised active id across restarts.  Clearing it here
    // made an edit of the live record look inactive, so saving never applied.
    let mut changed = false;
    for index in 0..state.records.len() {
        let reset_phase = matches!(
            state.records[index].phase.as_str(),
            "waiting" | "fetch" | "parse" | "enhance" | "validate" | "confirm" | "apply"
        );
        if reset_phase {
            state.records[index].phase = "idle".into();
            changed = true;
        }
        if state.records[index].auto_update {
            if state.records[index].link.is_none() {
                if state.records[index].next_attempt_at.is_some() {
                    state.records[index].next_attempt_at = None;
                    changed = true;
                }
            } else if state.records[index]
                .next_attempt_at
                .map(|t| t <= now)
                .unwrap_or(true)
            {
                // Spread overdue subscription refreshes after a restart instead of
                // stampeding the network at the first tick.
                state.records[index].next_attempt_at =
                    Some(now.saturating_add(500).saturating_add((index as u64) * 250));
                changed = true;
            }
        }
    }
    if changed {
        let _ = save_state_file(&root, &state);
    }
    // Stop workers from the previous runtime generation.
    {
        let mut old = lock_runtime();
        for task in old.tasks.values() {
            task.cancel.store(true, Ordering::SeqCst);
        }
        old.initialized = false;
    }
    let selected = state
        .active
        .clone()
        .or_else(|| state.records.first().map(|r| r.id.clone()));
    let epoch = next_epoch();
    let apply = global_apply_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let rt = Runtime {
        initialized: true,
        dir: root,
        state,
        epoch,
        transport,
        clock,
        apply,
        tasks: HashMap::new(),
        task_order: Vec::new(),
        active_tasks: HashMap::new(),
        generations: HashMap::new(),
        next_task: 0,
        next_batch: 0,
        drafts: HashMap::new(),
        selected,
        reveals: Reveals::default(),
        detail_cache: None,
        last_deleted: None,
        last_error: load_error.map(|e| json!({"code": e, "message": e})),
        persist_error: None,
    };
    *lock_runtime() = rt;
    if scheduler {
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(250));
                let mut rt = lock_runtime();
                if !rt.initialized || rt.epoch != epoch {
                    break;
                }
                let now = rt.clock.now_ms();
                let _ = tick_locked(&mut rt, now);
            }
        });
    }
}

pub(crate) fn init(dir: &Path) {
    init_impl(dir, Arc::new(CurlTransport), Arc::new(SystemClock), true);
}

#[cfg(test)]
pub(crate) fn init_for_test(dir: &Path, transport: Arc<dyn Transport>, clock: Arc<dyn Clock>) {
    init_impl(dir, transport, clock, false);
}

// ---------------------------------------------------------------------------
// Action errors and small payload helpers
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct ActionError {
    code: String,
    message: Option<String>,
    diagnostics: Vec<Diagnostic>,
}

impl ActionError {
    fn code(code: &str) -> Self {
        Self {
            code: code.to_string(),
            message: None,
            diagnostics: Vec::new(),
        }
    }
    fn msg(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: Some(message.into()),
            diagnostics: Vec::new(),
        }
    }
    fn from_diag(d: Diagnostic) -> Self {
        Self {
            code: d.code.clone(),
            message: Some(d.message.clone()),
            diagnostics: vec![d],
        }
    }
    fn from_diags(ds: Vec<Diagnostic>) -> Self {
        let code = ds
            .first()
            .map(|d| d.code.clone())
            .unwrap_or_else(|| "validation.failed".into());
        Self {
            code,
            message: None,
            diagnostics: ds,
        }
    }
}

fn payload_map(cmd: &FeatureCommand) -> Result<&Map<String, Value>, ActionError> {
    cmd.payload
        .as_object()
        .ok_or_else(|| ActionError::code("payload.invalid"))
}

/// Convert an adapter rejection into an action error.  The built-in sentinel
/// becomes its own localized code; a host adapter text is surfaced unchanged.
fn apply_failure(reason: String) -> ActionError {
    if reason == APPLY_UNAVAILABLE {
        ActionError::code(APPLY_UNAVAILABLE)
    } else if reason.trim().is_empty() {
        ActionError::code("apply.failed")
    } else {
        ActionError::msg("apply.failed", reason)
    }
}

fn apply_failure_code(reason: &str) -> &'static str {
    if reason == APPLY_UNAVAILABLE {
        APPLY_UNAVAILABLE
    } else {
        "apply.failed"
    }
}

fn field_str<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key).and_then(Value::as_str)
}

fn command_id(cmd: &FeatureCommand) -> Result<String, ActionError> {
    if let Some(s) = cmd.payload.get("id").and_then(Value::as_str) {
        return Ok(s.to_string());
    }
    if let Some(s) = cmd.envelope.profile_id.as_deref() {
        return Ok(s.to_string());
    }
    Err(ActionError::code("record.id_missing"))
}

fn validate_name(raw: &str) -> Result<String, ActionError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 128 || name.chars().any(|c| c.is_control()) {
        return Err(ActionError::code("import.name"));
    }
    Ok(name.to_string())
}

fn parse_interval(value: Option<&Value>, default: u32) -> Result<u32, ActionError> {
    match value {
        None | Some(Value::Null) => Ok(default),
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| ActionError::code("settings.interval"))?;
            if !(core::MIN_INTERVAL as u64..=core::MAX_INTERVAL as u64).contains(&n) {
                return Err(ActionError::code("settings.interval"));
            }
            Ok(n as u32)
        }
    }
}

fn apply_settings_payload(
    settings: &mut core::DownloadSettings,
    map: &Map<String, Value>,
) -> Result<(), ActionError> {
    if map.contains_key("user_agent") {
        match map.get("user_agent") {
            Some(Value::Null) => {
                settings.user_agent = None;
            }
            Some(Value::String(s)) if s.is_empty() => {
                settings.user_agent = None;
            }
            Some(Value::String(s)) => {
                let ua = transfer::validate_user_agent(s).map_err(|_| {
                    ActionError::from_diag(core::diag(
                        "settings.user_agent",
                        "settings.user_agent",
                        Severity::Error,
                        "",
                    ))
                })?;
                settings.user_agent = Some(ua);
            }
            _ => return Err(ActionError::code("settings.user_agent")),
        }
    }
    if map.contains_key("auth_header") {
        let (clear, value) = match map.get("auth_header") {
            Some(Value::Null) => (true, None),
            Some(Value::String(s)) if s.is_empty() => (true, None),
            Some(Value::String(s)) => (false, Some(s.clone())),
            _ => return Err(ActionError::code("settings.auth_header")),
        };
        if clear {
            settings.auth_header = None;
            settings.auth_invalid = false;
        } else if let Some(raw) = value {
            let valid = transfer::validate_auth_header(&raw).map_err(|_| {
                ActionError::from_diag(core::diag(
                    "settings.auth_header",
                    "settings.auth_header",
                    Severity::Error,
                    "",
                ))
            })?;
            let sealed = core::seal(&valid).map_err(|code| ActionError::code(&code))?;
            settings.auth_header = Some(sealed);
            settings.auth_invalid = false;
        }
    }
    if let Some(v) = map.get("timeout_secs").filter(|v| !v.is_null()) {
        let n = v
            .as_u64()
            .ok_or_else(|| ActionError::code("settings.timeout"))?;
        if !(core::MIN_TIMEOUT as u64..=core::MAX_TIMEOUT as u64).contains(&n) {
            return Err(ActionError::code("settings.timeout"));
        }
        settings.timeout_secs = n as u32;
    }
    if let Some(v) = map.get("proxy").filter(|v| !v.is_null()) {
        let s = v
            .as_str()
            .ok_or_else(|| ActionError::code("settings.proxy"))?;
        settings.proxy = ProxyMode::parse(s).ok_or_else(|| ActionError::code("settings.proxy"))?;
    }
    Ok(())
}

fn settings_object(map: &Map<String, Value>) -> &Map<String, Value> {
    map.get("settings")
        .and_then(Value::as_object)
        .unwrap_or(map)
}

fn b64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    let mut saw = false;
    for c in text.bytes() {
        if c.is_ascii_whitespace() {
            continue;
        }
        if c == b'=' {
            continue;
        }
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        saw = true;
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    if saw { Some(out) } else { None }
}

fn normalize_import_body(bytes: &[u8]) -> Result<String, ActionError> {
    core::decode_body(bytes).map_err(ActionError::from_diag)
}

fn preview_import_body(
    bytes: &[u8],
    override_yaml: Option<&str>,
) -> Result<(String, Preview), ActionError> {
    let raw = normalize_import_body(bytes)?;
    let preview = core::preview(&raw, override_yaml, false);
    if !preview.valid {
        return Err(ActionError::from_diags(preview.diagnostics));
    }
    Ok((raw, preview))
}

fn make_record(id: String, name: String, origin: &str, now: u64) -> Record {
    Record {
        id,
        name,
        origin: origin.to_string(),
        link: None,
        link_locked: false,
        current_digest: None,
        revision: 0,
        created_at: now,
        updated_at: now,
        last_success_at: None,
        last_attempt_at: None,
        next_attempt_at: None,
        failure: None,
        retryable: false,
        needs_user: false,
        attempts: 0,
        auto_update: false,
        interval_minutes: 60,
        settings: core::DownloadSettings::default(),
        cache: core::CacheValidators::default(),
        history: Vec::new(),
        phase: "idle".into(),
        title_hint: None,
    }
}

fn take_next_id(state: &mut ShellState) -> String {
    state.next_id = state.next_id.saturating_add(1);
    format!("p{}", state.next_id)
}

fn store_imported_content(
    rt: &mut Runtime,
    candidate: &mut ShellState,
    rec: &mut Record,
    raw: &str,
    preview: &Preview,
    now: u64,
) -> Result<(), ActionError> {
    let raw_sha = core::sha256_hex(raw.as_bytes());
    write_blob(&rt.dir, &rec.id, &raw_blob_name(&raw_sha), raw.as_bytes())
        .map_err(|e| ActionError::code(&e))?;
    write_blob(
        &rt.dir,
        &rec.id,
        &preview.digest,
        preview.final_yaml.as_bytes(),
    )
    .map_err(|e| ActionError::code(&e))?;
    rec.current_digest = Some(preview.digest.clone());
    rec.revision = 1;
    rec.phase = "done".into();
    rec.last_success_at = Some(now);
    rec.updated_at = now;
    rec.cache.raw_digest = Some(raw_sha.clone());
    rec.cache.override_sha = Some(override_sha(candidate.settings.override_yaml.as_deref()));
    rec.history = vec![HistEntry {
        digest: preview.digest.clone(),
        revision: 1,
        saved_at: now,
        raw_digest: Some(raw_sha),
    }];
    let _ = candidate;
    Ok(())
}

fn commit_state(rt: &mut Runtime, candidate: ShellState) -> Result<(), ActionError> {
    match save_state_file(&rt.dir, &candidate) {
        Ok(()) => {
            rt.state = candidate;
            rt.persist_error = None;
            rt.detail_cache = None;
            // Background workers finish without a service reply; wake the
            // dynamic UI snapshot so completed progress is not stranded.
            wake_ui();
            Ok(())
        }
        Err(e) => {
            rt.persist_error = Some(e.clone());
            wake_ui();
            Err(ActionError::code("persist.failed"))
        }
    }
}

// Session wake is owned by the running desktop shell; unit tests exercise the
// feature without a bound wake channel, and a background thread must only
// signal it when present.
fn wake_ui() {
    #[cfg(not(test))]
    crate::session::poke();
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

fn action_import(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    let source = field_str(map, "source").unwrap_or("content").to_string();
    let now = rt.clock.now_ms();
    let display_name = field_str(map, "name")
        .map(str::to_string)
        .unwrap_or_default();
    match source.as_str() {
        "url" => import_url(rt, cmd, map, &display_name, now),
        "content" | "text" | "manual" | "local" | "base64" | "share" => {
            import_content_source(rt, cmd, map, &display_name, &source, now)
        }
        "snapshot" => import_snapshot(rt, map, now),
        "migration" => import_migration(rt, map, &display_name, now),
        _ => Err(ActionError::code("import.source")),
    }
}

fn import_url(
    rt: &mut Runtime,
    _cmd: &FeatureCommand,
    map: &Map<String, Value>,
    display_name: &str,
    now: u64,
) -> Result<Value, ActionError> {
    let raw_url = field_str(map, "url")
        .ok_or_else(|| ActionError::code("import.url"))?
        .trim();
    let parsed = url::Url::parse(raw_url).map_err(|_| ActionError::code("import.url"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(ActionError::code("import.url"));
    }
    let link = core::seal(raw_url).map_err(|code| ActionError::code(&code))?;
    let mut settings = core::DownloadSettings::default();
    apply_settings_payload(&mut settings, settings_object(map))?;
    let auto_update = map
        .get("auto_update")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let interval = parse_interval(map.get("interval_minutes"), 60)?;
    let name = if display_name.trim().is_empty() {
        parsed.host_str().unwrap_or("subscription").to_string()
    } else {
        validate_name(display_name)?
    };
    let mut candidate = rt.state.clone();
    let id = take_next_id(&mut candidate);
    let mut rec = make_record(id.clone(), name, "remote", now);
    rec.link = Some(link);
    rec.settings = settings;
    rec.auto_update = auto_update;
    rec.interval_minutes = interval;
    rec.next_attempt_at = if auto_update {
        Some(now.saturating_add((interval as u64) * 60_000))
    } else {
        None
    };
    candidate.records.push(rec);
    commit_state(rt, candidate)?;
    let fetch = map.get("fetch").and_then(Value::as_bool).unwrap_or(false);
    let mut task_id: Option<String> = None;
    if fetch {
        task_id = start_update_locked(rt, &id, "manual", None)
            .ok()
            .map(|(tid, _)| tid);
    }
    Ok(json!({"id": id, "task_id": task_id}))
}

fn import_content_source(
    rt: &mut Runtime,
    _cmd: &FeatureCommand,
    map: &Map<String, Value>,
    display_name: &str,
    source: &str,
    now: u64,
) -> Result<Value, ActionError> {
    let (normalized_bytes, origin): (Vec<u8>, &str) = match source {
        "base64" => {
            let encoded = field_str(map, "content")
                .ok_or_else(|| ActionError::code("import.content_missing"))?;
            (
                b64_decode(encoded).ok_or_else(|| ActionError::code("input.base64"))?,
                "local",
            )
        }
        "share" => {
            let raw = field_str(map, "content")
                .ok_or_else(|| ActionError::code("import.content_missing"))?;
            let converted = crate::subscriptions::links::convert(raw)
                .ok_or_else(|| ActionError::code("input.share"))?;
            (converted.into_bytes(), "local")
        }
        "content" | "text" | "manual" => {
            let raw = field_str(map, "content")
                .ok_or_else(|| ActionError::code("import.content_missing"))?;
            (raw.as_bytes().to_vec(), "manual")
        }
        _ => (
            field_str(map, "content")
                .ok_or_else(|| ActionError::code("import.content_missing"))?
                .as_bytes()
                .to_vec(),
            "local",
        ),
    };
    let (raw, preview) = preview_import_body(
        &normalized_bytes,
        rt.state.settings.override_yaml.as_deref(),
    )?;
    let mut candidate = rt.state.clone();
    let id = take_next_id(&mut candidate);
    let name = if display_name.trim().is_empty() {
        tr_args(
            "import.local_default",
            &[("n", candidate.next_id.to_string())],
        )
    } else {
        validate_name(display_name)?
    };
    let mut rec = make_record(id.clone(), name, origin, now);
    let mut settings = core::DownloadSettings::default();
    apply_settings_payload(&mut settings, settings_object(map))?;
    rec.settings = settings;
    store_imported_content(rt, &mut candidate, &mut rec, &raw, &preview, now)?;
    candidate.records.push(rec);
    commit_state(rt, candidate)?;
    Ok(json!({"id": id, "digest": preview.digest, "revision": 1}))
}

fn import_snapshot(
    rt: &mut Runtime,
    map: &Map<String, Value>,
    now: u64,
) -> Result<Value, ActionError> {
    let text = field_str(map, "content")
        .or_else(|| field_str(map, "snapshot"))
        .ok_or_else(|| ActionError::code("import.content_missing"))?;
    let parsed: Value =
        serde_json::from_str(text).map_err(|_| ActionError::code("input.snapshot"))?;
    let items = match &parsed {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o
            .get("records")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut candidate = rt.state.clone();
    let mut imported = Vec::new();
    let mut skipped = 0usize;
    for item in items {
        let entry = match item.as_object() {
            Some(o) => o,
            None => {
                skipped += 1;
                continue;
            }
        };
        let raw = entry
            .get("content")
            .or_else(|| entry.get("yaml"))
            .or_else(|| entry.get("raw"))
            .and_then(Value::as_str);
        let content = match raw {
            Some(c) => c,
            None => {
                skipped += 1;
                continue;
            }
        };
        let (raw_text, preview) = match preview_import_body(
            content.as_bytes(),
            candidate.settings.override_yaml.as_deref(),
        ) {
            Ok(v) => v,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let name = match entry.get("name").and_then(Value::as_str) {
            Some(n) => match validate_name(n) {
                Ok(n) => n,
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            },
            None => {
                skipped += 1;
                continue;
            }
        };
        let id = take_next_id(&mut candidate);
        let mut rec = make_record(id.clone(), name, "snapshot", now);
        // Snapshots are untrusted, link-less copies: never import credentials,
        // links or scheduling state from them.
        rec.auto_update = false;
        rec.next_attempt_at = None;
        if store_imported_content(rt, &mut candidate, &mut rec, &raw_text, &preview, now).is_err() {
            skipped += 1;
            continue;
        }
        candidate.records.push(rec);
        imported.push(id);
    }
    if imported.is_empty() {
        return Err(ActionError::code(if skipped > 0 {
            "input.snapshot"
        } else {
            "import.empty"
        }));
    }
    commit_state(rt, candidate)?;
    Ok(json!({"imported": imported, "skipped": skipped, "auto_update_disabled": true}))
}

fn import_migration(
    rt: &mut Runtime,
    map: &Map<String, Value>,
    display_name: &str,
    now: u64,
) -> Result<Value, ActionError> {
    let mut candidate = rt.state.clone();
    let id = take_next_id(&mut candidate);
    let name = if display_name.trim().is_empty() {
        tr_args(
            "import.migration_default",
            &[("n", candidate.next_id.to_string())],
        )
    } else {
        validate_name(display_name)?
    };
    let mut rec = make_record(id.clone(), name, "migration", now);
    let link = field_str(map, "link");
    let had_link = link.is_some();
    if let Some(link) = link {
        let link = link.trim();
        if link.is_empty() {
            // Missing link in a migration is allowed; the user can author one later.
        } else if core::looks_sealed(link) {
            rec.link = Some(link.to_string());
            rec.link_locked = true;
        } else {
            return Err(ActionError::code("link.plaintext_refused"));
        }
    }
    if let Some(content) = field_str(map, "content") {
        let (raw, preview) = preview_import_body(
            content.as_bytes(),
            candidate.settings.override_yaml.as_deref(),
        )?;
        store_imported_content(rt, &mut candidate, &mut rec, &raw, &preview, now)?;
    }
    rec.auto_update = false;
    candidate.records.push(rec);
    commit_state(rt, candidate)?;
    Ok(
        json!({"id": id, "has_link": had_link && !field_str(map, "link").map(str::trim).unwrap_or("").is_empty()}),
    )
}

// ---------------------------------------------------------------------------
// Public command boundary and dispatch
// ---------------------------------------------------------------------------

/// Handle one profiles intent.  Unknown actions, missing records and invalid
/// payloads are returned as structured errors; this function never panics on
/// user-controlled JSON.
pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    let envelope = command.envelope.clone();
    if command.module != "profiles" {
        return FeatureReply::error(
            envelope,
            "profiles",
            "module.invalid",
            &err_text("module.invalid"),
        );
    }
    if envelope.request_id.trim().is_empty() {
        return FeatureReply::error(
            envelope,
            "profiles",
            "request.missing",
            &err_text("request.missing"),
        );
    }
    let mut rt = lock_runtime();
    if !rt.initialized {
        return FeatureReply::error(
            envelope,
            "profiles",
            "not_initialized",
            &err_text("not_initialized"),
        );
    }
    match dispatch(&mut rt, &command) {
        Ok(data) => {
            let mut reply = FeatureReply::ok(envelope, "profiles", data);
            if let Some(d) = reply.data.get("digest").and_then(Value::as_str) {
                reply.digest = Some(d.to_string());
            }
            reply
        }
        Err(e) => {
            let message = e.message.clone().unwrap_or_else(|| err_text(&e.code));
            let mut reply = FeatureReply::error(envelope, "profiles", &e.code, &message);
            if !e.diagnostics.is_empty() {
                reply.diagnostics = e.diagnostics;
            }
            reply
        }
    }
}

fn dispatch(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    match cmd.action.as_str() {
        "snapshot" | "state" | "get_state" => Ok(snapshot_locked(rt)),
        "import" => action_import(rt, cmd),
        "select" => action_select(rt, cmd),
        "reveal" => action_reveal(rt, cmd, true),
        "conceal" => action_reveal(rt, cmd, false),
        "update" | "refresh" => action_update(rt, cmd),
        "update_all" | "update_batch" | "batch_update" => action_update_all(rt, cmd),
        "cancel" => action_cancel(rt, cmd),
        "tick" => action_tick(rt),
        "activate" | "set_active" => action_activate(rt, cmd),
        "delete" | "remove" => action_delete(rt, cmd),
        "undo_delete" => action_undo_delete(rt),
        "set_link" => action_set_link(rt, cmd),
        "set_schedule" => action_set_schedule(rt, cmd),
        "set_settings" => action_set_settings(rt, cmd),
        "set_global_settings" => action_set_global_settings(rt, cmd),
        "set_override" | "clear_override" | "set_overlay" => action_set_override(rt, cmd),
        "copy_local" | "copy_as_local" => action_copy_local(rt, cmd),
        "rename" => action_rename(rt, cmd),
        "rollback" => action_rollback(rt, cmd),
        "edit_open" | "draft_open" => action_edit_open(rt, cmd),
        "edit_update" | "draft_update" => action_edit_update(rt, cmd),
        "draft" => action_draft(rt, cmd),
        "edit_undo" => action_edit_undo(rt, cmd),
        "edit_redo" => action_edit_redo(rt, cmd),
        "edit_discard" | "draft_discard" => action_edit_discard(rt, cmd),
        "edit_save" | "draft_save" => action_edit_save(rt, cmd),
        other => Err(ActionError::msg(
            "action.unknown",
            format!("{}: {other}", err_text("action.unknown")),
        )),
    }
}

fn action_select(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    let id = match map.get("id").or_else(|| map.get("profile_id")) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Null) => None,
        None => cmd.envelope.profile_id.clone(),
        _ => return Err(ActionError::code("record.id_missing")),
    };
    if let Some(ref id) = id
        && rt.state.record(id).is_none()
    {
        return Err(ActionError::code("record.not_found"));
    }
    if rt.selected != id {
        rt.selected = id.clone();
        rt.reveals = Reveals::default();
        rt.detail_cache = None;
    }
    Ok(json!({"selected": id}))
}

fn action_reveal(rt: &mut Runtime, cmd: &FeatureCommand, show: bool) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    let field = field_str(map, "field")
        .or_else(|| field_str(map, "target"))
        .unwrap_or("text");
    let show = if cmd.action == "conceal" {
        false
    } else {
        map.get("shown")
            .or_else(|| map.get("visible"))
            .and_then(Value::as_bool)
            .unwrap_or(show)
    };
    if show && field != "override_yaml" {
        let id = rt
            .selected
            .clone()
            .ok_or_else(|| ActionError::code("record.not_selected"))?;
        let rec = rt
            .state
            .record(&id)
            .ok_or_else(|| ActionError::code("record.not_found"))?
            .clone();
        match field {
            "link" => {
                if rec.link.is_none() {
                    return Err(ActionError::code("link.missing"));
                }
                if let Some(sealed) = rec.link.as_deref()
                    && (!core::looks_sealed(sealed) || core::unseal(sealed).is_err())
                {
                    return Err(ActionError::code("link.unseal"));
                }
            }
            "auth" => {
                if let Some(sealed) = rec.settings.auth_header.as_deref()
                    && core::unseal(sealed).is_err()
                {
                    return Err(ActionError::code("auth.unseal"));
                }
                if rec.settings.auth_header.is_none() {
                    return Err(ActionError::code("settings.no_auth"));
                }
            }
            _ => {}
        }
    }
    match field {
        "text" => rt.reveals.text = show,
        "link" => rt.reveals.link = show,
        "auth" | "auth_header" => rt.reveals.auth = show,
        "override_yaml" => rt.reveals.override_yaml = show,
        "all" => {
            rt.reveals = if show {
                Reveals {
                    text: true,
                    link: true,
                    auth: true,
                    override_yaml: true,
                }
            } else {
                Reveals::default()
            };
        }
        _ => return Err(ActionError::code("reveal.field")),
    }
    Ok(json!({"field": field, "revealed": show}))
}

fn action_update(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let (task_id, merged) = start_update_locked(rt, &id, "manual", None)?;
    Ok(json!({"task_id": task_id, "merged": merged}))
}

fn action_update_all(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    let ids: Vec<String> = match map.get("ids") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(v)) => {
            let mut out = Vec::new();
            for item in v {
                let s = item
                    .as_str()
                    .ok_or_else(|| ActionError::code("payload.invalid"))?;
                out.push(s.to_string());
            }
            out
        }
        _ => return Err(ActionError::code("payload.invalid")),
    };
    let candidates: Vec<String> = if ids.is_empty() {
        rt.state
            .records
            .iter()
            .filter(|r| r.link.is_some())
            .map(|r| r.id.clone())
            .collect()
    } else {
        ids
    };
    if candidates.is_empty() {
        return Err(ActionError::code("update.empty"));
    }
    rt.next_batch = rt.next_batch.saturating_add(1);
    let batch = format!("b{}", rt.next_batch);
    let mut task_ids = Vec::new();
    let mut merged = Vec::new();
    let mut skipped = Vec::new();
    for id in candidates {
        match start_update_locked(rt, &id, "batch", Some(batch.clone())) {
            Ok((tid, was_merged)) => {
                if was_merged {
                    merged.push(json!({"id": id, "task_id": tid}));
                } else {
                    task_ids.push(tid);
                }
            }
            Err(_) => skipped.push(id),
        }
    }
    let batch_id = if task_ids.is_empty() && merged.is_empty() {
        None
    } else {
        Some(batch)
    };
    Ok(json!({"batch_id": batch_id, "task_ids": task_ids, "merged": merged, "skipped": skipped}))
}

fn action_cancel(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    let now = rt.clock.now_ms();
    let mut targets: Vec<String> = Vec::new();
    if let Some(tid) = field_str(map, "task_id") {
        let t = rt
            .tasks
            .get(tid)
            .ok_or_else(|| ActionError::code("task.not_found"))?;
        targets.push(t.id.clone());
    } else if let Some(id) = map
        .get("id")
        .and_then(Value::as_str)
        .or(cmd.envelope.profile_id.as_deref())
    {
        if let Some(tid) = rt.active_tasks.get(id) {
            targets.push(tid.clone());
        }
    } else {
        targets.extend(rt.active_tasks.values().cloned());
    }
    if targets.is_empty() {
        return Ok(json!({"cancelled": [], "count": 0}));
    }
    let mut cancelled_records = Vec::new();
    let mut cancelled_ids = Vec::new();
    for tid in targets {
        if let Some(rec_id) = cancel_task_locked(rt, &tid, "cancelled", now) {
            cancelled_records.push(rec_id);
            cancelled_ids.push(tid);
        }
    }
    if !cancelled_records.is_empty() {
        let mut candidate = rt.state.clone();
        for rid in &cancelled_records {
            if let Some(r) = candidate.record_mut(rid) {
                r.phase = "cancelled".into();
            }
        }
        commit_state(rt, candidate)?;
        // Free the concurrency slot immediately so queued work can start while
        // the cancelled request is still unwinding in its worker thread.
        spawn_ready_locked(rt);
    }
    Ok(json!({"cancelled": cancelled_ids, "count": cancelled_ids.len()}))
}

fn cancel_task_locked(rt: &mut Runtime, task_id: &str, reason: &str, now: u64) -> Option<String> {
    let task = rt.tasks.get(task_id)?.clone();
    if task.terminal() {
        return None;
    }
    if let Some(t) = rt.tasks.get_mut(task_id) {
        t.cancel.store(true, Ordering::SeqCst);
        t.phase = "cancelled".into();
        t.finished_at = Some(now);
        t.retry_at = None;
        t.error = Some(reason.into());
    }
    let record_id = task.record_id.clone();
    if rt
        .active_tasks
        .get(&record_id)
        .map(|x| x == task_id)
        .unwrap_or(false)
    {
        rt.active_tasks.remove(&record_id);
    }
    *rt.generations.entry(record_id.clone()).or_insert(0) += 1;
    Some(record_id)
}

fn invalidate_record(rt: &mut Runtime, id: &str, now: u64) {
    *rt.generations.entry(id.to_string()).or_insert(0) += 1;
    if let Some(tid) = rt.active_tasks.get(id).cloned() {
        let _ = cancel_task_locked(rt, &tid, "cancelled.invalidated", now);
    }
}

fn action_tick(rt: &mut Runtime) -> Result<Value, ActionError> {
    let now = rt.clock.now_ms();
    let started = tick_locked(rt, now);
    Ok(json!({"now": now, "started": started}))
}

fn action_activate(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    if rec.current_digest.is_none() {
        return Err(ActionError::code("content.missing"));
    }
    let previous_id = rt.state.active.clone();
    let previous_digest = previous_id
        .as_deref()
        .and_then(|p| rt.state.record(p))
        .and_then(|r| r.current_digest.clone());
    if previous_id.as_deref() == Some(id.as_str()) {
        return Ok(json!({"active": id, "changed": false, "digest": rec.current_digest}));
    }
    if let Err(reason) = apply_tx(
        rt,
        &id,
        rec.current_digest.as_deref(),
        previous_digest.as_deref(),
    ) {
        return Err(apply_failure(reason));
    }
    let mut candidate = rt.state.clone();
    candidate.active = Some(id.clone());
    match commit_state(rt, candidate) {
        Ok(()) => Ok(json!({"active": id, "changed": true, "digest": rec.current_digest})),
        Err(e) => {
            let _ = apply_tx(
                rt,
                previous_id.as_deref().unwrap_or(""),
                previous_digest.as_deref(),
                rec.current_digest.as_deref(),
            );
            Err(e)
        }
    }
}

fn action_delete(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    let was_active = rt.state.active.as_deref() == Some(id.as_str());
    let old_digest = rec.current_digest.clone();
    let mut replacement: Option<String> = None;
    if was_active {
        let remaining: Vec<String> = rt
            .state
            .records
            .iter()
            .filter(|r| r.id != id)
            .map(|r| r.id.clone())
            .collect();
        match map.get("replacement") {
            Some(Value::String(s)) if !s.trim().is_empty() => {
                let rep = s.trim().to_string();
                if !remaining.contains(&rep) {
                    return Err(ActionError::code("delete.replacement"));
                }
                if rt
                    .state
                    .record(&rep)
                    .and_then(|r| r.current_digest.as_ref())
                    .is_none()
                {
                    return Err(ActionError::code("content.missing"));
                }
                replacement = Some(rep);
            }
            Some(Value::Null) => {
                replacement = None;
            }
            None if !remaining.is_empty() => {
                return Err(ActionError::code("delete.choose_replacement"));
            }
            _ => return Err(ActionError::code("delete.replacement")),
        }
        if let Some(rep) = replacement.as_deref() {
            let rep_digest = rt.state.record(rep).and_then(|r| r.current_digest.clone());
            if let Err(reason) = apply_tx(rt, rep, rep_digest.as_deref(), old_digest.as_deref()) {
                return Err(apply_failure(reason));
            }
        } else if let Err(reason) = apply_tx(rt, "", None, old_digest.as_deref()) {
            return Err(apply_failure(reason));
        }
    }
    let now = rt.clock.now_ms();
    invalidate_record(rt, &id, now);
    let mut candidate = rt.state.clone();
    candidate.records.retain(|r| r.id != id);
    if was_active {
        candidate.active = replacement.clone();
    }
    rt.drafts.remove(&id);
    if rt.selected.as_deref() == Some(id.as_str()) {
        rt.selected = candidate
            .active
            .clone()
            .or_else(|| candidate.records.first().map(|r| r.id.clone()));
        rt.detail_cache = None;
    }
    let dir = rt.dir.join("blobs").join(&id);
    let mut saved_blobs = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
                && let Ok(bytes) = fs::read(&path)
            {
                saved_blobs.push((name.to_owned(), bytes));
            }
        }
    }
    match commit_state(rt, candidate) {
        Ok(()) => {
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_file(blob_path(&rt.dir, &id, "x")); // parents remove handles files
            rt.last_deleted = Some(DeletedProfile {
                record: rec,
                blobs: saved_blobs,
                was_active,
            });
            Ok(json!({"id": id, "active": replacement, "was_active": was_active}))
        }
        Err(e) => {
            if was_active {
                if let Some(rep) = replacement.as_deref() {
                    let d = rt.state.record(rep).and_then(|r| r.current_digest.clone());
                    let _ = apply_tx(rt, &id, old_digest.as_deref(), d.as_deref());
                } else {
                    let _ = apply_tx(rt, &id, old_digest.as_deref(), None);
                }
            }
            Err(e)
        }
    }
}

fn action_undo_delete(rt: &mut Runtime) -> Result<Value, ActionError> {
    let Some(deleted) = rt.last_deleted.clone() else {
        return Err(ActionError::code("delete.nothing_to_undo"));
    };
    let id = deleted.record.id.clone();
    if rt.state.record(&id).is_some() {
        rt.last_deleted = None;
        return Err(ActionError::code("delete.nothing_to_undo"));
    }
    let blob_dir = rt.dir.join("blobs").join(&id);
    if !deleted.blobs.is_empty() {
        fs::create_dir_all(&blob_dir).map_err(|_| ActionError::code("persist.failed"))?;
        for (name, bytes) in &deleted.blobs {
            fs::write(blob_dir.join(name), bytes)
                .map_err(|_| ActionError::code("persist.failed"))?;
        }
    }
    let mut candidate = rt.state.clone();
    let restore_active = deleted.was_active && candidate.active.is_none();
    candidate.records.push(deleted.record.clone());
    if restore_active {
        candidate.active = Some(id.clone());
        if let Err(reason) = apply_tx(rt, &id, deleted.record.current_digest.as_deref(), None) {
            let _ = fs::remove_dir_all(&blob_dir);
            return Err(apply_failure(reason));
        }
    }
    match commit_state(rt, candidate) {
        Ok(()) => {
            rt.last_deleted = None;
            rt.selected = Some(id.clone());
            rt.detail_cache = None;
            Ok(json!({
                "id": id,
                "name": deleted.record.name,
                "restored": true,
                "active": restore_active,
            }))
        }
        Err(e) => {
            if restore_active {
                let _ = apply_tx(rt, "", None, deleted.record.current_digest.as_deref());
            }
            let _ = fs::remove_dir_all(&blob_dir);
            Err(e)
        }
    }
}

fn action_set_link(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    let now = rt.clock.now_ms();
    let value = map.get("link").or_else(|| map.get("url"));
    let new_link: Option<String> = match value {
        None => return Err(ActionError::code("import.url")),
        Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => {
            let s = s.trim();
            if rec.link_locked {
                if !core::looks_sealed(s) {
                    return Err(ActionError::code("link.plaintext_refused"));
                }
                if rt.state.record(&id).and_then(|r| r.link.as_deref()) != Some(s) {
                    return Err(ActionError::code("link.locked"));
                }
                rec.link.clone()
            } else if core::looks_sealed(s) {
                Some(s.to_string())
            } else {
                let parsed = url::Url::parse(s).map_err(|_| ActionError::code("import.url"))?;
                if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
                    return Err(ActionError::code("import.url"));
                }
                Some(core::seal(s).map_err(|c| ActionError::code(&c))?)
            }
        }
        _ => return Err(ActionError::code("import.url")),
    };
    if rec.link_locked && new_link.as_deref() != rec.link.as_deref() {
        return Err(ActionError::code("link.locked"));
    }
    invalidate_record(rt, &id, now);
    let mut candidate = rt.state.clone();
    let r = candidate.record_mut(&id).unwrap();
    r.link = new_link.clone();
    r.cache.etag = None;
    r.cache.last_modified = None;
    r.cache.fetch_fingerprint = None;
    r.updated_at = now;
    r.phase = "idle".into();
    r.failure = None;
    r.needs_user = false;
    r.retryable = false;
    if r.link.is_some() && r.auto_update {
        r.next_attempt_at = Some(now.saturating_add((r.interval_minutes as u64) * 60_000));
    } else if r.link.is_none() {
        r.next_attempt_at = None;
    }
    commit_state(rt, candidate)?;
    Ok(json!({"id": id, "has_link": new_link.is_some(), "link_locked": rec.link_locked}))
}

fn action_set_schedule(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    let auto = match map.get("auto_update") {
        None => rec.auto_update,
        Some(Value::Bool(b)) => *b,
        _ => return Err(ActionError::code("settings.auto")),
    };
    let interval = parse_interval(map.get("interval_minutes"), rec.interval_minutes)?;
    if auto && rec.link.is_none() {
        return Err(ActionError::code("link.missing"));
    }
    let now = rt.clock.now_ms();
    let mut candidate = rt.state.clone();
    let r = candidate.record_mut(&id).unwrap();
    r.auto_update = auto;
    r.interval_minutes = interval;
    r.updated_at = now;
    r.next_attempt_at = if auto {
        Some(now.saturating_add((interval as u64) * 60_000))
    } else {
        None
    };
    if auto {
        r.needs_user = false;
    }
    commit_state(rt, candidate)?;
    Ok(
        json!({"id": id, "auto_update": auto, "interval_minutes": interval, "next_attempt_at": if auto { Some(now + (interval as u64) * 60_000) } else { None }}),
    )
}

fn action_set_settings(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    let mut settings = rec.settings.clone();
    apply_settings_payload(&mut settings, settings_object(map))?;
    let now = rt.clock.now_ms();
    let mut candidate = rt.state.clone();
    let r = candidate.record_mut(&id).unwrap();
    r.settings = settings;
    r.updated_at = now;
    commit_state(rt, candidate)?;
    Ok(json!({"id": id}))
}

fn action_set_global_settings(
    rt: &mut Runtime,
    cmd: &FeatureCommand,
) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    let mut settings = rt.state.settings.clone();
    if let Some(v) = map.get("max_concurrency") {
        let n = v
            .as_u64()
            .ok_or_else(|| ActionError::code("settings.concurrency"))?;
        if !(1..=32).contains(&n) {
            return Err(ActionError::code("settings.concurrency"));
        }
        settings.max_concurrency = n as u32;
    }
    if let Some(v) = map.get("max_attempts") {
        let n = v
            .as_u64()
            .ok_or_else(|| ActionError::code("settings.attempts"))?;
        if !(1..=10).contains(&n) {
            return Err(ActionError::code("settings.attempts"));
        }
        settings.max_attempts = n as u32;
    }
    if let Some(v) = map.get("current_proxy") {
        settings.current_proxy = match v {
            Value::Null => None,
            Value::String(s) if s.trim().is_empty() => None,
            Value::String(s) if s.len() <= 512 => Some(s.clone()),
            _ => return Err(ActionError::code("settings.proxy")),
        };
    }
    if map.contains_key("override_yaml") {
        let new_override = match map.get("override_yaml") {
            Some(Value::Null) => None,
            Some(Value::String(s)) if s.trim().is_empty() => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => return Err(ActionError::code("settings.override")),
        };
        if let Some(ref ov) = new_override {
            let probe = core::preview("rules: []\n", Some(ov), false);
            if !probe.valid {
                return Err(ActionError::from_diags(probe.diagnostics));
            }
        }
        settings.override_yaml = new_override;
    }
    let prior = rt.state.clone();
    let now = rt.clock.now_ms();
    let mut candidate = prior.clone();
    candidate.settings = settings;
    let overlay = candidate.settings.override_yaml.as_deref();

    // Stage every derived final before touching the committed state.  A bad
    // cached raw, an invalid overlay or a failed blob write aborts the whole
    // operation: no record revision, no overlay and no active apply changes.
    let mut rebuilt = 0usize;
    for index in 0..candidate.records.len() {
        if candidate.records[index].current_digest.is_none() {
            continue;
        }
        let raw = load_raw_text(&rt.dir, &prior.records[index])
            .map_err(|_| ActionError::msg("override.rebuild", tr("err.override.rebuild")))?;
        let p = core::preview(&raw, overlay, false);
        if !p.valid {
            return Err(ActionError::from_diags(p.diagnostics));
        }
        if candidate.records[index].current_digest.as_deref() != Some(p.digest.as_str()) {
            let raw_sha = core::sha256_hex(raw.as_bytes());
            write_blob(
                &rt.dir,
                &candidate.records[index].id,
                &raw_blob_name(&raw_sha),
                raw.as_bytes(),
            )
            .map_err(|_| ActionError::code("persist.failed"))?;
            write_blob(
                &rt.dir,
                &candidate.records[index].id,
                &p.digest,
                p.final_yaml.as_bytes(),
            )
            .map_err(|_| ActionError::code("persist.failed"))?;
            let rec = &mut candidate.records[index];
            rec.revision = rec.revision.saturating_add(1);
            rec.current_digest = Some(p.digest.clone());
            rec.cache.raw_digest = Some(raw_sha.clone());
            rec.history.push(HistEntry {
                digest: p.digest.clone(),
                revision: rec.revision,
                saved_at: now,
                raw_digest: Some(raw_sha),
            });
            if rec.history.len() > 64 {
                let drop = rec.history.len() - 64;
                rec.history.drain(0..drop);
            }
            rebuilt += 1;
        }
        candidate.records[index].cache.override_sha = Some(override_sha(overlay));
        candidate.records[index].updated_at = now;
    }

    let active_id = prior.active.clone();
    let old_active_digest = active_id
        .as_deref()
        .and_then(|id| prior.record(id))
        .and_then(|r| r.current_digest.clone());
    let new_active_digest = active_id
        .as_deref()
        .and_then(|id| candidate.record(id))
        .and_then(|r| r.current_digest.clone());
    let apply_changed = new_active_digest != old_active_digest;
    if apply_changed {
        let new_digest = new_active_digest
            .as_deref()
            .ok_or_else(|| ActionError::code("apply.failed"))?;
        apply_tx(
            rt,
            active_id.as_deref().unwrap_or(""),
            Some(new_digest),
            old_active_digest.as_deref(),
        )
        .map_err(apply_failure)?;
    }
    if let Err(e) = commit_state(rt, candidate) {
        // Compensate the already-live kernel before reporting the persistence
        // failure.  The on-disk state still names the previous digest.
        if apply_changed {
            let _ = apply_tx(
                rt,
                active_id.as_deref().unwrap_or(""),
                old_active_digest.as_deref(),
                new_active_digest.as_deref(),
            );
        }
        return Err(e);
    }
    Ok(json!({"rebuilt": rebuilt, "override": rt.state.settings.override_yaml.is_some()}))
}

fn action_set_override(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    if cmd.action == "clear_override" {
        return action_set_global_settings(
            rt,
            &FeatureCommand {
                module: cmd.module.clone(),
                action: cmd.action.clone(),
                envelope: cmd.envelope.clone(),
                payload: json!({"override_yaml": null}),
            },
        );
    }
    let mut p = Map::new();
    for key in ["override_yaml", "yaml", "text", "content"] {
        if let Some(v) = map.get(key) {
            p.insert("override_yaml".into(), v.clone());
            break;
        }
    }
    if !p.contains_key("override_yaml") {
        return Err(ActionError::code("settings.override"));
    }
    action_set_global_settings(
        rt,
        &FeatureCommand {
            module: cmd.module.clone(),
            action: cmd.action.clone(),
            envelope: cmd.envelope.clone(),
            payload: Value::Object(p),
        },
    )
}

fn action_copy_local(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    let raw = load_raw_text(&rt.dir, &rec).map_err(|_| ActionError::code("content.missing"))?;
    let preview = core::preview(&raw, rt.state.settings.override_yaml.as_deref(), false);
    if !preview.valid {
        return Err(ActionError::from_diags(preview.diagnostics));
    }
    let now = rt.clock.now_ms();
    let mut candidate = rt.state.clone();
    let new_id = take_next_id(&mut candidate);
    let default_name = tr_args("copy.default_name", &[("name", rec.name.clone())]);
    let name = match map.get("name") {
        Some(Value::String(s)) if !s.trim().is_empty() => validate_name(s)?,
        _ => {
            let mut n: String = default_name.chars().take(128).collect();
            n = validate_name(&n)?;
            n
        }
    };
    let mut copy = make_record(new_id.clone(), name, "local", now);
    store_imported_content(rt, &mut candidate, &mut copy, &raw, &preview, now)?;
    candidate.records.push(copy);
    commit_state(rt, candidate)?;
    Ok(json!({"id": new_id, "digest": preview.digest, "revision": 1}))
}

fn action_rename(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let name =
        validate_name(field_str(map, "name").ok_or_else(|| ActionError::code("import.name"))?)?;
    let mut candidate = rt.state.clone();
    let r = candidate
        .record_mut(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?;
    r.name = name.clone();
    r.updated_at = rt.clock.now_ms();
    commit_state(rt, candidate)?;
    Ok(json!({"id": id, "name": name}))
}

fn action_rollback(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    let target = if let Some(d) = field_str(map, "digest") {
        rec.history.iter().find(|h| h.digest == d).cloned()
    } else if let Some(rev) = map.get("revision").and_then(Value::as_u64) {
        rec.history
            .iter()
            .rev()
            .find(|h| h.revision == rev)
            .cloned()
    } else {
        None
    };
    let target = target.ok_or_else(|| ActionError::code("history.missing"))?;
    let raw = match target.raw_digest.as_deref() {
        Some(raw_digest) => fs::read_to_string(blob_path(&rt.dir, &id, &raw_blob_name(raw_digest))),
        // Legacy entries archived only the derived final as their payload.
        None => fs::read_to_string(blob_path(&rt.dir, &id, &target.digest)),
    }
    .map_err(|_| ActionError::code("history.missing"))?;
    let preview = core::preview(&raw, rt.state.settings.override_yaml.as_deref(), false);
    if !preview.valid {
        return Err(ActionError::from_diags(preview.diagnostics));
    }
    if rec.current_digest.as_deref() == Some(preview.digest.as_str()) {
        return Ok(
            json!({"id": id, "digest": preview.digest, "revision": rec.revision, "changed": false}),
        );
    }
    let now = rt.clock.now_ms();
    let old_digest = rec.current_digest.clone();
    let was_active = rt.state.active.as_deref() == Some(id.as_str());
    let new_revision = rec.revision.saturating_add(1);
    let raw_sha = core::sha256_hex(raw.as_bytes());
    // Persist both blobs before the host can observe the new digest. A failed
    // write therefore leaves the running kernel and committed state untouched.
    write_blob(&rt.dir, &id, &raw_blob_name(&raw_sha), raw.as_bytes())
        .map_err(|_| ActionError::code("persist.failed"))?;
    write_blob(&rt.dir, &id, &preview.digest, preview.final_yaml.as_bytes())
        .map_err(|_| ActionError::code("persist.failed"))?;
    if was_active
        && let Err(reason) = apply_tx(rt, &id, Some(&preview.digest), old_digest.as_deref())
    {
        return Err(apply_failure(reason));
    }
    invalidate_record(rt, &id, now);
    let mut candidate = rt.state.clone();
    let r = candidate.record_mut(&id).unwrap();
    r.current_digest = Some(preview.digest.clone());
    r.revision = new_revision;
    r.phase = "done".into();
    r.updated_at = now;
    r.failure = None;
    r.retryable = false;
    r.needs_user = false;
    r.cache.raw_digest = Some(raw_sha.clone());
    r.cache.override_sha = Some(override_sha(rt.state.settings.override_yaml.as_deref()));
    r.history.push(HistEntry {
        digest: preview.digest.clone(),
        revision: new_revision,
        saved_at: now,
        raw_digest: r.cache.raw_digest.clone(),
    });
    if let Err(e) = commit_state(rt, candidate) {
        // The host already switched; restore the previous digest before
        // surfacing the persistence error so traffic and metadata agree.
        if was_active {
            let _ = apply_tx(rt, &id, old_digest.as_deref(), Some(&preview.digest));
        }
        return Err(e);
    }
    Ok(json!({"id": id, "digest": preview.digest, "revision": new_revision, "changed": true}))
}

// ---------------------------------------------------------------------------
// Four-tab editor drafts
// ---------------------------------------------------------------------------

fn raw_is_sensitive(raw: &str) -> bool {
    core::mask_yaml(raw) != raw
}

fn action_edit_open(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    if rec.link.is_some() {
        return Err(ActionError::msg(
            "edit.remote_readonly",
            tr("edit.remote_readonly"),
        ));
    }
    if rt.drafts.contains_key(&id) {
        let d = rt.drafts.get(&id).unwrap();
        return Ok(json!({"draft": draft_json(d, rt.reveals.text), "id": id}));
    }
    let raw = load_raw_text(&rt.dir, &rec).map_err(|_| ActionError::code("content.missing"))?;
    if raw_is_sensitive(&raw) && !rt.reveals.text {
        return Err(ActionError::msg("edit.locked", tr("edit.locked")));
    }
    let preview = core::preview(&raw, rt.state.settings.override_yaml.as_deref(), false);
    let draft = Draft {
        id: id.clone(),
        base_revision: rec.revision,
        text: raw.clone(),
        original: raw,
        undo: Vec::new(),
        redo: Vec::new(),
        dirty: false,
        preview,
        override_sha: override_sha(rt.state.settings.override_yaml.as_deref()),
    };
    let value = draft_json(&draft, rt.reveals.text);
    rt.drafts.insert(id.clone(), draft);
    Ok(json!({"id": id, "draft": value}))
}

fn action_edit_update(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let map = payload_map(cmd)?;
    let text = field_str(map, "text")
        .or_else(|| field_str(map, "content"))
        .or_else(|| field_str(map, "yaml"))
        .ok_or_else(|| ActionError::code("draft.text_missing"))?
        .to_string();
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    if rec.link.is_some() {
        return Err(ActionError::msg(
            "edit.remote_readonly",
            tr("edit.remote_readonly"),
        ));
    }
    if !rt.drafts.contains_key(&id) {
        return Err(ActionError::code("draft.missing"));
    }
    if text.len() > core::MAX_BODY * 2 {
        return Err(ActionError::code("content.too_large"));
    }
    let (base_rev, original, masked_literal) = {
        let d = rt.drafts.get(&id).unwrap();
        (
            d.base_revision,
            d.original.clone(),
            core::contains_mask(&d.original),
        )
    };
    if rec.revision != base_rev
        || (cmd.envelope.base_revision != 0 && cmd.envelope.base_revision != base_rev)
    {
        return Err(ActionError::code("draft.conflict"));
    }
    if raw_is_sensitive(&original) && !rt.reveals.text {
        return Err(ActionError::msg("edit.locked", tr("edit.locked")));
    }
    if core::contains_mask(&text) && !masked_literal {
        return Err(ActionError::msg(
            "edit.masked_placeholder",
            tr("edit.masked_placeholder"),
        ));
    }
    let preview = core::preview(&text, rt.state.settings.override_yaml.as_deref(), false);
    let ov_sha = override_sha(rt.state.settings.override_yaml.as_deref());
    let d = rt.drafts.get_mut(&id).unwrap();
    if d.text != text {
        d.undo.push(d.text.clone());
        if d.undo.len() > 100 {
            d.undo.remove(0);
        }
        d.redo.clear();
        d.text = text.clone();
    }
    d.dirty = d.text != d.original;
    d.preview = preview;
    d.override_sha = ov_sha;
    let out = draft_json(rt.drafts.get(&id).unwrap(), rt.reveals.text);
    Ok(
        json!({"id": id, "draft": out, "valid": rt.drafts.get(&id).map(|d| d.preview.valid).unwrap_or(false)}),
    )
}

fn action_draft(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let map = payload_map(cmd)?;
    let no_draft = {
        let id = command_id(cmd)?;
        !rt.drafts.contains_key(&id)
    };
    if no_draft {
        action_edit_open(rt, cmd)?;
    }
    if map.get("text").is_some() || map.get("content").is_some() || map.get("yaml").is_some() {
        action_edit_update(rt, cmd)
    } else {
        action_edit_open(rt, cmd)
    }
}

fn refresh_draft_preview(d: &mut Draft, override_yaml: Option<&str>) {
    d.preview = core::preview(&d.text, override_yaml, false);
    d.override_sha = override_sha(override_yaml);
    d.dirty = d.text != d.original;
}

fn action_edit_undo(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let ov_text = rt.state.settings.override_yaml.clone();
    let d = rt
        .drafts
        .get_mut(&id)
        .ok_or_else(|| ActionError::code("draft.missing"))?;
    if let Some(prev) = d.undo.pop() {
        let current = std::mem::replace(&mut d.text, prev);
        d.redo.push(current);
        if d.redo.len() > 100 {
            d.redo.remove(0);
        }
        refresh_draft_preview(d, ov_text.as_deref());
    }
    let out = draft_json(rt.drafts.get(&id).unwrap(), rt.reveals.text);
    Ok(json!({"id": id, "draft": out}))
}

fn action_edit_redo(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let ov_text = rt.state.settings.override_yaml.clone();
    let d = rt
        .drafts
        .get_mut(&id)
        .ok_or_else(|| ActionError::code("draft.missing"))?;
    if let Some(next) = d.redo.pop() {
        let current = std::mem::replace(&mut d.text, next);
        d.undo.push(current);
        if d.undo.len() > 100 {
            d.undo.remove(0);
        }
        refresh_draft_preview(d, ov_text.as_deref());
    }
    let out = draft_json(rt.drafts.get(&id).unwrap(), rt.reveals.text);
    Ok(json!({"id": id, "draft": out}))
}

fn action_edit_discard(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let closed = rt.drafts.remove(&id).is_some();
    Ok(json!({"id": id, "closed": closed}))
}

fn action_edit_save(rt: &mut Runtime, cmd: &FeatureCommand) -> Result<Value, ActionError> {
    let id = command_id(cmd)?;
    let rec = rt
        .state
        .record(&id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    if rec.link.is_some() {
        return Err(ActionError::msg(
            "edit.remote_readonly",
            tr("edit.remote_readonly"),
        ));
    }
    let draft = rt
        .drafts
        .get(&id)
        .cloned()
        .ok_or_else(|| ActionError::code("draft.missing"))?;
    if rec.revision != draft.base_revision
        || (cmd.envelope.base_revision != 0 && cmd.envelope.base_revision != draft.base_revision)
    {
        return Err(ActionError::code("draft.conflict"));
    }
    if raw_is_sensitive(&draft.original) && !rt.reveals.text {
        return Err(ActionError::msg("edit.locked", tr("edit.locked")));
    }
    if core::contains_mask(&draft.text) && !core::contains_mask(&draft.original) {
        return Err(ActionError::msg(
            "edit.masked_placeholder",
            tr("edit.masked_placeholder"),
        ));
    }
    let preview = core::preview(
        &draft.text,
        rt.state.settings.override_yaml.as_deref(),
        false,
    );
    if !preview.valid {
        if let Some(d) = rt.drafts.get_mut(&id) {
            d.preview = preview.clone();
        }
        return Err(ActionError::from_diags(preview.diagnostics));
    }
    let now = rt.clock.now_ms();
    let was_active = rt.state.active.as_deref() == Some(id.as_str());
    let raw_sha = core::sha256_hex(draft.text.as_bytes());
    write_blob(
        &rt.dir,
        &id,
        &raw_blob_name(&raw_sha),
        draft.text.as_bytes(),
    )
    .map_err(|_| ActionError::code("persist.failed"))?;
    write_blob(&rt.dir, &id, &preview.digest, preview.final_yaml.as_bytes())
        .map_err(|_| ActionError::code("persist.failed"))?;
    if was_active
        && let Err(reason) = apply_tx(
            rt,
            &id,
            Some(&preview.digest),
            rec.current_digest.as_deref(),
        )
    {
        if let Some(d) = rt.drafts.get_mut(&id) {
            d.preview = preview;
        }
        return Err(apply_failure(reason));
    }
    invalidate_record(rt, &id, now);
    let mut candidate = rt.state.clone();
    let new_revision = rec.revision.saturating_add(1);
    let r = candidate.record_mut(&id).unwrap();
    r.current_digest = Some(preview.digest.clone());
    r.revision = new_revision;
    r.updated_at = now;
    r.phase = "done".into();
    r.failure = None;
    r.retryable = false;
    r.needs_user = false;
    r.cache.raw_digest = Some(raw_sha.clone());
    r.cache.override_sha = Some(override_sha(rt.state.settings.override_yaml.as_deref()));
    r.cache.etag = None;
    r.cache.last_modified = None;
    r.cache.fetch_fingerprint = None;
    r.history.push(HistEntry {
        digest: preview.digest.clone(),
        revision: new_revision,
        saved_at: now,
        raw_digest: Some(raw_sha),
    });
    if r.history.len() > 64 {
        let drop = r.history.len() - 64;
        r.history.drain(0..drop);
    }
    match commit_state(rt, candidate) {
        Ok(()) => {
            rt.drafts.remove(&id);
            Ok(json!({"id": id, "revision": new_revision, "digest": preview.digest, "saved": true}))
        }
        Err(e) => {
            if was_active {
                let _ = apply_tx(
                    rt,
                    &id,
                    rec.current_digest.as_deref(),
                    Some(&preview.digest),
                );
            }
            Err(e)
        }
    }
}
