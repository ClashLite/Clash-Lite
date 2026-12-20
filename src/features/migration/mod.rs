//! Migration runtime: persisted state, staged background jobs, command dispatch and read-only snapshot.
//!
//! Only this module writes the migration target document. The UI reads snapshot() and sends
//! FeatureCommand actions through Message::Feature; it never edits state directly.
use crate::features::common::{FeatureCommand, FeaturePhase, FeatureReply, RequestEnvelope};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod crypto;
pub(crate) mod locale;
pub(crate) mod model;
pub(crate) mod plan;
pub(crate) mod source;
pub(crate) mod txn;
pub(crate) mod webdav;
pub(crate) mod zip;

use model::*;
use plan::{DedupeEntry, Plan};
use source::{Candidate, Enhancement, SourceHead};

pub(crate) const MODULE: &str = "migration";

#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct Job {
    pub id: String,
    pub kind: String,
    pub stage: String,
    pub phase: FeaturePhase,
    pub done: usize,
    pub total: usize,
    pub started: u64,
    pub updated: u64,
    #[serde(default)]
    pub finished: Option<u64>,
    #[serde(default)]
    pub cancellable: bool,
    #[serde(default)]
    pub cancel_requested: bool,
    #[serde(default)]
    pub error: Option<ErrorView>,
    #[serde(default)]
    pub result: Option<Value>,
}

impl Job {
    fn active(&self) -> bool {
        !matches!(
            self.phase,
            FeaturePhase::Done | FeaturePhase::Failed | FeaturePhase::Cancelled
        )
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct HistoryEntry {
    pub at: u64,
    pub kind: String,
    pub imported: usize,
    pub before_revision: u64,
    pub after_revision: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct LastApply {
    pub at: u64,
    pub before_hash: String,
    pub after_hash: String,
    pub before_revision: u64,
    pub after_revision: u64,
    pub restore_point: String,
    pub imported: usize,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct WebDavConfig {
    pub endpoint: String,
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    pub remote: String,
    #[serde(default = "default_keep")]
    pub keep: u32,
}

fn default_keep() -> u32 {
    10
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct WebDavVersion {
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
    pub at: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct State {
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub target_path: Option<String>,
    #[serde(default)]
    pub source: Option<SourceHead>,
    #[serde(default)]
    pub candidates: Vec<Candidate>,
    #[serde(default)]
    pub prefs_candidate: Option<Value>,
    #[serde(default)]
    pub dns_candidate: Option<Value>,
    #[serde(default)]
    pub enhancements: Vec<Enhancement>,
    #[serde(default)]
    pub plan: Option<Plan>,
    #[serde(default)]
    pub dedupe: Vec<DedupeEntry>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    #[serde(default)]
    pub last_apply: Option<LastApply>,
    #[serde(default)]
    pub last_error: Option<ErrorView>,
    #[serde(default)]
    pub last_result: Option<Value>,
    #[serde(default)]
    pub last_notice: Option<String>,
    /// Recovery found a journal/target combination that must not be guessed at. Cleared only
    /// when a later init can prove the target matches a known hash.
    #[serde(default)]
    pub recovery_block: Option<String>,
    #[serde(default)]
    pub job: Option<Job>,
    #[serde(default)]
    pub webdav: Option<WebDavConfig>,
    #[serde(default)]
    pub webdav_versions: Vec<WebDavVersion>,
    #[serde(default)]
    pub webdav_last: Option<Value>,
}

struct Store {
    root: PathBuf,
    state: State,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static CANCEL: AtomicBool = AtomicBool::new(false);

fn state_path(root: &Path) -> PathBuf {
    root.join("state.json")
}

fn save_state(root: &Path, state: &State) -> Result<(), String> {
    atomic_write_json(&state_path(root), state).map_err(|_| "state_write_failed".to_string())
}

fn load_state(root: &Path) -> Result<State, String> {
    let path = state_path(root);
    match std::fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice::<State>(&bytes).map_err(|_| "state_corrupt".to_string())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(_) => Err("state_read_failed".to_string()),
    }
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn absolute_path(path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() {
        p
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    }
}

/// Reject any target/output path that would alter the source snapshot.
fn reject_source_overlap(source: &str, candidate: &str) -> Result<(), String> {
    let src = absolute_path(source);
    let cand = absolute_path(candidate);
    if src == cand {
        return Err("target_in_source".into());
    }
    if src.is_dir() && cand.starts_with(&src) {
        return Err("target_in_source".into());
    }
    Ok(())
}

/// Writes the state for the app and reports state-schema or write failures as a diagnostic.
pub(crate) fn init(dir: &Path) {
    let root = dir.join("migration");
    let _ = std::fs::create_dir_all(&root);
    let mut state = match load_state(&root) {
        Ok(s) => s,
        Err(code) => {
            let s = State {
                last_error: Some(ErrorView {
                    code: code.clone(),
                    message: locale::tr(&format!("err.{code}")),
                    retryable: false,
                    needs_user: true,
                    at: now_secs(),
                }),
                ..Default::default()
            };
            let _ = std::fs::copy(
                state_path(&root),
                root.join(format!("state.corrupt-{}.json", now_secs())),
            );
            s
        }
    };
    let _ = txn::recover(&root, &mut state);
    if let Some(job) = state.job.as_mut()
        && job.active()
    {
        // A job thread never survives a process restart. The plan stays usable so the
        // user can explicitly retry; journal recovery has already resolved the target file.
        job.stage = "interrupted".into();
        job.phase = FeaturePhase::Failed;
        job.cancellable = false;
        job.finished = Some(now_secs());
        job.error = Some(ErrorView {
            code: "job_interrupted".into(),
            message: locale::tr("err.job_interrupted"),
            retryable: true,
            needs_user: false,
            at: now_secs(),
        });
    }
    let _ = save_state(&root, &state);
    if let Ok(mut g) = STORE.lock() {
        *g = Some(Store { root, state });
    }
}

fn snapshot_value(state: &State, root: &Path) -> Value {
    let sources: Vec<Value> = state
        .candidates
        .iter()
        .map(|c| {
            let link = c
                .link
                .as_deref()
                .map(link_summary)
                .unwrap_or_else(|| json!({"available": false}));
            json!({
                "name": c.name, "origin": c.origin, "active": c.active,
                "link": link, "has_link": c.link.is_some(), "interval": c.interval,
                "interval_changed": c.interval_changed, "converted": c.converted,
                "source_ref": c.source_ref, "invalid": c.invalid, "notes": c.notes,
                "input_kind": c.input_kind, "summary": config_summary(&c.config),
            })
        })
        .collect();
    let restore_points: Vec<Value> = txn::list_restore_points(root).into_iter().map(|r| json!({
        "id": r.id, "created": r.created, "kind": r.kind, "bytes": r.bytes, "profiles": r.profiles, "corrupt": r.corrupt,
    })).collect();
    let webdav = state.webdav.as_ref().map(|w| json!({
        "configured": true, "endpoint": w.endpoint, "username": w.username,
        "has_password": w.password.is_some(), "remote": w.remote, "keep": w.keep,
        "versions": state.webdav_versions, "last": state.webdav_last,
    })).unwrap_or_else(|| json!({"configured": false, "versions": state.webdav_versions, "last": state.webdav_last}));
    let unread = state
        .candidates
        .iter()
        .filter(|c| c.invalid.is_some())
        .count();
    json!({
        "v": 1,
        "revision": state.revision,
        "busy": state.job.as_ref().map(Job::active).unwrap_or(false),
        "job": state.job,
        "target_path": state.target_path,
        "target_name": state.target_path.as_deref().map(file_name_of),
        "source_path": state.source_path,
        "source": state.source,
        "source_count": state.candidates.len(),
        "unread_count": unread,
        "sources": sources,
        "plan": state.plan,
        "dedupe_count": state.dedupe.len(),
        "history": state.history,
        "last_apply": state.last_apply,
        "last_error": state.last_error,
        "last_result": state.last_result,
        "last_notice": state.last_notice,
        "recovery_block": state.recovery_block,
        "restore_points": restore_points,
        "webdav": webdav,
        "loc": locale::current_locale(),
    })
}

/// Read-only view for the panel; contains no subscription URLs, raw configs, passwords or tokens.
pub(crate) fn snapshot() -> Value {
    let g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(s) => snapshot_value(&s.state, &s.root),
        None => Value::Null,
    }
}

fn err_key(code: &str) -> String {
    let key = format!("err.{code}");
    let s = locale::tr(&key);
    if s == key { code.to_string() } else { s }
}

fn error_flags(code: &str) -> (bool, bool) {
    match code {
        "webdav_timeout" | "webdav_network" | "target_busy" | "disk_full"
        | "state_write_failed" | "job_interrupted" | "webdav_status" => (true, false),
        "webdav_unauthorized"
        | "webdav_forbidden"
        | "webdav_not_configured"
        | "webdav_precondition_failed"
        | "webdav_move_unsupported"
        | "restore_point_corrupt"
        | "restore_point_not_found"
        | "source_changed"
        | "target_changed"
        | "undo_conflict"
        | "webdav_digest_mismatch"
        | "webdav_parent_missing"
        | "webdav_invalid_name" => (false, true),
        "txn_recovery_blocked" | "txn_recovery_conflict" | "txn_journal_corrupt" => (false, true),
        "cancelled" => (true, false),
        _ => (false, false),
    }
}

impl Store {
    fn save(&self) -> Result<(), String> {
        save_state(&self.root, &self.state)
    }

    fn snapshot(&self) -> Value {
        snapshot_value(&self.state, &self.root)
    }

    fn ok(&self, env: RequestEnvelope) -> FeatureReply {
        let digest = self.state.plan.as_ref().map(|p| p.digest.clone());
        let mut reply = FeatureReply::ok(env, MODULE, self.snapshot());
        reply.digest = digest;
        reply
    }

    fn begin_job(&mut self, kind: &str, total: usize) -> Job {
        let now = now_secs();
        let job = Job {
            id: short_id("job"),
            kind: kind.to_string(),
            stage: "queued".into(),
            phase: FeaturePhase::Waiting,
            done: 0,
            total,
            started: now,
            updated: now,
            finished: None,
            cancellable: true,
            cancel_requested: false,
            error: None,
            result: None,
        };
        self.state.job = Some(job.clone());
        self.state.last_error = None;
        job
    }

    fn dispatch(&mut self, command: FeatureCommand) -> FeatureReply {
        let env = command.envelope.clone();
        if command.module != MODULE {
            return FeatureReply::error(
                env,
                MODULE,
                "wrong_module",
                "This command is not for the migration module.",
            );
        }
        if env.request_id.trim().is_empty() {
            return FeatureReply::error(
                env,
                MODULE,
                "request_id_required",
                &err_key("request_id_required"),
            );
        }
        if env.cancelled {
            return FeatureReply::error(
                env,
                MODULE,
                "request_cancelled",
                &err_key("request_cancelled"),
            );
        }
        let action = command.action.as_str();
        let payload = &command.payload;

        if action == "status" || action == "restore_points" {
            return self.ok(env);
        }
        if action == "cancel" {
            if let Some(job) = self.state.job.as_mut()
                && job.active()
                && job.cancellable
            {
                job.cancel_requested = true;
                CANCEL.store(true, Ordering::Release);
                self.state.revision += 1;
                let _ = self.save();
            }
            return self.ok(env);
        }
        if self.state.job.as_ref().is_some_and(Job::active) {
            return FeatureReply::error(env, MODULE, "busy", &err_key("busy"));
        }
        if env.base_revision != self.state.revision {
            let mut reply =
                FeatureReply::error(env, MODULE, "stale_revision", &err_key("stale_revision"));
            reply.data = json!({"revision": self.state.revision});
            return reply;
        }

        if matches!(
            action,
            "apply" | "undo" | "restore_point" | "webdav_restore"
        ) && (self.state.recovery_block.is_some() || self.root.join("journal.json").exists())
        {
            return FeatureReply::error(
                env,
                MODULE,
                "txn_recovery_blocked",
                &err_key("txn_recovery_blocked"),
            );
        }

        match action {
            "select" => {
                let Some(plan) = self.state.plan.as_mut() else {
                    return FeatureReply::error(env, MODULE, "no_plan", &err_key("no_plan"));
                };
                let selected = payload.get("selected").and_then(Value::as_bool);
                let Some(selected) = selected else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "select_payload_invalid",
                        &err_key("select_payload_invalid"),
                    );
                };
                let ids: Option<Vec<String>> =
                    payload.get("ids").and_then(Value::as_array).map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    });
                let scope = payload.get("scope").and_then(Value::as_str);
                match plan::set_selection(plan, ids.as_deref(), scope, selected) {
                    Ok(touched) => {
                        let digest = plan.digest.clone();
                        self.state.revision += 1;
                        if let Err(e) = self.save() {
                            return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                        }
                        let mut reply = self.ok(env);
                        reply.digest = Some(digest);
                        reply.data["touched"] = json!(touched);
                        reply
                    }
                    Err(code) => FeatureReply::error(env, MODULE, &code, &err_key(&code)),
                }
            }
            "resolve" => {
                let Some(item_id) = payload.get("item_id").and_then(Value::as_str) else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "resolve_payload_invalid",
                        &err_key("resolve_payload_invalid"),
                    );
                };
                let Some(value) = payload.get("value").and_then(Value::as_str) else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "resolve_payload_invalid",
                        &err_key("resolve_payload_invalid"),
                    );
                };
                let Some(plan) = self.state.plan.as_mut() else {
                    return FeatureReply::error(env, MODULE, "no_plan", &err_key("no_plan"));
                };
                match plan::resolve(plan, item_id, value) {
                    Ok(()) => {
                        self.state.revision += 1;
                        if let Err(e) = self.save() {
                            return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                        }
                        self.ok(env)
                    }
                    Err(code) => FeatureReply::error(env, MODULE, &code, &err_key(&code)),
                }
            }
            "clear_plan" => {
                self.state.plan = None;
                self.state.candidates.clear();
                self.state.source = None;
                self.state.prefs_candidate = None;
                self.state.dns_candidate = None;
                self.state.enhancements.clear();
                self.state.last_error = None;
                self.state.last_notice = Some("plan_cleared".into());
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "dismiss_error" => {
                self.state.last_error = None;
                self.state.last_notice = None;
                if let Some(job) = self.state.job.as_mut()
                    && !job.active()
                {
                    self.state.job = None;
                }
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "load" => {
                let Some(source) = payload
                    .get("source")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "invalid_payload",
                        &err_key("invalid_payload"),
                    );
                };
                if !Path::new(source).exists() {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "source_not_found",
                        &err_key("source_not_found"),
                    );
                }
                let target = payload
                    .get("target")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| self.state.target_path.clone())
                    .unwrap_or_else(|| self.root.join("target.json").to_string_lossy().to_string());
                let target_abs = absolute_path(&target);
                if let Err(code) = reject_source_overlap(source, &target_abs.to_string_lossy()) {
                    return FeatureReply::error(env, MODULE, &code, &err_key(&code));
                }
                if !target_abs.parent().map(|p| p.is_dir()).unwrap_or(false) {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "target_dir_missing",
                        &err_key("target_dir_missing"),
                    );
                }
                self.state.source_path = Some(absolute_path(source).to_string_lossy().to_string());
                self.state.target_path = Some(target_abs.to_string_lossy().to_string());
                self.state.plan = None;
                self.state.candidates.clear();
                self.state.source = None;
                self.state.prefs_candidate = None;
                self.state.dns_candidate = None;
                self.state.enhancements.clear();
                self.state.last_result = None;
                self.state.last_notice = None;
                self.begin_job("load", 3);
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                let work = Work::Load {
                    source: absolute_path(source).to_string_lossy().to_string(),
                    target: self.state.target_path.clone().unwrap_or_default(),
                };
                if let Err(e) = spawn_worker(work) {
                    if let Some(job) = self.state.job.as_mut() {
                        job.phase = FeaturePhase::Failed;
                        job.stage = "failed".into();
                        job.error = Some(ErrorView {
                            code: e.clone(),
                            message: err_key(&e),
                            retryable: true,
                            needs_user: false,
                            at: now_secs(),
                        });
                    }
                    let _ = self.save();
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "apply" => {
                let Some(digest) = payload.get("digest").and_then(Value::as_str) else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "invalid_payload",
                        &err_key("invalid_payload"),
                    );
                };
                if payload.get("confirm").and_then(Value::as_bool) != Some(true) {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "confirm_required",
                        &err_key("confirm_required"),
                    );
                }
                let Some(plan) = self.state.plan.as_ref() else {
                    return FeatureReply::error(env, MODULE, "no_plan", &err_key("no_plan"));
                };
                if plan.digest != digest {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "plan_changed",
                        &err_key("plan_changed"),
                    );
                }
                if !plan.ready {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "plan_not_ready",
                        &err_key("plan_not_ready"),
                    );
                }
                let digest = digest.to_string();
                self.begin_job("apply", 5);
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                if let Err(e) = spawn_worker(Work::Apply { digest }) {
                    if let Some(job) = self.state.job.as_mut() {
                        job.phase = FeaturePhase::Failed;
                        job.stage = "failed".into();
                        job.error = Some(ErrorView {
                            code: e.clone(),
                            message: err_key(&e),
                            retryable: true,
                            needs_user: false,
                            at: now_secs(),
                        });
                    }
                    let _ = self.save();
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "undo" => {
                let Some(last) = self.state.last_apply.clone() else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "nothing_to_undo",
                        &err_key("nothing_to_undo"),
                    );
                };
                let Some(target_path) = self.state.target_path.clone() else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "target_required",
                        &err_key("target_required"),
                    );
                };
                self.begin_job("undo", 4);
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                let work = Work::Undo { last, target_path };
                if let Err(e) = spawn_worker(work) {
                    if let Some(job) = self.state.job.as_mut() {
                        job.phase = FeaturePhase::Failed;
                        job.stage = "failed".into();
                        job.error = Some(ErrorView {
                            code: e.clone(),
                            message: err_key(&e),
                            retryable: true,
                            needs_user: false,
                            at: now_secs(),
                        });
                    }
                    let _ = self.save();
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "restore_point" => {
                let Some(id) = payload.get("id").and_then(Value::as_str) else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "invalid_payload",
                        &err_key("invalid_payload"),
                    );
                };
                let Some(target_path) = self.state.target_path.clone() else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "target_required",
                        &err_key("target_required"),
                    );
                };
                match txn::load_restore_point(&self.root, id) {
                    Ok((_, meta)) if meta.corrupt => {
                        return FeatureReply::error(
                            env,
                            MODULE,
                            "restore_point_corrupt",
                            &err_key("restore_point_corrupt"),
                        );
                    }
                    Ok(_) => {}
                    Err(code) => return FeatureReply::error(env, MODULE, &code, &err_key(&code)),
                }
                self.begin_job("restore_point", 4);
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                let work = Work::RestorePoint {
                    id: id.to_string(),
                    target_path,
                };
                if let Err(e) = spawn_worker(work) {
                    if let Some(job) = self.state.job.as_mut() {
                        job.phase = FeaturePhase::Failed;
                        job.stage = "failed".into();
                        job.error = Some(ErrorView {
                            code: e.clone(),
                            message: err_key(&e),
                            retryable: true,
                            needs_user: false,
                            at: now_secs(),
                        });
                    }
                    let _ = self.save();
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "export" => {
                let Some(output) = payload
                    .get("output")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "invalid_payload",
                        &err_key("invalid_payload"),
                    );
                };
                let output_abs = absolute_path(output);
                if let Some(target) = &self.state.target_path
                    && absolute_path(target) == output_abs
                {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "export_same_as_target",
                        &err_key("export_same_as_target"),
                    );
                }
                if let Some(source) = &self.state.source_path
                    && let Err(_code) = reject_source_overlap(source, &output_abs.to_string_lossy())
                {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "export_in_source",
                        &err_key("export_in_source"),
                    );
                }
                let links = payload
                    .get("links")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.begin_job("export", 2);
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                let work = Work::Export {
                    output: output_abs.to_string_lossy().to_string(),
                    links,
                };
                if let Err(e) = spawn_worker(work) {
                    if let Some(job) = self.state.job.as_mut() {
                        job.phase = FeaturePhase::Failed;
                        job.stage = "failed".into();
                        job.error = Some(ErrorView {
                            code: e.clone(),
                            message: err_key(&e),
                            retryable: true,
                            needs_user: false,
                            at: now_secs(),
                        });
                    }
                    let _ = self.save();
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "webdav_config" => {
                let Some(endpoint) = payload.get("endpoint").and_then(Value::as_str) else {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "invalid_payload",
                        &err_key("invalid_payload"),
                    );
                };
                if let Err(code) = webdav::validate_endpoint(endpoint) {
                    return FeatureReply::error(env, MODULE, &code, &err_key(&code));
                }
                let username = payload
                    .get("username")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if username.chars().any(|c| c.is_control()) {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "webdav_invalid_credentials",
                        &err_key("webdav_invalid_credentials"),
                    );
                }
                let remote = payload
                    .get("remote")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let remote = match webdav::normalize_remote(&remote) {
                    Ok(r) => r,
                    Err(code) => return FeatureReply::error(env, MODULE, &code, &err_key(&code)),
                };
                let keep = payload
                    .get("keep")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .clamp(1, MAX_WEBDAV_KEEP as u64) as u32;
                let mut password = self.state.webdav.as_ref().and_then(|w| w.password.clone());
                if let Some(pw) = payload.get("password").and_then(Value::as_str)
                    && !pw.is_empty()
                {
                    if pw.chars().any(|c| c.is_control()) {
                        return FeatureReply::error(
                            env,
                            MODULE,
                            "webdav_invalid_credentials",
                            &err_key("webdav_invalid_credentials"),
                        );
                    }
                    let key_path = self.root.join("webdav.key");
                    match crypto::protect(pw.as_bytes(), &key_path) {
                        Ok(sealed) => password = Some(sealed),
                        Err(()) => {
                            return FeatureReply::error(
                                env,
                                MODULE,
                                "secret_store_failed",
                                &err_key("secret_store_failed"),
                            );
                        }
                    }
                }
                if payload.get("clear_password").and_then(Value::as_bool) == Some(true) {
                    password = None;
                }
                self.state.webdav = Some(WebDavConfig {
                    endpoint: endpoint.trim().to_string(),
                    username,
                    password,
                    remote,
                    keep,
                });
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            "webdav_test" | "webdav_backup" | "webdav_list" | "webdav_restore"
            | "webdav_cleanup" => {
                let cfg = self.state.webdav.clone();
                if cfg.as_ref().map(|c| c.password.is_none()).unwrap_or(true) {
                    return FeatureReply::error(
                        env,
                        MODULE,
                        "webdav_not_configured",
                        &err_key("webdav_not_configured"),
                    );
                }
                let op = match action {
                    "webdav_test" => WebdavOp::Test,
                    "webdav_backup" => WebdavOp::Backup {
                        links: payload
                            .get("links")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    },
                    "webdav_list" => WebdavOp::List,
                    "webdav_restore" => {
                        let Some(name) = payload.get("name").and_then(Value::as_str) else {
                            return FeatureReply::error(
                                env,
                                MODULE,
                                "invalid_payload",
                                &err_key("invalid_payload"),
                            );
                        };
                        if webdav::parse_backup_name(name).is_none() {
                            return FeatureReply::error(
                                env,
                                MODULE,
                                "webdav_invalid_name",
                                &err_key("webdav_invalid_name"),
                            );
                        }
                        WebdavOp::Restore {
                            name: name.to_string(),
                        }
                    }
                    _ => {
                        if payload.get("confirm").and_then(Value::as_bool) != Some(true) {
                            return FeatureReply::error(
                                env,
                                MODULE,
                                "confirm_required",
                                &err_key("confirm_required"),
                            );
                        }
                        WebdavOp::Cleanup
                    }
                };
                let total = if action == "webdav_backup" { 5 } else { 3 };
                self.begin_job(action, total);
                self.state.revision += 1;
                if let Err(e) = self.save() {
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                let work = Work::Webdav { op };
                if let Err(e) = spawn_worker(work) {
                    if let Some(job) = self.state.job.as_mut() {
                        job.phase = FeaturePhase::Failed;
                        job.stage = "failed".into();
                        job.error = Some(ErrorView {
                            code: e.clone(),
                            message: err_key(&e),
                            retryable: true,
                            needs_user: false,
                            at: now_secs(),
                        });
                    }
                    let _ = self.save();
                    return FeatureReply::error(env, MODULE, &e, &err_key(&e));
                }
                self.ok(env)
            }
            _ => FeatureReply::error(env, MODULE, "unknown_action", &err_key("unknown_action")),
        }
    }
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_mut() {
        Some(store) => store.dispatch(command),
        None => {
            let env = command.envelope.clone();
            FeatureReply::error(env, MODULE, "not_initialized", &err_key("not_initialized"))
        }
    }
}

// ---------------------------------------------------------------------------
// Background work

enum WebdavOp {
    Test,
    Backup { links: bool },
    List,
    Restore { name: String },
    Cleanup,
}

enum Work {
    Load {
        source: String,
        target: String,
    },
    Apply {
        digest: String,
    },
    Undo {
        last: LastApply,
        target_path: String,
    },
    RestorePoint {
        id: String,
        target_path: String,
    },
    Export {
        output: String,
        links: bool,
    },
    Webdav {
        op: WebdavOp,
    },
}

fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    g.as_mut().map(f)
}

fn spawn_worker(work: Work) -> Result<(), String> {
    std::thread::Builder::new()
        .name("migration-worker".into())
        .spawn(move || worker_entry(work))
        .map(|_| ())
        .map_err(|_| "worker_spawn_failed".to_string())
}

#[cfg(test)]
pub(crate) static FAIL_COMPLETE_SAVE: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
pub(crate) static INJECT_CANCEL_AFTER_COMMIT: AtomicBool = AtomicBool::new(false);

// Once the target has been replaced the transaction is decided. Progress/state writes may still
// fail (and are reported), but cancellation must never turn a committed target into a cancelled job.
fn checkpoint_committed(
    stage: &str,
    phase: FeaturePhase,
    done: usize,
    total: usize,
) -> Result<(), String> {
    with_store(|s| {
        if let Some(job) = s.state.job.as_mut() {
            job.stage = stage.to_string();
            job.phase = phase;
            job.done = done;
            job.total = total;
            job.updated = now_secs();
            job.cancellable = false;
            job.cancel_requested = false;
        }
        CANCEL.store(false, Ordering::Release);
        s.state.revision += 1;
        s.save().map_err(|_| "state_write_failed".to_string())
    })
    .unwrap_or_else(|| Err("not_initialized".into()))
}

#[cfg(test)]
fn maybe_inject_cancel_after_commit() {
    if INJECT_CANCEL_AFTER_COMMIT.swap(false, Ordering::SeqCst) {
        CANCEL.store(true, Ordering::Release);
        let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = g.as_mut()
            && let Some(job) = s.state.job.as_mut()
        {
            job.cancel_requested = true;
        }
    }
}
#[cfg(not(test))]
fn maybe_inject_cancel_after_commit() {}

fn checkpoint(stage: &str, phase: FeaturePhase, done: usize, total: usize) -> Result<(), String> {
    if CANCEL.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }
    with_store(|s| {
        if let Some(job) = s.state.job.as_mut() {
            if job.cancel_requested {
                CANCEL.store(true, Ordering::Release);
                return Err("cancelled".into());
            }
            job.stage = stage.to_string();
            job.phase = phase;
            job.done = done;
            job.total = total;
            job.updated = now_secs();
        }
        s.state.revision += 1;
        s.save().map_err(|_| "state_write_failed".to_string())
    })
    .unwrap_or_else(|| Err("not_initialized".into()))
}

fn record_state_write_failure(s: &mut Store) -> Result<(), String> {
    let now = now_secs();
    let ev = ErrorView {
        code: "state_write_failed".into(),
        message: err_key("state_write_failed"),
        retryable: true,
        needs_user: false,
        at: now,
    };
    s.state.last_error = Some(ev.clone());
    if let Some(job) = s.state.job.as_mut() {
        job.phase = FeaturePhase::Failed;
        job.stage = "failed".into();
        job.finished = Some(now);
        job.cancellable = false;
        job.error = Some(ev);
    }
    Err("state_write_failed".into())
}

/// Saving is part of completing a job. If the write fails, keep the result in memory, expose a
/// state_write_failed error to the UI and return it so the worker can record the failed phase.
fn complete_job(result: Value) -> Result<(), String> {
    #[cfg(test)]
    let injected = FAIL_COMPLETE_SAVE.swap(false, Ordering::SeqCst);
    #[cfg(not(test))]
    let injected = false;
    with_store(|s| {
        let now = now_secs();
        if let Some(job) = s.state.job.as_mut() {
            job.phase = FeaturePhase::Done;
            job.stage = "done".into();
            job.finished = Some(now);
            job.cancellable = false;
            job.cancel_requested = false;
            job.error = None;
            job.result = Some(result.clone());
            job.done = job.total;
        }
        s.state.last_error = None;
        s.state.last_result = Some(result);
        s.state.revision += 1;
        let saved = if injected {
            Err("state_write_failed".to_string())
        } else {
            s.save()
        };
        CANCEL.store(false, Ordering::Release);
        if saved.is_err() {
            return record_state_write_failure(s);
        }
        Ok(())
    })
    .unwrap_or_else(|| Err("not_initialized".into()))
}

fn fail_job(code: &str) -> Result<(), String> {
    if code == "cancelled" {
        return with_store(|s| {
            let now = now_secs();
            if let Some(job) = s.state.job.as_mut() {
                job.phase = FeaturePhase::Cancelled;
                job.stage = "cancelled".into();
                job.finished = Some(now);
                job.cancellable = false;
                job.cancel_requested = false;
            }
            s.state.last_notice = Some("cancelled".into());
            s.state.revision += 1;
            let saved = s.save();
            CANCEL.store(false, Ordering::Release);
            if saved.is_err() {
                return record_state_write_failure(s);
            }
            Ok(())
        })
        .unwrap_or_else(|| Err("not_initialized".into()));
    }
    let (retryable, needs_user) = error_flags(code);
    let ev = ErrorView {
        code: code.to_string(),
        message: err_key(code),
        retryable,
        needs_user,
        at: now_secs(),
    };
    with_store(|s| {
        let now = now_secs();
        if let Some(job) = s.state.job.as_mut() {
            job.phase = FeaturePhase::Failed;
            job.stage = "failed".into();
            job.finished = Some(now);
            job.cancellable = false;
            job.error = Some(ev.clone());
        }
        s.state.last_error = Some(ev);
        s.state.revision += 1;
        let saved = s.save();
        CANCEL.store(false, Ordering::Release);
        if saved.is_err() {
            return record_state_write_failure(s);
        }
        Ok(())
    })
    .unwrap_or_else(|| Err("not_initialized".into()))
}

fn worker_entry(work: Work) {
    let result = match work {
        Work::Load { source, target } => run_load(source, target),
        Work::Apply { digest } => run_apply(digest),
        Work::Undo { last, target_path } => run_undo(last, target_path),
        Work::RestorePoint { id, target_path } => run_restore_point(id, target_path),
        Work::Export { output, links } => run_export(output, links),
        Work::Webdav { op } => run_webdav(op),
    };
    match result {
        Ok(value) => {
            if let Err(code) = complete_job(value) {
                // complete_job already recorded state_write_failed in memory; this retry records
                // the failed job phase and persists it when the storage is writable again.
                if fail_job(&code).is_err() { /* in-memory state still exposes state_write_failed */
                }
            }
        }
        Err(code) => {
            if fail_job(&code).is_err() { /* in-memory state still exposes state_write_failed */ }
        }
    }
}

fn target_name_of(target: &Path) -> String {
    target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "target.json".into())
}

fn run_load(source: String, target: String) -> Result<Value, String> {
    checkpoint("reading", FeaturePhase::Parse, 0, 3)?;
    let loaded = source::load(Path::new(&source))?;
    checkpoint("validate", FeaturePhase::Validate, 1, 3)?;
    let target_loaded = plan::load_target(Path::new(&target))?;
    let target_name = target_name_of(Path::new(&target));
    if CANCEL.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }
    let digest = with_store(|s| -> Result<String, String> {
        let now = now_secs();
        let plan = plan::build(&loaded, &target_loaded, &s.state.dedupe, now, &target_name);
        let digest = plan.digest.clone();
        let summary = json!({
            "kind": "load", "items": plan.items.len(), "warnings": plan.warnings,
            "format": loaded.head.format, "source_fingerprint": loaded.head.fingerprint,
            "ready": plan.ready, "digest": digest,
        });
        s.state.source = Some(loaded.head.clone());
        s.state.candidates = loaded.candidates.clone();
        s.state.prefs_candidate = loaded.prefs.clone();
        s.state.dns_candidate = loaded.dns.clone();
        s.state.enhancements = loaded.enhancements.clone();
        s.state.plan = Some(plan);
        s.state.last_error = None;
        s.state.last_result = Some(summary);
        s.state.revision += 1;
        s.state.last_notice = Some("plan_ready".into());
        s.save()?;
        Ok(digest)
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    Ok(json!({"kind": "load", "plan_digest": digest}))
}

fn mark_plan_stale() {
    let _ = with_store(|s| {
        if let Some(p) = s.state.plan.as_mut() {
            p.stale = true;
            p.ready = false;
        }
        s.state.revision += 1;
        let _ = s.save();
    });
}

type ApplyContext = (Plan, String, String, Vec<DedupeEntry>, PathBuf, u64);

fn run_apply(expected_digest: String) -> Result<Value, String> {
    checkpoint("validate", FeaturePhase::Validate, 0, 5)?;
    let (plan, source_path, target_path, dedupe, root, before_state_rev) =
        with_store(|s| -> Result<ApplyContext, String> {
            let plan = s.state.plan.clone().ok_or("no_plan")?;
            if plan.digest != expected_digest {
                return Err("plan_changed".into());
            }
            if !plan.ready {
                return Err("plan_not_ready".into());
            }
            let source_path = s.state.source_path.clone().ok_or("no_plan")?;
            let target_path = s.state.target_path.clone().ok_or("target_required")?;
            Ok((
                plan,
                source_path,
                target_path,
                s.state.dedupe.clone(),
                s.root.clone(),
                s.state.revision,
            ))
        })
        .unwrap_or_else(|| Err("not_initialized".into()))?;

    let loaded = match source::load(Path::new(&source_path)) {
        Ok(l) => l,
        Err(code) => {
            mark_plan_stale();
            return Err(code);
        }
    };
    if loaded.head.fingerprint != plan.source_fp {
        mark_plan_stale();
        return Err("source_changed".into());
    }
    let target = plan::load_target(Path::new(&target_path))?;
    if target.hash != plan.target_hash {
        mark_plan_stale();
        return Err("target_changed".into());
    }
    if CANCEL.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }
    if plan.items.iter().all(|i| !i.selected) {
        return Err("plan_not_ready".into());
    }
    let now = now_secs();
    let outcome = plan::apply_doc(&plan, &target.doc, &loaded, &dedupe, now)?;
    checkpoint("backup", FeaturePhase::Apply, 1, 5)?;
    let restore = txn::save_restore_point(&root, &target.doc, "pre_apply", now)?;
    checkpoint("stage", FeaturePhase::Apply, 2, 5)?;
    if CANCEL.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }

    let after_hash = plan::doc_hash(&outcome.doc);
    let result = json!({
        "kind": "apply", "imported": outcome.imported, "before_revision": target.doc.revision,
        "after_revision": outcome.doc.revision, "before_hash": plan.target_hash, "after_hash": after_hash,
        "restore_point": restore.id, "active_set": outcome.active_set,
    });
    let next_state: State = with_store(|s| -> Result<State, String> {
        let mut next = s.state.clone();
        next.plan = None;
        next.candidates.clear();
        next.source = None;
        next.prefs_candidate = None;
        next.dns_candidate = None;
        next.enhancements.clear();
        next.dedupe = outcome.dedupe.clone();
        next.last_apply = Some(LastApply {
            at: now,
            before_hash: plan.target_hash.clone(),
            after_hash: after_hash.clone(),
            before_revision: target.doc.revision,
            after_revision: outcome.doc.revision,
            restore_point: restore.id.clone(),
            imported: outcome.imported,
        });
        next.history.push(HistoryEntry {
            at: now,
            kind: "apply".into(),
            imported: outcome.imported,
            before_revision: target.doc.revision,
            after_revision: outcome.doc.revision,
        });
        next.last_result = Some(result.clone());
        next.last_error = None;
        next.last_notice = Some("apply_done".into());
        next.revision = s.state.revision.max(before_state_rev) + 1;
        // Keep the job active until worker_entry completes it after the target is committed.
        Ok(next)
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    let after_value =
        serde_json::to_value(&next_state).map_err(|_| "state_write_failed".to_string())?;

    checkpoint("replace", FeaturePhase::Apply, 3, 5)?;
    let commit_result = with_store(|s| -> Result<(), String> {
        let current = plan::load_target(Path::new(&target_path))?;
        if current.hash != plan.target_hash {
            return Err("target_changed".to_string());
        }
        txn::commit(
            &s.root,
            Path::new(&target_path),
            &plan.target_hash,
            &outcome.doc,
            &after_value,
            #[cfg(test)]
            txn::CommitFault::None,
            now,
        )
    })
    .unwrap_or_else(|| Err("not_initialized".into()));
    commit_result?;
    maybe_inject_cancel_after_commit();

    checkpoint_committed("verify", FeaturePhase::Apply, 4, 5)?;
    with_store(|s| -> Result<(), String> {
        let check = plan::load_target(Path::new(&target_path))?;
        if check.hash != after_hash {
            return Err("txn_verify_failed".into());
        }
        let mut ns = next_state.clone();
        ns.revision = s.state.revision.max(next_state.revision) + 1;
        s.state = ns;
        s.save()?;
        txn::finish(&s.root);
        // Read-back verification of the persisted feature state.
        let reread = load_state(&s.root).map_err(|_| "state_write_failed".to_string())?;
        s.state = reread;
        Ok(())
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    Ok(result)
}

fn fresh_after_state(s: &State, _now: u64) -> State {
    let mut next = s.clone();
    next.plan = None;
    next.candidates.clear();
    next.source = None;
    next.prefs_candidate = None;
    next.dns_candidate = None;
    next.enhancements.clear();
    next.last_apply = None;
    next.last_error = None;
    next.revision += 1;
    next.dedupe.clear();
    next
}

fn run_undo(last: LastApply, target_path: String) -> Result<Value, String> {
    checkpoint("validate", FeaturePhase::Validate, 0, 4)?;
    let (root, target) = with_store(|s| -> Result<(PathBuf, plan::LoadedTarget), String> {
        Ok((s.root.clone(), plan::load_target(Path::new(&target_path))?))
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    if target.hash != last.after_hash {
        return Err("undo_conflict".into());
    }
    let (doc, meta) = txn::load_restore_point(&root, &last.restore_point).map_err(|e| {
        if e == "restore_point_corrupt" {
            "restore_point_corrupt".to_string()
        } else {
            e.to_string()
        }
    })?;
    if plan::doc_hash(&doc) != last.before_hash {
        return Err("restore_point_corrupt".into());
    }
    let now = now_secs();
    let pre = txn::save_restore_point(&root, &target.doc, "pre_undo", now)?;
    checkpoint("stage", FeaturePhase::Apply, 1, 4)?;
    if CANCEL.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }
    let result = json!({"kind": "undo", "restored_hash": last.before_hash, "undone_hash": last.after_hash, "restore_point": meta.id, "pre_undo_restore_point": pre.id});
    let next_state = with_store(|s| -> Result<State, String> {
        let mut next = fresh_after_state(&s.state, now);
        next.history.push(HistoryEntry {
            at: now,
            kind: "undo".into(),
            imported: 0,
            before_revision: last.after_revision,
            after_revision: doc.revision,
        });
        next.last_result = Some(result.clone());
        next.last_notice = Some("undo_done".into());
        Ok(next)
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    let after_value =
        serde_json::to_value(&next_state).map_err(|_| "state_write_failed".to_string())?;
    checkpoint("replace", FeaturePhase::Apply, 2, 4)?;
    let r = with_store(|s| {
        txn::commit(
            &s.root,
            Path::new(&target_path),
            &last.after_hash,
            &doc,
            &after_value,
            #[cfg(test)]
            txn::CommitFault::None,
            now,
        )
    })
    .unwrap_or_else(|| Err("not_initialized".into()));
    r?;
    maybe_inject_cancel_after_commit();
    checkpoint_committed("verify", FeaturePhase::Apply, 3, 4)?;
    with_store(|s| -> Result<(), String> {
        if plan::load_target(Path::new(&target_path))?.hash != last.before_hash {
            return Err("txn_verify_failed".into());
        }
        let mut ns = next_state.clone();
        ns.revision = s.state.revision.max(next_state.revision) + 1;
        s.state = ns;
        s.save()?;
        txn::finish(&s.root);
        Ok(())
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    Ok(result)
}

fn run_restore_point(id: String, target_path: String) -> Result<Value, String> {
    checkpoint("validate", FeaturePhase::Validate, 0, 4)?;
    let (root, current) = with_store(|s| -> Result<(PathBuf, plan::LoadedTarget), String> {
        Ok((s.root.clone(), plan::load_target(Path::new(&target_path))?))
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    let (doc, _meta) = txn::load_restore_point(&root, &id)?;
    let target_hash = plan::doc_hash(&doc);
    if current.hash == target_hash {
        return Err("restore_point_is_current".into());
    }
    let now = now_secs();
    let pre = txn::save_restore_point(&root, &current.doc, "pre_restore", now)?;
    checkpoint("stage", FeaturePhase::Apply, 1, 4)?;
    if CANCEL.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }
    let result = json!({"kind": "restore_point", "restore_point": id, "restored_hash": target_hash,
        "before_hash": current.hash, "pre_restore_point": pre.id, "profiles": doc.profiles.len()});
    let next_state = with_store(|s| -> Result<State, String> {
        let mut next = fresh_after_state(&s.state, now);
        next.history.push(HistoryEntry {
            at: now,
            kind: "restore_point".into(),
            imported: doc.profiles.len(),
            before_revision: current.doc.revision,
            after_revision: doc.revision,
        });
        next.last_result = Some(result.clone());
        next.last_notice = Some("restore_point_done".into());
        // Keep the job active until worker_entry completes it after the target is committed.
        Ok(next)
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    let after_value =
        serde_json::to_value(&next_state).map_err(|_| "state_write_failed".to_string())?;
    checkpoint("replace", FeaturePhase::Apply, 2, 4)?;
    let r = with_store(|s| {
        txn::commit(
            &s.root,
            Path::new(&target_path),
            &current.hash,
            &doc,
            &after_value,
            #[cfg(test)]
            txn::CommitFault::None,
            now,
        )
    })
    .unwrap_or_else(|| Err("not_initialized".into()));
    r?;
    maybe_inject_cancel_after_commit();
    checkpoint_committed("verify", FeaturePhase::Apply, 3, 4)?;
    with_store(|s| -> Result<(), String> {
        if plan::load_target(Path::new(&target_path))?.hash != target_hash {
            return Err("txn_verify_failed".into());
        }
        let mut ns = next_state.clone();
        ns.revision = s.state.revision.max(next_state.revision) + 1;
        s.state = ns;
        s.save()?;
        txn::finish(&s.root);
        Ok(())
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    Ok(result)
}

fn run_export(output: String, links: bool) -> Result<Value, String> {
    checkpoint("build", FeaturePhase::Enhance, 0, 2)?;
    let (target_path, target, now) =
        with_store(|s| -> Result<(String, plan::LoadedTarget, u64), String> {
            let t = s.state.target_path.clone().ok_or("target_required")?;
            Ok((t.clone(), plan::load_target(Path::new(&t))?, now_secs()))
        })
        .unwrap_or_else(|| Err("not_initialized".into()))?;
    let _ = target_path;
    let bundle = plan::export_bundle(&target.doc, links, now);
    let bytes = serde_json::to_vec_pretty(&bundle).map_err(|_| "export_failed".to_string())?;
    let sha = sha256_hex(&bytes);
    let profiles = bundle
        .get("profiles")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    checkpoint("write", FeaturePhase::Apply, 1, 2)?;
    if CANCEL.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }
    let out = Path::new(&output);
    if out.is_dir() {
        return Err("export_output_is_dir".into());
    }
    model::atomic_write(out, &bytes).map_err(|_| "export_write_failed".to_string())?;
    let result = json!({"kind": "export", "output_name": file_name_of(&output), "bytes": bytes.len(), "profiles": profiles, "sha256": sha, "links": links, "created": now});
    with_store(|s| {
        s.state.last_result = Some(result.clone());
        s.state.last_error = None;
        s.state.last_notice = Some("export_done".into());
        s.state.revision += 1;
        let _ = s.save();
    });
    Ok(result)
}

fn run_webdav(op: WebdavOp) -> Result<Value, String> {
    checkpoint("connect", FeaturePhase::Fetch, 0, 3)?;
    let (cfg, root) = with_store(|s| -> Result<(WebDavConfig, PathBuf), String> {
        Ok((
            s.state.webdav.clone().ok_or("webdav_not_configured")?,
            s.root.clone(),
        ))
    })
    .unwrap_or_else(|| Err("not_initialized".into()))?;
    let client = webdav::Client::from_config(&cfg, &root.join("webdav.key"))?;
    match op {
        WebdavOp::Test => {
            let info = client.test()?;
            let now = now_secs();
            let result =
                json!({"kind": "webdav_test", "ok": true, "status": info["status"], "at": now});
            with_store(|s| {
                s.state.webdav_last = Some(result.clone());
                s.state.last_notice = Some("webdav_test_done".into());
                s.state.revision += 1;
                let _ = s.save();
            });
            Ok(result)
        }
        WebdavOp::List => {
            let versions = client.list()?;
            checkpoint("list", FeaturePhase::Fetch, 1, 3)?;
            let result = json!({"kind": "webdav_list", "count": versions.len(), "at": now_secs()});
            with_store(|s| {
                s.state.webdav_versions = versions;
                s.state.webdav_last = Some(result.clone());
                s.state.last_notice = Some("webdav_list_done".into());
                s.state.revision += 1;
                let _ = s.save();
            });
            Ok(result)
        }
        WebdavOp::Backup { links } => {
            let target_path = with_store(|s| {
                s.state
                    .target_path
                    .clone()
                    .ok_or("target_required".to_string())
            })
            .unwrap_or_else(|| Err("not_initialized".into()))?;
            let target = plan::load_target(Path::new(&target_path))?;
            let now = now_secs();
            let bundle = plan::export_bundle(&target.doc, links, now);
            let bytes =
                serde_json::to_vec_pretty(&bundle).map_err(|_| "export_failed".to_string())?;
            let sha = sha256_hex(&bytes);
            if bytes.len() as u64 > MAX_BUNDLE_BYTES {
                return Err("bundle_too_large".into());
            }
            checkpoint("snapshot", FeaturePhase::Enhance, 1, 5)?;
            let name = format!("clash-lite-{now}-{}.json", &sha[..16]);
            checkpoint("upload", FeaturePhase::Apply, 2, 5)?;
            client.upload(&name, &bytes)?;
            checkpoint("list", FeaturePhase::Apply, 3, 5)?;
            let mut versions = client.list().unwrap_or_else(|_| {
                vec![WebDavVersion {
                    name: name.clone(),
                    sha256: sha[..16].to_string(),
                    bytes: bytes.len() as u64,
                    at: now,
                }]
            });
            if !versions.iter().any(|v| v.name == name) {
                versions.push(WebDavVersion {
                    name: name.clone(),
                    sha256: sha[..16].to_string(),
                    bytes: bytes.len() as u64,
                    at: now,
                });
                versions.sort_unstable_by(|a, b| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
            }
            checkpoint("prune", FeaturePhase::Apply, 4, 5)?;
            let keep = cfg.keep.clamp(1, MAX_WEBDAV_KEEP) as usize;
            let mut pruned = 0usize;
            let mut prune_failed = 0usize;
            if versions.len() > keep {
                let mut idx = keep;
                while idx < versions.len() {
                    let vname = versions[idx].name.clone();
                    if vname == name {
                        idx += 1;
                        continue;
                    }
                    match client.delete(&vname) {
                        Ok(()) => {
                            pruned += 1;
                            versions.remove(idx);
                        }
                        Err(_) => {
                            prune_failed += 1;
                            idx += 1;
                        }
                    }
                }
            }
            let result = json!({"kind": "webdav_backup", "name": name, "sha256": sha, "bytes": bytes.len(), "profiles": target.doc.profiles.len(), "pruned": pruned, "prune_failed": prune_failed, "at": now});
            with_store(|s| {
                s.state.webdav_versions = versions;
                s.state.webdav_last = Some(result.clone());
                s.state.last_notice = Some("webdav_backup_done".into());
                s.state.revision += 1;
                let _ = s.save();
            });
            Ok(result)
        }
        WebdavOp::Cleanup => {
            let versions = client.list()?;
            checkpoint("cleanup", FeaturePhase::Apply, 1, 3)?;
            let keep = cfg.keep.clamp(1, MAX_WEBDAV_KEEP) as usize;
            let mut removed = 0usize;
            let mut kept: Vec<WebDavVersion> = Vec::new();
            for (i, v) in versions.into_iter().enumerate() {
                if i < keep {
                    kept.push(v);
                } else if client.delete(&v.name).is_ok() {
                    removed += 1;
                } else {
                    kept.push(v);
                }
            }
            let result = json!({"kind": "webdav_cleanup", "removed": removed, "remaining": kept.len(), "at": now_secs()});
            with_store(|s| {
                s.state.webdav_versions = kept;
                s.state.webdav_last = Some(result.clone());
                s.state.last_notice = Some("webdav_cleanup_done".into());
                s.state.revision += 1;
                let _ = s.save();
            });
            Ok(result)
        }
        WebdavOp::Restore { name } => {
            let bytes = client.download(&name)?;
            checkpoint("validate", FeaturePhase::Validate, 1, 3)?;
            let doc = parse_bundle_doc(&bytes, now_secs())?;
            let target_hash = plan::doc_hash(&doc);
            let target_path = with_store(|s| {
                s.state
                    .target_path
                    .clone()
                    .ok_or("target_required".to_string())
            })
            .unwrap_or_else(|| Err("not_initialized".into()))?;
            let current = plan::load_target(Path::new(&target_path))?;
            let now = now_secs();
            let pre = txn::save_restore_point(&root, &current.doc, "pre_webdav_restore", now)?;
            checkpoint("stage", FeaturePhase::Apply, 2, 3)?;
            if CANCEL.load(Ordering::Acquire) {
                return Err("cancelled".into());
            }
            let result = json!({"kind": "webdav_restore", "name": name, "sha256": sha256_hex(&bytes), "restored_hash": target_hash, "before_hash": current.hash, "pre_restore_point": pre.id, "profiles": doc.profiles.len(), "at": now});
            let next_state = with_store(|s| -> Result<State, String> {
                let mut next = fresh_after_state(&s.state, now);
                next.history.push(HistoryEntry {
                    at: now,
                    kind: "webdav_restore".into(),
                    imported: doc.profiles.len(),
                    before_revision: current.doc.revision,
                    after_revision: doc.revision,
                });
                next.last_result = Some(result.clone());
                next.last_notice = Some("webdav_restore_done".into());
                // Keep the job active until worker_entry completes it after the target is committed.
                Ok(next)
            })
            .unwrap_or_else(|| Err("not_initialized".into()))?;
            let after_value =
                serde_json::to_value(&next_state).map_err(|_| "state_write_failed".to_string())?;
            with_store(|s| {
                txn::commit(
                    &s.root,
                    Path::new(&target_path),
                    &current.hash,
                    &doc,
                    &after_value,
                    #[cfg(test)]
                    txn::CommitFault::None,
                    now,
                )
            })
            .unwrap_or_else(|| Err("not_initialized".into()))?;
            maybe_inject_cancel_after_commit();
            checkpoint_committed("verify", FeaturePhase::Apply, 2, 3)?;
            with_store(|s| -> Result<(), String> {
                if plan::load_target(Path::new(&target_path))?.hash != target_hash {
                    return Err("txn_verify_failed".into());
                }
                let mut ns = next_state.clone();
                ns.revision = s.state.revision.max(next_state.revision) + 1;
                s.state = ns;
                s.save()?;
                txn::finish(&s.root);
                Ok(())
            })
            .unwrap_or_else(|| Err("not_initialized".into()))?;
            Ok(result)
        }
    }
}

/// Parse and sanitize a Lite backup bundle for an explicit restore. This never touches the target.
fn parse_bundle_doc(bytes: &[u8], now: u64) -> Result<plan::TargetDoc, String> {
    if bytes.len() as u64 > MAX_BUNDLE_BYTES {
        return Err("bundle_too_large".into());
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| "bundle_invalid".to_string())?;
    if v.get("format").and_then(Value::as_str) != Some(BUNDLE_FORMAT) {
        return Err("bundle_invalid".into());
    }
    let version = v
        .get("version")
        .and_then(Value::as_u64)
        .ok_or("bundle_invalid")?;
    if version > BUNDLE_VERSION as u64 {
        return Err("bundle_newer_version".into());
    }
    if version == 0 {
        return Err("bundle_invalid".into());
    }
    let arr = v
        .get("profiles")
        .and_then(Value::as_array)
        .ok_or("bundle_invalid")?;
    if arr.len() > MAX_TARGET_PROFILES {
        return Err("too_many_profiles".into());
    }
    let mut profiles: Vec<Value> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for p in arr {
        let name = p
            .get("name")
            .and_then(Value::as_str)
            .and_then(sanitize_name)
            .filter(|n| !n.is_empty())
            .ok_or("bundle_invalid")?;
        if names.contains(&name) {
            return Err("bundle_duplicate_name".into());
        }
        names.push(name.clone());
        let config = p
            .get("config")
            .and_then(Value::as_str)
            .ok_or("bundle_invalid")?;
        if config.len() > MAX_CONFIG_BYTES || model::parse_config(config).is_none() {
            return Err("bundle_invalid".into());
        }
        let active = p.get("active").and_then(Value::as_bool).unwrap_or(false);
        let interval = p
            .get("interval")
            .and_then(Value::as_u64)
            .filter(|n| *n >= MIN_INTERVAL as u64 && *n <= MAX_INTERVAL as u64)
            .map(|n| n as u32);
        let mut out =
            json!({"name": name, "config": config, "active": active, "routes": {}, "choices": {}});
        if let Some(l) = p
            .get("link")
            .and_then(Value::as_str)
            .filter(|l| !l.trim().is_empty())
        {
            out["link"] = json!(l);
        }
        if let Some(i) = interval {
            out["interval"] = json!(i);
        }
        profiles.push(out);
    }
    if profiles
        .iter()
        .filter(|p| p["active"] == json!(true))
        .count()
        > 1
    {
        return Err("multiple_active".into());
    }
    let prefs_value = v.get("prefs").cloned().unwrap_or_else(|| json!({}));
    let prefs_map = plan::filter_prefs(&prefs_value);
    let prefs: crate::preferences::Preferences =
        crate::features::common::from_json_value(&Value::Object(prefs_map))
            .map_err(|_| "prefs_invalid".to_string())?;
    let prefs_value = serde_json::to_value(prefs).map_err(|_| "prefs_invalid".to_string())?;
    let dns: crate::dns::Settings = match v.get("dns") {
        Some(d) => {
            crate::features::common::from_json_value(d).map_err(|_| "dns_invalid".to_string())?
        }
        None => crate::dns::Settings::default(),
    };
    dns.validate().map_err(|_| "dns_invalid".to_string())?;
    let dns_value = serde_json::to_value(dns).map_err(|_| "dns_invalid".to_string())?;
    let _ = now;
    Ok(plan::TargetDoc {
        revision: 0,
        preferences: prefs_value,
        dns: dns_value,
        profiles,
        extra: Default::default(),
    })
}

#[cfg(test)]
mod tests;
