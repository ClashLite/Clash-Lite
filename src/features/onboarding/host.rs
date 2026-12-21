//! Production onboarding adapter for the local profile and compatibility backends.
//!
//! Onboarding imports a profile, then asks the host adapter to make exactly that profile the
//! active catalog entry before reporting success. It never confirms a pending configuration or
//! changes proxy/TUN/DNS state. The journal keeps activation idempotent across retries.
use super::super::common::{
    Diagnostic, FeatureCommand, FeaturePhase, FeatureReply, RequestEnvelope, Severity,
};
use super::types::{
    ActivationTarget, Choice, CommitReport, HostError, LoopbackStatus, OnboardingHost,
    SourceCandidate, SourceKind, SourceRequest, UndoReport, ValidationProgress, ValidationReport,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const MAX_SOURCE_BYTES: u64 = 8 * 1024 * 1024;
const SUBSCRIPTION_CHOICE: &str = "subscription";

/// Narrow JSON seam over modules owned by other teams. The default implementation calls the
/// real crate::features backends; tests can inject a backend whose replies model failure paths.
pub(super) trait Backend: Send {
    fn profiles(&mut self, command: FeatureCommand) -> FeatureReply;
    fn compat(&mut self, command: FeatureCommand) -> FeatureReply;
    fn migration(&mut self, command: FeatureCommand) -> FeatureReply;
    /// Publish the imported profile and make it the active catalog entry. Production wiring lives
    /// in the service layer; without it onboarding must report `host_activation_unavailable`
    /// instead of claiming the profile is usable.
    fn activate(&mut self, target: &ActivationTarget) -> Result<(), HostError> {
        let _ = target;
        Err(HostError::new("host_activation_unavailable", true))
    }
    /// Deactivate one catalog entry before onboarding deletes it. Must be idempotent.
    fn deactivate(&mut self, profile_id: &str) -> Result<(), HostError> {
        let _ = profile_id;
        Err(HostError::new("host_activation_unavailable", true))
    }
    /// Remove exactly the onboarding-imported profile's staged catalog card.
    /// Implementations must match `profile:{profile_id}` only and must be idempotent;
    /// clearing every `profile:*` draft would delete older workbench cards.
    fn discard_draft(&mut self, profile_id: &str) -> Result<(), HostError> {
        let _ = profile_id;
        Err(HostError::new("host_draft_cleanup_unavailable", true))
    }
    /// Fetch a remote subscription URL and return its UTF-8 YAML body plus an
    /// optional display title derived from HTTP headers.
    fn fetch_url(&mut self, url: &str) -> Result<(String, Option<String>), HostError> {
        let _ = url;
        Err(HostError::new("host_url_fetch_failed", true))
    }
}

struct SystemBackend;

type ActivateHook = Arc<dyn Fn(&ActivationTarget) -> Result<(), HostError> + Send + Sync>;
type DeactivateHook = Arc<dyn Fn(&str) -> Result<(), HostError> + Send + Sync>;
type ServiceHooks = (ActivateHook, DeactivateHook);

static SERVICE_ACTIVATION: OnceLock<Mutex<Option<ServiceHooks>>> = OnceLock::new();

type DraftCleanup = Arc<dyn Fn(&str) -> Result<(), HostError> + Send + Sync>;
static SERVICE_DRAFT_CLEANUP: OnceLock<Mutex<Option<DraftCleanup>>> = OnceLock::new();

fn service_activation() -> &'static Mutex<Option<ServiceHooks>> {
    SERVICE_ACTIVATION.get_or_init(|| Mutex::new(None))
}

fn service_draft_cleanup() -> &'static Mutex<Option<DraftCleanup>> {
    SERVICE_DRAFT_CLEANUP.get_or_init(|| Mutex::new(None))
}

/// Installs the exact-draft cleanup hook used when onboarding undo must remove an
/// imported catalog card without touching other `profile:*` cards or the active item.
///
/// Minimal service wiring: dispatch an exact `profile:{id}` draft removal against
/// `catalog.discard_profile_draft(id)` (not `clear_active_profile_drafts`), never
/// confirming pending configuration or touching proxy/TUN/DNS state. Repeated calls
/// must be idempotent and preserve every other card.
pub(crate) fn install_service_draft_cleanup(cleanup: DraftCleanup) {
    *service_draft_cleanup()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(cleanup);
}

/// Installs the service-owned catalog publication transaction used by the production backend.
///
/// The service calls this after constructing its profile store and catalog. Both hooks must be
/// synchronous and transaction-safe: `activate` publishes exactly `target` (id, digest and
/// revision) and persists the active id; `deactivate` clears it if it is still the active one.
/// They must not confirm pending configuration or touch proxy/TUN/DNS state. Repeated calls are
/// allowed and replace the previous hooks; replacing them is how isolated service tests avoid
/// carrying global state between cases.
pub(crate) fn install_service_activation(activate: ActivateHook, deactivate: DeactivateHook) {
    *service_activation()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((activate, deactivate));
}

impl Backend for SystemBackend {
    fn profiles(&mut self, command: FeatureCommand) -> FeatureReply {
        crate::features::profiles::handle(command)
    }
    fn compat(&mut self, command: FeatureCommand) -> FeatureReply {
        crate::features::compat::handle(command)
    }
    fn migration(&mut self, command: FeatureCommand) -> FeatureReply {
        crate::features::migration::handle(command)
    }
    fn activate(&mut self, target: &ActivationTarget) -> Result<(), HostError> {
        let hook = service_activation()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(activate, _)| Arc::clone(activate));
        match hook {
            Some(activate) => activate(target),
            None => Err(HostError::new("host_activation_unavailable", true)),
        }
    }
    fn deactivate(&mut self, profile_id: &str) -> Result<(), HostError> {
        let hook = service_activation()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, deactivate)| Arc::clone(deactivate));
        match hook {
            Some(deactivate) => deactivate(profile_id),
            None => Err(HostError::new("host_activation_unavailable", true)),
        }
    }
    fn discard_draft(&mut self, profile_id: &str) -> Result<(), HostError> {
        let hook = service_draft_cleanup()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match hook {
            Some(cleanup) => cleanup(profile_id),
            None => Err(HostError::new("host_draft_cleanup_unavailable", true)),
        }
    }
    fn fetch_url(&mut self, url: &str) -> Result<(String, Option<String>), HostError> {
        use crate::features::profiles::core::DownloadSettings;
        use crate::features::profiles::transfer::{
            CurlTransport, TransferError, fetch_with_redirects, profile_title,
        };
        use std::sync::atomic::AtomicBool;

        let cancel = AtomicBool::new(false);
        let settings = DownloadSettings::default();
        let transport = CurlTransport;
        let fetched = fetch_with_redirects(&transport, url, &settings, None, None, &[], &cancel)
            .map_err(|e| match e {
                TransferError::TooLarge => HostError::new("host_file_too_large", false),
                _ => HostError::new("host_url_fetch_failed", true),
            })?;
        if (fetched.body.len() as u64) > MAX_SOURCE_BYTES {
            return Err(HostError::new("host_file_too_large", false));
        }
        let raw = String::from_utf8(fetched.body)
            .map_err(|_| HostError::new("host_file_not_utf8", false))?;
        let title = profile_title(&fetched.headers);
        Ok((raw, title))
    }
}

static DATA_DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
fn data_dir_cell() -> &'static Mutex<Option<PathBuf>> {
    DATA_DIR.get_or_init(|| Mutex::new(None))
}

/// Called by the engine at every init, after the service has selected the app data directory.
pub(super) fn configure(dir: &Path) {
    *data_dir_cell().lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
}

fn data_dir() -> Result<PathBuf, HostError> {
    data_dir_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| HostError::new("host_backend_unavailable", true))
}

fn request_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("onboarding-host-{seq:016x}-{now:x}")
}

fn envelope(profile_id: Option<String>, base_revision: u64) -> RequestEnvelope {
    RequestEnvelope::new(request_id(), profile_id, base_revision)
}

fn command(
    module: &str,
    action: &str,
    profile_id: Option<String>,
    base_revision: u64,
    payload: Value,
) -> FeatureCommand {
    FeatureCommand::new(module, action, envelope(profile_id, base_revision), payload)
}

use crate::features::common::sha256_hex;

fn code_of(reply: &FeatureReply) -> &str {
    reply
        .diagnostics
        .first()
        .map(|d| d.code.as_str())
        .unwrap_or("")
}

fn backend_unavailable() -> HostError {
    HostError::new("host_backend_unavailable", true)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum JournalState {
    Prepared,
    Imported,
    Undone,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct JournalImport {
    source_name: String,
    import_name: String,
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    imported_digest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MigrationJournal {
    input: String,
    selected: Vec<String>,
    loaded_digest: String,
    final_digest: String,
    applied: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Journal {
    schema: u32,
    tx_id: String,
    raw_sha256: String,
    import_name: String,
    prior_ids: Vec<String>,
    state: JournalState,
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    imported_digest: Option<String>,
    #[serde(default)]
    imports: Vec<JournalImport>,
    #[serde(default)]
    migration: Option<MigrationJournal>,
    /// True only after every imported profile was activated by the host adapter.
    #[serde(default)]
    activated: bool,
    /// The active profile before this transaction imported anything; restored on undo
    /// only when the imported profile is still the active one.
    #[serde(default)]
    prior_active: Option<String>,
    /// Original subscription URL when imported from `SourceKind::Url`.
    #[serde(default)]
    source_url: Option<String>,
}

#[derive(Clone, Debug)]
struct PreparedMigration {
    input: String,
    names: Vec<(String, String)>,
}

#[derive(Clone)]
struct Prepared {
    raw: String,
    fingerprint: String,
    source: SourceKind,
    source_url: Option<String>,
    migration: Option<PreparedMigration>,
}

struct CompatSnapshot;

pub(super) struct ProductionHost {
    backend: Box<dyn Backend>,
    candidates: HashMap<String, Prepared>,
}

impl Default for ProductionHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ProductionHost {
    pub(super) fn new() -> Self {
        Self {
            backend: Box::new(SystemBackend),
            candidates: HashMap::new(),
        }
    }

    #[cfg(test)]
    fn with_backend(backend: Box<dyn Backend>) -> Self {
        Self {
            backend,
            candidates: HashMap::new(),
        }
    }

    fn compat_snapshot(&mut self) -> Result<CompatSnapshot, HostError> {
        let reply = self
            .backend
            .compat(command("compat", "status", None, 0, json!({})));
        if !reply.ok || reply.data.get("initialized").and_then(Value::as_bool) != Some(true) {
            return Err(backend_unavailable());
        }
        if reply.data.get("state_error").is_some_and(|v| !v.is_null()) {
            return Err(HostError::new("host_backend_unavailable", false));
        }
        if reply.data.get("revision").and_then(Value::as_u64).is_none() {
            return Err(backend_unavailable());
        }
        if !matches!(
            reply.data.get("profile_id"),
            None | Some(Value::Null) | Some(Value::String(_))
        ) {
            return Err(backend_unavailable());
        }
        Ok(CompatSnapshot)
    }

    fn profile_records(&mut self) -> Result<Vec<Value>, HostError> {
        let reply = self
            .backend
            .profiles(command("profiles", "snapshot", None, 0, json!({})));
        if !reply.ok || reply.data.get("initialized").and_then(Value::as_bool) != Some(true) {
            return Err(backend_unavailable());
        }
        reply
            .data
            .get("records")
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(backend_unavailable)
    }

    fn activate_record(&mut self, profile_id: &str, digest: Option<&str>) -> Result<(), HostError> {
        let records = self.profile_records()?;
        let record = records
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(profile_id))
            .ok_or_else(|| HostError::new("host_profile_missing", false))?;
        if record.get("is_active").and_then(Value::as_bool) == Some(true) {
            return Ok(());
        }
        let target = ActivationTarget {
            profile_id: profile_id.to_string(),
            digest: record
                .get("digest")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| digest.map(str::to_string)),
            revision: record.get("revision").and_then(Value::as_u64).unwrap_or(1),
        };
        self.backend.activate(&target)
    }

    fn remember(&mut self, token: String, prepared: Prepared) {
        if self.candidates.len() >= 16 {
            self.candidates.clear();
        }
        self.candidates.insert(token, prepared);
    }

    fn prepared_for(&self, candidate: &SourceCandidate) -> Result<&Prepared, HostError> {
        let token = candidate
            .bridge
            .get("token")
            .and_then(Value::as_str)
            .ok_or_else(|| HostError::new("host_candidate_expired", false))?;
        let prepared = self
            .candidates
            .get(token)
            .ok_or_else(|| HostError::new("host_candidate_expired", false))?;
        if candidate.fingerprint != prepared.fingerprint || candidate.source != prepared.source {
            return Err(HostError::new("host_candidate_expired", false));
        }
        Ok(prepared)
    }

    fn host_dir(&self) -> Result<PathBuf, HostError> {
        data_dir().map(|d| d.join(".onboarding-host"))
    }

    fn preview_target(&self) -> Result<PathBuf, HostError> {
        Ok(self.host_dir()?.join("migration-preview.json"))
    }

    fn migration_status(&mut self) -> Result<Value, HostError> {
        let reply = self
            .backend
            .migration(command("migration", "status", None, 0, json!({})));
        if !reply.ok || reply.data.get("v").and_then(Value::as_u64) != Some(1) {
            return Err(backend_unavailable());
        }
        Ok(reply.data)
    }

    fn migration_wait(&mut self) -> Result<Value, HostError> {
        for _ in 0..2000 {
            let status = self.migration_status()?;
            if status.get("busy").and_then(Value::as_bool) != Some(true) {
                return Ok(status);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Err(HostError::new("host_migration_failed", true))
    }

    fn migration_load_to(&mut self, input: &str, target: &Path) -> Result<Value, HostError> {
        ensure_host_dir(self)?;
        let before = self.migration_status()?;
        if before.get("busy").and_then(Value::as_bool) == Some(true) {
            return Err(HostError::new("host_source_migration_busy", true));
        }
        if before.get("recovery_block").is_some_and(|v| !v.is_null()) {
            return Err(HostError::new("host_source_migration_busy", false));
        }
        let owned_root = self.host_dir()?;
        if let Some(existing) = before.get("target_path").and_then(Value::as_str)
            && !Path::new(existing).starts_with(&owned_root)
        {
            let plan_or_source = before.get("plan").is_some_and(|v| !v.is_null())
                || before.get("source_path").is_some_and(|v| !v.is_null());
            if plan_or_source {
                return Err(HostError::new("host_source_migration_busy", false));
            }
        }
        let revision = before
            .get("revision")
            .and_then(Value::as_u64)
            .ok_or_else(backend_unavailable)?;
        let reply = self.backend.migration(command(
            "migration",
            "load",
            None,
            revision,
            json!({ "source": input, "target": target.to_string_lossy() }),
        ));
        if !reply.ok {
            let code = code_of(&reply);
            return Err(HostError::new(
                if matches!(code, "busy" | "stale_revision") {
                    "host_source_migration_busy"
                } else {
                    "host_migration_failed"
                },
                matches!(code, "busy" | "stale_revision"),
            ));
        }
        let after = self.migration_wait()?;
        if after.get("last_error").is_some_and(|v| !v.is_null())
            || after
                .get("job")
                .and_then(|j| j.get("error"))
                .is_some_and(|v| !v.is_null())
        {
            return Err(HostError::new("host_migration_failed", false));
        }
        if after.get("plan").is_none_or(Value::is_null) {
            return Err(HostError::new("host_migration_failed", false));
        }
        Ok(after)
    }

    fn migration_select(&mut self, ids: &[String], selected: bool) -> Result<Value, HostError> {
        if ids.is_empty() {
            return self.migration_status();
        }
        let snapshot = self.migration_status()?;
        let revision = snapshot
            .get("revision")
            .and_then(Value::as_u64)
            .ok_or_else(backend_unavailable)?;
        let reply = self.backend.migration(command(
            "migration",
            "select",
            None,
            revision,
            json!({ "ids": ids, "selected": selected }),
        ));
        if !reply.ok {
            return Err(HostError::new("host_migration_failed", true));
        }
        self.migration_wait()
    }

    /// Select exactly the usable profiles, never prefs, DNS, enhancement flags or TUN settings.
    fn migration_prepare_selection(&mut self, snapshot: &Value) -> Result<Value, HostError> {
        let items = snapshot
            .pointer("/plan/items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let top: Vec<&Value> = items
            .iter()
            .filter(|i| {
                matches!(
                    i.get("kind").and_then(Value::as_str),
                    Some("profile" | "prefs" | "dns")
                )
            })
            .collect();
        let all_ids: Vec<String> = top
            .iter()
            .filter_map(|i| i["id"].as_str().map(str::to_string))
            .collect();
        let usable_profiles: Vec<String> = top
            .iter()
            .filter(|i| i["kind"] == "profile" && migration_item_usable(i))
            .filter_map(|i| i["id"].as_str().map(str::to_string))
            .collect();
        let _ = self.migration_select(&all_ids, false)?;
        self.migration_select(&usable_profiles, true)
    }

    fn migration_sync_selection(
        &mut self,
        selected: &[String],
    ) -> Result<(Value, bool), HostError> {
        let snapshot = self.migration_status()?;
        let plan = snapshot
            .get("plan")
            .filter(|p| p.is_object())
            .ok_or_else(|| HostError::new("host_candidate_expired", false))?;
        let items = plan
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| HostError::new("host_candidate_expired", false))?;
        let top: Vec<&Value> = items
            .iter()
            .filter(|i| {
                matches!(
                    i.get("kind").and_then(Value::as_str),
                    Some("profile" | "prefs" | "dns")
                )
            })
            .collect();
        let usable_profiles: Vec<String> = top
            .iter()
            .filter(|i| i["kind"] == "profile" && migration_item_usable(i))
            .filter_map(|i| i["id"].as_str().map(str::to_string))
            .collect();
        if selected
            .iter()
            .any(|id| !usable_profiles.iter().any(|u| u == id))
        {
            return Err(HostError::new("host_selected_mismatch", false));
        }
        let all_ids: Vec<String> = top
            .iter()
            .filter_map(|i| i["id"].as_str().map(str::to_string))
            .collect();
        let _ = self.migration_select(&all_ids, false)?;
        let wanted: Vec<String> = usable_profiles
            .iter()
            .filter(|id| selected.iter().any(|s| s == *id))
            .cloned()
            .collect();
        let after = self.migration_select(&wanted, true)?;
        let ready = after
            .pointer("/plan/ready")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && !wanted.is_empty();
        Ok((after, ready))
    }

    fn tx_path(&self, tx_id: &str) -> Result<PathBuf, HostError> {
        Ok(self
            .host_dir()?
            .join(format!("{}.json", sha256_hex(tx_id.as_bytes()))))
    }

    fn stage_path(&self, tx_id: &str) -> Result<PathBuf, HostError> {
        Ok(self
            .host_dir()?
            .join(format!("{}.yaml", sha256_hex(tx_id.as_bytes()))))
    }
}

fn diagnostic_from(reply: &FeatureReply) -> Vec<Diagnostic> {
    reply.diagnostics.clone()
}

fn has_blocking(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|d| matches!(d.severity, Severity::Error | Severity::Blocking))
}

fn ensure_blocking(diagnostics: &mut Vec<Diagnostic>, code: &str) {
    if !has_blocking(diagnostics) {
        let mut d = Diagnostic::new(code, "", Severity::Blocking, code);
        d.needs_user = true;
        diagnostics.push(d);
    }
}

impl OnboardingHost for ProductionHost {
    fn discard_transaction(&mut self, tx_id: &str) -> Result<(), HostError> {
        for path in [self.tx_path(tx_id)?, self.stage_path(tx_id)?] {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(HostError::new("host_journal_failed", true)),
            }
        }
        Ok(())
    }

    fn preview(&mut self, request: &SourceRequest) -> Result<SourceCandidate, HostError> {
        if !matches!(request.source, SourceKind::GenericYaml | SourceKind::Url) {
            return self.preview_migration(request);
        }
        let input = request.input.as_deref().unwrap_or("").trim();
        let (raw, display, source_url) = if request.source == SourceKind::Url {
            let parsed = url::Url::parse(input)
                .ok()
                .filter(|u| {
                    matches!(u.scheme(), "http" | "https")
                        && u.host_str().is_some_and(|h| !h.is_empty())
                        && !input.chars().any(|c| c.is_control() || c.is_whitespace())
                })
                .ok_or_else(|| HostError::new("host_url_invalid", false))?;
            let (raw, title) = self.backend.fetch_url(parsed.as_str())?;
            if (raw.len() as u64) > MAX_SOURCE_BYTES {
                return Err(HostError::new("host_file_too_large", false));
            }
            let display = title
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    parsed
                        .path_segments()
                        .and_then(|mut segs| segs.rfind(|s| !s.is_empty()))
                        .map(str::to_string)
                })
                .or_else(|| parsed.host_str().map(str::to_string))
                .unwrap_or_else(|| "subscription.yaml".to_string());
            (raw, display, Some(parsed.to_string()))
        } else {
            let path = Path::new(input);
            let meta = fs::metadata(path).map_err(|e| {
                let code = if e.kind() == std::io::ErrorKind::NotFound {
                    "host_file_not_found"
                } else {
                    "host_file_unreadable"
                };
                HostError::new(code, false)
            })?;
            if !meta.is_file() {
                return Err(HostError::new("host_file_not_file", false));
            }
            if meta.len() > MAX_SOURCE_BYTES {
                return Err(HostError::new("host_file_too_large", false));
            }
            let bytes =
                fs::read(path).map_err(|_| HostError::new("host_file_unreadable", false))?;
            let raw = String::from_utf8(bytes)
                .map_err(|_| HostError::new("host_file_not_utf8", false))?;
            let display = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "onboarding.yaml".to_string());
            (raw, display, None)
        };
        let fingerprint = sha256_hex(raw.as_bytes());
        let mut name: String = display
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(100)
            .collect();
        if name.is_empty() {
            name = "onboarding.yaml".into();
        }
        let reply =
            self.backend
                .compat(command("compat", "parse", None, 0, json!({ "yaml": raw })));
        let diagnostics = diagnostic_from(&reply);
        let blocked = reply
            .data
            .get("blocked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let needs_confirmation = reply
            .data
            .get("needs_confirmation")
            .is_some_and(|v| match v {
                Value::Array(a) => !a.is_empty(),
                Value::Bool(b) => *b,
                _ => false,
            });
        let mut all_diagnostics = diagnostics;
        let usable = reply.ok && !blocked && !needs_confirmation;
        if !usable {
            ensure_blocking(
                &mut all_diagnostics,
                if needs_confirmation {
                    "compat_confirmation_required"
                } else {
                    "compat_parse_failed"
                },
            );
        }
        let token = format!(
            "src-{}-{}-{}",
            request_id(),
            fingerprint.chars().take(16).collect::<String>(),
            self.candidates.len()
        );
        let choice = Choice {
            id: SUBSCRIPTION_CHOICE.into(),
            label: SUBSCRIPTION_CHOICE.into(),
            detail: String::new(),
            category: super::types::Category::Subscription,
            default_selected: usable,
            danger: false,
            disabled: !usable,
            requires: Vec::new(),
            takeover: false,
        };
        self.remember(
            token.clone(),
            Prepared {
                raw,
                fingerprint: fingerprint.clone(),
                source: request.source,
                source_url,
                migration: None,
            },
        );
        Ok(SourceCandidate {
            name,
            source: request.source,
            bridge: json!({ "token": token }),
            revision: 1,
            fingerprint,
            choices: vec![choice],
            diagnostics: all_diagnostics,
            snapshot_only: true,
            takeover_available: false,
        })
    }

    fn validate(
        &mut self,
        candidate: &SourceCandidate,
        selected: &[String],
        progress: &mut dyn FnMut(ValidationProgress),
    ) -> Result<ValidationReport, HostError> {
        let prepared: Prepared = (*self.prepared_for(candidate)?).clone();
        if prepared.migration.is_some() {
            return self.validate_migration(&prepared, selected, progress);
        }
        let raw = prepared.raw.clone();
        if selected.len() != 1 || selected.first().map(String::as_str) != Some(SUBSCRIPTION_CHOICE)
        {
            return Err(HostError::new("host_selected_mismatch", false));
        }
        let mut phases = vec![ValidationProgress {
            phase: FeaturePhase::Parse,
            label: "parse".into(),
            checked: 1,
            total: Some(2),
        }];
        progress(phases[0].clone());
        // Preflight must be read-only: compat "parse" only screens the candidate. "finalize" would
        // overwrite persisted options and leave a pending candidate, so onboarding never calls it.
        let _ = self.compat_snapshot()?;
        let reply =
            self.backend
                .compat(command("compat", "parse", None, 0, json!({ "yaml": raw })));
        let blocked = reply
            .data
            .get("blocked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let needs_confirmation = reply
            .data
            .get("needs_confirmation")
            .is_some_and(|v| match v {
                Value::Array(a) => !a.is_empty(),
                Value::Bool(b) => *b,
                _ => false,
            });
        let passed = reply.ok && !blocked && !needs_confirmation;
        phases.push(ValidationProgress {
            phase: FeaturePhase::Validate,
            label: "validate".into(),
            checked: 2,
            total: Some(2),
        });
        progress(phases[1].clone());
        let mut diagnostics = diagnostic_from(&reply);
        if passed {
            if let Some(d) = diagnostics
                .iter_mut()
                .find(|d| matches!(d.severity, Severity::Error | Severity::Blocking))
            {
                d.severity = Severity::Warning;
            }
        } else if !has_blocking(&diagnostics) {
            ensure_blocking(&mut diagnostics, "host_validation_failed");
        }
        let _ = prepared.fingerprint;
        Ok(ValidationReport {
            passed,
            checked: 2,
            total: Some(2),
            phases,
            diagnostics,
            loopback: LoopbackStatus::NotChecked,
        })
    }

    fn commit(
        &mut self,
        tx_id: &str,
        candidate: &SourceCandidate,
        selected: &[String],
    ) -> Result<CommitReport, HostError> {
        let prepared: Prepared = (*self.prepared_for(candidate)?).clone();
        if prepared.migration.is_some() {
            return self.commit_migration(tx_id, &prepared, selected);
        }
        if selected.len() != 1 || selected.first().map(String::as_str) != Some(SUBSCRIPTION_CHOICE)
        {
            return Err(HostError::new("host_selected_mismatch", false));
        }
        if let Some(journal) = load_journal(self, tx_id)? {
            if journal.raw_sha256 != prepared.fingerprint {
                return Err(HostError::new("host_transaction_conflict", false));
            }
            match journal.state {
                JournalState::Imported => return self.activate_single_import(journal),
                JournalState::Undone => {
                    return Err(HostError::new("host_transaction_undone", false));
                }
                JournalState::Prepared => return self.finish_import(&journal),
            }
        }
        let records = self.profile_records()?;
        let prior_ids: Vec<String> = records
            .iter()
            .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        let prior_active = active_record_id(&records);
        let journal = Journal {
            schema: 1,
            tx_id: tx_id.to_string(),
            raw_sha256: prepared.fingerprint.clone(),
            import_name: import_name(candidate, tx_id),
            prior_ids,
            state: JournalState::Prepared,
            profile_id: None,
            imported_digest: None,
            imports: Vec::new(),
            migration: None,
            activated: false,
            prior_active,
            source_url: prepared.source_url.clone(),
        };
        write_stage(self, tx_id, &prepared.raw)?;
        if save_journal(self, &journal).is_err() {
            return Err(HostError::new("host_journal_failed", true));
        }
        self.finish_import(&journal)
    }

    fn resume(&mut self, tx_id: &str) -> Result<CommitReport, HostError> {
        self.retry(tx_id)
    }

    fn retry(&mut self, tx_id: &str) -> Result<CommitReport, HostError> {
        let journal = load_journal(self, tx_id)?
            .ok_or_else(|| HostError::new("host_transaction_lost", false))?;
        match journal.state {
            JournalState::Imported if journal.migration.is_some() => {
                self.activate_migration_imports(journal)
            }
            JournalState::Imported => self.activate_single_import(journal),
            JournalState::Undone => Err(HostError::new("host_transaction_undone", false)),
            JournalState::Prepared if journal.migration.is_some() => {
                self.resume_migration(&journal)
            }
            JournalState::Prepared => self.finish_import(&journal),
        }
    }

    fn undo(&mut self, tx_id: &str) -> Result<UndoReport, HostError> {
        let mut journal = load_journal(self, tx_id)?
            .ok_or_else(|| HostError::new("host_transaction_not_imported", false))?;
        if journal.state == JournalState::Undone {
            return Ok(UndoReport {
                undone: 0,
                restore_failed: false,
            });
        }
        if journal.migration.is_some() {
            return self.undo_migration(&journal);
        }
        let Some(profile_id) = journal.profile_id.clone() else {
            return Err(HostError::new("host_transaction_not_imported", false));
        };
        let records = self.profile_records()?;
        let record = records
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(profile_id.as_str()))
            .cloned();
        let was_active = record
            .as_ref()
            .and_then(|r| r.get("is_active"))
            .and_then(Value::as_bool)
            == Some(true);
        if was_active {
            self.backend.deactivate(&profile_id)?;
        }
        if record.is_some() {
            let reply = self.backend.profiles(command(
                "profiles",
                "delete",
                None,
                0,
                json!({ "id": profile_id }),
            ));
            if !reply.ok && !matches!(code_of(&reply), "record.not_found" | "profile_not_found") {
                if was_active {
                    let digest = journal.imported_digest.as_deref();
                    if self.activate_record(&profile_id, digest).is_err() {
                        return Err(HostError::new("host_undo_restore_failed", true));
                    }
                }
                return Err(HostError::new("host_profile_delete_failed", true));
            }
        }
        // Remove only the card created for this import. Never use a catalog-wide
        // `clear_active_profile_drafts`: older `profile:*` cards must survive even
        // when the host has switched the active entry elsewhere.
        if self.backend.discard_draft(&profile_id).is_err() {
            let _ = self.restore_preimage(&journal);
            return Err(HostError::new("host_draft_cleanup_failed", true));
        }
        // Restore the pre-import active profile only if the imported profile was
        // still the active one (i.e. it was deactivated above). If the user or the
        // host switched to another active entry, leave that newer choice alone.
        self.restore_preimage(&journal)?;
        journal.state = JournalState::Undone;
        journal.activated = false;
        save_journal(self, &journal)?;
        let _ = fs::remove_file(self.stage_path(tx_id)?);
        Ok(UndoReport {
            undone: u32::from(record.is_some()),
            restore_failed: false,
        })
    }
}

impl ProductionHost {
    fn finish_import(&mut self, journal: &Journal) -> Result<CommitReport, HostError> {
        // Reconcile a profile written just before a crash, before the journal could record its id.
        let records = self.profile_records()?;
        if let Some(record) = records.iter().find(|r| {
            r.get("name").and_then(Value::as_str) == Some(journal.import_name.as_str())
                && r.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !journal.prior_ids.iter().any(|p| p == id))
        }) {
            let mut done = journal.clone();
            done.profile_id = record.get("id").and_then(Value::as_str).map(str::to_string);
            done.imported_digest = record
                .get("digest")
                .and_then(Value::as_str)
                .map(str::to_string);
            done.state = JournalState::Imported;
            save_journal(self, &done)?;
            let _ = fs::remove_file(self.stage_path(&journal.tx_id)?);
            return self.activate_single_import(done);
        }
        let stage = self.stage_path(&journal.tx_id)?;
        let raw = fs::read_to_string(&stage)
            .map_err(|_| HostError::new("host_transaction_lost", false))?;
        if sha256_hex(raw.as_bytes()) != journal.raw_sha256 {
            return Err(HostError::new("host_journal_corrupt", false));
        }
        let reply = self.backend.profiles(command(
            "profiles",
            "import",
            None,
            0,
            json!({ "source": "content", "content": raw, "name": journal.import_name }),
        ));
        if !reply.ok {
            return Err(HostError::new("host_profile_import_failed", true));
        }
        let id = reply
            .data
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| HostError::new("host_profile_import_failed", true))?;
        if let Some(url) = journal.source_url.as_deref() {
            let _ = self.backend.profiles(command(
                "profiles",
                "set_link",
                Some(id.clone()),
                0,
                json!({ "id": id, "url": url }),
            ));
        }
        let mut done = journal.clone();
        done.profile_id = Some(id);
        done.imported_digest = reply
            .data
            .get("digest")
            .and_then(Value::as_str)
            .map(str::to_string);
        done.state = JournalState::Imported;
        save_journal(self, &done)?;
        let _ = fs::remove_file(&stage);
        self.activate_single_import(done)
    }

    /// Activation is a separate idempotent step after the journal records `Imported`; a failure
    /// leaves the imported record for `retry` to activate without importing it again.
    fn activate_single_import(&mut self, journal: Journal) -> Result<CommitReport, HostError> {
        if journal.activated {
            return Ok(report_for(&journal));
        }
        let id = journal
            .profile_id
            .as_deref()
            .ok_or_else(|| HostError::new("host_transaction_not_imported", false))?;
        self.activate_record(id, journal.imported_digest.as_deref())?;
        let mut done = journal;
        done.activated = true;
        save_journal(self, &done)?;
        Ok(report_for(&done))
    }

    fn activate_migration_imports(&mut self, journal: Journal) -> Result<CommitReport, HostError> {
        if journal.activated {
            return Ok(report_for(&journal));
        }
        for import in &journal.imports {
            let id = import
                .profile_id
                .as_deref()
                .ok_or_else(|| HostError::new("host_transaction_not_imported", false))?;
            self.activate_record(id, import.imported_digest.as_deref())?;
        }
        let mut done = journal;
        done.activated = true;
        save_journal(self, &done)?;
        Ok(report_for(&done))
    }
}

impl ProductionHost {
    fn preview_migration(&mut self, request: &SourceRequest) -> Result<SourceCandidate, HostError> {
        let input = request.input.as_deref().unwrap_or("").trim().to_string();
        let path = Path::new(&input);
        let meta = fs::metadata(path).map_err(|e| {
            let code = if e.kind() == std::io::ErrorKind::NotFound {
                "host_file_not_found"
            } else {
                "host_file_unreadable"
            };
            HostError::new(code, false)
        })?;
        if !meta.is_file() && !meta.is_dir() {
            return Err(HostError::new("host_file_not_file", false));
        }
        if meta.is_file() && meta.len() > MAX_SOURCE_BYTES {
            return Err(HostError::new("host_file_too_large", false));
        }
        let target = self.preview_target()?;
        let loaded = self.migration_load_to(&input, &target)?;
        let snapshot = self.migration_prepare_selection(&loaded)?;
        let plan = snapshot
            .get("plan")
            .filter(|p| p.is_object())
            .ok_or_else(|| HostError::new("host_migration_failed", false))?;
        let fingerprint = plan
            .get("source_fp")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(backend_unavailable)?
            .to_string();
        let items = plan
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut choices = Vec::new();
        let mut names = Vec::new();
        let mut blocked_profiles = 0usize;
        for item in items
            .iter()
            .filter(|i| i.get("kind").and_then(Value::as_str) == Some("profile"))
        {
            let Some(id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            let usable = migration_item_usable(item);
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id)
                .to_string();
            if usable {
                names.push((id.to_string(), name.clone()));
            } else {
                blocked_profiles += 1;
            }
            choices.push(Choice {
                id: id.to_string(),
                label: name,
                detail: String::new(),
                category: super::types::Category::Subscription,
                default_selected: usable
                    && item
                        .get("selected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                danger: false,
                disabled: !usable,
                requires: Vec::new(),
                takeover: false,
            });
        }
        let ready = plan.get("ready").and_then(Value::as_bool).unwrap_or(false);
        let mut diagnostics = Vec::new();
        if blocked_profiles > 0 {
            diagnostics.push(Diagnostic::new(
                "migration_profile_unavailable",
                "",
                Severity::Warning,
                "migration_profile_unavailable",
            ));
        }
        if names.is_empty() {
            ensure_blocking(&mut diagnostics, "migration_no_profiles");
        } else if !ready {
            ensure_blocking(&mut diagnostics, "migration_plan_not_ready");
        }
        let display = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "onboarding-migration".to_string());
        let name: String = display
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(100)
            .collect();
        let name = if name.is_empty() {
            "onboarding-migration".to_string()
        } else {
            name
        };
        let token = format!(
            "src-{}-{}-{}",
            request_id(),
            fingerprint.chars().take(16).collect::<String>(),
            self.candidates.len()
        );
        self.remember(
            token.clone(),
            Prepared {
                raw: String::new(),
                fingerprint: fingerprint.clone(),
                source: request.source,
                source_url: None,
                migration: Some(PreparedMigration { input, names }),
            },
        );
        Ok(SourceCandidate {
            name,
            source: request.source,
            bridge: json!({ "token": token }),
            revision: 1,
            fingerprint,
            choices,
            diagnostics,
            snapshot_only: true,
            takeover_available: false,
        })
    }

    fn migration_plan_matches(&mut self, prepared: &Prepared) -> Result<Value, HostError> {
        let snapshot = self.migration_status()?;
        let target = self.preview_target()?;
        let same_source = snapshot.pointer("/plan/source_fp").and_then(Value::as_str)
            == Some(prepared.fingerprint.as_str());
        let same_target = snapshot
            .get("target_path")
            .and_then(Value::as_str)
            .is_some_and(|t| Path::new(t) == target.as_path());
        if snapshot.get("busy").and_then(Value::as_bool) == Some(true)
            || !same_source
            || !same_target
        {
            return Err(HostError::new("host_candidate_expired", false));
        }
        Ok(snapshot)
    }

    fn validate_migration(
        &mut self,
        prepared: &Prepared,
        selected: &[String],
        progress: &mut dyn FnMut(ValidationProgress),
    ) -> Result<ValidationReport, HostError> {
        let _ = self.migration_plan_matches(prepared)?;
        progress(ValidationProgress {
            phase: FeaturePhase::Parse,
            label: "parse".into(),
            checked: 1,
            total: Some(2),
        });
        let (snapshot, ready) = self.migration_sync_selection(selected)?;
        progress(ValidationProgress {
            phase: FeaturePhase::Validate,
            label: "validate".into(),
            checked: 2,
            total: Some(2),
        });
        let mut diagnostics = Vec::new();
        if !ready {
            ensure_blocking(
                &mut diagnostics,
                if selected.is_empty() {
                    "migration_no_selection"
                } else {
                    "migration_plan_not_ready"
                },
            );
        }
        let _ = snapshot;
        Ok(ValidationReport {
            passed: ready,
            checked: 2,
            total: Some(2),
            phases: vec![
                ValidationProgress {
                    phase: FeaturePhase::Parse,
                    label: "parse".into(),
                    checked: 1,
                    total: Some(2),
                },
                ValidationProgress {
                    phase: FeaturePhase::Validate,
                    label: "validate".into(),
                    checked: 2,
                    total: Some(2),
                },
            ],
            diagnostics,
            loopback: LoopbackStatus::NotChecked,
        })
    }

    fn commit_migration(
        &mut self,
        tx_id: &str,
        prepared: &Prepared,
        selected: &[String],
    ) -> Result<CommitReport, HostError> {
        let Some(migration) = prepared.migration.as_ref() else {
            return Err(HostError::new("host_transaction_lost", false));
        };
        if let Some(journal) = load_journal(self, tx_id)? {
            if journal.migration.is_none() || journal.raw_sha256 != prepared.fingerprint {
                return Err(HostError::new("host_transaction_conflict", false));
            }
            return match journal.state {
                JournalState::Imported => self.activate_migration_imports(journal),
                JournalState::Undone => Err(HostError::new("host_transaction_undone", false)),
                JournalState::Prepared => self.resume_migration(&journal),
            };
        }
        let _ = self.migration_plan_matches(prepared)?;
        let (snapshot, ready) = self.migration_sync_selection(selected)?;
        if !ready {
            return Err(HostError::new("host_validation_failed", false));
        }
        let final_digest = snapshot
            .pointer("/plan/digest")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let target = self.tx_target(tx_id)?;
        let _ = fs::remove_file(&target);
        let loaded = self.migration_load_to(&migration.input, &target)?;
        let loaded = self.migration_prepare_selection(&loaded)?;
        let loaded_digest = loaded
            .pointer("/plan/digest")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let (final_snapshot, ready) = self.migration_sync_selection(selected)?;
        if !ready
            || final_snapshot
                .pointer("/plan/digest")
                .and_then(Value::as_str)
                != Some(final_digest.as_str())
        {
            return Err(HostError::new("host_candidate_expired", false));
        }
        let mut imports = Vec::new();
        for (index, id) in selected.iter().enumerate() {
            let Some((_, name)) = migration.names.iter().find(|(item_id, _)| item_id == id) else {
                return Err(HostError::new("host_selected_mismatch", false));
            };
            imports.push(JournalImport {
                source_name: name.clone(),
                import_name: migration_import_name(name, tx_id, index),
                profile_id: None,
                imported_digest: None,
            });
        }
        let records = self.profile_records()?;
        let prior_ids: Vec<String> = records
            .iter()
            .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        let prior_active = active_record_id(&records);
        let mut journal = Journal {
            schema: 1,
            tx_id: tx_id.to_string(),
            raw_sha256: prepared.fingerprint.clone(),
            import_name: String::new(),
            prior_ids,
            state: JournalState::Prepared,
            profile_id: None,
            imported_digest: None,
            imports,
            migration: Some(MigrationJournal {
                input: migration.input.clone(),
                selected: selected.to_vec(),
                loaded_digest,
                final_digest,
                applied: false,
            }),
            activated: false,
            prior_active,
            source_url: None,
        };
        if save_journal(self, &journal).is_err() {
            let _ = fs::remove_file(&target);
            return Err(HostError::new("host_journal_failed", true));
        }
        self.migration_apply(&mut journal)?;
        self.finish_migration_imports(&journal)
    }

    fn tx_target(&self, tx_id: &str) -> Result<PathBuf, HostError> {
        Ok(self
            .host_dir()?
            .join(format!("migration-{}.json", sha256_hex(tx_id.as_bytes()))))
    }

    fn migration_restore_selection(&mut self, journal: &Journal) -> Result<Value, HostError> {
        let Some(migration) = journal.migration.as_ref() else {
            return Err(HostError::new("host_transaction_lost", false));
        };
        let target = self.tx_target(&journal.tx_id)?;
        let loaded = self.migration_load_to(&migration.input, &target)?;
        let loaded = self.migration_prepare_selection(&loaded)?;
        if loaded.pointer("/plan/digest").and_then(Value::as_str)
            != Some(migration.loaded_digest.as_str())
        {
            return Err(HostError::new("host_candidate_expired", false));
        }
        let (snapshot, ready) = self.migration_sync_selection(&migration.selected)?;
        if !ready
            || snapshot.pointer("/plan/digest").and_then(Value::as_str)
                != Some(migration.final_digest.as_str())
        {
            return Err(HostError::new("host_candidate_expired", false));
        }
        Ok(snapshot)
    }

    fn migration_apply(&mut self, journal: &mut Journal) -> Result<(), HostError> {
        let Some(migration) = journal.migration.as_ref() else {
            return Err(HostError::new("host_transaction_lost", false));
        };
        if migration.applied {
            return Ok(());
        }
        let target = self.tx_target(&journal.tx_id)?;
        let names: Vec<String> = journal
            .imports
            .iter()
            .map(|i| i.source_name.clone())
            .collect();
        let present = target_profile_names(&target);
        let applied_already = !names.is_empty() && names.iter().all(|name| present.contains(name));
        if !applied_already {
            let snapshot = self.migration_status()?;
            let plan_digest = snapshot
                .pointer("/plan/digest")
                .and_then(Value::as_str)
                .unwrap_or("");
            if plan_digest != migration.final_digest
                || snapshot.get("busy").and_then(Value::as_bool) == Some(true)
            {
                let _ = self.migration_restore_selection(journal)?;
            }
            let snapshot = self.migration_status()?;
            let revision = snapshot
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(backend_unavailable)?;
            let reply = self.backend.migration(command(
                "migration",
                "apply",
                None,
                revision,
                json!({ "digest": migration.final_digest, "confirm": true }),
            ));
            if !reply.ok {
                return Err(HostError::new("host_migration_failed", true));
            }
            let after = self.migration_wait()?;
            if after.get("last_error").is_some_and(|v| !v.is_null())
                || after
                    .get("job")
                    .and_then(|j| j.get("error"))
                    .is_some_and(|v| !v.is_null())
            {
                return Err(HostError::new("host_migration_failed", true));
            }
        }
        let present = target_profile_names(&target);
        if names.is_empty() || !names.iter().all(|name| present.contains(name)) {
            return Err(HostError::new("host_migration_failed", true));
        }
        let mut done = journal.clone();
        if let Some(m) = done.migration.as_mut() {
            m.applied = true;
        }
        save_journal(self, &done)?;
        *journal = done;
        Ok(())
    }

    fn resume_migration(&mut self, journal: &Journal) -> Result<CommitReport, HostError> {
        let mut journal = journal.clone();
        if journal.migration.as_ref().is_some_and(|m| !m.applied) {
            let target = self.tx_target(&journal.tx_id)?;
            let names: Vec<String> = journal
                .imports
                .iter()
                .map(|i| i.source_name.clone())
                .collect();
            let already = target_profile_names(&target);
            if names.is_empty() || !names.iter().all(|name| already.contains(name)) {
                self.migration_restore_selection(&journal)?;
            }
            self.migration_apply(&mut journal)?;
        } else {
            self.migration_apply(&mut journal)?;
        }
        self.finish_migration_imports(&journal)
    }

    fn finish_migration_imports(&mut self, journal: &Journal) -> Result<CommitReport, HostError> {
        let target = self.tx_target(&journal.tx_id)?;
        let mut journal = journal.clone();
        let source = target_profiles(&target);
        for index in 0..journal.imports.len() {
            if journal.imports[index].profile_id.is_some() {
                continue;
            }
            let records = self.profile_records()?;
            if let Some(record) = records.iter().find(|r| {
                r.get("name").and_then(Value::as_str)
                    == Some(journal.imports[index].import_name.as_str())
                    && r.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| !journal.prior_ids.iter().any(|p| p == id))
            }) {
                journal.imports[index].profile_id =
                    record.get("id").and_then(Value::as_str).map(str::to_string);
                journal.imports[index].imported_digest = record
                    .get("digest")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                save_journal(self, &journal)?;
                continue;
            }
            let name = journal.imports[index].source_name.clone();
            let Some(raw) = source
                .iter()
                .find(|(n, _)| n == &name)
                .map(|(_, cfg)| cfg.clone())
            else {
                return Err(HostError::new("host_transaction_lost", false));
            };
            let import_name = journal.imports[index].import_name.clone();
            let reply = self.backend.profiles(command(
                "profiles",
                "import",
                None,
                0,
                json!({ "source": "content", "content": raw, "name": import_name }),
            ));
            if !reply.ok {
                return Err(HostError::new("host_profile_import_failed", true));
            }
            let id = reply
                .data
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| HostError::new("host_profile_import_failed", true))?;
            journal.imports[index].profile_id = Some(id);
            journal.imports[index].imported_digest = reply
                .data
                .get("digest")
                .and_then(Value::as_str)
                .map(str::to_string);
            save_journal(self, &journal)?;
        }
        journal.state = JournalState::Imported;
        save_journal(self, &journal)?;
        let _ = fs::remove_file(&target);
        let _ = fs::remove_file(self.preview_target()?);
        self.activate_migration_imports(journal)
    }

    fn undo_migration(&mut self, journal: &Journal) -> Result<UndoReport, HostError> {
        let ids: Vec<&str> = {
            let mut ids = Vec::with_capacity(journal.imports.len());
            for import in &journal.imports {
                let Some(id) = import.profile_id.as_deref() else {
                    return Err(HostError::new("host_transaction_not_imported", false));
                };
                ids.push(id);
            }
            ids
        };
        let records = self.profile_records()?;
        for id in &ids {
            if records.iter().any(|r| {
                r.get("id").and_then(Value::as_str) == Some(*id)
                    && r.get("is_active").and_then(Value::as_bool) == Some(true)
            }) {
                self.backend.deactivate(id)?;
            }
        }
        let mut undone = 0u32;
        for id in &ids {
            let exists = records
                .iter()
                .any(|r| r.get("id").and_then(Value::as_str) == Some(*id));
            if !exists {
                continue;
            }
            let reply =
                self.backend
                    .profiles(command("profiles", "delete", None, 0, json!({ "id": id })));
            if !reply.ok && !matches!(code_of(&reply), "record.not_found" | "profile_not_found") {
                if self.restore_preimage(journal).is_err() {
                    return Err(HostError::new("host_undo_restore_failed", true));
                }
                return Err(HostError::new("host_profile_delete_failed", true));
            }
            undone += u32::from(reply.ok);
        }
        for id in &ids {
            if self.backend.discard_draft(id).is_err() {
                let _ = self.restore_preimage(journal);
                return Err(HostError::new("host_draft_cleanup_failed", true));
            }
        }
        self.restore_preimage(journal)?;
        let mut done = journal.clone();
        done.state = JournalState::Undone;
        done.activated = false;
        save_journal(self, &done)?;
        let _ = fs::remove_file(self.tx_target(&journal.tx_id)?);
        Ok(UndoReport {
            undone,
            restore_failed: false,
        })
    }

    /// Restore the active profile recorded before the transaction only when undo
    /// left no active entry. A newer active selection made after import is kept.
    fn restore_preimage(&mut self, journal: &Journal) -> Result<(), HostError> {
        let records = self.profile_records()?;
        if active_record_id(&records).is_some() {
            return Ok(());
        }
        let Some(previous) = journal.prior_active.as_deref() else {
            return Ok(());
        };
        if !records
            .iter()
            .any(|r| r.get("id").and_then(Value::as_str) == Some(previous))
        {
            return Ok(());
        }
        self.activate_record(previous, None)
            .map_err(|_| HostError::new("host_undo_restore_failed", true))
    }
}

fn active_record_id(records: &[Value]) -> Option<String> {
    records
        .iter()
        .find(|r| r.get("is_active").and_then(Value::as_bool) == Some(true))
        .and_then(|r| r.get("id").and_then(Value::as_str).map(str::to_string))
}

fn migration_item_usable(item: &Value) -> bool {
    item.get("kind").and_then(Value::as_str) == Some("profile")
        && item.get("requires_decision").and_then(Value::as_bool) != Some(true)
        && !matches!(
            item.get("state").and_then(Value::as_str),
            Some("blocked" | "skipped" | "invalid")
        )
}

fn migration_import_name(name: &str, tx_id: &str, index: usize) -> String {
    let tx_hash = sha256_hex(tx_id.as_bytes());
    let base: String = name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(70)
        .collect();
    let base = if base.is_empty() {
        "onboarding-profile"
    } else {
        base.as_str()
    };
    format!("{base} [onboarding-{}-{index}]", &tx_hash[..8])
}

fn target_profiles(path: &Path) -> Vec<(String, String)> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    value
        .get("profiles")
        .and_then(Value::as_array)
        .map(|profiles| {
            profiles
                .iter()
                .filter_map(|p| {
                    Some((
                        p.get("name")?.as_str()?.to_string(),
                        p.get("config")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn target_profile_names(path: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    value
        .get("profiles")
        .and_then(Value::as_array)
        .map(|profiles| {
            profiles
                .iter()
                .filter_map(|p| p.get("name")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn report_for(journal: &Journal) -> CommitReport {
    let imported = if journal.migration.is_some() {
        journal.imports.len() as u32
    } else {
        1
    };
    let (profile_id, profile_digest, profile_revision) = if journal.migration.is_some() {
        (
            journal.imports.last().and_then(|i| i.profile_id.clone()),
            journal
                .imports
                .last()
                .and_then(|i| i.imported_digest.clone()),
            1,
        )
    } else {
        (
            journal.profile_id.clone(),
            journal.imported_digest.clone(),
            1,
        )
    };
    CommitReport {
        imported,
        skipped: 0,
        loopback_validated: false,
        restore_failed: false,
        restore_error_code: None,
        takeover_available: false,
        undo_available: true,
        activated: journal.activated,
        profile_id,
        profile_digest,
        profile_revision,
    }
}

fn import_name(candidate: &SourceCandidate, tx_id: &str) -> String {
    let tx_hash = sha256_hex(tx_id.as_bytes());
    let base: String = candidate
        .name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(80)
        .collect();
    let base = if base.is_empty() {
        "onboarding.yaml"
    } else {
        base.as_str()
    };
    format!("{base} [onboarding-{}]", &tx_hash[..8])
}

fn ensure_host_dir(host: &ProductionHost) -> Result<PathBuf, HostError> {
    let dir = host.host_dir()?;
    fs::create_dir_all(&dir).map_err(|_| HostError::new("host_journal_failed", true))?;
    Ok(dir)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), HostError> {
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|_| HostError::new("host_journal_failed", true))?;
    file.write_all(bytes)
        .map_err(|_| HostError::new("host_journal_failed", true))?;
    file.sync_all()
        .map_err(|_| HostError::new("host_journal_failed", true))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), HostError> {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let tmp = path.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    write_private(&tmp, bytes)?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(HostError::new("host_journal_failed", true));
        }
    }
    Ok(())
}

fn write_stage(host: &ProductionHost, tx_id: &str, raw: &str) -> Result<(), HostError> {
    ensure_host_dir(host)?;
    write_atomic(&host.stage_path(tx_id)?, raw.as_bytes())
}

fn save_journal(host: &ProductionHost, journal: &Journal) -> Result<(), HostError> {
    ensure_host_dir(host)?;
    let bytes =
        serde_json::to_vec(journal).map_err(|_| HostError::new("host_journal_failed", true))?;
    write_atomic(&host.tx_path(&journal.tx_id)?, &bytes)
}

fn load_journal(host: &ProductionHost, tx_id: &str) -> Result<Option<Journal>, HostError> {
    let path = host.tx_path(tx_id)?;
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(HostError::new("host_journal_corrupt", false)),
    };
    let journal: Journal = serde_json::from_slice(&bytes)
        .map_err(|_| HostError::new("host_journal_corrupt", false))?;
    if journal.schema != 1 || journal.tx_id != tx_id {
        return Err(HostError::new("host_journal_corrupt", false));
    }
    if journal.migration.is_some() && journal.imports.is_empty() {
        return Err(HostError::new("host_journal_corrupt", false));
    }
    Ok(Some(journal))
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod host_tests;
