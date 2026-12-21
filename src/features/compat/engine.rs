//! Persistent compatibility runtime. Only this module owns writes to compat-state.json;
//! everything it persists is sanitized metadata (never raw configs, secrets or logs).
use super::diff::{DiffEntry, diff_trees, summarize};
use super::redact::Scrubber;
use super::screen::{CompatDiag, Options, Screen, screen};
use super::yaml::{self, DiagLevel, Limits, ParseDiag};
use crate::features::common::{
    Diagnostic, FeatureCommand, FeaturePhase, FeatureReply, RequestEnvelope, Severity,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const STATE_SCHEMA: &str = "clashlite.compat.state/1";
pub const SNAPSHOT_SCHEMA: &str = "clashlite.compat.snapshot/1";
pub const SUMMARY_SCHEMA: &str = "clashlite.compat.summary/1";
pub const BINDING_SCHEMA: &str = "clashlite.compat.binding/1";
pub const CAPABILITIES: &str = include_str!("capabilities.json");
pub const STATE_FILE: &str = "compat-state.json";
/// Contains the enforced tree (including the injected controller secret) so restart diffs use
/// the real applied baseline. It is a sibling of the metadata ledger, never part of the report.
pub const BASELINE_FILE: &str = "compat-baseline.json";
pub const PENDING_TTL_MS: u64 = 15 * 60 * 1000;
const CACHE_LIMIT: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedActive {
    pub revision: u64,
    pub digest: String,
    pub applied_at: u64,
    pub summary: Value,
    #[serde(default)]
    pub tree_digest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedState {
    pub schema: String,
    pub state_revision: u64,
    pub revision: u64,
    pub profile_id: Option<String>,
    pub platform: String,
    pub options_public: Value,
    pub active: Option<PersistedActive>,
}

/// Host seam for real application. `commit` returns Ok only after both durable persistence and
/// kernel adoption succeeded. The host must not return a ticket whose rollback can no longer undo
/// the operation. Methods run synchronously while the compat engine lock is held: they must not
/// call back into `compat::handle`, block the UI, or log `request.final_yaml`.
pub trait ApplyPort: Send + Sync {
    fn prepare(&self, request: &ApplyRequest) -> Result<ApplyTicket, String>;
    fn commit(&self, ticket: &ApplyTicket, request: &ApplyRequest) -> Result<(), String>;
    /// Restore the pre-prepare durable configuration and, when commit partially changed it,
    /// re-adopt the previous kernel configuration. Idempotent.
    fn rollback(&self, ticket: &ApplyTicket, request: &ApplyRequest) -> Result<(), String>;
}

#[derive(Clone, Debug)]
pub struct ApplyRequest {
    pub profile_id: Option<String>,
    pub digest: String,
    /// Final enforced YAML, including the injected control secret. Never log or persist it.
    pub final_yaml: String,
}

impl std::fmt::Display for ApplyRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "compat apply request for profile {:?}", self.profile_id)
    }
}

#[derive(Clone, Debug)]
pub struct ApplyTicket {
    /// Host-owned token/backup identifier; must not contain configuration secrets.
    pub token: String,
}

struct UnavailableApplier;
impl ApplyPort for UnavailableApplier {
    fn prepare(&self, _: &ApplyRequest) -> Result<ApplyTicket, String> {
        Err("host_applier_not_configured".into())
    }
    fn commit(&self, _: &ApplyTicket, _: &ApplyRequest) -> Result<(), String> {
        Err("host_applier_not_configured".into())
    }
    fn rollback(&self, _: &ApplyTicket, _: &ApplyRequest) -> Result<(), String> {
        Ok(())
    }
}

impl PersistedState {
    fn fresh(platform: &str) -> Self {
        Self {
            schema: STATE_SCHEMA.into(),
            state_revision: 0,
            revision: 0,
            profile_id: None,
            platform: platform.into(),
            options_public: Value::Null,
            active: None,
        }
    }
}

#[derive(Clone)]
struct Pending {
    digest: String,
    base_revision: u64,
    state_revision: u64,
    profile_id: Option<String>,
    created_at: u64,
    expires_at: u64,
    tree: Value,
    options: Options,
    secret: String,
    summary: Value,
    diagnostics: Vec<Diagnostic>,
    kernel_verification: Option<Value>,
}

struct CachedReply {
    action: String,
    payload_hash: String,
    reply: FeatureReply,
}

struct RuntimeState {
    dir: PathBuf,
    persisted: PersistedState,
    pending: Option<Pending>,
    active_tree: Option<Value>,
    cache: HashMap<String, CachedReply>,
    cache_order: Vec<String>,
    last: Option<Value>,
    load_error: Option<String>,
    applier: Arc<dyn ApplyPort>,
    base_tree: Option<Value>,
    base_digest: Option<String>,
    baseline_ok: bool,
}

#[derive(Serialize, Deserialize)]
struct BaselineFile {
    schema: String,
    digest: String,
    tree: Value,
}

pub const BASELINE_SCHEMA: &str = "clashlite.compat.baseline/1";

fn tree_digest(tree: &Value) -> String {
    sha256_hex(tree.to_string().as_bytes())
}

static RUNTIME: Mutex<Option<RuntimeState>> = Mutex::new(None);

// Crate-wide tests share the service lifecycle, which re-initializes every feature. A test-only
// read barrier keeps an in-flight engine scenario from being reset by an unrelated service test;
// public init takes the write side so production behavior is unchanged.
#[cfg(test)]
static TEST_GATE: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(test)]
pub(crate) fn hold_for_test() -> std::sync::RwLockReadGuard<'static, ()> {
    TEST_GATE.read().unwrap_or_else(|e| e.into_inner())
}

pub(crate) use crate::features::common::{hex_encode, sha256_hex};

fn random_bytes(len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    if getrandom::fill(&mut buf).is_ok() {
        return buf;
    }
    // Entropy fallback is only used if the OS generator is unavailable; mix time, pid and address entropy.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!("{now}:{}:{:p}", std::process::id(), &buf);
    let mut out = Vec::with_capacity(len);
    let mut counter = 0u32;
    while out.len() < len {
        let mut h = sha256_hex(format!("{seed}:{counter}").as_bytes()).into_bytes();
        for byte in h.drain(..).take((len - out.len()).min(32)) {
            out.push(byte);
        }
        counter = counter.wrapping_add(1);
    }
    out
}

pub fn random_secret() -> String {
    hex_encode(&random_bytes(32))
}

fn now_ms(payload: &Value) -> u64 {
    #[cfg(test)]
    if let Some(n) = payload.get("now_ms").and_then(Value::as_u64) {
        return n;
    }
    #[cfg(not(test))]
    let _ = payload;
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn host_platform() -> String {
    if cfg!(target_os = "windows") {
        "windows".into()
    } else if cfg!(target_os = "macos") {
        "macos".into()
    } else {
        "linux".into()
    }
}

fn payload_hash(payload: &Value) -> String {
    sha256_hex(payload.to_string().as_bytes())
}

fn error_reply(envelope: &RequestEnvelope, code: &str, message: &str, path: &str) -> FeatureReply {
    let mut env = envelope.clone();
    env.phase = FeaturePhase::Failed;
    FeatureReply {
        module: "compat".into(),
        envelope: env,
        ok: false,
        digest: None,
        diagnostics: vec![Diagnostic::new(code, path, Severity::Error, message)],
        data: Value::Null,
    }
}

fn cancelled_reply(envelope: &RequestEnvelope) -> FeatureReply {
    let mut env = envelope.clone();
    env.phase = FeaturePhase::Cancelled;
    FeatureReply {
        module: "compat".into(),
        envelope: env,
        ok: false,
        digest: None,
        diagnostics: vec![Diagnostic::new(
            "compat_cancelled",
            "",
            Severity::Info,
            "request was cancelled before it was applied",
        )],
        data: json!({ "stage": "cancelled" }),
    }
}

fn yaml_diag_to_common(d: &ParseDiag) -> Diagnostic {
    let severity = match d.level {
        DiagLevel::Error => Severity::Error,
        DiagLevel::Warning => Severity::Warning,
        DiagLevel::Info => Severity::Info,
    };
    let fallback = format!("yaml[{}:{}]", d.line, d.column);
    let path = if d.path.is_empty() || d.path == "$" {
        fallback
    } else {
        d.path.clone()
    };
    Diagnostic {
        code: d.code.to_string(),
        path,
        severity,
        message: format!("line {}, column {}: {}", d.line, d.column, d.message),
        retryable: false,
        needs_user: false,
        redacted: true,
    }
}

fn yaml_diag_json(d: &ParseDiag) -> Value {
    json!({
        "code": d.code,
        "path": d.path,
        "line": d.line,
        "column": d.column,
        "level": match d.level { DiagLevel::Error => "error", DiagLevel::Warning => "warning", DiagLevel::Info => "info" },
        "message": d.message,
        "redacted": true,
    })
}

fn compat_diag_to_common(c: &CompatDiag) -> Diagnostic {
    let severity = match c.severity.as_str() {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        _ => Severity::Info,
    };
    Diagnostic {
        code: c.code.clone(),
        path: c.path.clone(),
        severity,
        message: c.message.clone(),
        retryable: c.retryable,
        needs_user: c.needs_user,
        redacted: true,
    }
}

fn screen_has_errors(screen: &Screen) -> bool {
    screen.blocked || screen.diagnostics.iter().any(|d| d.severity == "error")
}

fn capability_counts() -> Value {
    let table: Value = serde_json::from_str(CAPABILITIES).unwrap_or(Value::Null);
    let fields = table
        .get("fields")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tally = |key: &str| {
        let mut counts: Map<String, Value> = Map::new();
        for f in &fields {
            if let Some(c) = f.get(key).and_then(Value::as_str) {
                let n = counts.get(c).and_then(Value::as_u64).unwrap_or(0) + 1;
                counts.insert(c.to_string(), json!(n));
            }
        }
        Value::Object(counts)
    };
    json!({
        "id": table.get("id").cloned().unwrap_or(Value::Null),
        "version": table.get("version").cloned().unwrap_or(Value::Null),
        "kernel": table.get("kernel").cloned().unwrap_or(Value::Null),
        "capabilities_sha256": sha256_hex(CAPABILITIES.as_bytes()),
        "fields": fields.len(),
        "by_classification": tally("classification"),
        "by_decision": tally("decision"),
        "by_verification": tally("verification"),
    })
}

fn persist_file(dir: &Path, state: &PersistedState) -> Result<(), String> {
    let json =
        serde_json::to_vec_pretty(state).map_err(|_| "state serialization failed".to_string())?;
    if json.len() > 4 * 1024 * 1024 {
        return Err("state document exceeds the size limit".into());
    }
    let target = dir.join(STATE_FILE);
    let tmp = dir.join(format!("{STATE_FILE}.tmp-{}", std::process::id()));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)
            .map_err(|_| "state file could not be created".to_string())?;
        f.write_all(&json)
            .map_err(|_| "state file could not be written".to_string())?;
        f.sync_all()
            .map_err(|_| "state file could not be flushed".to_string())?;
    }
    std::fs::rename(&tmp, &target).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        "state file could not be replaced atomically".to_string()
    })
}

fn persist_baseline(dir: &Path, tree: &Value) -> Result<String, String> {
    let digest = tree_digest(tree);
    let doc = BaselineFile {
        schema: BASELINE_SCHEMA.into(),
        digest: digest.clone(),
        tree: tree.clone(),
    };
    let json = serde_json::to_vec(&doc).map_err(|_| "baseline serialization failed".to_string())?;
    if json.len() > 8 * 1024 * 1024 {
        return Err("baseline exceeds the size limit".into());
    }
    let target = dir.join(BASELINE_FILE);
    let tmp = dir.join(format!("{BASELINE_FILE}.tmp-{}", std::process::id()));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)
            .map_err(|_| "baseline file could not be created".to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        f.write_all(&json)
            .map_err(|_| "baseline file could not be written".to_string())?;
        f.sync_all()
            .map_err(|_| "baseline file could not be flushed".to_string())?;
    }
    std::fs::rename(&tmp, &target).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        "baseline file could not be replaced atomically".to_string()
    })?;
    Ok(digest)
}

fn restore_baseline(dir: &Path, previous: Option<&[u8]>) {
    let target = dir.join(BASELINE_FILE);
    match previous {
        Some(bytes) => {
            let tmp = dir.join(format!("{BASELINE_FILE}.restore-{}", std::process::id()));
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &target);
            }
        }
        None => {
            let _ = std::fs::remove_file(&target);
        }
    }
}

pub(crate) fn init(dir: &Path) {
    init_with_applier(dir, Arc::new(UnavailableApplier));
}

/// Production hosts must inject an applier that owns durable config storage and kernel rollout.
pub(crate) fn init_with_applier(dir: &Path, applier: Arc<dyn ApplyPort>) {
    #[cfg(test)]
    let _init_guard = TEST_GATE.write().unwrap_or_else(|e| e.into_inner());
    init_inner(dir, applier);
}

fn init_inner(dir: &Path, applier: Arc<dyn ApplyPort>) {
    let platform = host_platform();
    let path = dir.join(STATE_FILE);
    let mut load_error: Option<String> = None;
    let persisted = match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => PersistedState::fresh(&platform),
        Err(_) => {
            load_error = Some("state_unreadable".into());
            PersistedState::fresh(&platform)
        }
        Ok(bytes) if bytes.len() > 4 * 1024 * 1024 => {
            load_error = Some("state_too_large".into());
            PersistedState::fresh(&platform)
        }
        Ok(bytes) => match serde_json::from_slice::<PersistedState>(&bytes) {
            Ok(mut p) if p.schema == STATE_SCHEMA => {
                p.platform = platform.clone();
                p
            }
            Ok(_) => {
                load_error = Some("state_schema_mismatch".into());
                PersistedState::fresh(&platform)
            }
            Err(_) => {
                load_error = Some("state_corrupt".into());
                PersistedState::fresh(&platform)
            }
        },
    };
    let mut baseline_ok = true;
    let mut base_tree = None;
    let mut base_digest = None;
    if let Some(active) = persisted.active.as_ref() {
        let expected = active.tree_digest.as_deref().unwrap_or("");
        match std::fs::read(dir.join(BASELINE_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<BaselineFile>(&b).ok())
            .filter(|b| b.schema == BASELINE_SCHEMA && !expected.is_empty())
        {
            Some(b) if b.digest == expected && tree_digest(&b.tree) == b.digest => {
                base_digest = Some(b.digest);
                base_tree = Some(b.tree);
            }
            _ => {
                baseline_ok = false;
                load_error = Some("baseline_unavailable".into());
            }
        }
    }
    let state = RuntimeState {
        dir: dir.to_path_buf(),
        persisted,
        pending: None,
        active_tree: None,
        cache: HashMap::new(),
        cache_order: Vec::new(),
        last: None,
        load_error,
        applier,
        base_tree,
        base_digest,
        baseline_ok,
    };
    *RUNTIME.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
}

#[cfg(test)]
pub(crate) fn init_held_for_test(dir: &Path) {
    init_inner(dir, Arc::new(AcceptingTestApplier));
}

#[cfg(test)]
pub(crate) fn init_with_applier_held_for_test(dir: &Path, applier: Arc<dyn ApplyPort>) {
    init_inner(dir, applier);
}

/// Unit tests of the engine ledger use an explicit in-memory test double. Production init
/// always uses `UnavailableApplier` until the host supplies an applier via `init_with_applier`.
#[cfg(test)]
struct AcceptingTestApplier;

#[cfg(test)]
impl ApplyPort for AcceptingTestApplier {
    fn prepare(&self, _: &ApplyRequest) -> Result<ApplyTicket, String> {
        Ok(ApplyTicket {
            token: "unit-test".into(),
        })
    }
    fn commit(&self, _: &ApplyTicket, _: &ApplyRequest) -> Result<(), String> {
        Ok(())
    }
    fn rollback(&self, _: &ApplyTicket, _: &ApplyRequest) -> Result<(), String> {
        Ok(())
    }
}

fn sanitize_last(action: &str, reply: &FeatureReply) -> Value {
    let mut data = Map::new();
    if let Some(obj) = reply.data.as_object() {
        for k in [
            "stage",
            "summary",
            "expires_at",
            "revision",
            "digest",
            "needs_confirmation",
            "applied_fields",
            "verify",
            "parsed",
            "diagnostics",
            "counts",
            "state_revision",
            "applied",
            "tree_digest",
            "capabilities",
            "traces",
            "blocked",
            "accepted_unproven",
            "screen_diagnostics",
            "diff",
            "kernel_verification",
            "needs_kernel_validation",
            "note",
        ] {
            if let Some(v) = obj.get(k) {
                data.insert(k.to_string(), v.clone());
            }
        }
    }
    json!({
        "action": action,
        "request_id": reply.envelope.request_id,
        "ok": reply.ok,
        "digest": reply.digest,
        "diagnostics": reply.diagnostics,
        "data": Value::Object(data),
    })
}

pub(crate) fn snapshot() -> Value {
    let guard = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_ref() else {
        return json!({ "schema": SNAPSHOT_SCHEMA, "module": "compat", "initialized": false });
    };
    let pending = st.pending.as_ref().map(|p| {
        json!({
            "digest": p.digest,
            "base_revision": p.base_revision,
            "state_revision": p.state_revision,
            "profile_id": p.profile_id,
            "created_at": p.created_at,
            "expires_at": p.expires_at,
            "summary": p.summary,
            "diagnostics": p.diagnostics,
            "kernel_verification": p.kernel_verification,
            "needs_kernel_validation": p.kernel_verification.is_none(),
        })
    });
    json!({
        "schema": SNAPSHOT_SCHEMA,
        "module": "compat",
        "initialized": true,
        "state_revision": st.persisted.state_revision,
        "revision": st.persisted.revision,
        "profile_id": st.persisted.profile_id,
        "platform": st.persisted.platform,
        "options": st.persisted.options_public,
        "active": st.persisted.active,
        "pending": pending,
        "last": st.last,
        "capabilities": capability_counts(),
        // Full table is static metadata (no config values); keeping it in the snapshot means a
        // Refresh/status reply cannot erase the capability list from the workbench.
        "capability_table": serde_json::from_str::<Value>(CAPABILITIES).unwrap_or(Value::Null),
        "baseline_ok": st.baseline_ok,
        "state_persisted_ok": st.load_error.is_none(),
        "state_error": st.load_error,
        "kernel_runtime_verified": false,
        "note": "Kernel -t acceptance is recorded only through the verify_kernel helper; runtime equivalence remains unproven.",
    })
}

fn diag_from_compat_json(d: &CompatDiag) -> Value {
    serde_json::to_value(d).unwrap_or(Value::Null)
}

fn source_text(payload: &Value) -> Result<String, (String, String)> {
    if let Some(y) = payload.get("yaml") {
        if let Some(s) = y.as_str() {
            return Ok(s.to_string());
        }
        return Err((
            "compat_invalid_payload".into(),
            "payload.yaml must be a string".into(),
        ));
    }
    if let Some(c) = payload.get("config") {
        if !c.is_object() {
            return Err((
                "compat_invalid_payload".into(),
                "payload.config must be a JSON object".into(),
            ));
        }
        return serde_yaml::to_string(c).map_err(|_| {
            (
                "compat_invalid_payload".into(),
                "config could not be serialized to YAML".into(),
            )
        });
    }
    Err((
        "compat_invalid_payload".into(),
        "payload must include yaml (string) or config (object)".into(),
    ))
}

fn status_data(st: &RuntimeState) -> Value {
    let pending = st.pending.as_ref().map(|p| {
        json!({
            "digest": p.digest,
            "base_revision": p.base_revision,
            "state_revision": p.state_revision,
            "profile_id": p.profile_id,
            "created_at": p.created_at,
            "expires_at": p.expires_at,
            "summary": p.summary,
            "diagnostics": p.diagnostics,
            "kernel_verification": p.kernel_verification,
            "needs_kernel_validation": p.kernel_verification.is_none(),
        })
    });
    json!({
        "schema": SNAPSHOT_SCHEMA,
        "module": "compat",
        "initialized": true,
        "state_revision": st.persisted.state_revision,
        "revision": st.persisted.revision,
        "profile_id": st.persisted.profile_id,
        "platform": st.persisted.platform,
        "options": st.persisted.options_public,
        "active": st.persisted.active,
        "pending": pending,
        "last": st.last,
        "capabilities": capability_counts(),
        "state_persisted_ok": st.load_error.is_none(),
        "state_error": st.load_error,
        "kernel_runtime_verified": false,
        "note": "Kernel -t acceptance is recorded only through the verify_kernel helper; runtime equivalence remains unproven.",
    })
}

fn act_status(st: &RuntimeState, env: &RequestEnvelope) -> FeatureReply {
    let mut e = env.clone();
    e.phase = FeaturePhase::Done;
    FeatureReply::ok(e, "compat", status_data(st))
}

fn act_capabilities(env: &RequestEnvelope) -> FeatureReply {
    let mut e = env.clone();
    e.phase = FeaturePhase::Done;
    let table: Value = serde_json::from_str(CAPABILITIES).unwrap_or(Value::Null);
    FeatureReply::ok(
        e,
        "compat",
        json!({
            "stage": "capabilities",
            "capabilities": table,
            "counts": capability_counts(),
            "redacted": true,
        }),
    )
}

fn act_parse(st: &RuntimeState, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
    let source = match source_text(payload) {
        Ok(s) => s,
        Err((code, msg)) => return error_reply(env, &code, &msg, ""),
    };
    let mut e = env.clone();
    let parsed = yaml::parse_with(&source, Limits::default());
    let detailed: Vec<Value> = parsed.diagnostics.iter().map(yaml_diag_json).collect();
    let common: Vec<Diagnostic> = parsed.diagnostics.iter().map(yaml_diag_to_common).collect();
    let counts = json!({
        "bytes": source.len(),
        "nodes": parsed.nodes,
        "alias_expansions": parsed.alias_expansions,
        "documents": parsed.documents,
        "diagnostics": parsed.diagnostics.len(),
        "errors": parsed.diagnostics.iter().filter(|d| d.level == DiagLevel::Error).count(),
        "warnings": parsed.diagnostics.iter().filter(|d| d.level == DiagLevel::Warning).count(),
    });
    if parsed.has_errors() {
        e.phase = FeaturePhase::Failed;
        return FeatureReply {
            module: "compat".into(),
            envelope: e,
            ok: false,
            digest: None,
            diagnostics: common,
            data: json!({ "stage": "parse", "diagnostics": detailed, "counts": counts, "parsed": Value::Null, "redacted": true }),
        };
    }
    let tree = parsed.value.unwrap_or_else(|| json!({}));
    let options = match Options::parse(payload.get("options")) {
        Ok(o) => o,
        Err((code, msg)) => return error_reply(env, &code, &msg, "options"),
    };
    let platform = if payload
        .get("platform")
        .and_then(Value::as_str)
        .is_some_and(|p| p == "windows" || p == "macos" || p == "linux")
    {
        payload
            .get("platform")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    } else {
        st.persisted.platform.clone()
    };
    let secret_guard = if options.control_secret.is_empty() {
        random_secret()
    } else {
        options.control_secret.clone()
    };
    let screened = screen(&tree, &options, &platform, &secret_guard);
    let mut scrubber = Scrubber::new();
    scrubber.add_secret(&secret_guard);
    scrubber.collect_from(&tree);
    let safe_tree = scrubber.scrub_value(&screened.tree);
    let mut all_common = common;
    all_common.extend(screened.diagnostics.iter().map(compat_diag_to_common));
    for d in &mut all_common {
        d.path = scrubber.scrub_text(&d.path);
        d.message = scrubber.scrub_text(&d.message);
    }
    let screen_diags: Vec<Value> = screened
        .diagnostics
        .iter()
        .map(diag_from_compat_json)
        .map(|v| scrubber.scrub_value(&v))
        .collect();
    e.phase = if screen_has_errors(&screened) {
        FeaturePhase::Failed
    } else {
        FeaturePhase::Done
    };
    FeatureReply {
        module: "compat".into(),
        envelope: e,
        ok: !screen_has_errors(&screened),
        digest: None,
        diagnostics: all_common,
        data: json!({
            "stage": "screen",
            "parsed": safe_tree,
            "diagnostics": detailed,
            "screen_diagnostics": screen_diags,
            "traces": screened.traces,
            "counts": counts,
            "blocked": screened.blocked,
            "needs_confirmation": screened.needs_confirmation,
            "accepted_unproven": screened.accepted_unproven,
            "applied_fields": screened.applied_fields,
            "redacted": true,
        }),
    }
}

fn scrubbed_diffs(diffs: &[DiffEntry], scrubber: &Scrubber) -> Vec<DiffEntry> {
    diffs
        .iter()
        .map(|d| {
            let mut c = d.clone();
            c.before = scrubber.scrub_value(&c.before);
            c.after = scrubber.scrub_value(&c.after);
            if c.before != d.before || c.after != d.after {
                c.redacted = true;
            }
            c
        })
        .collect()
}

fn profile_matches(persisted: &PersistedState, requested: &Option<String>) -> bool {
    persisted.profile_id == *requested
}

/// Applied state outlives the in-memory review candidate. Keep path, kind and
/// counts for the report, but never write raw leaf values to active state.
fn persisted_active_summary(summary: &Value) -> Value {
    let mut persisted = summary.clone();
    if let Some(entries) = persisted.get_mut("diff").and_then(Value::as_array_mut) {
        for entry in entries {
            let Some(obj) = entry.as_object_mut() else {
                continue;
            };
            let mut replaced = false;
            for key in ["before", "after"] {
                if let Some(value) = obj.get_mut(key)
                    && !value.is_null()
                {
                    *value = Value::String("<redacted>".into());
                    replaced = true;
                }
            }
            if replaced {
                obj.insert("redacted".into(), Value::Bool(true));
            }
        }
    }
    persisted
}

fn act_finalize(st: &mut RuntimeState, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
    if let Some(pid) = payload.get("profile_id")
        && pid.as_str() != env.profile_id.as_deref()
    {
        return error_reply(
            env,
            "compat_profile_mismatch",
            "payload.profile_id does not match the request envelope",
            "profile_id",
        );
    }
    if !profile_matches(&st.persisted, &env.profile_id) {
        return error_reply(
            env,
            "compat_profile_mismatch",
            "request profile differs from the profile bound to compatibility state",
            "profile_id",
        );
    }
    if env.base_revision != st.persisted.revision {
        return error_reply(
            env,
            "compat_stale_candidate",
            "base_revision does not match the active configuration revision; refresh and retry",
            "base_revision",
        );
    }
    let options = match Options::parse(payload.get("options")) {
        Ok(o) => o,
        Err((code, msg)) => return error_reply(env, &code, &msg, "options"),
    };
    let source = match source_text(payload) {
        Ok(s) => s,
        Err((code, msg)) => return error_reply(env, &code, &msg, ""),
    };
    let parsed = yaml::parse_with(&source, Limits::default());
    let detailed: Vec<Value> = parsed.diagnostics.iter().map(yaml_diag_json).collect();
    let yaml_common: Vec<Diagnostic> = parsed.diagnostics.iter().map(yaml_diag_to_common).collect();
    if parsed.has_errors() || parsed.value.is_none() {
        let mut e = env.clone();
        e.phase = FeaturePhase::Failed;
        return FeatureReply {
            module: "compat".into(),
            envelope: e,
            ok: false,
            digest: None,
            diagnostics: yaml_common,
            data: json!({ "stage": "parse", "diagnostics": detailed, "summary": Value::Null, "redacted": true }),
        };
    }
    let input = parsed.value.unwrap_or_else(|| json!({}));
    let platform = st.persisted.platform.clone();
    let secret = if options.control_secret.is_empty() {
        random_secret()
    } else {
        options.control_secret.clone()
    };
    let screened = screen(&input, &options, &platform, &secret);
    let now = now_ms(payload);
    let expires_at = now.saturating_add(PENDING_TTL_MS);
    let mut scrubber = Scrubber::new();
    scrubber.add_secret(&secret);
    scrubber.collect_from(&input);
    if !st.baseline_ok
        || (st.persisted.active.is_some() && (st.base_tree.is_none() || st.base_digest.is_none()))
    {
        let mut e = env.clone();
        e.phase = FeaturePhase::Failed;
        return FeatureReply {
            module: "compat".into(),
            envelope: e,
            ok: false,
            digest: None,
            diagnostics: vec![Diagnostic::new(
                "compat_baseline_unavailable",
                "state",
                Severity::Error,
                "the applied baseline cannot be verified; refusing to diff against an empty tree",
            )],
            data: json!({ "stage": "baseline", "blocked": true, "baseline_ok": false }),
        };
    }
    let before = st.base_tree.clone().unwrap_or_else(|| json!({}));
    let raw_diffs = diff_trees(
        "finalize",
        "apply",
        "candidate_vs_active",
        "review",
        &before,
        &screened.tree,
    );
    let diffs = scrubbed_diffs(&raw_diffs, &scrubber);
    let diff_summary = summarize(&diffs);
    let mut all_common = yaml_common;
    all_common.extend(screened.diagnostics.iter().map(compat_diag_to_common));
    for d in &mut all_common {
        d.path = scrubber.scrub_text(&d.path);
        d.message = scrubber.scrub_text(&d.message);
    }
    let screen_diags: Vec<Value> = screened
        .diagnostics
        .iter()
        .map(diag_from_compat_json)
        .map(|v| scrubber.scrub_value(&v))
        .collect();
    let traces = serde_json::to_value(&screened.traces).unwrap_or(Value::Array(vec![Value::Null]));
    let safe_traces = scrubber.scrub_value(&traces);
    let candidate_tree_sha = sha256_hex(screened.tree.to_string().as_bytes());
    let raw_sha = sha256_hex(source.as_bytes());
    let state_next = st.persisted.state_revision.saturating_add(1);
    let profile_next = env.profile_id.clone();
    let binding = json!({
        "schema": BINDING_SCHEMA,
        "raw_sha256": raw_sha,
        "candidate_tree_sha256": candidate_tree_sha,
        "state_revision": state_next,
        "base_revision": env.base_revision,
        "profile_id": profile_next,
        "platform": platform,
        "capabilities_sha256": sha256_hex(CAPABILITIES.as_bytes()),
        "kernel": { "name": super::kernel::KERNEL_NAME, "locked_version": super::kernel::KERNEL_LOCKED_VERSION, "runtime_verified": false, "verification": "helper_required" },
        "secret_fingerprint": sha256_hex(format!("clashlite.compat.secret/1:{secret}").as_bytes()),
        "options": options.sanitized_public(),
        "enforced": {
            "external-controller": format!("127.0.0.1:{}", options.api_port),
            "log-level": "silent",
            "geo-auto-update": false,
            "allow-lan": options.allow_lan,
            "ipv6": options.ipv6,
            "tun_allowed": options.tun_allowed,
            "secret_injected": true,
        },
    });
    let base_summary = json!({
        "schema": SUMMARY_SCHEMA,
        "created_at": now,
        "expires_at": expires_at,
        "binding": binding,
        "counts": {
            "traces": screened.traces.len(),
            "diff_entries": diffs.len(),
            "applied_fields": screened.applied_fields.len(),
            "accepted_unproven": screened.accepted_unproven.len(),
            "needs_confirmation": screened.needs_confirmation.len(),
            "diagnostics": all_common.len(),
            "redacted_diff_entries": diffs.iter().filter(|d| d.redacted).count(),
            "yaml_nodes": parsed.nodes,
        },
        "diff": diffs,
        "diff_summary": diff_summary,
        "traces": safe_traces,
        "diagnostics": all_common,
        "screen_diagnostics": screen_diags,
        "accepted_unproven": screened.accepted_unproven,
        "applied_fields": screened.applied_fields,
    });
    let summary_scrubbed = scrubber.scrub_value(&base_summary);
    let digest = sha256_hex(
        format!(
            "{}|{}",
            serde_json::to_string(&binding).unwrap_or_default(),
            serde_json::to_string(&summary_scrubbed).unwrap_or_default()
        )
        .as_bytes(),
    );
    let mut summary = summary_scrubbed;
    if let Some(obj) = summary.as_object_mut() {
        obj.insert("digest".into(), Value::String(digest.clone()));
    }
    if screen_has_errors(&screened) || !screened.needs_confirmation.is_empty() {
        let mut e = env.clone();
        e.phase = FeaturePhase::Failed;
        let stage = if screened.blocked {
            "blocked"
        } else {
            "confirm"
        };
        return FeatureReply {
            module: "compat".into(),
            envelope: e,
            ok: false,
            digest: None,
            diagnostics: all_common,
            data: json!({
                "stage": stage,
                "blocked": screened.blocked,
                "needs_confirmation": screened.needs_confirmation,
                "accepted_unproven": screened.accepted_unproven,
                "applied_fields": screened.applied_fields,
                "summary": summary,
                "diagnostics": screen_diags,
                "traces": safe_traces,
                "redacted": true,
            }),
        };
    }
    let mut next = st.persisted.clone();
    next.state_revision = state_next;
    next.profile_id = profile_next.clone();
    next.options_public = options.sanitized_public();
    next.active = st.persisted.active.clone();
    if persist_file(&st.dir, &next).is_err() {
        return error_reply(
            env,
            "compat_state_persist_failed",
            "compatibility state could not be persisted; no candidate was staged",
            "state",
        );
    }
    st.persisted = next;
    st.pending = Some(Pending {
        digest: digest.clone(),
        base_revision: env.base_revision,
        state_revision: state_next,
        profile_id: profile_next,
        created_at: now,
        expires_at,
        tree: screened.tree,
        options,
        secret,
        summary: summary.clone(),
        diagnostics: all_common.clone(),
        kernel_verification: None,
    });
    let mut e = env.clone();
    e.phase = FeaturePhase::Confirm;
    FeatureReply {
        module: "compat".into(),
        envelope: e,
        ok: true,
        digest: Some(digest.clone()),
        diagnostics: all_common,
        data: json!({
            "stage": "confirm",
            "digest": digest,
            "state_revision": state_next,
            "expires_at": expires_at,
            "base_revision": env.base_revision,
            "summary": summary,
            "diagnostics": screen_diags,
            "applied_fields": screened.applied_fields,
            "applied": false,
            "note": "Candidate staged as a pending digest. Confirm with the same digest and state_revision before expiry.",
        }),
    }
}

fn act_confirm(st: &mut RuntimeState, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
    let digest_req = match payload.get("digest").and_then(Value::as_str) {
        Some(d) if !d.is_empty() => d.to_string(),
        _ => {
            return error_reply(
                env,
                "compat_invalid_payload",
                "payload.digest is required",
                "digest",
            );
        }
    };
    let state_req = match payload.get("state_revision").and_then(Value::as_u64) {
        Some(v) => v,
        None => {
            return error_reply(
                env,
                "compat_invalid_payload",
                "payload.state_revision is required",
                "state_revision",
            );
        }
    };
    let Some(pending) = st.pending.clone() else {
        return error_reply(
            env,
            "compat_no_pending",
            "there is no pending compatibility candidate",
            "pending",
        );
    };
    let now = now_ms(payload);
    if now > pending.expires_at {
        let mut next = st.persisted.clone();
        next.state_revision = next.state_revision.saturating_add(1);
        if persist_file(&st.dir, &next).is_ok() {
            st.persisted = next;
        }
        st.pending = None;
        return error_reply(
            env,
            "compat_pending_expired",
            "the pending candidate expired; stage and review it again",
            "pending",
        );
    }
    if digest_req != pending.digest {
        return error_reply(
            env,
            "compat_digest_mismatch",
            "digest does not match the pending candidate",
            "digest",
        );
    }
    if state_req != st.persisted.state_revision || state_req != pending.state_revision {
        return error_reply(
            env,
            "compat_stale_candidate",
            "state_revision is stale; the candidate or state changed",
            "state_revision",
        );
    }
    if env.base_revision != pending.base_revision || pending.base_revision != st.persisted.revision
    {
        return error_reply(
            env,
            "compat_stale_candidate",
            "base_revision no longer matches the active revision",
            "base_revision",
        );
    }
    if env.profile_id != pending.profile_id || st.persisted.profile_id != pending.profile_id {
        return error_reply(
            env,
            "compat_profile_mismatch",
            "request profile differs from the staged candidate profile",
            "profile_id",
        );
    }
    let platform = st.persisted.platform.clone();
    let screened = screen(&pending.tree, &pending.options, &platform, &pending.secret);
    if screen_has_errors(&screened)
        || !screened.needs_confirmation.is_empty()
        || screened.tree != pending.tree
    {
        return error_reply(
            env,
            "compat_final_verify_failed",
            "re-running safety enforcement on the pending tree produced a different or blocked result",
            "pending",
        );
    }
    let final_yaml = match serde_yaml::to_string(&pending.tree) {
        Ok(y) => y,
        Err(_) => {
            return error_reply(
                env,
                "compat_serialize_failed",
                "pending configuration could not be serialized",
                "pending",
            );
        }
    };
    let mut next = st.persisted.clone();
    let revision = pending.base_revision.saturating_add(1);
    next.revision = revision;
    next.state_revision = st.persisted.state_revision.saturating_add(1);
    next.profile_id = pending.profile_id.clone();
    next.options_public = pending.options.sanitized_public();
    let baseline_digest = tree_digest(&pending.tree);
    next.active = Some(PersistedActive {
        revision,
        digest: pending.digest.clone(),
        applied_at: now,
        summary: persisted_active_summary(&pending.summary),
        tree_digest: Some(baseline_digest.clone()),
    });
    // Real application is host-owned and two-phase. A successful reply means the host has
    // durably saved and adopted the configuration and our ledger/baseline are consistent.
    let request = ApplyRequest {
        profile_id: pending.profile_id.clone(),
        digest: pending.digest.clone(),
        final_yaml,
    };
    let mut scrubber = Scrubber::new();
    scrubber.add_secret(&pending.secret);
    let host_message = |e: String| scrubber.scrub_text(&e);
    let ticket = match st.applier.prepare(&request) {
        Ok(t) if !t.token.is_empty() && t.token.len() <= 256 => t,
        Ok(_) => {
            return error_reply(
                env,
                "compat_apply_prepare_failed",
                "host applier returned an invalid ticket; nothing was applied",
                "applier",
            );
        }
        Err(e) => {
            return error_reply(
                env,
                "compat_apply_prepare_failed",
                &format!(
                    "host could not prepare persistence or adoption: {}",
                    host_message(e)
                ),
                "applier",
            );
        }
    };
    if let Err(e) = st.applier.commit(&ticket, &request) {
        let msg = host_message(e);
        return match st.applier.rollback(&ticket, &request) {
            Ok(()) => error_reply(
                env,
                "compat_apply_commit_failed",
                &format!(
                    "host did not confirm persistence and kernel adoption; rolled back: {msg}"
                ),
                "applier",
            ),
            Err(r) => error_reply(
                env,
                "compat_apply_rollback_failed",
                &format!(
                    "host did not confirm application ({msg}) and rollback was not confirmed ({}); retry or reconcile the host configuration",
                    host_message(r)
                ),
                "applier",
            ),
        };
    }
    let previous_baseline = std::fs::read(st.dir.join(BASELINE_FILE)).ok();
    let baseline_result = persist_baseline(&st.dir, &pending.tree);
    let ledger_result = if baseline_result.is_ok() {
        persist_file(&st.dir, &next)
    } else {
        Err("baseline_persist_failed".into())
    };
    if let Err(e) = ledger_result {
        restore_baseline(&st.dir, previous_baseline.as_deref());
        let rollback = st.applier.rollback(&ticket, &request);
        let code = if rollback.is_ok() {
            "compat_state_persist_failed"
        } else {
            "compat_apply_rollback_failed"
        };
        let msg = if rollback.is_ok() {
            format!(
                "compatibility state could not be persisted ({e}); host application was rolled back"
            )
        } else {
            format!(
                "compatibility state could not be persisted ({e}) and host rollback was not confirmed; reconcile before retrying"
            )
        };
        return error_reply(env, code, &msg, "state");
    }
    let state_revision = next.state_revision;
    st.persisted = next;
    st.base_tree = Some(pending.tree.clone());
    st.base_digest = Some(baseline_digest);
    st.active_tree = Some(pending.tree.clone());
    st.baseline_ok = true;
    st.pending = None;
    let mut e = env.clone();
    e.phase = FeaturePhase::Done;
    FeatureReply {
        module: "compat".into(),
        envelope: e,
        ok: true,
        digest: Some(pending.digest.clone()),
        diagnostics: pending.diagnostics.clone(),
        data: json!({
            "stage": "applied",
            "applied": true,
            "revision": revision,
            "state_revision": state_revision,
            "digest": pending.digest,
            "final_yaml": request.final_yaml,
            "summary": pending.summary,
            "applied_fields": screened.applied_fields,
            "kernel_verification": pending.kernel_verification,
            "kernel_runtime_verified": false,
            "redacted_metadata": true,
            "note": "The host applier confirmed durable persistence and kernel adoption. final_yaml contains the injected control secret; never log or persist it from this reply.",
        }),
    }
}

fn act_cancel(st: &mut RuntimeState, env: &RequestEnvelope) -> FeatureReply {
    let Some(pending) = st.pending.clone() else {
        let mut e = env.clone();
        e.phase = FeaturePhase::Done;
        return FeatureReply::ok(
            e,
            "compat",
            json!({ "stage": "cancelled", "cancelled": false, "state_revision": st.persisted.state_revision, "message": "no pending candidate to cancel" }),
        );
    };
    if env.base_revision != pending.base_revision {
        return error_reply(
            env,
            "compat_stale_candidate",
            "base_revision does not match the pending candidate",
            "base_revision",
        );
    }
    let mut next = st.persisted.clone();
    next.state_revision = next.state_revision.saturating_add(1);
    if persist_file(&st.dir, &next).is_err() {
        return error_reply(
            env,
            "compat_state_persist_failed",
            "compatibility state could not be persisted; pending candidate was kept",
            "state",
        );
    }
    let state_revision = next.state_revision;
    st.persisted = next;
    st.pending = None;
    let mut e = env.clone();
    e.phase = FeaturePhase::Done;
    FeatureReply::ok(
        e,
        "compat",
        json!({
            "stage": "cancelled",
            "cancelled": true,
            "digest": pending.digest,
            "state_revision": state_revision,
        }),
    )
}

fn act_verify_kernel(
    st: &mut RuntimeState,
    env: &RequestEnvelope,
    payload: &Value,
) -> FeatureReply {
    let digest_req = match payload.get("digest").and_then(Value::as_str) {
        Some(d) if !d.is_empty() => d.to_string(),
        _ => {
            return error_reply(
                env,
                "compat_invalid_payload",
                "payload.digest is required",
                "digest",
            );
        }
    };
    let exe = match payload.get("exe").and_then(Value::as_str) {
        Some(e) if !e.trim().is_empty() => PathBuf::from(e),
        _ => {
            return error_reply(
                env,
                "compat_invalid_payload",
                "payload.exe must be a path to a caller-supplied kernel executable",
                "exe",
            );
        }
    };
    let Some(pending) = st.pending.as_mut() else {
        return error_reply(
            env,
            "compat_no_pending",
            "there is no pending compatibility candidate to validate",
            "pending",
        );
    };
    if digest_req != pending.digest {
        return error_reply(
            env,
            "compat_digest_mismatch",
            "digest does not match the pending candidate",
            "digest",
        );
    }
    if now_ms(payload) > pending.expires_at {
        return error_reply(
            env,
            "compat_pending_expired",
            "the pending candidate expired; stage and review it again",
            "pending",
        );
    }
    let yaml = match serde_yaml::to_string(&pending.tree) {
        Ok(y) => y,
        Err(_) => {
            return error_reply(
                env,
                "compat_serialize_failed",
                "pending configuration could not be serialized",
                "pending",
            );
        }
    };
    let report = super::kernel::verify_candidate(
        &exe,
        &yaml,
        &pending.secret,
        super::kernel::KERNEL_LOCKED_VERSION,
    );
    let value = serde_json::to_value(&report).unwrap_or(Value::Null);
    let mut scrubber = Scrubber::new();
    scrubber.add_secret(&pending.secret);
    let safe_report = scrubber.scrub_value(&value);
    pending.kernel_verification = Some(safe_report.clone());
    let mut e = env.clone();
    e.phase = FeaturePhase::Done;
    let ok = report.ok;
    let mut reply = FeatureReply {
        module: "compat".into(),
        envelope: e,
        ok,
        digest: Some(pending.digest.clone()),
        diagnostics: Vec::new(),
        data: json!({
            "stage": "kernel",
            "verify": safe_report,
            "kernel_runtime_verified": false,
            "redacted": true,
            "note": "The helper runs only the short-lived config check (-t) with the caller-supplied binary. Acceptance does not prove runtime equivalence; production activation was not performed.",
        }),
    };
    if !ok {
        reply.diagnostics.push(Diagnostic::new(
            "compat_kernel_check_failed",
            "kernel",
            Severity::Warning,
            "kernel config check did not accept the candidate; inspect verify.code",
        ));
    }
    reply
}

fn dispatch(st: &mut RuntimeState, command: &FeatureCommand) -> FeatureReply {
    match command.action.as_str() {
        "status" => act_status(st, &command.envelope),
        "capabilities" => act_capabilities(&command.envelope),
        "parse" => act_parse(st, &command.envelope, &command.payload),
        "finalize" => act_finalize(st, &command.envelope, &command.payload),
        "confirm" => act_confirm(st, &command.envelope, &command.payload),
        "cancel" => act_cancel(st, &command.envelope),
        "verify_kernel" => act_verify_kernel(st, &command.envelope, &command.payload),
        _ => error_reply(
            &command.envelope,
            "compat_unknown_action",
            "unknown compat action",
            "action",
        ),
    }
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    if command.module != "compat" {
        return error_reply(
            &command.envelope,
            "compat_wrong_module",
            "command was not addressed to the compat module",
            "module",
        );
    }
    let mut guard = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_mut() else {
        return error_reply(
            &command.envelope,
            "compat_not_initialized",
            "compat module is not initialized",
            "",
        );
    };
    if command.envelope.request_id.trim().is_empty() || command.envelope.request_id.len() > 128 {
        return error_reply(
            &command.envelope,
            "compat_request_id_invalid",
            "request_id must be a non-empty string of at most 128 characters",
            "request_id",
        );
    }
    let ph = payload_hash(&command.payload);
    if let Some(cached) = st.cache.get(&command.envelope.request_id) {
        if cached.action != command.action || cached.payload_hash != ph {
            return error_reply(
                &command.envelope,
                "compat_request_id_conflict",
                "request_id was already used with a different action or payload",
                "request_id",
            );
        }
        return cached.reply.clone();
    }
    if command.envelope.cancelled {
        return cancelled_reply(&command.envelope);
    }
    let action = command.action.clone();
    let req_id = command.envelope.request_id.clone();
    let result = dispatch(st, &command);
    if action != "status" || result.ok {
        if st.cache.len() >= CACHE_LIMIT
            && let Some(old) = st.cache_order.first().cloned()
        {
            st.cache_order.remove(0);
            st.cache.remove(&old);
        }
        if !st.cache.contains_key(&req_id) {
            st.cache_order.push(req_id.clone());
        }
        st.cache.insert(
            req_id,
            CachedReply {
                action: action.clone(),
                payload_hash: ph,
                reply: result.clone(),
            },
        );
    }
    st.last = Some(sanitize_last(&action, &result));
    result
}
