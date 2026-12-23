//! Native onboarding adapter.
//!
//! Onboarding is a guided front end for the migration transaction the Backup & Migration
//! page already uses: a source is loaded into the native migration store, previewed with
//! the user's selection, applied by the service, which validates every profile with the
//! kernel and saves once, and then committed or aborted as a unit. The adapter itself
//! keeps a journal of ids only, so an interrupted commit can be reconciled without
//! writing twice. A subscription link is never written to the journal or the log.
use super::super::common::{Diagnostic, FeatureCommand, FeaturePhase, RequestEnvelope, Severity};
use super::types::{
    Category, Choice, CommitReport, HostError, LoopbackStatus, OnboardingHost, SourceCandidate,
    SourceKind, SourceRequest, UndoReport, ValidationProgress, ValidationReport,
};
use crate::features::compat::check::{self, HostPolicy};
use crate::features::migration::model::sanitize_name;
use crate::features::migration::native;
use crate::features::migration::source::{Candidate, Loaded, SourceHead};
use crate::service::{Message, OnboardingJob, OnboardingRequest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const PROFILE: &str = "profile:";
const ACTIVATE: &str = "activate:";
/// Checking one `activate:` choice replaces any other that was checked.
const ACTIVATE_GROUP: &str = "activate";
const PREFS: &str = "prefs";
const DNS: &str = "dns";
const HOST_DIR: &str = "onboarding-host";
/// A source with more profiles than this offers the first ones; the rest stay untouched.
const MAX_PROFILES: usize = 200;
/// Unusable profiles are listed up to this many; the rest only count.
const MAX_LISTED_INVALID: usize = 20;
/// Candidates remembered for one session; older previews cannot be committed.
const REMEMBERED: usize = 16;
const MAX_SOURCE_BYTES: u64 = 8 * 1024 * 1024;

fn text(key: &str) -> String {
    crate::i18n::feature_lookup(
        crate::i18n::feature_locales::ONBOARDING,
        crate::i18n::current_tag(),
        key,
    )
    .unwrap_or(key)
    .to_owned()
}

fn formatted(key: &str, args: &[(&str, &str)]) -> String {
    crate::i18n::feature_format(&text(key), args)
}

/// The library as the service sees it while onboarding runs on the feature worker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Library {
    pub(super) cards: Vec<Card>,
    /// Whether the packaged kernel is usable at all.
    pub(super) kernel: bool,
    pub(super) ipv6: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Card {
    pub(super) id: u64,
    pub(super) name: String,
    pub(super) active: bool,
}

impl Library {
    fn from_value(value: &Value) -> Self {
        Self {
            cards: crate::features::common::from_json_value(
                value.get("cards").unwrap_or(&Value::Null),
            )
            .unwrap_or_default(),
            kernel: value
                .get("kernel")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ipv6: value.get("ipv6").and_then(Value::as_bool).unwrap_or(false),
        }
    }
    fn has_active(&self) -> bool {
        self.cards.iter().any(|card| card.active)
    }
}

/// What the service's library reply amounts to, for a test of that reply's shape.
#[cfg(test)]
pub(crate) fn library_from_reply(value: &Value) -> (usize, bool, bool) {
    let library = Library::from_value(value);
    (library.cards.len(), library.kernel, library.ipv6)
}

/// What the user decided to bring over. Profile ids are the source's stable ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Selection {
    pub(super) included: Vec<String>,
    /// `None` leaves the enabled configuration alone.
    pub(super) activate: Option<String>,
    pub(super) prefs: bool,
    pub(super) dns: bool,
}

impl Selection {
    fn payload(&self, token: Option<u64>, unverified: bool) -> Value {
        json!({
            "selected_candidates": self.included,
            "active_candidate": self.activate.clone().unwrap_or_default(),
            "include_prefs": self.prefs,
            "include_dns": self.dns,
            "token": token.unwrap_or(0),
            "unverified": unverified,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Applied {
    /// The recovery point to undo later, absent when the service kept none.
    pub(super) undo_id: Option<u64>,
    pub(super) added: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum KernelState {
    #[default]
    Unavailable,
    Verified,
    Failed,
}

/// Everything the adapter needs the service loop for. The production port sends a
/// [`Message::Onboarding`] and waits; the loop never waits on the adapter.
pub(super) trait ServicePort: Send {
    /// `preview_native`: re-checks the selection against the live files and issues a token.
    fn preview(&mut self, selection: &Selection) -> Result<u64, HostError>;
    /// `apply_native` and the restore that follows. Returns once the service saved or
    /// refused the plan.
    fn apply(
        &mut self,
        token: u64,
        selection: &Selection,
        unverified: bool,
    ) -> Result<Applied, HostError>;
    /// `undo_native`: restores the files from before the apply and returns once saved.
    fn undo(&mut self, id: u64) -> Result<(), HostError>;
    /// Runs one configuration through the kernel the service would run.
    fn kernel(&mut self, yaml: &str) -> KernelState;
    fn library(&mut self) -> Result<Library, HostError>;
    /// Makes one card the enabled configuration.
    fn select(&mut self, id: u64) -> Result<(), HostError>;
    /// The recovery point of the last applied migration plan, if one was kept.
    fn recovery_point(&mut self) -> Option<u64>;
    /// Whether a migration plan is being applied right now.
    fn applying(&mut self) -> bool;
}

static SERVICE: OnceLock<Mutex<Option<mpsc::Sender<Message>>>> = OnceLock::new();

fn service_cell() -> &'static Mutex<Option<mpsc::Sender<Message>>> {
    SERVICE.get_or_init(|| Mutex::new(None))
}

/// Called by the service with the channel of the loop that owns the files.
pub(crate) fn install_service_port(tx: mpsc::Sender<Message>) {
    *service_cell().lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
}

/// Codes the loop answers with that only mean "try again".
fn retryable(code: &str) -> bool {
    matches!(
        code,
        "busy"
            | "timeout"
            | "preview_stale"
            | "apply_in_progress"
            | "host_backend_unavailable"
            | "host_apply_timeout"
    )
}

/// Native codes keep their meaning under a `host_` prefix; the engine shows every
/// code it does not know as a generic one, so the prefix never hides information.
fn service_error(code: &str) -> HostError {
    let retryable = retryable(code);
    let code = if code.starts_with("host_") {
        code.to_owned()
    } else {
        format!("host_{code}")
    };
    HostError::new(&code, retryable)
}

/// The port of the running service. Without a service every call fails with a
/// retryable code, so onboarding reports that it cannot work instead of guessing.
pub(super) struct LivePort;

impl LivePort {
    fn call(&self, job: OnboardingJob, timeout: Duration) -> Result<Value, HostError> {
        let tx = service_cell()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| HostError::new("host_backend_unavailable", true))?;
        let (ack, reply) = mpsc::channel();
        tx.send(Message::Onboarding(OnboardingRequest::new(job, ack)))
            .map_err(|_| HostError::new("host_backend_unavailable", true))?;
        match reply.recv_timeout(timeout) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(code)) => Err(service_error(&code)),
            Err(_) => Err(HostError::new("host_apply_timeout", true)),
        }
    }

    fn migration(
        &self,
        action: &str,
        payload: Value,
        timeout: Duration,
    ) -> Result<Value, HostError> {
        let command = FeatureCommand::new(
            "migration",
            action,
            RequestEnvelope::new(request_id(), None, 0),
            payload,
        );
        self.call(OnboardingJob::Migration(command), timeout)
    }
}

impl ServicePort for LivePort {
    fn preview(&mut self, selection: &Selection) -> Result<u64, HostError> {
        let snapshot = self.migration(
            "preview_native",
            selection.payload(None, false),
            Duration::from_secs(30),
        )?;
        let token = snapshot
            .get("plan")
            .and_then(|plan| plan.get("token"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if token == 0 {
            return Err(HostError::new("host_preview_required", false));
        }
        Ok(token)
    }

    fn apply(
        &mut self,
        token: u64,
        selection: &Selection,
        unverified: bool,
    ) -> Result<Applied, HostError> {
        // Every profile of the plan may take the kernel its whole check timeout.
        let timeout =
            Duration::from_secs((60 + 35 * selection.included.len().max(1) as u64).min(900));
        let value = self.migration(
            "apply_native",
            selection.payload(Some(token), unverified),
            timeout,
        )?;
        Ok(Applied {
            undo_id: value.get("undo_id").and_then(Value::as_u64),
            added: value.get("added").and_then(Value::as_u64).unwrap_or(0) as u32,
        })
    }

    fn undo(&mut self, id: u64) -> Result<(), HostError> {
        self.migration("undo_native", json!({ "id": id }), Duration::from_secs(180))
            .map(|_| ())
    }

    fn kernel(&mut self, yaml: &str) -> KernelState {
        match self.call(
            OnboardingJob::Kernel {
                yaml: yaml.to_owned(),
            },
            Duration::from_secs(60),
        ) {
            Ok(value) => match value.get("state").and_then(Value::as_str) {
                Some("verified") => KernelState::Verified,
                Some("failed") => KernelState::Failed,
                _ => KernelState::Unavailable,
            },
            // No answer is no verdict: the configuration is stored unverified, never
            // reported as runnable.
            Err(_) => KernelState::Unavailable,
        }
    }

    fn library(&mut self) -> Result<Library, HostError> {
        self.call(OnboardingJob::Cards, Duration::from_secs(30))
            .map(|value| Library::from_value(&value))
    }

    fn select(&mut self, id: u64) -> Result<(), HostError> {
        self.call(OnboardingJob::Select { id }, Duration::from_secs(150))
            .map(|_| ())
    }

    fn recovery_point(&mut self) -> Option<u64> {
        native::undo_id()
    }

    fn applying(&mut self) -> bool {
        native::apply_in_progress()
    }
}

static DATA_DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

fn data_dir_cell() -> &'static Mutex<Option<PathBuf>> {
    DATA_DIR.get_or_init(|| Mutex::new(None))
}

/// Called by the engine at every init, after the service has selected the app data
/// directory. Candidates belong to the engine session that previewed them.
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

fn blocking(code: &str, path: &str) -> Diagnostic {
    let mut d = Diagnostic::new(code, path, Severity::Blocking, "");
    d.retryable = true;
    d.needs_user = true;
    d
}

fn warning(code: &str, path: &str, message: &str) -> Diagnostic {
    Diagnostic::new(code, path, Severity::Warning, message)
}

#[derive(Clone, Debug)]
struct SourceProfile {
    stable: String,
    name: String,
    origin: String,
    /// The profile as the source holds it; checked, never written by the adapter.
    config: String,
    active: bool,
}

#[derive(Clone, Debug)]
struct Prepared {
    /// Binds a commit to the source the user saw; never contains the source itself.
    fingerprint: String,
    profiles: Vec<SourceProfile>,
    has_prefs: bool,
    has_dns: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum JournalState {
    /// Previewed but not yet applied; nothing was written.
    Previewing,
    /// The apply was requested; whether it was saved is unknown until reconciled.
    Applying,
    Applied,
    Undone,
}

/// The adapter's own record of one transaction: ids and names only, so a retry or a
/// restart can finish or undo it without importing the same profiles twice.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Journal {
    schema: u32,
    tx_id: String,
    state: JournalState,
    fingerprint: String,
    selection: Selection,
    /// `(stable id, name)` of every profile the apply is expected to add.
    names: Vec<(String, String)>,
    /// Library card ids from before the apply; the import's cards are the others.
    prior_ids: Vec<u64>,
    /// The plan token, which is also the id of the recovery point once committed.
    token: Option<u64>,
    undo_id: Option<u64>,
    added: u32,
    /// The card `selection.activate` named, once it is the enabled configuration.
    activate_id: Option<u64>,
    activated: bool,
    /// Why enabling failed after the import was saved; retried on its own.
    activation_error: Option<String>,
}

pub(super) struct NativeHost {
    port: Box<dyn ServicePort>,
    /// The loaded source behind each candidate token; memory only.
    sources: HashMap<String, Prepared>,
}

impl Default for NativeHost {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeHost {
    pub(super) fn new() -> Self {
        Self {
            port: Box::new(LivePort),
            sources: HashMap::new(),
        }
    }

    #[cfg(test)]
    fn with_port(port: Box<dyn ServicePort>) -> Self {
        Self {
            port,
            sources: HashMap::new(),
        }
    }

    fn remember(&mut self, prepared: Prepared) -> String {
        let token = format!("src-{}-{}", request_id(), &prepared.fingerprint[..16]);
        if self.sources.len() >= REMEMBERED {
            self.sources.clear();
        }
        self.sources.insert(token.clone(), prepared);
        token
    }

    fn prepared(&self, candidate: &SourceCandidate) -> Result<&Prepared, HostError> {
        candidate
            .bridge
            .get("token")
            .and_then(Value::as_str)
            .and_then(|token| self.sources.get(token))
            .filter(|prepared| prepared.fingerprint == candidate.fingerprint)
            .ok_or_else(|| HostError::new("host_candidate_expired", false))
    }

    fn journal_path(&self, tx_id: &str) -> Result<PathBuf, HostError> {
        // The id becomes a file name, so only the engine's own format is accepted.
        if tx_id.is_empty()
            || tx_id.len() > 64
            || !tx_id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(HostError::new("host_transaction_lost", false));
        }
        Ok(data_dir()?.join(HOST_DIR).join(format!("{tx_id}.json")))
    }
}

/// Reads the loaded source out of the native store and turns it into choices.
fn candidate_from_store(
    host: &mut NativeHost,
    kind: SourceKind,
    snapshot: &Value,
    fallback_name: &str,
) -> Result<SourceCandidate, HostError> {
    let bool_at = |key: &str| snapshot.get(key).and_then(Value::as_bool).unwrap_or(false);
    let configs = native::loaded_profiles();
    let mut profiles: Vec<SourceProfile> = Vec::new();
    let mut invalid: Vec<(String, String)> = Vec::new();
    if let Some(list) = snapshot.get("profiles").and_then(Value::as_array) {
        for item in list {
            let Some(stable) = item.get("stable").and_then(Value::as_str) else {
                continue;
            };
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if !item.get("valid").and_then(Value::as_bool).unwrap_or(false) {
                // The loader only writes a reason for a profile it could not read;
                // empty text is the other case it refuses.
                let reason = match item.get("reason").and_then(Value::as_str) {
                    Some(code) => crate::features::migration::native::diag_text(code),
                    None => text("choice.no_content"),
                };
                invalid.push((name, reason));
                continue;
            }
            let Some((_, _, config)) = configs.iter().find(|(id, _, _)| id == stable) else {
                continue;
            };
            profiles.push(SourceProfile {
                stable: stable.to_owned(),
                name: sanitize_name(&name).unwrap_or(name),
                origin: item
                    .get("origin")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                config: config.clone(),
                active: item.get("active").and_then(Value::as_bool).unwrap_or(false),
            });
        }
    }
    let has_prefs = bool_at("has_prefs");
    let has_dns = bool_at("has_dns");
    if profiles.is_empty() && !has_prefs && !has_dns {
        return Err(HostError::new("host_source_empty", false));
    }
    let truncated = profiles.len() > MAX_PROFILES;
    profiles.truncate(MAX_PROFILES);

    // The library decides what enabling would replace and which names collide. Without
    // an answer nothing is preselected for enabling and no collision is claimed.
    let library = host.port.library().ok();
    let has_active = library.as_ref().is_none_or(Library::has_active);
    let existing: Vec<String> = library
        .iter()
        .flat_map(|l| l.cards.iter().map(|c| c.name.clone()))
        .collect();

    let mut fingerprint = crate::features::common::sha256_hex(
        json!({
            "profiles": profiles.iter().map(|p| (
                &p.stable,
                &p.name,
                crate::features::common::sha256_hex(p.config.as_bytes()),
            )).collect::<Vec<_>>(),
            "prefs": has_prefs,
            "dns": has_dns,
            "head": snapshot.get("source").and_then(|s| s.get("fingerprint")).cloned().unwrap_or(Value::Null),
        })
        .to_string()
        .as_bytes(),
    );
    fingerprint.truncate(64);
    let default_active = if has_active {
        None
    } else {
        profiles
            .iter()
            .find(|p| p.active)
            .or_else(|| profiles.first())
            .map(|p| p.stable.clone())
    };

    let mut choices = Vec::new();
    let mut diagnostics = Vec::new();
    for (index, (name, reason)) in invalid.iter().take(MAX_LISTED_INVALID).enumerate() {
        choices.push(Choice {
            id: format!("invalid:{index}"),
            label: name.clone(),
            detail: reason.clone(),
            category: Category::Subscription,
            default_selected: false,
            danger: false,
            disabled: true,
            requires: Vec::new(),
            takeover: false,
            exclusive_group: String::new(),
        });
        diagnostics.push(warning(
            "host_profile_invalid",
            name,
            &formatted("choice.invalid", &[("reason", reason)]),
        ));
    }
    for profile in &profiles {
        let duplicate = existing.contains(&profile.name);
        choices.push(Choice {
            id: format!("{PROFILE}{}", profile.stable),
            label: profile.name.clone(),
            detail: if duplicate {
                text("choice.duplicate_name")
            } else if profile.origin.is_empty() {
                String::new()
            } else {
                profile.origin.clone()
            },
            category: Category::Subscription,
            default_selected: true,
            danger: false,
            disabled: false,
            requires: Vec::new(),
            takeover: false,
            exclusive_group: String::new(),
        });
        if duplicate {
            diagnostics.push(warning(
                "host_duplicate_name",
                &profile.name,
                &text("choice.duplicate_name"),
            ));
        }
        choices.push(Choice {
            id: format!("{ACTIVATE}{}", profile.stable),
            label: formatted("choice.activate", &[("name", &profile.name)]),
            detail: text("choice.activate_detail"),
            category: Category::Subscription,
            default_selected: default_active.as_deref() == Some(profile.stable.as_str()),
            danger: false,
            disabled: false,
            requires: vec![format!("{PROFILE}{}", profile.stable)],
            takeover: false,
            exclusive_group: ACTIVATE_GROUP.to_owned(),
        });
    }
    if truncated {
        diagnostics.push(warning(
            "host_source_truncated",
            "",
            &formatted("choice.truncated", &[("count", &MAX_PROFILES.to_string())]),
        ));
    }
    if has_prefs {
        choices.push(Choice {
            id: PREFS.to_owned(),
            label: text("choice.prefs"),
            detail: text("choice.prefs_detail"),
            category: Category::Preference,
            default_selected: false,
            danger: false,
            disabled: false,
            requires: Vec::new(),
            takeover: false,
            exclusive_group: String::new(),
        });
    }
    if has_dns {
        // DNS changes how this machine resolves names, so it always starts off.
        choices.push(Choice {
            id: DNS.to_owned(),
            label: text("choice.dns"),
            detail: text("choice.dns_detail"),
            category: Category::Network,
            default_selected: false,
            danger: true,
            disabled: false,
            requires: Vec::new(),
            takeover: false,
            exclusive_group: String::new(),
        });
    }
    if snapshot
        .get("source")
        .and_then(|s| s.get("tun_detected"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        diagnostics.push(warning("host_tun_ignored", "", &text("choice.tun_ignored")));
    }

    let head_label = snapshot
        .get("source")
        .and_then(|s| s.get("label"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let name: String = if head_label.is_empty() || kind == SourceKind::GenericYaml {
        fallback_name.to_owned()
    } else {
        head_label
    };
    let token = host.remember(Prepared {
        fingerprint: fingerprint.clone(),
        profiles,
        has_prefs,
        has_dns,
    });
    Ok(SourceCandidate {
        name: name.chars().take(100).collect(),
        source: kind,
        bridge: json!({ "token": token }),
        revision: 1,
        fingerprint,
        choices,
        diagnostics,
        // A file or another client's data is a snapshot; a subscription keeps its link.
        snapshot_only: kind != SourceKind::Url,
        takeover_available: false,
    })
}

fn native_error(reply: &crate::features::common::FeatureReply) -> HostError {
    let code = reply
        .diagnostics
        .first()
        .map(|d| d.code.as_str())
        .unwrap_or("source_unavailable");
    service_error(code)
}

impl OnboardingHost for NativeHost {
    fn preview(&mut self, request: &SourceRequest) -> Result<SourceCandidate, HostError> {
        match request.source {
            SourceKind::Url => self.preview_url(request),
            SourceKind::Skip => Err(HostError::new("invalid_source", false)),
            kind => self.preview_path(kind, request),
        }
    }

    fn validate(
        &mut self,
        candidate: &SourceCandidate,
        selected: &[String],
        progress: &mut dyn FnMut(ValidationProgress),
    ) -> Result<ValidationReport, HostError> {
        let prepared = self.prepared(candidate)?.clone();
        let (selection, chosen) = selection_for(&prepared, selected)?;
        let library = self.port.library()?;
        let policy = HostPolicy { ipv6: library.ipv6 };
        let total = (chosen.len() * 2 + 1) as u64;
        let mut checked = 0u64;
        let mut phases = Vec::new();
        let mut diagnostics: Vec<Diagnostic> = Vec::new();
        let kernel = library.kernel;
        for profile in &chosen {
            let report = check::check(&profile.config, &policy, &[]);
            for mut d in report.diagnostics {
                if matches!(d.severity, Severity::Error | Severity::Blocking) {
                    d.severity = Severity::Blocking;
                    d.needs_user = true;
                }
                if d.path.is_empty() {
                    d.path = format!("{PROFILE}{}", profile.stable);
                }
                diagnostics.push(d);
            }
            // Onboarding has no way to accept what the check wants confirmed.
            if !report.needs_confirmation.is_empty() {
                diagnostics.push(blocking(
                    "host_confirmation_required",
                    &format!("{PROFILE}{}", profile.stable),
                ));
            }
            checked += 1;
            phases.push(ValidationProgress {
                phase: FeaturePhase::Parse,
                label: profile.stable.clone(),
                checked,
                total: Some(total),
            });
            progress(phases[phases.len() - 1].clone());
            if kernel && self.port.kernel(&profile.config) == KernelState::Failed {
                diagnostics.push(blocking(
                    "host_kernel_rejected",
                    &format!("{PROFILE}{}", profile.stable),
                ));
            }
            checked += 1;
            phases.push(ValidationProgress {
                phase: FeaturePhase::Validate,
                label: profile.stable.clone(),
                checked,
                total: Some(total),
            });
            progress(phases[phases.len() - 1].clone());
        }
        if !kernel {
            diagnostics.push(warning(
                "host_kernel_unverified",
                "",
                &text("validate.kernel_unverified"),
            ));
            if let Some(activate) = &selection.activate {
                diagnostics.push(blocking(
                    "host_kernel_unavailable",
                    &format!("{ACTIVATE}{activate}"),
                ));
            }
        }
        phases.push(ValidationProgress {
            phase: FeaturePhase::Validate,
            label: String::new(),
            checked: total,
            total: Some(total),
        });
        progress(phases[phases.len() - 1].clone());
        let passed = !diagnostics
            .iter()
            .any(|d| matches!(d.severity, Severity::Error | Severity::Blocking));
        Ok(ValidationReport {
            passed,
            checked: total,
            total: Some(total),
            phases,
            diagnostics,
            // Nothing here talks to a running core, so the loopback is never claimed.
            loopback: LoopbackStatus::NotChecked,
        })
    }

    fn commit(
        &mut self,
        tx_id: &str,
        candidate: &SourceCandidate,
        selected: &[String],
    ) -> Result<CommitReport, HostError> {
        let prepared = self.prepared(candidate)?.clone();
        let (selection, chosen) = selection_for(&prepared, selected)?;
        let path = self.journal_path(tx_id)?;
        if let Some(journal) = load_journal(&path)? {
            if journal.fingerprint != candidate.fingerprint || journal.selection != selection {
                return Err(HostError::new("host_transaction_conflict", false));
            }
            return match journal.state {
                JournalState::Undone => Err(HostError::new("host_transaction_undone", false)),
                _ => self.finish(journal, &path),
            };
        }
        let library = self.port.library()?;
        let journal = Journal {
            schema: 1,
            tx_id: tx_id.to_owned(),
            state: JournalState::Previewing,
            fingerprint: candidate.fingerprint.clone(),
            selection: selection.clone(),
            names: chosen
                .iter()
                .map(|p| (p.stable.clone(), p.name.clone()))
                .collect(),
            prior_ids: library.cards.iter().map(|card| card.id).collect(),
            token: None,
            undo_id: None,
            added: 0,
            activate_id: None,
            activated: false,
            activation_error: None,
        };
        save_journal(&path, &journal)?;
        self.apply(journal, &path)
    }

    fn resume(&mut self, tx_id: &str) -> Result<CommitReport, HostError> {
        self.retry(tx_id)
    }

    fn retry(&mut self, tx_id: &str) -> Result<CommitReport, HostError> {
        let path = self.journal_path(tx_id)?;
        let journal =
            load_journal(&path)?.ok_or_else(|| HostError::new("host_transaction_lost", false))?;
        match journal.state {
            JournalState::Undone => Err(HostError::new("host_transaction_undone", false)),
            JournalState::Applied => self.finish(journal, &path),
            JournalState::Previewing | JournalState::Applying => self.apply(journal, &path),
        }
    }

    fn undo(&mut self, tx_id: &str) -> Result<UndoReport, HostError> {
        let path = self.journal_path(tx_id)?;
        let journal = load_journal(&path)?
            .ok_or_else(|| HostError::new("host_transaction_not_imported", false))?;
        match journal.state {
            JournalState::Undone | JournalState::Previewing => Ok(UndoReport::default()),
            JournalState::Applying => {
                // The apply may or may not have been saved before the interruption.
                let applied = self.reconcile(journal)?;
                if applied.state != JournalState::Applied {
                    return Ok(UndoReport::default());
                }
                self.undo_applied(applied, &path)
            }
            JournalState::Applied => self.undo_applied(journal, &path),
        }
    }

    fn discard_transaction(&mut self, tx_id: &str) -> Result<(), HostError> {
        // Only the adapter's own record goes away. Imported profiles and the recovery
        // point in the migration store belong to the user.
        let path = self.journal_path(tx_id)?;
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(HostError::new("host_journal_failed", true)),
        }
        Ok(())
    }
}

impl NativeHost {
    fn preview_path(
        &mut self,
        kind: SourceKind,
        request: &SourceRequest,
    ) -> Result<SourceCandidate, HostError> {
        let path = request.input.as_deref().unwrap_or("").trim();
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // The reason names no path: the user typed it and can read it back.
                return Err(HostError::new("host_file_not_found", false));
            }
            Err(_) => return Err(HostError::new("host_file_unreadable", false)),
        };
        if kind == SourceKind::GenericYaml {
            if !meta.is_file() {
                return Err(HostError::new("host_file_not_file", false));
            }
            if meta.len() > MAX_SOURCE_BYTES {
                return Err(HostError::new("host_file_too_large", false));
            }
        }
        let command = FeatureCommand::new(
            "migration",
            "scan",
            RequestEnvelope::new(request_id(), None, 0),
            json!({ "path": path }),
        );
        let reply = native::handle(command);
        if !reply.ok {
            return Err(native_error(&reply));
        }
        let display = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().trim().to_owned())
            .unwrap_or_default();
        let fallback = if display.is_empty() {
            "onboarding.yaml"
        } else {
            display.as_str()
        };
        candidate_from_store(self, kind, &reply.data, fallback)
    }

    fn preview_url(&mut self, request: &SourceRequest) -> Result<SourceCandidate, HostError> {
        let input = request.input.as_deref().unwrap_or("").trim();
        if input.len() > 8192
            || input.chars().any(|c| c.is_control() || c.is_whitespace())
            || !input.contains("://")
        {
            return Err(HostError::new("host_url_invalid", false));
        }
        let (body, title, link) = crate::subscriptions::fetch_remote(input).map_err(|code| {
            let labels = &crate::i18n::t().subscription;
            if code == labels.invalid_link {
                HostError::new("host_url_invalid", false)
            } else if code == labels.html {
                HostError::new("host_url_not_subscription", false)
            } else {
                HostError::new("host_url_fetch_failed", true)
            }
        })?;
        let host = url::Url::parse(input)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned));
        let display = title
            .filter(|s| !s.trim().is_empty())
            .or(host)
            .unwrap_or_else(|| "subscription.yaml".to_owned());
        let name = sanitize_name(&display).unwrap_or_else(|| "subscription".to_owned());
        let head = SourceHead {
            format: "subscription".into(),
            label: name.clone(),
            ..Default::default()
        };
        // The link stays inside the native store, where the catalog protects it at rest.
        let loaded = Loaded {
            head,
            candidates: vec![Candidate {
                stable: "subscription".into(),
                origin: "url".into(),
                name,
                config: body,
                link: Some(link),
                interval: None,
                interval_changed: false,
                active: false,
                source_ref: String::new(),
                invalid: None,
                notes: Vec::new(),
                converted: false,
                input_kind: "url".into(),
            }],
            prefs: None,
            dns: None,
            enhancements: Vec::new(),
        };
        native::adopt(loaded, &display);
        let snapshot = native::snapshot();
        candidate_from_store(self, SourceKind::Url, &snapshot, &display)
    }

    /// Previews and applies the journaled selection. Every earlier attempt is
    /// reconciled first, so a retry never imports the same profiles twice.
    fn apply(&mut self, mut journal: Journal, path: &Path) -> Result<CommitReport, HostError> {
        journal = self.reconcile(journal)?;
        if journal.state == JournalState::Applied {
            return self.finish(journal, path);
        }
        if self.port.applying() {
            return Err(HostError::new("host_source_migration_busy", true));
        }
        let library = self.port.library()?;
        // Without a usable kernel the profiles are stored unverified and none is
        // enabled; validation refused that combination before commit was offered.
        let unverified = !library.kernel;
        if unverified && journal.selection.activate.is_some() {
            return Err(HostError::new("host_kernel_unavailable", false));
        }
        let token = self.port.preview(&journal.selection)?;
        journal.token = Some(token);
        journal.state = JournalState::Applying;
        save_journal(path, &journal)?;
        let applied = match self.port.apply(token, &journal.selection, unverified) {
            Ok(applied) => applied,
            Err(error) => {
                // A timeout leaves the outcome open: the journal stays `Applying` and
                // the next attempt reconciles. A refusal means nothing was saved.
                if error.code != "host_apply_timeout" && error.code != "host_backend_unavailable" {
                    journal.state = JournalState::Previewing;
                    save_journal(path, &journal)?;
                }
                return Err(error);
            }
        };
        journal.added = applied.added;
        journal.undo_id = applied.undo_id;
        journal.state = JournalState::Applied;
        save_journal(path, &journal)?;
        self.finish(journal, path)
    }

    /// Settles whether an interrupted apply was saved. The plan token is the id of the
    /// recovery point the service writes after a save, so a matching recovery point
    /// means the apply happened; cards that appeared meanwhile mean the same when the
    /// point was since replaced by a later migration.
    fn reconcile(&mut self, mut journal: Journal) -> Result<Journal, HostError> {
        if journal.state != JournalState::Applying {
            return Ok(journal);
        }
        let Some(token) = journal.token else {
            journal.state = JournalState::Previewing;
            return Ok(journal);
        };
        if self.port.applying() {
            return Err(HostError::new("host_source_migration_busy", true));
        }
        if self.port.recovery_point() == Some(token) {
            // The recovery point outlives the process, so the undo id is recoverable.
            journal.undo_id = Some(token);
            journal.state = JournalState::Applied;
            journal.added = self.added_cards(&journal)?.len() as u32;
            return Ok(journal);
        }
        match self.added_cards(&journal)?.len() {
            0 => journal.state = JournalState::Previewing,
            // Saved by an attempt whose recovery point is gone; it cannot be undone
            // from here, and the migration page still holds whatever it kept.
            n if n == journal.names.len() => {
                journal.state = JournalState::Applied;
                journal.undo_id = None;
                journal.added = n as u32;
            }
            _ => return Err(HostError::new("host_transaction_conflict", false)),
        }
        Ok(journal)
    }

    /// The library cards this transaction's import added: unknown before the apply and
    /// named like one of its profiles.
    fn added_cards(&mut self, journal: &Journal) -> Result<Vec<Card>, HostError> {
        let library = self.port.library()?;
        Ok(library
            .cards
            .into_iter()
            .filter(|card| {
                !journal.prior_ids.contains(&card.id)
                    && journal.names.iter().any(|(_, name)| name == &card.name)
            })
            .collect())
    }

    /// Builds the report from the live library and, when enabling was requested and is
    /// still missing, retries just that step.
    fn finish(&mut self, mut journal: Journal, path: &Path) -> Result<CommitReport, HostError> {
        if journal.selection.activate.is_some() && !journal.activated {
            match self.enable(&journal) {
                Ok(id) => {
                    journal.activated = true;
                    journal.activate_id = Some(id);
                    journal.activation_error = None;
                }
                Err(error) => journal.activation_error = Some(error.code.clone()),
            }
            save_journal(path, &journal)?;
        }
        Ok(report_for(&journal))
    }

    /// Makes the activated profile the enabled configuration when it is not already.
    fn enable(&mut self, journal: &Journal) -> Result<u64, HostError> {
        let library = self.port.library()?;
        let name = journal
            .selection
            .activate
            .as_ref()
            .and_then(|stable| {
                journal
                    .names
                    .iter()
                    .find(|(id, _)| id == stable)
                    .map(|(_, name)| name.as_str())
            })
            .ok_or_else(|| HostError::new("host_selected_mismatch", false))?;
        let added = |card: &Card| !journal.prior_ids.contains(&card.id);
        if let Some(card) = library
            .cards
            .iter()
            .find(|card| card.active && card.name == name)
        {
            return Ok(card.id);
        }
        let card = library
            .cards
            .iter()
            .find(|card| added(card) && card.name == name)
            .ok_or_else(|| HostError::new("host_activation_failed", true))?;
        self.port.select(card.id)?;
        Ok(card.id)
    }

    fn undo_applied(&mut self, mut journal: Journal, path: &Path) -> Result<UndoReport, HostError> {
        if let Some(id) = journal.undo_id {
            self.port.undo(id)?;
        }
        journal.state = JournalState::Undone;
        save_journal(path, &journal)?;
        Ok(UndoReport {
            undone: journal.added,
            restore_failed: false,
        })
    }
}

/// Maps the selected choice ids onto the source. Anything the source does not hold, or
/// two profiles to enable at once, is refused instead of partly applied. The profiles
/// come back in the order they will be applied.
fn selection_for<'a>(
    prepared: &'a Prepared,
    selected: &[String],
) -> Result<(Selection, Vec<&'a SourceProfile>), HostError> {
    let mismatch = || HostError::new("host_selected_mismatch", false);
    let mut selection = Selection::default();
    for id in selected {
        if let Some(stable) = id.strip_prefix(PROFILE) {
            if !prepared.profiles.iter().any(|p| p.stable == stable) {
                return Err(mismatch());
            }
            selection.included.push(stable.to_owned());
        } else if let Some(stable) = id.strip_prefix(ACTIVATE) {
            if selection.activate.replace(stable.to_owned()).is_some() {
                return Err(mismatch());
            }
        } else if id == PREFS {
            if !prepared.has_prefs {
                return Err(mismatch());
            }
            selection.prefs = true;
        } else if id == DNS {
            if !prepared.has_dns {
                return Err(mismatch());
            }
            selection.dns = true;
        } else {
            return Err(mismatch());
        }
    }
    selection.included.sort();
    selection.included.dedup();
    if selection
        .activate
        .as_ref()
        .is_some_and(|stable| !selection.included.contains(stable))
        || (selection.included.is_empty() && !selection.prefs && !selection.dns)
    {
        return Err(mismatch());
    }
    let chosen = selection
        .included
        .iter()
        .filter_map(|stable| prepared.profiles.iter().find(|p| &p.stable == stable))
        .collect();
    Ok((selection, chosen))
}

fn report_for(journal: &Journal) -> CommitReport {
    let requested = journal.names.len();
    CommitReport {
        imported: journal.added,
        skipped: (requested as u32).saturating_sub(journal.added),
        loopback_validated: false,
        restore_failed: journal.activation_error.is_some(),
        restore_error_code: journal.activation_error.clone(),
        takeover_available: false,
        undo_available: journal.undo_id.is_some(),
        activated: journal.activated,
        profile_id: journal.activate_id.map(|id| id.to_string()),
        profile_digest: Some(journal.fingerprint.clone()),
        profile_revision: 1,
    }
}

fn save_journal(path: &Path, journal: &Journal) -> Result<(), HostError> {
    let parent = path
        .parent()
        .ok_or_else(|| HostError::new("host_journal_failed", true))?;
    std::fs::create_dir_all(parent).map_err(|_| HostError::new("host_journal_failed", true))?;
    crate::features::migration::model::atomic_write_json(path, journal)
        .map_err(|_| HostError::new("host_journal_failed", true))
}

fn load_journal(path: &Path) -> Result<Option<Journal>, HostError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(HostError::new("host_journal_failed", true)),
    };
    let journal: Journal = serde_json::from_slice(&bytes)
        .map_err(|_| HostError::new("host_journal_corrupt", false))?;
    if journal.schema != 1 {
        return Err(HostError::new("host_journal_corrupt", false));
    }
    Ok(Some(journal))
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod host_tests;
