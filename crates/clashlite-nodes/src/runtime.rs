//! Persistent backend runtime for the nodes feature. All mutations validate
//! against a cloned state, persist atomically, and only then publish the new
//! state. Snapshots are sanitized views; credentials never enter them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::compose;
use super::diag::{dx, error};
use super::group;
use super::localnode;
use super::model::*;
use clashlite_common::{Diagnostic, FeatureCommand, FeatureReply, RequestEnvelope, Severity};

pub mod panel;

const STORE_FILE: &str = "nodes_store.json";
// Selection clicks are kept in a small durable overlay so a click does not
// rewrite and fsync the full node store. Any full commit writes the complete
// state with a newer global revision, which makes an older overlay ignorable.
const SELECTION_FILE: &str = "nodes_selections.json";
const MAX_PREVIEWS: usize = 64;
const MAX_RECENT_REPLIES: usize = 32;
const MAX_BATCH_KEEP: usize = 8;
const MAX_DELAY_NODES: usize = 5000;
const DEFAULT_DELAY_TIMEOUT_MS: u64 = 2000;
const MIN_DELAY_TIMEOUT_MS: u64 = 50;
const MAX_DELAY_TIMEOUT_MS: u64 = 15000;
const MAX_DELAY_CONCURRENCY: usize = 8;

pub const MUTATING_ACTIONS: &[&str] = &[
    "compose",
    "preview",
    "confirm",
    "group_save",
    "group_duplicate",
    "group_delete",
    "rules_save",
    "local_add",
    "local_edit",
    "local_duplicate",
    "local_transition",
    "node_delete",
    "undo_delete",
    "bulk_apply",
    "selection_save",
    "selection_complete",
    "profile_select",
    "delay_start",
    "delay_cancel",
    "cancel_preview",
    "cancel",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Persisted {
    schema_version: u32,
    state: ModuleState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SelectionOverlay {
    schema_version: u32,
    global_revision: u64,
    selections: BTreeMap<String, BTreeMap<String, SelectionRecord>>,
}

type EvalCache = BTreeMap<String, (u64, BTreeMap<String, group::GroupEval>)>;

#[derive(Clone, Debug)]
struct Preview {
    preview_id: String,
    base_revision: u64,
    profile_id: Option<String>,
    intent: String,
    payload: Value,
    digest: String,
}

#[derive(Clone, Debug, serde::Serialize)]
struct PendingSelection {
    sequence: u64,
    request_id: String,
    profile_id: String,
    group: String,
    member_id: String,
    member_name: String,
    member_kind: String,
    source_revision: u64,
    module_revision: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct RefreshProfileReport {
    pub profile_id: String,
    /// `updated`, `unchanged`, `stale` or `failed`.
    pub status: String,
    pub error_code: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceRefreshReport {
    pub source_id: String,
    pub source_revision: u64,
    pub source_digest: String,
    pub ok: bool,
    /// `updated`, `unchanged`, `stale`, `unbound`, `partial` or `failed`.
    pub status: String,
    pub error_code: Option<String>,
    pub profiles: Vec<RefreshProfileReport>,
}

impl SourceRefreshReport {
    fn failed(source_id: &str, source_revision: u64, code: &str) -> Self {
        Self {
            source_id: source_id.to_owned(),
            source_revision,
            source_digest: String::new(),
            ok: false,
            status: "failed".into(),
            error_code: Some(code.into()),
            profiles: Vec::new(),
        }
    }

    pub fn not_initialized(source_id: &str, source_revision: u64) -> Self {
        Self::failed(source_id, source_revision, "not_initialized")
    }
}

#[derive(Clone, Debug)]
struct ProbeMsg {
    node_id: String,
    outcome: ProbeOutcome,
}

#[derive(Clone, Debug)]
pub enum ProbeOutcome {
    Measured(u64),
    Timeout,
    Failed,
}

/// Probe abstraction for delay tests and future kernel-backed implementations.
pub trait DelayProbe: Send + Sync {
    fn probe(&self, node: &Value, timeout: Duration) -> ProbeOutcome;
}

struct TcpDelayProbe;

impl DelayProbe for TcpDelayProbe {
    fn probe(&self, node: &Value, timeout: Duration) -> ProbeOutcome {
        use std::net::{SocketAddr, ToSocketAddrs};
        let host = node
            .get("server")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let Some(port) = node
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
        else {
            return ProbeOutcome::Failed;
        };
        if host.is_empty() {
            return ProbeOutcome::Failed;
        }
        let started = Instant::now();
        let addrs: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
            Ok(it) => it.collect(),
            Err(_) => return ProbeOutcome::Failed,
        };
        if addrs.is_empty() {
            return ProbeOutcome::Failed;
        }
        for addr in addrs {
            let left = timeout.saturating_sub(started.elapsed());
            if left.is_zero() {
                return ProbeOutcome::Timeout;
            }
            match std::net::TcpStream::connect_timeout(&addr, left) {
                Ok(_) => {
                    let ms = started.elapsed().as_millis().max(1) as u64;
                    return ProbeOutcome::Measured(ms);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    return ProbeOutcome::Timeout;
                }
                Err(_) => continue,
            }
        }
        ProbeOutcome::Failed
    }
}

static PROBE_OVERRIDE: Mutex<Option<Arc<dyn DelayProbe>>> = Mutex::new(None);

pub fn set_probe_override(probe: Option<Arc<dyn DelayProbe>>) {
    *PROBE_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = probe;
}

fn active_probe() -> Arc<dyn DelayProbe> {
    if let Some(probe) = PROBE_OVERRIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        return probe;
    }
    Arc::new(TcpDelayProbe)
}

struct DelayBatch {
    batch_id: String,
    profile_id: String,
    source_revision: u64,
    module_revision: u64,
    group: Option<String>,
    total: usize,
    done: usize,
    status: String,
    cancel: Arc<AtomicBool>,
    rx: Receiver<ProbeMsg>,
}

#[derive(Clone, Debug)]
struct DeleteUndo {
    profile_id: String,
    kind: String,
    label: String,
    before: Profile,
}

pub struct Runtime {
    dir: PathBuf,
    initialized: bool,
    load_error: Option<String>,
    state: ModuleState,
    previews: Vec<Preview>,
    preview_seq: u64,
    recent: VecDeque<(String, FeatureReply)>,
    pending_selection: BTreeMap<String, PendingSelection>,
    batches: Vec<DelayBatch>,
    batch_seq: u64,
    last_persist_error: Option<String>,
    // Evaluated groups keyed by profile; entries are valid only for the
    // profile module_revision they were computed from.
    eval_cache: EvalCache,
    // Selection clicks publish their durable choice immediately and defer
    // derived tree/YAML/digest materialization to the next read or compose.
    dirty_composed: BTreeSet<String>,
    derived_error: Option<String>,
    publish_outcomes: BTreeMap<String, PublishOutcome>,
    last_delete_undo: Option<DeleteUndo>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn diag_reply(
    envelope: RequestEnvelope,
    diagnostics: Vec<Diagnostic>,
    data: Value,
) -> FeatureReply {
    let mut envelope = envelope;
    if !diagnostics.is_empty() {
        envelope.phase = clashlite_common::FeaturePhase::Failed;
    }
    FeatureReply {
        module: "nodes".into(),
        envelope,
        ok: false,
        digest: None,
        diagnostics,
        data,
    }
}

fn fail(
    envelope: RequestEnvelope,
    code: &str,
    path: &str,
    message_key: &str,
    args: &[(&str, String)],
) -> FeatureReply {
    diag_reply(
        envelope,
        vec![error(code, path, message_key, args)],
        Value::Null,
    )
}

fn fail_data(
    envelope: RequestEnvelope,
    code: &str,
    path: &str,
    message_key: &str,
    args: &[(&str, String)],
    data: Value,
) -> FeatureReply {
    diag_reply(envelope, vec![error(code, path, message_key, args)], data)
}

fn ok_reply(
    mut envelope: RequestEnvelope,
    digest: Option<String>,
    diagnostics: Vec<Diagnostic>,
    data: Value,
) -> FeatureReply {
    envelope.phase = clashlite_common::FeaturePhase::Done;
    FeatureReply {
        module: "nodes".into(),
        envelope,
        ok: true,
        digest,
        diagnostics,
        data,
    }
}

impl Runtime {
    pub fn load(dir: &Path) -> Self {
        let mut rt = Self {
            dir: dir.to_path_buf(),
            initialized: true,
            load_error: None,
            state: ModuleState::default(),
            previews: Vec::new(),
            preview_seq: 0,
            recent: VecDeque::new(),
            pending_selection: BTreeMap::new(),
            batches: Vec::new(),
            batch_seq: 0,
            last_persist_error: None,
            eval_cache: BTreeMap::new(),
            dirty_composed: BTreeSet::new(),
            derived_error: None,
            publish_outcomes: BTreeMap::new(),
            last_delete_undo: None,
        };
        if let Err(e) = std::fs::create_dir_all(dir) {
            rt.load_error = Some("store_unavailable".to_string());
            let _ = e;
            return rt;
        }
        let path = dir.join(STORE_FILE);
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Persisted>(&bytes) {
                Ok(persisted)
                    if persisted.schema_version == SCHEMA_VERSION
                        && persisted.state.schema_version == SCHEMA_VERSION =>
                {
                    rt.state = persisted.state;
                }
                _ => rt.load_error = Some("store_corrupt".into()),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => rt.load_error = Some("store_io".into()),
        }
        if rt.load_error.is_none() {
            let overlay_path = dir.join(SELECTION_FILE);
            match std::fs::read(&overlay_path) {
                Ok(bytes) => match serde_json::from_slice::<SelectionOverlay>(&bytes) {
                    Ok(overlay) if overlay.schema_version == SCHEMA_VERSION => {
                        if overlay.global_revision > rt.state.global_revision {
                            let mut changed_profiles = Vec::new();
                            for (profile_id, selections) in overlay.selections {
                                if let Some(profile) = rt.state.profiles.get_mut(&profile_id) {
                                    profile.selections = selections;
                                    changed_profiles.push(profile_id);
                                }
                            }
                            rt.state.global_revision = overlay.global_revision;
                            // The overlay stores only the small selection maps.
                            // Re-render the derived tree/YAML/digest so a restart
                            // observes the same first member as the live runtime.
                            for profile_id in changed_profiles {
                                if let Some(profile) = rt.state.profiles.get_mut(&profile_id)
                                    && compose::rebuild_after_edit(profile, &BTreeSet::new())
                                        .is_err()
                                {
                                    rt.load_error = Some("store_corrupt".into());
                                    break;
                                }
                            }
                        }
                    }
                    _ => rt.load_error = Some("store_corrupt".into()),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => rt.load_error = Some("store_io".into()),
            }
        }
        rt
    }

    fn persist_bytes(&self, file_name: &str, bytes: &[u8]) -> Result<(), Vec<Diagnostic>> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|_| vec![error("store_io", "store", "err.store_io", &[])])?;
        let tmp = self.dir.join(format!(
            ".{}.tmp-{}-{}",
            file_name,
            std::process::id(),
            now_ms()
        ));
        let target = self.dir.join(file_name);
        let write_result = (|| -> std::io::Result<()> {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &target)?;
            Ok(())
        })();
        if write_result.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return Err(vec![error("store_io", "store", "err.store_io", &[])]);
        }
        Ok(())
    }

    fn persist(&self, state: &ModuleState) -> Result<(), Vec<Diagnostic>> {
        let store = Persisted {
            schema_version: SCHEMA_VERSION,
            state: state.clone(),
        };
        let bytes = serde_json::to_vec(&store)
            .map_err(|_| vec![error("store_io", "store", "err.store_io", &[])])?;
        self.persist_bytes(STORE_FILE, &bytes)
    }

    fn persist_selection_overlay(&self, state: &ModuleState) -> Result<(), Vec<Diagnostic>> {
        let overlay = SelectionOverlay {
            schema_version: SCHEMA_VERSION,
            global_revision: state.global_revision,
            selections: state
                .profiles
                .iter()
                .map(|(id, profile)| (id.clone(), profile.selections.clone()))
                .collect(),
        };
        self.persist_overlay(&overlay)
    }

    fn persist_overlay(&self, overlay: &SelectionOverlay) -> Result<(), Vec<Diagnostic>> {
        let bytes = serde_json::to_vec(overlay)
            .map_err(|_| vec![error("store_io", "store", "err.store_io", &[])])?;
        self.persist_bytes(SELECTION_FILE, &bytes)
    }

    fn persist_selections_and_publish(&mut self, next: ModuleState) -> Result<(), Vec<Diagnostic>> {
        self.persist_selection_overlay(&next)?;
        self.state = next;
        self.last_persist_error = None;
        self.previews.clear();
        Ok(())
    }

    fn persist_and_publish(&mut self, next: ModuleState) -> Result<(), Vec<Diagnostic>> {
        self.persist(&next)?;
        self.state = next;
        self.last_persist_error = None;
        self.previews.clear();
        Ok(())
    }

    pub fn record_publication(
        &mut self,
        profile_id: &str,
        digest: &str,
        result: Result<(), String>,
    ) -> bool {
        if !self.initialized
            || self.load_error.is_some()
            || !self.state.profiles.contains_key(profile_id)
        {
            return false;
        }
        let error = result.err().map(|raw| {
            raw.chars()
                .filter(|c| !c.is_control())
                .take(400)
                .collect::<String>()
        });
        self.publish_outcomes.insert(
            profile_id.to_owned(),
            PublishOutcome {
                profile_id: profile_id.to_owned(),
                digest: digest.to_owned(),
                ok: error.is_none(),
                error,
                at_ms: now_ms(),
            },
        );
        true
    }

    /// Reapply one subscription snapshot to every custom profile bound to it.
    /// Overlays are preserved by `apply_candidate`; each profile commits only
    /// after its composed output validates, and a failed profile stays intact.
    pub fn refresh_source(
        &mut self,
        source_id: &str,
        source_revision: u64,
        source_digest: &str,
        raw_yaml: &str,
    ) -> SourceRefreshReport {
        let source_id = source_id.trim();
        if !self.initialized || self.load_error.is_some() {
            return SourceRefreshReport::not_initialized(source_id, source_revision);
        }
        if source_id.is_empty() {
            return SourceRefreshReport::failed(source_id, source_revision, "source_id_missing");
        }
        let actual_digest = super::model::sha256_hex(raw_yaml.as_bytes());
        if source_digest != actual_digest {
            return SourceRefreshReport::failed(
                source_id,
                source_revision,
                "source_digest_mismatch",
            );
        }
        let tree: Value = match serde_yaml::from_str(raw_yaml) {
            Ok(tree @ Value::Object(_)) => tree,
            _ => {
                return SourceRefreshReport::failed(
                    source_id,
                    source_revision,
                    "source_yaml_invalid",
                );
            }
        };
        if let Err(diags) = self.flush_dirty_composed() {
            let mut report =
                SourceRefreshReport::failed(source_id, source_revision, "source_refresh_failed");
            report.error_code = diags.first().map(|d| d.code.clone());
            return report;
        }
        let bound: Vec<String> = self
            .state
            .profiles
            .iter()
            .filter(|(_, p)| {
                p.source_binding
                    .as_ref()
                    .is_some_and(|b| b.source_id == source_id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut report = SourceRefreshReport {
            source_id: source_id.to_owned(),
            source_revision,
            source_digest: actual_digest.clone(),
            ok: true,
            status: if bound.is_empty() {
                "unbound"
            } else {
                "unchanged"
            }
            .into(),
            error_code: None,
            profiles: Vec::new(),
        };
        let mut any_updated = false;
        let mut any_failed = false;
        for pid in bound {
            let Some(old) = self.state.profiles.get(&pid) else {
                continue;
            };
            let previous = old.source_binding.clone().unwrap_or(SourceBinding {
                source_id: source_id.to_owned(),
                source_revision: 0,
                source_digest: String::new(),
            });
            if source_revision < previous.source_revision {
                report.profiles.push(RefreshProfileReport {
                    profile_id: pid,
                    status: "stale".into(),
                    error_code: Some("source_revision_stale".into()),
                    diagnostics: Vec::new(),
                });
                continue;
            }
            if source_revision == previous.source_revision
                && actual_digest == previous.source_digest
                && actual_digest == old.source_digest
            {
                report.profiles.push(RefreshProfileReport {
                    profile_id: pid,
                    status: "unchanged".into(),
                    error_code: None,
                    diagnostics: Vec::new(),
                });
                continue;
            }
            let payload = json!({
                "profile_id": pid,
                "revision": source_revision,
                "origin": old.origin,
                "stage": old.stage,
                "name": old.name,
                "enhanced": old.enhanced,
                "network_planned": old.network_planned,
                "raw_yaml": raw_yaml,
                "tree": tree,
                "source_binding": {
                    "source_id": source_id,
                    "source_revision": source_revision,
                    "source_digest": actual_digest,
                },
                "activate": false,
            });
            let mut next = self.state.clone();
            match compose::apply_candidate(&next, &payload) {
                Ok(outcome) => {
                    next.profiles.insert(pid.clone(), outcome.profile);
                    next.global_revision = next.global_revision.saturating_add(1);
                    match self.persist_and_publish(next) {
                        Ok(()) => {
                            self.invalidate_runtime_for_commit();
                            self.dirty_composed.remove(&pid);
                            self.derived_error = None;
                            any_updated = true;
                            report.profiles.push(RefreshProfileReport {
                                profile_id: pid,
                                status: "updated".into(),
                                error_code: None,
                                diagnostics: outcome.warnings,
                            });
                        }
                        Err(diags) => {
                            self.last_persist_error = Some("store_io".into());
                            any_failed = true;
                            report.profiles.push(RefreshProfileReport {
                                profile_id: pid,
                                status: "failed".into(),
                                error_code: Some("store_io".into()),
                                diagnostics: diags,
                            });
                        }
                    }
                }
                Err(diags) => {
                    any_failed = true;
                    report.profiles.push(RefreshProfileReport {
                        profile_id: pid,
                        status: "failed".into(),
                        error_code: diags.first().map(|d| d.code.clone()),
                        diagnostics: diags,
                    });
                }
            }
        }
        if any_failed {
            report.ok = false;
            report.status = if any_updated { "partial" } else { "failed" }.into();
            report.error_code = report
                .profiles
                .iter()
                .find(|p| p.status == "failed")
                .and_then(|p| p.error_code.clone());
        } else if any_updated {
            report.status = "updated".into();
        } else if !report.profiles.is_empty() && report.profiles.iter().all(|p| p.status == "stale")
        {
            report.status = "stale".into();
        }
        report
    }

    fn base_revision_ok(&self, envelope: &RequestEnvelope) -> bool {
        envelope.base_revision == self.state.global_revision
    }

    pub fn handle(&mut self, command: FeatureCommand) -> FeatureReply {
        let envelope = command.envelope.clone();
        if command.module != "nodes" {
            return fail(
                envelope,
                "module_mismatch",
                "module",
                "err.module_mismatch",
                &[("module", command.module.clone())],
            );
        }
        if envelope.request_id.trim().is_empty() {
            return fail(
                envelope,
                "payload_invalid",
                "envelope.request_id",
                "err.candidate_field_missing",
                &[("field", "request_id".into())],
            );
        }
        if let Some(rt) = &self.load_error {
            let key = if rt == "store_corrupt" {
                "err.store_corrupt"
            } else {
                "err.store_io"
            };
            return fail(envelope, rt, "store", key, &[]);
        }
        if command.action != "snapshot" && envelope.cancelled {
            return fail(
                envelope,
                "request_cancelled",
                "envelope.cancelled",
                "err.request_cancelled",
                &[],
            );
        }
        let is_read_only = matches!(command.action.as_str(), "snapshot" | "selection_readback");
        if !is_read_only
            && let Some((_, cached)) = self
                .recent
                .iter()
                .find(|(id, _)| id == &envelope.request_id)
        {
            return cached.clone();
        }
        // The selection acknowledgement stays branch-light; every other
        // request first materializes pending derived output so no read or
        // preview can observe a stale selected member.
        if !matches!(
            command.action.as_str(),
            "selection_save" | "selection_complete"
        ) && let Err(diags) = self.flush_dirty_composed()
        {
            return diag_reply(envelope, diags, Value::Null);
        }
        let reply = self.dispatch(command);
        if !is_read_only
            && !(reply.ok
                && matches!(
                    reply.data.get("preview").and_then(Value::as_bool),
                    Some(true)
                ))
        {
            if self.recent.len() >= MAX_RECENT_REPLIES {
                self.recent.pop_front();
            }
            self.recent
                .push_back((envelope.request_id.clone(), reply.clone()));
        }
        reply
    }

    fn dispatch(&mut self, command: FeatureCommand) -> FeatureReply {
        let envelope = command.envelope.clone();
        let payload = &command.payload;
        match command.action.as_str() {
            "snapshot" => {
                let snap = self.snapshot_value();
                ok_reply(envelope, None, Vec::new(), snap)
            }
            "selection_readback" => {
                let data = self.selection_readback(envelope.profile_id.as_deref());
                ok_reply(envelope, None, Vec::new(), data)
            }
            "preview" => self.handle_preview(envelope, payload),
            "confirm" => self.handle_confirm(envelope, payload),
            "cancel_preview" => self.handle_cancel_preview(envelope, payload),
            "cancel" => self.handle_cancel(envelope, payload),
            "delay_start" => self.handle_delay_start(envelope, payload),
            "delay_cancel" => self.handle_delay_cancel(envelope, payload),
            "selection_save" => self.handle_selection_save(envelope, payload),
            "selection_complete" => self.handle_selection_complete(envelope, payload),
            "profile_select" => self.handle_profile_select(envelope, payload),
            action if MUTATING_ACTIONS.contains(&action) => {
                self.handle_mutation(envelope, action, payload)
            }
            other => fail(
                envelope,
                "unknown_action",
                "action",
                "action.unknown_action",
                &[("action", other.to_owned())],
            ),
        }
    }

    fn resolve_profile_id(&self, envelope: &RequestEnvelope, payload: &Value) -> Option<String> {
        let from_payload = payload
            .get("profile_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        match (&envelope.profile_id, from_payload) {
            (Some(a), Some(b)) if a.trim() != b => None,
            (Some(a), _) if !a.trim().is_empty() => Some(a.clone()),
            (_, Some(b)) => Some(b),
            _ => self.state.active_profile.clone(),
        }
    }

    fn profile_mismatch(envelope: &RequestEnvelope, payload: &Value) -> bool {
        matches!(
            (envelope.profile_id.as_deref(), payload.get("profile_id").and_then(Value::as_str)),
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() && a != b
        )
    }

    fn handle_preview(&mut self, envelope: RequestEnvelope, payload: &Value) -> FeatureReply {
        if !self.base_revision_ok(&envelope) {
            return self.stale_revision(envelope);
        }
        if Self::profile_mismatch(&envelope, payload) {
            return fail(
                envelope,
                "invalid_action_context",
                "profile_id",
                "err.invalid_action_context",
                &[],
            );
        }
        let intent = payload
            .get("intent")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if !MUTATING_ACTIONS.contains(&intent.as_str())
            || matches!(
                intent.as_str(),
                "preview"
                    | "confirm"
                    | "cancel_preview"
                    | "cancel"
                    | "selection_complete"
                    | "delay_cancel"
                    | "delay_start"
                    | "selection_save"
                    | "profile_select"
            )
        {
            return fail(
                envelope,
                "invalid_action_context",
                "intent",
                "err.invalid_action_context",
                &[],
            );
        }
        let inner = payload.get("payload").cloned().unwrap_or_else(|| json!({}));
        let result = self.build_plan(&intent, &inner, &envelope);
        match result {
            Ok(plan) => {
                let preview_id = self.next_preview_id(&plan.digest);
                let preview = Preview {
                    preview_id: preview_id.clone(),
                    base_revision: self.state.global_revision,
                    profile_id: plan.profile_id.clone(),
                    intent: intent.clone(),
                    payload: inner,
                    digest: plan.digest.clone(),
                };
                self.store_preview(preview);
                let summary = self.preview_summary(&intent, &plan.data);
                let data = json!({
                    "preview": true,
                    "preview_id": preview_id,
                    "intent": intent,
                    "base_revision": self.state.global_revision,
                    "digest": plan.digest,
                    "summary": summary,
                    "diagnostics": plan.warnings,
                });
                let mut diags = plan.warnings;
                diags.push(dx(
                    "preview_ready",
                    "preview",
                    Severity::Info,
                    "ui.preview_ready",
                    &[],
                ));
                ok_reply(envelope, None, diags, data)
            }
            Err(diags) => diag_reply(envelope, diags, Value::Null),
        }
    }

    fn next_preview_id(&mut self, digest: &str) -> String {
        self.preview_seq = self.preview_seq.saturating_add(1);
        let suffix = &digest[..digest.len().min(10)];
        format!(
            "pv-{}-{}-{}",
            self.state.global_revision, self.preview_seq, suffix
        )
    }

    fn store_preview(&mut self, preview: Preview) {
        if self.previews.len() >= MAX_PREVIEWS {
            self.previews.remove(0);
        }
        self.previews.push(preview);
    }

    fn stale_revision(&self, envelope: RequestEnvelope) -> FeatureReply {
        let base = envelope.base_revision;
        let current = self.state.global_revision;
        fail_data(
            envelope,
            "revision_conflict",
            "envelope.base_revision",
            "err.revision_conflict",
            &[("base", base.to_string()), ("current", current.to_string())],
            json!({"current_revision": self.state.global_revision}),
        )
    }

    fn preview_summary(&self, intent: &str, data: &Value) -> Value {
        if intent == "compose" {
            let p = data.get("profile").cloned().unwrap_or(Value::Null);
            return json!({
                "profile_id": p.get("profile_id"),
                "source_revision": p.get("source_revision"),
                "module_revision": p.get("module_revision"),
                "node_count": p.get("node_count"),
                "group_count": p.get("group_count"),
            });
        }
        data.clone()
    }

    fn handle_confirm(&mut self, envelope: RequestEnvelope, payload: &Value) -> FeatureReply {
        if !self.base_revision_ok(&envelope) {
            return self.stale_revision(envelope);
        }
        let Some(preview_id) = payload.get("preview_id").and_then(Value::as_str) else {
            return fail(
                envelope,
                "payload_invalid",
                "payload.preview_id",
                "err.candidate_field_missing",
                &[("field", "preview_id".into())],
            );
        };
        let provided_digest = payload
            .get("digest")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(preview) = self
            .previews
            .iter()
            .find(|p| p.preview_id == preview_id)
            .cloned()
        else {
            return fail(
                envelope,
                "preview_not_found",
                "payload.preview_id",
                "err.preview_unknown",
                &[],
            );
        };
        if preview.base_revision != self.state.global_revision {
            self.previews.retain(|p| p.preview_id != preview_id);
            return fail_data(
                envelope,
                "preview_stale",
                "payload.preview_id",
                "err.preview_superseded",
                &[],
                json!({"current_revision": self.state.global_revision}),
            );
        }
        if let Some(d) = &provided_digest
            && d != &preview.digest
        {
            return fail(
                envelope,
                "digest_mismatch",
                "payload.digest",
                "err.digest_mismatch",
                &[],
            );
        }
        if preview.profile_id.is_some()
            && envelope.profile_id.is_some()
            && preview.profile_id != envelope.profile_id
        {
            return fail(
                envelope,
                "invalid_action_context",
                "profile_id",
                "err.invalid_action_context",
                &[],
            );
        }
        if Self::profile_mismatch(&envelope, payload) {
            return fail(
                envelope,
                "invalid_action_context",
                "profile_id",
                "err.invalid_action_context",
                &[],
            );
        }
        let plan = match self.build_plan(&preview.intent, &preview.payload, &envelope) {
            Ok(p) => p,
            Err(diags) => return diag_reply(envelope, diags, Value::Null),
        };
        if plan.digest != preview.digest {
            self.previews.retain(|p| p.preview_id != preview_id);
            return fail(
                envelope,
                "preview_stale",
                "payload.preview_id",
                "err.preview_stale",
                &[],
            );
        }
        let pending_undo = self.capture_delete_undo(&preview.intent, &plan);
        match self.persist_and_publish(plan.next) {
            Ok(()) => {
                self.apply_delete_undo_transition(&preview.intent, pending_undo);
                self.previews.clear();
                self.invalidate_runtime_for_commit();
                let mut diags = plan.warnings;
                diags.push(dx(
                    "preview_confirmed",
                    "preview",
                    Severity::Info,
                    "ui.preview_confirmed",
                    &[],
                ));
                ok_reply(envelope, Some(plan.digest), diags, plan.data)
            }
            Err(diags) => {
                self.last_persist_error = Some("store_io".into());
                diag_reply(envelope, diags, Value::Null)
            }
        }
    }

    fn handle_cancel_preview(
        &mut self,
        envelope: RequestEnvelope,
        payload: &Value,
    ) -> FeatureReply {
        let id = payload
            .get("preview_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        let before = self.previews.len();
        if !id.is_empty() {
            self.previews.retain(|p| p.preview_id != id);
        } else {
            self.previews.clear();
        }
        let cancelled = if id.is_empty() {
            before > 0
        } else {
            self.previews.len() != before
        };
        let _ = cancelled;
        ok_reply(
            envelope,
            None,
            Vec::new(),
            json!({"cancelled": true, "preview_id": id}),
        )
    }

    fn handle_cancel(&mut self, envelope: RequestEnvelope, payload: &Value) -> FeatureReply {
        // Explicit cancel may arrive with a stale revision; it never publishes a
        // new state and simply stops outstanding work.
        let preview_id = payload.get("preview_id").and_then(Value::as_str);
        if let Some(id) = preview_id {
            self.previews.retain(|p| p.preview_id != id);
        }
        let batch_id = payload.get("batch_id").and_then(Value::as_str);
        for batch in &mut self.batches {
            if (batch_id.is_none() || batch_id == Some(batch.batch_id.as_str()))
                && (batch.status == "running" || batch.status == "queued")
            {
                batch.status = "cancelled".into();
                batch.cancel.store(true, Ordering::SeqCst);
            }
        }
        let target = payload.get("target_request_id").and_then(Value::as_str);
        let mut cancelled_selection = false;
        if let Some(req) = target {
            for p in self.pending_selection.values_mut() {
                if p.request_id == req {
                    p.sequence = 0;
                    cancelled_selection = true;
                }
            }
            self.pending_selection.retain(|_, p| p.sequence != 0);
        }
        ok_reply(
            envelope,
            None,
            Vec::new(),
            json!({"cancelled": true, "selection_cancelled": cancelled_selection}),
        )
    }

    /// Materialize selected-first exported groups after compact selection
    /// overlays were published. Failure keeps the dirty marker so a retry or
    /// a later snapshot still knows the derived artifacts are not current.
    fn flush_dirty_composed(&mut self) -> Result<(), Vec<Diagnostic>> {
        if self.dirty_composed.is_empty() {
            self.derived_error = None;
            return Ok(());
        }
        let pending: Vec<String> = self.dirty_composed.iter().cloned().collect();
        for pid in pending {
            let Some(module_revision) = self.state.profiles.get(&pid).map(|p| p.module_revision)
            else {
                self.dirty_composed.remove(&pid);
                continue;
            };
            let cache_fresh = self
                .eval_cache
                .get(&pid)
                .is_some_and(|(rev, _)| *rev == module_revision);
            if !cache_fresh {
                let Some(profile) = self.state.profiles.get(&pid) else {
                    continue;
                };
                match compose::evaluate_all_groups(profile) {
                    Ok((evals, _)) => {
                        self.eval_cache
                            .insert(pid.clone(), (module_revision, evals));
                    }
                    Err(diags) => {
                        self.derived_error = diags
                            .first()
                            .map(|d| d.code.clone())
                            .or_else(|| Some("recompose_failed".into()));
                        return Err(diags);
                    }
                }
            }
            let Some((_, evals)) = self.eval_cache.get(&pid) else {
                continue;
            };
            let Some(profile) = self.state.profiles.get_mut(&pid) else {
                continue;
            };
            match compose::recompose_for_selection(profile, evals) {
                Ok(_warnings) => {
                    self.dirty_composed.remove(&pid);
                }
                Err(diags) => {
                    self.derived_error = diags
                        .first()
                        .map(|d| d.code.clone())
                        .or_else(|| Some("recompose_failed".into()));
                    return Err(diags);
                }
            }
        }
        self.derived_error = None;
        Ok(())
    }

    fn invalidate_runtime_for_commit(&mut self) {
        self.pending_selection.clear();
        for batch in &mut self.batches {
            if batch.status == "running" || batch.status == "queued" {
                batch.status = "stale".into();
                batch.cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    fn handle_mutation(
        &mut self,
        envelope: RequestEnvelope,
        action: &str,
        payload: &Value,
    ) -> FeatureReply {
        if !self.base_revision_ok(&envelope) {
            return self.stale_revision(envelope);
        }
        if Self::profile_mismatch(&envelope, payload) {
            return fail(
                envelope,
                "invalid_action_context",
                "profile_id",
                "err.invalid_action_context",
                &[],
            );
        }
        let dry_run = payload
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if action == "selection_save" && !dry_run {
            return self.handle_selection_quick(envelope, payload);
        }
        let plan = match self.build_plan(action, payload, &envelope) {
            Ok(p) => p,
            Err(diags) => return diag_reply(envelope, diags, Value::Null),
        };
        if dry_run {
            let preview_id = self.next_preview_id(&plan.digest);
            let preview = Preview {
                preview_id: preview_id.clone(),
                base_revision: self.state.global_revision,
                profile_id: plan.profile_id.clone(),
                intent: action.to_owned(),
                payload: payload.clone(),
                digest: plan.digest.clone(),
            };
            self.store_preview(preview);
            let summary = self.preview_summary(action, &plan.data);
            let mut diags = plan.warnings;
            diags.push(dx(
                "preview_ready",
                "preview",
                Severity::Info,
                "ui.preview_ready",
                &[],
            ));
            return ok_reply(
                envelope,
                None,
                diags,
                json!({
                    "preview": true,
                    "preview_id": preview_id,
                    "intent": action,
                    "base_revision": self.state.global_revision,
                    "digest": plan.digest,
                    "summary": summary,
                }),
            );
        }
        let pending_undo = self.capture_delete_undo(action, &plan);
        let persisted = if action == "selection_save" {
            self.persist_selections_and_publish(plan.next)
        } else {
            self.persist_and_publish(plan.next)
        };
        match persisted {
            Ok(()) => {
                self.apply_delete_undo_transition(action, pending_undo);
                self.invalidate_runtime_for_commit();
                ok_reply(envelope, Some(plan.digest), plan.warnings, plan.data)
            }
            Err(diags) => {
                self.last_persist_error = Some("store_io".into());
                diag_reply(envelope, diags, Value::Null)
            }
        }
    }

    /// Interactive selection writes only the small overlay and updates the
    /// published selection in place. This avoids cloning the full node/tree
    /// state on every click while preserving durable-before-publish.
    fn handle_selection_quick(
        &mut self,
        envelope: RequestEnvelope,
        payload: &Value,
    ) -> FeatureReply {
        let pid = match self.resolve_profile_id(&envelope, payload) {
            Some(pid) => pid,
            None => {
                return fail(
                    envelope,
                    "profile_id_mismatch",
                    "profile_id",
                    "err.profile_id_mismatch",
                    &[],
                );
            }
        };
        let Some(module_revision) = self.state.profiles.get(&pid).map(|p| p.module_revision) else {
            return fail(
                envelope,
                "profile_not_found",
                "profile_id",
                "err.profile_not_found",
                &[("profile", pid.clone())],
            );
        };
        let group_name = payload
            .get("group")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if group_name.is_empty() {
            return fail(
                envelope,
                "payload_invalid",
                "group",
                "err.candidate_field_missing",
                &[("field", "group".into())],
            );
        }
        let Some(group_kind) = self
            .state
            .profiles
            .get(&pid)
            .and_then(|p| p.groups.get(&group_name))
            .map(|g| g.kind.clone())
        else {
            return fail(
                envelope,
                "group_not_found",
                "group",
                "err.group_not_found",
                &[("name", group_name.clone())],
            );
        };
        // Only select groups own a manual choice. url-test, fallback and
        // load-balance are driven by the kernel's scheduling policy; storing
        // a "selected" member for them would present state that is never
        // honored. Clearing a legacy record remains allowed.
        let clear_requested = payload.get("clear").and_then(Value::as_bool) == Some(true);
        if group_kind != "select" && !clear_requested {
            return fail(
                envelope,
                "selection_auto_group",
                "group",
                "err.selection_auto_group",
                &[("group", group_name.clone()), ("kind", group_kind)],
            );
        }
        // Evaluate once per module revision; both membership validation and
        // the subsequent derived-output refresh use this same cache snapshot.
        let cache_fresh = self
            .eval_cache
            .get(&pid)
            .is_some_and(|(rev, _)| *rev == module_revision);
        if !cache_fresh {
            let Some(profile) = self.state.profiles.get(&pid) else {
                return fail(
                    envelope,
                    "profile_not_found",
                    "profile_id",
                    "err.profile_not_found",
                    &[("profile", pid.clone())],
                );
            };
            match compose::evaluate_all_groups(profile) {
                Ok((evals, _)) => {
                    self.eval_cache
                        .insert(pid.clone(), (module_revision, evals));
                }
                Err(diags) => return diag_reply(envelope, diags, Value::Null),
            }
        }
        // Validate and build only the small selection record before persisting.
        // The 5000-node profile is never cloned on the acknowledgement path;
        // the record is applied to live state only after the overlay commits.
        let clear = payload.get("clear").and_then(Value::as_bool) == Some(true);
        let record = if clear {
            None
        } else {
            let member_id = payload
                .get("member_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            if member_id.is_empty() {
                return fail(
                    envelope,
                    "selection_invalid",
                    "member_id",
                    "err.selection_invalid",
                    &[],
                );
            }
            let Some(eval) = self
                .eval_cache
                .get(&pid)
                .and_then(|(_, evals)| evals.get(&group_name))
            else {
                return fail(
                    envelope,
                    "group_not_found",
                    "group",
                    "err.group_not_found",
                    &[("name", group_name.clone())],
                );
            };
            let Some(member) = eval.members.iter().find(|m| m.member_id == member_id) else {
                return fail(
                    envelope,
                    "selection_not_member",
                    "member_id",
                    "err.selection_not_member",
                    &[("name", member_id.clone()), ("group", group_name.clone())],
                );
            };
            Some(SelectionRecord {
                group: group_name.clone(),
                member_id: member.member_id.clone(),
                member_name: member.name.clone(),
                member_kind: member.kind.clone(),
                state: SelectionState::Valid,
            })
        };
        let data = if clear {
            json!({"group": group_name, "cleared": true})
        } else {
            json!({"group": group_name, "member_id": payload.get("member_id").and_then(Value::as_str).unwrap_or("").trim(), "saved": true})
        };
        // Derived output is marked dirty below and rendered lazily by the
        // first non-selection request (snapshot, export/readback, or preview).
        let mut next_selections: BTreeMap<String, BTreeMap<String, SelectionRecord>> = self
            .state
            .profiles
            .iter()
            .map(|(id, p)| (id.clone(), p.selections.clone()))
            .collect();
        let target = next_selections.entry(pid.clone()).or_default();
        if let Some(record) = &record {
            target.insert(group_name.clone(), record.clone());
        } else {
            target.remove(&group_name);
        }
        let new_revision = self.state.global_revision.saturating_add(1);
        let overlay = SelectionOverlay {
            schema_version: SCHEMA_VERSION,
            global_revision: new_revision,
            selections: next_selections,
        };
        if let Err(diags) = self.persist_overlay(&overlay) {
            self.last_persist_error = Some("store_io".into());
            return diag_reply(envelope, diags, Value::Null);
        }
        // Publish only after the small durable overlay is committed. On
        // failure the prior selection and its already composed outputs remain.
        self.state.global_revision = new_revision;
        if let Some(profile) = self.state.profiles.get_mut(&pid) {
            if let Some(record) = record {
                profile.selections.insert(group_name, record);
            } else {
                profile.selections.remove(&group_name);
            }
        }
        self.dirty_composed.insert(pid);
        self.last_persist_error = None;
        self.previews.clear();
        self.invalidate_runtime_for_commit();
        let digest = plan_digest(envelope.base_revision, "selection_save", payload, &data);
        ok_reply(envelope, Some(digest), Vec::new(), data)
    }

    fn handle_profile_select(
        &mut self,
        envelope: RequestEnvelope,
        payload: &Value,
    ) -> FeatureReply {
        if !self.base_revision_ok(&envelope) {
            return self.stale_revision(envelope);
        }
        let id = payload
            .get("profile_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if !self.state.profiles.contains_key(&id) {
            return fail(
                envelope,
                "profile_not_found",
                "payload.profile_id",
                "err.profile_not_found",
                &[("profile", id.clone())],
            );
        }
        let mut next = self.state.clone();
        next.active_profile = Some(id.clone());
        next.bump();
        match self.persist_and_publish(next) {
            Ok(()) => {
                self.invalidate_runtime_for_commit();
                ok_reply(
                    envelope,
                    None,
                    Vec::new(),
                    json!({"profile_id": id, "global_revision": self.state.global_revision}),
                )
            }
            Err(diags) => diag_reply(envelope, diags, Value::Null),
        }
    }

    fn handle_selection_complete(
        &mut self,
        envelope: RequestEnvelope,
        payload: &Value,
    ) -> FeatureReply {
        self.handle_mutation(envelope, "selection_save", payload)
    }

    fn handle_selection_save(
        &mut self,
        envelope: RequestEnvelope,
        payload: &Value,
    ) -> FeatureReply {
        self.handle_mutation(envelope, "selection_save", payload)
    }

    fn selection_readback(&mut self, profile_id: Option<&str>) -> Value {
        let id = profile_id
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| self.state.active_profile.clone());
        let Some(id) = id else {
            return json!({"profile_id": null, "revision": self.state.global_revision, "selections": {}, "available": false});
        };
        let selections = self
            .state
            .profiles
            .get(&id)
            .map(|p| p.selections.clone())
            .unwrap_or_default();
        let pending: Vec<&PendingSelection> = self
            .pending_selection
            .values()
            .filter(|p| p.profile_id == id && p.sequence != 0)
            .collect();
        json!({
            "profile_id": id,
            "revision": self.state.global_revision,
            "selections": selections,
            "pending": pending,
            "available": self.state.profiles.contains_key(&id),
        })
    }

    fn handle_delay_start(&mut self, envelope: RequestEnvelope, payload: &Value) -> FeatureReply {
        self.drain_batches();
        if !self.base_revision_ok(&envelope) {
            return self.stale_revision(envelope);
        }
        if Self::profile_mismatch(&envelope, payload) {
            return fail(
                envelope,
                "invalid_action_context",
                "profile_id",
                "err.profile_id_mismatch",
                &[],
            );
        }
        let Some(profile_id) = self.resolve_profile_id(&envelope, payload) else {
            return fail(
                envelope,
                "profile_id_mismatch",
                "profile_id",
                "err.profile_id_mismatch",
                &[],
            );
        };
        let Some(profile) = self.state.profiles.get(&profile_id) else {
            return fail(
                envelope,
                "profile_not_found",
                "profile_id",
                "err.profile_not_found",
                &[("profile", profile_id)],
            );
        };
        let timeout_ms = payload
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_DELAY_TIMEOUT_MS);
        if !(MIN_DELAY_TIMEOUT_MS..=MAX_DELAY_TIMEOUT_MS).contains(&timeout_ms) {
            return fail(
                envelope,
                "delay_timeout_invalid",
                "timeout_ms",
                "err.delay_timeout_invalid",
                &[
                    ("min", MIN_DELAY_TIMEOUT_MS.to_string()),
                    ("max", MAX_DELAY_TIMEOUT_MS.to_string()),
                ],
            );
        }
        let group = payload
            .get("group")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let mut node_ids: Vec<String> = Vec::new();
        if let Some(ids) = payload.get("node_ids").and_then(Value::as_array) {
            for value in ids {
                let Some(id) = value.as_str() else {
                    return fail(
                        envelope,
                        "delay_spec_invalid",
                        "node_ids",
                        "err.delay_spec_invalid",
                        &[],
                    );
                };
                if !node_ids.iter().any(|x| x == id) {
                    node_ids.push(id.to_owned());
                }
            }
        } else if let Some(group_name) = &group {
            let Some(def) = profile.groups.get(group_name) else {
                return fail(
                    envelope,
                    "group_not_found",
                    "group",
                    "err.group_not_found",
                    &[("name", group_name.clone())],
                );
            };
            let eval = group::evaluate_group(def, profile);
            for member in eval.members {
                if let Some((kind, key)) = group::split_ref(&member.member_id)
                    && kind == "node"
                    && !node_ids.iter().any(|x| x == key)
                {
                    node_ids.push(key.to_owned());
                }
            }
        } else {
            for id in &profile.node_order {
                if let Some(record) = profile.nodes.get(id)
                    && record.active()
                {
                    node_ids.push(id.clone());
                }
            }
        }
        if node_ids.is_empty() {
            return fail(
                envelope,
                "delay_spec_invalid",
                "node_ids",
                "err.delay_spec_invalid",
                &[],
            );
        }
        if node_ids.len() > MAX_DELAY_NODES {
            return fail(
                envelope,
                "delay_spec_invalid",
                "node_ids",
                "err.node_limit",
                &[("max", MAX_DELAY_NODES.to_string())],
            );
        }
        let mut jobs = VecDeque::new();
        for id in &node_ids {
            let Some(record) = profile.nodes.get(id) else {
                return fail(
                    envelope,
                    "delay_node_unavailable",
                    "node_ids",
                    "err.delay_node_unavailable",
                    &[],
                );
            };
            if !record.active() {
                return fail(
                    envelope,
                    "delay_node_unavailable",
                    "node_ids",
                    "err.delay_node_unavailable",
                    &[],
                );
            }
            if record.kind == "direct"
                || record
                    .object
                    .get("server")
                    .and_then(Value::as_str)
                    .is_none()
            {
                return fail(
                    envelope,
                    "delay_spec_invalid",
                    "node_ids",
                    "err.delay_node_unavailable",
                    &[],
                );
            }
            jobs.push_back((id.clone(), record.object.clone()));
        }
        self.batch_seq = self.batch_seq.saturating_add(1);
        let batch_id = format!("dl-{}-{}", self.state.global_revision, self.batch_seq);
        let (tx, rx) = mpsc::channel::<ProbeMsg>();
        let cancel = Arc::new(AtomicBool::new(false));
        let jobs = Arc::new(Mutex::new(jobs));
        let probe = active_probe();
        let timeout = Duration::from_millis(timeout_ms);
        let workers = MAX_DELAY_CONCURRENCY.min(node_ids.len());
        for _ in 0..workers {
            let jobs = Arc::clone(&jobs);
            let tx = tx.clone();
            let probe = Arc::clone(&probe);
            let cancel = Arc::clone(&cancel);
            std::thread::spawn(move || {
                loop {
                    if cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    let job = {
                        let mut guard = jobs.lock().unwrap_or_else(|e| e.into_inner());
                        guard.pop_front()
                    };
                    let Some((node_id, node)) = job else { break };
                    let outcome = probe.probe(&node, timeout);
                    if tx.send(ProbeMsg { node_id, outcome }).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        self.batches.push(DelayBatch {
            batch_id: batch_id.clone(),
            profile_id: profile_id.clone(),
            source_revision: profile.source_revision,
            module_revision: profile.module_revision,
            group,
            total: node_ids.len(),
            done: 0,
            status: "running".into(),
            cancel,
            rx,
        });
        self.trim_batches();
        ok_reply(
            envelope,
            None,
            Vec::new(),
            json!({
                "batch_id": batch_id,
                "profile_id": profile_id,
                "total": node_ids.len(),
                "status": "running",
                "timeout_ms": timeout_ms,
            }),
        )
    }

    fn trim_batches(&mut self) {
        let mut removable: Vec<usize> = self
            .batches
            .iter()
            .enumerate()
            .filter(|(_, b)| b.status != "running" && b.status != "queued")
            .map(|(i, _)| i)
            .collect();
        let excess_finished = removable.len().saturating_sub(MAX_BATCH_KEEP);
        removable.truncate(excess_finished);
        for index in removable.into_iter().rev() {
            self.batches.remove(index);
        }
    }

    fn handle_delay_cancel(&mut self, envelope: RequestEnvelope, payload: &Value) -> FeatureReply {
        let batch_id = payload.get("batch_id").and_then(Value::as_str);
        let mut found = Vec::new();
        for batch in &mut self.batches {
            if batch_id.is_none() || batch_id == Some(batch.batch_id.as_str()) {
                if batch.status == "running" || batch.status == "queued" {
                    batch.status = "cancelled".into();
                    batch.cancel.store(true, Ordering::SeqCst);
                }
                found.push(batch.batch_id.clone());
            }
        }
        if let Some(id) = batch_id
            && !found.iter().any(|x| x == id)
        {
            return fail(
                envelope,
                "batch_not_found",
                "batch_id",
                "err.batch_not_found",
                &[],
            );
        }
        // Mark cancellation before collecting so probes that landed earlier in
        // the same tick cannot be committed after the user cancelled them.
        self.drain_batches();
        ok_reply(
            envelope,
            None,
            Vec::new(),
            json!({"cancelled": true, "batch_ids": found}),
        )
    }

    /// Collect completed probes. Results are admitted only when the profile's
    /// source and module revisions still match the revisions captured at start.
    fn drain_batches(&mut self) {
        if self.batches.is_empty() {
            return;
        }
        let mut received: Vec<(usize, ProbeMsg)> = Vec::new();
        let mut closed = vec![false; self.batches.len()];
        for (index, batch) in self.batches.iter_mut().enumerate() {
            loop {
                match batch.rx.try_recv() {
                    Ok(msg) => received.push((index, msg)),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closed[index] = true;
                        break;
                    }
                }
            }
        }
        let mut next_state = self.state.clone();
        let mut statuses: Vec<(usize, String)> = Vec::new();
        let mut admitted: Vec<usize> = Vec::new();
        for (index, msg) in received {
            let batch = &self.batches[index];
            if batch.status != "running" {
                continue;
            }
            let Some(profile) = next_state.profiles.get_mut(&batch.profile_id) else {
                statuses.push((index, "stale".into()));
                continue;
            };
            if profile.source_revision != batch.source_revision
                || profile.module_revision != batch.module_revision
            {
                statuses.push((index, "stale".into()));
                continue;
            }
            let (status, delay_ms) = match msg.outcome {
                ProbeOutcome::Measured(ms) => ("measured", Some(ms)),
                ProbeOutcome::Timeout => ("timeout", None),
                ProbeOutcome::Failed => ("failed", None),
            };
            let record = DelayRecord {
                node_id: msg.node_id.clone(),
                batch_id: batch.batch_id.clone(),
                status: status.to_owned(),
                delay_ms,
                measured_at: now_ms(),
                profile_id: batch.profile_id.clone(),
                source_revision: batch.source_revision,
                module_revision: batch.module_revision,
            };
            profile.delay_results.insert(msg.node_id.clone(), record);
            admitted.push(index);
        }
        let mut admitted_counts = vec![0usize; self.batches.len()];
        if !admitted.is_empty() {
            if self.persist(&next_state).is_ok() {
                self.state = next_state;
                self.last_persist_error = None;
                for index in admitted {
                    admitted_counts[index] += 1;
                }
            } else {
                self.last_persist_error = Some("store_io".into());
                for index in admitted {
                    statuses.push((index, "failed".into()));
                }
            }
        }
        for (index, count) in admitted_counts.into_iter().enumerate() {
            if count > 0
                && let Some(batch) = self.batches.get_mut(index)
                && batch.status == "running"
            {
                batch.done = (batch.done + count).min(batch.total);
            }
        }
        for (index, batch) in self.batches.iter_mut().enumerate() {
            if batch.status == "running" {
                if batch.done >= batch.total {
                    batch.status = "completed".into();
                } else if closed[index] {
                    batch.status = "failed".into();
                }
            }
        }
        for (index, status) in statuses {
            if let Some(batch) = self.batches.get_mut(index)
                && (status == "failed" || batch.status == "running")
            {
                batch.status = status;
            }
        }
        self.trim_batches();
    }
    /// Snapshot is a sanitized, read-only projection. It never contains wire
    /// objects, source trees, composed trees, YAML, or credential values.
    pub fn composed_group_first_for_test(
        &mut self,
        profile_id: &str,
        group: &str,
    ) -> Option<String> {
        let _ = self.flush_dirty_composed();
        let profile = self.state.profiles.get(profile_id)?;
        let groups = profile.composed_tree.get("proxy-groups")?.as_array()?;
        let entry = groups
            .iter()
            .find(|g| g.get("name").and_then(Value::as_str) == Some(group))?;
        entry
            .get("proxies")?
            .as_array()?
            .first()?
            .as_str()
            .map(str::to_owned)
    }

    pub fn composed_export_for_test(&mut self, profile_id: &str) -> Option<Value> {
        let _ = self.flush_dirty_composed();
        let profile = self.state.profiles.get(profile_id)?;
        Some(json!({
            "tree": profile.composed_tree,
            "yaml": profile.composed_yaml,
            "digest": profile.composed_digest,
            "module_revision": profile.module_revision,
        }))
    }

    pub fn publication(
        &mut self,
        cmd: &FeatureCommand,
        default_label: &str,
    ) -> Option<clashlite_common::Draft> {
        if !self.base_revision_ok(&cmd.envelope)
            || cmd.envelope.cancelled
            || cmd.envelope.profile_id != self.state.active_profile
        {
            return None;
        }
        self.draft_for_active(default_label)
    }

    fn draft_for_active(&mut self, default_label: &str) -> Option<clashlite_common::Draft> {
        self.flush_dirty_composed().ok()?;
        let id = self.state.active_profile.as_deref()?;
        let p = self.state.profiles.get(id)?;
        if p.stage == "custom" && p.providers.is_empty() && !p.nodes.values().any(|n| n.active()) {
            return None;
        }
        let digest = super::model::sha256_hex(p.composed_yaml.as_bytes());
        if digest != p.composed_digest || p.composed_yaml.is_empty() {
            return None;
        }
        Some(clashlite_common::Draft {
            key: format!("nodes:{id}"),
            name: if p.stage == "custom" {
                p.name.clone()
            } else {
                format!("{} · {}", p.name, default_label)
            },
            yaml: p.composed_yaml.clone(),
            digest,
        })
    }

    pub fn snapshot_value(&mut self) -> Value {
        let _ = self.flush_dirty_composed();
        self.drain_batches();
        let active = self.state.active_profile.clone();
        let mut profiles = Vec::with_capacity(self.state.profiles.len());
        for (id, p) in &self.state.profiles {
            profiles.push(Self::profile_snapshot(
                id,
                p,
                active.as_deref(),
                &mut self.eval_cache,
                &self.batches,
            ));
        }
        let groups_unmanaged = self
            .state
            .active_profile
            .as_deref()
            .and_then(|id| self.state.profiles.get(id))
            .map(group::unmanaged_groups)
            .unwrap_or_default();
        let publish = active.as_deref().and_then(|id| {
            let outcome = self.publish_outcomes.get(id)?;
            let stale = self
                .state
                .profiles
                .get(id)
                .is_none_or(|p| p.composed_digest != outcome.digest);
            Some(json!({
                "profile_id": outcome.profile_id,
                "digest": outcome.digest,
                "ok": outcome.ok,
                "error": outcome.error,
                "at_ms": outcome.at_ms,
                "stale": stale,
            }))
        });
        let undo_delete = active.as_deref().and_then(|id| {
            let entry = self.last_delete_undo.as_ref()?;
            (entry.profile_id == id).then(|| {
                json!({
                    "profile_id": entry.profile_id,
                    "kind": entry.kind,
                    "label": entry.label,
                })
            })
        });
        json!({
            "schema_version": SCHEMA_VERSION,
            "initialized": self.initialized,
            "load_error": self.load_error,
            "persist_error": self.last_persist_error,
            "derived_error": self.derived_error,
            "global_revision": self.state.global_revision,
            "active_profile": self.state.active_profile,
            "publish": publish,
            "undo_delete": undo_delete,
            "profiles": profiles,
            "unmanaged_groups": groups_unmanaged,
            "node_kinds": localnode::kinds(),
            "capabilities": {
                "group_kinds": GROUP_KINDS,
                "strategies": STRATEGIES,
                "reserved_group_names": RESERVED_GROUP_NAMES,
                "builtin_members": BUILTIN_MEMBERS,
                "delay": {"min_timeout_ms": MIN_DELAY_TIMEOUT_MS, "max_timeout_ms": MAX_DELAY_TIMEOUT_MS, "max_nodes": MAX_DELAY_NODES, "concurrency": MAX_DELAY_CONCURRENCY},
            },
        })
    }

    fn profile_snapshot(
        id: &str,
        p: &Profile,
        active: Option<&str>,
        cache: &mut EvalCache,
        batches: &[DelayBatch],
    ) -> Value {
        let cache_fresh = cache
            .get(id)
            .is_some_and(|(rev, _)| *rev == p.module_revision);
        if !cache_fresh && let Ok((evals, _)) = compose::evaluate_all_groups(p) {
            cache.insert(id.to_owned(), (p.module_revision, evals));
        }
        let cached = cache
            .get(id)
            .filter(|(rev, _)| *rev == p.module_revision)
            .map(|(_, evals)| evals);
        let mut group_rows = Vec::new();
        for name in &p.group_order {
            let Some(def) = p.groups.get(name) else {
                continue;
            };
            let eval = cached
                .and_then(|evals| evals.get(name))
                .cloned()
                .unwrap_or_else(|| group::evaluate_group(def, p));
            let raw = serde_json::to_value(def).unwrap_or(Value::Null);
            let cycle = group::cycle_for_profile(p, Some(def));
            group_rows.push(json!({
                "name": def.name,
                "kind": def.kind,
                "def": raw,
                "capabilities": group::capabilities(&def.kind),
                "members": eval.members,
                "excluded": eval.excluded,
                "source_stats": eval.source_stats,
                "empty_reason": eval.empty_reason,
                "invalid": eval.invalid,
                "cycle": cycle,
                "has_auto_sources": def.has_auto_sources(),
            }));
        }
        // Include any stored group missing from group_order defensively.
        let mut nodes = Vec::new();
        for node_id in &p.node_order {
            let Some(r) = p.nodes.get(node_id) else {
                continue;
            };
            let spec = localnode::fields_for(&r.kind);
            let mut fields = Map::new();
            let known: BTreeSet<&str> = spec
                .as_ref()
                .map(|fs| fs.iter().map(|f| f.key).collect())
                .unwrap_or_default();
            for (key, value) in compose::masked_fields(&r.object) {
                if known.contains(key.as_str()) {
                    fields.insert(key, value);
                }
            }
            let unknown_keys: Vec<String> = r
                .object
                .as_object()
                .map(|m| {
                    m.keys()
                        .filter(|k| {
                            k.as_str() != "name"
                                && k.as_str() != "type"
                                && !known.contains(k.as_str())
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let delay = p
                .delay_results
                .get(node_id)
                .filter(|d| d.profile_id == p.profile_id && d.source_revision == p.source_revision && d.module_revision == p.module_revision)
                .map(|d| json!({"status": d.status, "delay_ms": d.delay_ms, "measured_at": d.measured_at, "batch_id": d.batch_id}));
            nodes.push(json!({
                "node_id": r.node_id,
                "name": r.name,
                "kind": r.kind,
                "kind_label_key": localnode::label_key(&r.kind),
                "origin": r.origin,
                "provider": r.provider,
                "region": r.region,
                "present": r.present,
                "deleted": r.deleted,
                "disabled": r.disabled,
                "active": r.active(),
                "local_override": r.origin == NodeOrigin::Local || p.local.edits.contains_key(node_id) || p.local.disabled.contains(node_id),
                "fingerprint": r.fp.chars().take(12).collect::<String>(),
                "fields": Value::Object(fields),
                "field_order": spec.map(|fs| fs.into_iter().map(|f| f.key).collect::<Vec<_>>()).unwrap_or_default(),
                "unknown_field_count": unknown_keys.len(),
                "unknown_field_keys": unknown_keys,
                "delay": delay,
            }));
        }
        let batch_rows: Vec<Value> = batches.iter().filter(|b| b.profile_id == p.profile_id).map(|b| json!({
            "batch_id": b.batch_id,
            "source_revision": b.source_revision,
            "module_revision": b.module_revision,
            "group": b.group,
            "total": b.total,
            "done": b.done,
            "status": b.status,
            "valid": b.source_revision == p.source_revision && b.module_revision == p.module_revision && b.status != "stale",
        })).collect();
        let local_delay_count = p
            .delay_results
            .values()
            .filter(|d| {
                d.source_revision == p.source_revision && d.module_revision == p.module_revision
            })
            .count();
        json!({
            "profile_id": p.profile_id,
            "name": p.name,
            "active": active == Some(id),
            "origin": p.origin,
            "stage": p.stage,
            "enhanced": p.enhanced,
            "network_planned": p.network_planned,
            "source_revision": p.source_revision,
            "module_revision": p.module_revision,
            "source_digest": p.source_digest,
            "source_binding": p.source_binding,
            "composed_digest": p.composed_digest,
            "providers": p.providers,
            "nodes": nodes,
            "node_count": p.nodes.values().filter(|r| r.active()).count(),
            "total_node_count": p.nodes.len(),
            "groups": group_rows,
            "group_count": p.groups.len(),
            "selections": p.selections,
            "rules": p.local_rules,
            "rules_editable": p
                .local_rules
                .iter()
                .map(|r| json!({
                    "kind": r.kind,
                    "value": r.value,
                    "target": localnode::rule_target_name(p, &r.target)
                        .unwrap_or_else(|| r.target.clone()),
                }))
                .collect::<Vec<_>>(),
            "local": {
                "added": p.local.added_order.len(),
                "edits": p.local.edits.len(),
                "disabled": p.local.disabled.len(),
                "deleted": p.local.deleted.len(),
            },
            "delay_results_count": local_delay_count,
            "delay_batches": batch_rows,
        })
    }

    fn build_plan(
        &self,
        intent: &str,
        payload: &Value,
        envelope: &RequestEnvelope,
    ) -> Result<Plan, Vec<Diagnostic>> {
        if !payload.is_object() {
            return Err(vec![error(
                "payload_invalid",
                "payload",
                "err.payload_invalid",
                &[],
            )]);
        }
        let mut next = self.state.clone();
        let base_revision = next.global_revision;
        let profile_id: Option<String>;
        let data: Value;
        let mut warnings: Vec<Diagnostic> = Vec::new();
        if intent == "compose" {
            let pid = payload
                .get("profile_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    vec![error(
                        "profile_id_missing",
                        "profile_id",
                        "err.profile_id_missing",
                        &[],
                    )]
                })?
                .to_owned();
            if let Some(expected) = envelope.profile_id.as_deref().filter(|s| !s.is_empty())
                && expected != pid
            {
                return Err(vec![error(
                    "invalid_action_context",
                    "profile_id",
                    "err.profile_id_mismatch",
                    &[],
                )]);
            }
            if payload["stage"] == "custom"
                && next
                    .profiles
                    .iter()
                    .any(|(id, p)| id != &pid && p.stage == "custom" && payload["name"] == p.name)
            {
                return Err(vec![error(
                    "duplicate_name",
                    "name",
                    "err.duplicate_profile",
                    &[],
                )]);
            }
            let outcome = compose::apply_candidate(&next, payload)?;
            let activate_flag = payload.get("activate").and_then(Value::as_bool);
            if activate_flag == Some(true) || next.active_profile.is_none() {
                next.active_profile = Some(pid.clone());
            }
            let profile = outcome.profile;
            let candidate = json!({
                "profile_id": profile.profile_id,
                "revision": profile.source_revision,
                "origin": profile.origin,
                "stage": profile.stage,
                "enhanced": profile.enhanced,
                "network_planned": profile.network_planned,
                // Returned candidates are self-contained: raw_yaml must describe the
                // recomputed tree so the candidate can be validated and reapplied.
                "raw_yaml": profile.composed_yaml.clone(),
                "tree": profile.composed_tree,
            });
            let summary = json!({
                "profile_id": profile.profile_id,
                "name": profile.name,
                "source_revision": profile.source_revision,
                "module_revision": profile.module_revision,
                "source_digest": profile.source_digest,
                "composed_digest": profile.composed_digest,
                "node_count": profile.nodes.values().filter(|r| r.active()).count(),
                "group_count": profile.groups.len(),
                "provider_count": profile.providers.len(),
            });
            let composed_yaml = profile.composed_yaml.clone();
            let composed_digest = profile.composed_digest.clone();
            next.profiles.insert(pid.clone(), profile);
            next.bump();
            data = json!({
                "profile": summary,
                "candidate": candidate,
                "composed_yaml": composed_yaml,
                "composed_digest": composed_digest,
            });
            warnings = outcome.warnings;
            profile_id = Some(pid);
        } else {
            let pid = self.resolve_profile_id(envelope, payload).ok_or_else(|| {
                vec![error(
                    "profile_id_mismatch",
                    "profile_id",
                    "err.profile_id_mismatch",
                    &[],
                )]
            })?;
            if !next.profiles.contains_key(&pid) {
                return Err(vec![error(
                    "profile_not_found",
                    "profile_id",
                    "err.profile_not_found",
                    &[("profile", pid.clone())],
                )]);
            }
            profile_id = Some(pid.clone());
            let profile = next
                .profiles
                .get_mut(&pid)
                .expect("profile existence checked");
            let mut bump_module = true;
            match intent {
                "group_save" => {
                    let raw = payload.get("group").unwrap_or(payload);
                    let check = group::check_group(raw, profile);
                    if super::diag::has_blocking(&check.diagnostics) {
                        return Err(check.diagnostics);
                    }
                    let def = check.def;
                    if def.name.trim().is_empty() {
                        return Err(vec![error(
                            "invalid_group_name",
                            "group.name",
                            "err.group_name_empty",
                            &[],
                        )]);
                    }
                    let old_name = payload
                        .get("old_name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(def.name.as_str())
                        .to_owned();
                    if old_name != def.name {
                        if !profile.groups.contains_key(&old_name) {
                            return Err(vec![error(
                                "group_not_found",
                                "old_name",
                                "err.group_not_found",
                                &[("name", old_name.clone())],
                            )]);
                        }
                        if profile.groups.contains_key(&def.name) {
                            return Err(vec![error(
                                "group_name_duplicate",
                                "group.name",
                                "err.group_name_duplicate",
                                &[("name", def.name.clone())],
                            )]);
                        }
                    }
                    let mut def = def;
                    if old_name != def.name {
                        for group in profile.groups.values_mut() {
                            if group.name == old_name {
                                continue;
                            }
                            rewrite_group_name_refs(group, &old_name, &def.name);
                        }
                        localnode::rewrite_rule_target(
                            profile,
                            &format!("g:{old_name}"),
                            &format!("g:{}", def.name),
                        );
                        profile.groups.remove(&old_name);
                        for name in &mut profile.group_order {
                            if *name == old_name {
                                *name = def.name.clone();
                            }
                        }
                        if let Some(mut rec) = profile.selections.remove(&old_name) {
                            rec.group = def.name.clone();
                            profile.selections.insert(def.name.clone(), rec);
                        }
                    }
                    def.sources.retain(
                        |s| !matches!(s, MemberSource::Hand { members } if members.is_empty()),
                    );
                    let existed = profile
                        .groups
                        .insert(def.name.clone(), def.clone())
                        .is_some();
                    if !profile.group_order.contains(&def.name) {
                        profile.group_order.push(def.name.clone());
                    }
                    if let Some(cycle) = group::cycle_for_profile(profile, None) {
                        return Err(vec![super::diag::blocking(
                            "group_cycle",
                            "group.sources",
                            "err.group_cycle",
                            &[("path", cycle.join(" -> "))],
                        )]);
                    }
                    let eval = group::evaluate_group(&def, profile);
                    let matched: usize = eval.source_stats.iter().map(|s| s.matched).sum();
                    data = json!({
                        "group": def.name,
                        "kind": def.kind,
                        "saved": true,
                        "updated": existed,
                        "renamed": old_name != def.name,
                        "matched": eval.members.iter().map(|m| m.name.clone()).collect::<Vec<_>>(),
                        "matched_total": matched,
                        "excluded": eval.excluded.iter().map(|e| e.name.clone()).collect::<Vec<_>>(),
                        "empty_reason": eval.empty_reason,
                    });
                }
                "group_duplicate" => {
                    let name = payload
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            vec![error(
                                "payload_invalid",
                                "name",
                                "err.candidate_field_missing",
                                &[("field", "name".into())],
                            )]
                        })?
                        .to_owned();
                    let Some(mut cloned) = profile.groups.get(&name).cloned() else {
                        return Err(vec![error(
                            "group_not_found",
                            "name",
                            "err.group_not_found",
                            &[("name", name.clone())],
                        )]);
                    };
                    let explicit = payload
                        .get("new_name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    let new_name = explicit.unwrap_or_else(|| next_group_copy_name(profile, &name));
                    if profile.groups.contains_key(&new_name)
                        || group::unmanaged_groups(profile)
                            .iter()
                            .any(|(n, _)| n == &new_name)
                    {
                        return Err(vec![error(
                            "group_name_duplicate",
                            "name",
                            "err.group_name_duplicate",
                            &[("name", new_name)],
                        )]);
                    }
                    if RESERVED_GROUP_NAMES.contains(&new_name.as_str()) {
                        return Err(vec![error(
                            "group_name_reserved",
                            "name",
                            "err.group_name_reserved",
                            &[("name", new_name)],
                        )]);
                    }
                    if profile.nodes.values().any(|r| r.name == new_name) {
                        return Err(vec![error(
                            "group_name_conflict",
                            "name",
                            "err.group_name_conflict",
                            &[("name", new_name)],
                        )]);
                    }
                    cloned.name = new_name.clone();
                    profile.groups.insert(new_name.clone(), cloned);
                    profile.group_order.push(new_name.clone());
                    data = json!({"group": new_name, "source": name, "duplicated": true});
                }
                "undo_delete" => {
                    let Some(entry) = self
                        .last_delete_undo
                        .as_ref()
                        .filter(|e| e.profile_id == profile.profile_id)
                    else {
                        return Err(vec![error(
                            "undo_delete_unavailable",
                            "undo_delete",
                            "err.undo_delete_unavailable",
                            &[],
                        )]);
                    };
                    let current_rev = profile.module_revision;
                    *profile = entry.before.clone();
                    profile.module_revision = current_rev;
                    data = json!({
                        "restored": true,
                        "kind": entry.kind,
                        "label": entry.label,
                    });
                }
                "group_delete" => {
                    let name = payload
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            vec![error(
                                "payload_invalid",
                                "name",
                                "err.candidate_field_missing",
                                &[("field", "name".into())],
                            )]
                        })?
                        .to_owned();
                    if !profile.groups.contains_key(&name) {
                        return Err(vec![error(
                            "group_not_found",
                            "name",
                            "err.group_not_found",
                            &[("name", name.clone())],
                        )]);
                    }
                    let mut referrers = Vec::new();
                    let rule_refs = localnode::rules_referencing_group(profile, &name);
                    for group in profile.groups.values() {
                        if group.name == name {
                            continue;
                        }
                        let refers =
                            group
                                .sources
                                .iter()
                                .chain(group.excludes.iter())
                                .any(|s| match s {
                                    MemberSource::Hand { members } => members
                                        .iter()
                                        .any(|m| m == &name || m == &format!("g:{name}")),
                                    _ => false,
                                });
                        if refers {
                            referrers.push(group.name.clone());
                        }
                    }
                    if rule_refs > 0 {
                        referrers.push(format!("rules:{rule_refs}"));
                    }
                    if !referrers.is_empty() {
                        return Err(vec![error(
                            "group_referenced",
                            "name",
                            "err.group_referenced",
                            &[("name", name.clone()), ("groups", referrers.join(", "))],
                        )]);
                    }
                    profile.groups.remove(&name);
                    profile.group_order.retain(|n| n != &name);
                    profile.selections.remove(&name);
                    data = json!({"group": name, "deleted": true});
                }
                "rules_save" => {
                    localnode::save_rules(profile, payload)?;
                    data = json!({"rules_count": profile.local_rules.len()});
                }
                "local_add" => {
                    let (node_id, mut extra) =
                        localnode::add_local_with_warnings(profile, payload)?;
                    warnings.append(&mut extra);
                    data = json!({"node_id": node_id});
                }
                "local_edit" => {
                    let mut extra = localnode::edit_node_with_warnings(profile, payload)?;
                    warnings.append(&mut extra);
                    data = json!({"node_id": payload.get("node_id").cloned().unwrap_or(Value::Null), "edited": true});
                }
                "local_duplicate" => {
                    let (node_id, mut extra) = localnode::duplicate_local_node(profile, payload)?;
                    warnings.append(&mut extra);
                    let name = profile
                        .nodes
                        .get(&node_id)
                        .map(|r| r.name.clone())
                        .unwrap_or_default();
                    data = json!({"node_id": node_id, "name": name, "duplicated": true});
                }
                "local_transition" => {
                    localnode::transition_node(profile, payload)?;
                    data = json!({"node_id": payload.get("node_id").cloned().unwrap_or(Value::Null), "transition": payload.get("transition").cloned().unwrap_or(Value::Null)});
                }
                "node_delete" => {
                    let node_id = payload
                        .get("node_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    if node_id.is_empty() {
                        return Err(vec![error(
                            "payload_invalid",
                            "node_id",
                            "err.candidate_field_missing",
                            &[("field", "node_id".into())],
                        )]);
                    }
                    let replacement = payload.get("replacement_node_id").and_then(Value::as_str);
                    let node_name = profile
                        .nodes
                        .get(&node_id)
                        .map(|r| r.name.clone())
                        .unwrap_or_default();
                    let mut affected_groups = localnode::groups_referencing_node(profile, &node_id);
                    let source_groups = super::group::unmanaged_groups(profile)
                        .into_iter()
                        .filter(|(_, members)| members.contains(&node_name))
                        .map(|(name, _)| name)
                        .collect::<Vec<_>>();
                    let affected_rules = localnode::rules_referencing_node(profile, &node_id);
                    let mut rewritten =
                        localnode::delete_node_with_replacement(profile, &node_id, replacement)?;
                    if replacement.is_some() {
                        rewritten += source_groups.len();
                    }
                    affected_groups.extend(source_groups);
                    let replacement_name = replacement
                        .and_then(|id| profile.nodes.get(id))
                        .map(|r| r.name.clone());
                    data = json!({
                        "node_id": node_id,
                        "node_name": node_name,
                        "deleted": true,
                        "references_rewritten": rewritten,
                        "affected_groups": affected_groups,
                        "affected_rules": affected_rules,
                        "replacement_name": replacement_name,
                    });
                }
                "bulk_apply" => {
                    let report = localnode::bulk_apply(profile, payload)?;
                    data = serde_json::to_value(report)
                        .map_err(|_| vec![error("internal", "bulk", "err.internal", &[])])?;
                }
                "selection_save" => {
                    bump_module = false;
                    let group_name = payload
                        .get("group")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    if group_name.is_empty() {
                        return Err(vec![error(
                            "payload_invalid",
                            "group",
                            "err.candidate_field_missing",
                            &[("field", "group".into())],
                        )]);
                    }
                    let Some(group_kind) = profile.groups.get(&group_name).map(|g| g.kind.clone())
                    else {
                        return Err(vec![error(
                            "group_not_found",
                            "group",
                            "err.group_not_found",
                            &[("name", group_name.clone())],
                        )]);
                    };
                    if payload.get("clear").and_then(Value::as_bool) == Some(true) {
                        profile.selections.remove(&group_name);
                        data = json!({"group": group_name, "cleared": true});
                    } else {
                        if group_kind != "select" {
                            return Err(vec![error(
                                "selection_auto_group",
                                "group",
                                "err.selection_auto_group",
                                &[("group", group_name.clone()), ("kind", group_kind)],
                            )]);
                        }
                        let member_id = payload
                            .get("member_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_owned();
                        if member_id.is_empty() {
                            return Err(vec![error(
                                "selection_invalid",
                                "member_id",
                                "err.selection_invalid",
                                &[],
                            )]);
                        }
                        let (evals, _) = compose::evaluate_all_groups(profile)?;
                        let eval = evals.get(&group_name).ok_or_else(|| {
                            vec![error(
                                "group_not_found",
                                "group",
                                "err.group_not_found",
                                &[("name", group_name.clone())],
                            )]
                        })?;
                        let Some(member) = eval.members.iter().find(|m| m.member_id == member_id)
                        else {
                            return Err(vec![error(
                                "selection_not_member",
                                "member_id",
                                "err.selection_not_member",
                                &[("name", member_id.clone()), ("group", group_name.clone())],
                            )]);
                        };
                        let rec = SelectionRecord {
                            group: group_name.clone(),
                            member_id: member.member_id.clone(),
                            member_name: member.name.clone(),
                            member_kind: member.kind.clone(),
                            state: SelectionState::Valid,
                        };
                        profile.selections.insert(group_name.clone(), rec);
                        data = json!({"group": group_name, "member_id": member_id, "saved": true});
                    }
                }
                other => {
                    return Err(vec![error(
                        "invalid_action_context",
                        "intent",
                        "err.invalid_action_context",
                        &[("action", other.to_owned())],
                    )]);
                }
            }
            if bump_module {
                profile.module_revision = profile.module_revision.saturating_add(1);
                profile.delay_results.clear();
                let rebuilt = compose::rebuild_after_edit(profile, &BTreeSet::new())?;
                warnings.extend(rebuilt);
            } else if !bump_module {
                // A change of first member rewrites composed outputs. Keep the
                // module revision stable so measured delays stay valid; the
                // interactive path has an equivalent cached fast path below.
                let rebuilt = compose::rebuild_after_edit(profile, &BTreeSet::new())?;
                warnings.extend(rebuilt);
            }
            next.bump();
        }
        let digest = plan_digest(base_revision, intent, payload, &data);
        Ok(Plan {
            next,
            profile_id,
            data,
            warnings,
            digest,
        })
    }

    fn capture_delete_undo(&self, intent: &str, plan: &Plan) -> Option<DeleteUndo> {
        if !matches!(intent, "node_delete" | "group_delete") {
            return None;
        }
        let pid = plan.profile_id.as_ref()?;
        let before = self.state.profiles.get(pid)?.clone();
        let (kind, label) = if intent == "node_delete" {
            (
                "node".to_owned(),
                plan.data
                    .get("node_name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
            )
        } else {
            (
                "group".to_owned(),
                plan.data
                    .get("group")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
            )
        };
        Some(DeleteUndo {
            profile_id: pid.clone(),
            kind,
            label,
            before,
        })
    }

    fn apply_delete_undo_transition(&mut self, intent: &str, pending: Option<DeleteUndo>) {
        if let Some(entry) = pending {
            self.last_delete_undo = Some(entry);
        } else if intent == "undo_delete" || intent == "compose" {
            self.last_delete_undo = None;
        }
    }
}

fn next_group_copy_name(profile: &Profile, base: &str) -> String {
    let unmanaged = group::unmanaged_groups(profile);
    for n in 1u32.. {
        let suffix = if n == 1 {
            " (copy)".to_owned()
        } else {
            format!(" (copy {n})")
        };
        let budget = super::model::MAX_GROUP_NAME_CHARS.saturating_sub(suffix.chars().count());
        let stem: String = base.chars().take(budget).collect();
        let candidate = format!("{}{}", stem.trim_end(), suffix);
        let taken = RESERVED_GROUP_NAMES.contains(&candidate.as_str())
            || profile.groups.contains_key(&candidate)
            || unmanaged.iter().any(|(u, _)| u == &candidate)
            || profile.nodes.values().any(|r| r.name == candidate);
        if !taken {
            return candidate;
        }
    }
    unreachable!()
}

struct Plan {
    next: ModuleState,
    profile_id: Option<String>,
    data: Value,
    warnings: Vec<Diagnostic>,
    digest: String,
}

fn rewrite_group_name_refs(group: &mut GroupDef, old_name: &str, new_name: &str) {
    let old_ref = format!("g:{old_name}");
    let new_ref = format!("g:{new_name}");
    for source in group.sources.iter_mut().chain(group.excludes.iter_mut()) {
        if let MemberSource::Hand { members } = source {
            for member in members.iter_mut() {
                if member == old_name || member == &old_ref {
                    *member = new_ref.clone();
                }
            }
        }
    }
}

fn plan_digest(base_revision: u64, intent: &str, payload: &Value, result: &Value) -> String {
    let input = format!(
        "{base_revision}\u{1f}{intent}\u{1f}{}\u{1f}{}",
        compose::canonical_json(payload),
        compose::canonical_json(result)
    );
    sha256_hex(input.as_bytes())
}
