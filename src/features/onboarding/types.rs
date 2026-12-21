//! Onboarding domain types. The persisted subset is deliberately limited to
//! non-sensitive progress, selection ids, transaction ids and version markers.
use super::super::common::{Diagnostic, FeaturePhase};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: u32 = 1;
pub(crate) const COMPLETION_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    #[default]
    Welcome,
    Source,
    Select,
    Review,
    Validate,
    Commit,
    Result,
    Empty,
    Error,
    CancelPending,
    Recovery,
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SourceKind {
    #[default]
    VergeRev,
    FlClash,
    LiteBackup,
    GenericYaml,
    Url,
    Folder,
    Skip,
}

impl SourceKind {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw {
            "verge_rev" => Some(Self::VergeRev),
            "fl_clash" => Some(Self::FlClash),
            "lite_backup" => Some(Self::LiteBackup),
            "generic_yaml" => Some(Self::GenericYaml),
            "url" => Some(Self::Url),
            "folder" => Some(Self::Folder),
            "skip" => Some(Self::Skip),
            _ => None,
        }
    }
    pub(crate) fn needs_input(self) -> bool {
        !matches!(self, Self::Skip)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartupKind {
    Fresh,
    Upgraded,
    Skipped,
    Silent,
    CorruptPrefs,
    CorruptState,
    Unreadable,
    Unfinished,
    Resumed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecoveryKind {
    CorruptPrefs,
    CorruptState,
    Unreadable,
    UnfinishedTransaction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Category {
    #[default]
    Subscription,
    Group,
    Enhancement,
    Network,
    Preference,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct Choice {
    pub(crate) id: String,
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) detail: String,
    #[serde(default)]
    pub(crate) category: Category,
    #[serde(default)]
    pub(crate) default_selected: bool,
    /// A choice the module must leave off initially (scripts, LAN, takeover…).
    #[serde(default)]
    pub(crate) danger: bool,
    #[serde(default)]
    pub(crate) disabled: bool,
    /// Parent ids selected before this choice. Unchecking a parent also unchecks dependants.
    #[serde(default)]
    pub(crate) requires: Vec<String>,
    /// Hosts must never offer system takeover as an import choice. Accepted for adapters,
    /// dropped (with a warning) at the boundary.
    #[serde(default)]
    pub(crate) takeover: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SourceCandidate {
    pub(crate) name: String,
    pub(crate) source: SourceKind,
    /// Opaque adapter data: kept in memory only, never serialized into onboarding.json.
    #[serde(default)]
    pub(crate) bridge: serde_json::Value,
    pub(crate) revision: u64,
    #[serde(default)]
    pub(crate) fingerprint: String,
    #[serde(default)]
    pub(crate) choices: Vec<Choice>,
    #[serde(default)]
    pub(crate) diagnostics: Vec<Diagnostic>,
    #[serde(default)]
    pub(crate) snapshot_only: bool,
    #[serde(default)]
    pub(crate) takeover_available: bool,
}

// Adapter seam: real host implementations and tests read both fields; the
// in-module fallback only returns a structured unavailable error.
#[allow(
    dead_code,
    reason = "adapter request fields are read by injected host implementations"
)]
#[derive(Clone, Debug)]
pub(crate) struct SourceRequest {
    pub(crate) source: SourceKind,
    pub(crate) input: Option<String>,
}

/// Adapter failures carry a stable code only. Human strings never contain file paths,
/// URLs, tokens or source text and are not logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostError {
    pub(crate) code: String,
    pub(crate) retryable: bool,
}
impl HostError {
    pub(crate) fn new(code: &str, retryable: bool) -> Self {
        Self {
            code: code.into(),
            retryable,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ValidationProgress {
    pub(crate) phase: FeaturePhase,
    #[serde(default)]
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) checked: u64,
    #[serde(default)]
    pub(crate) total: Option<u64>,
}

impl Default for ValidationProgress {
    fn default() -> Self {
        Self {
            phase: FeaturePhase::Waiting,
            label: String::new(),
            checked: 0,
            total: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LoopbackStatus {
    #[default]
    NotChecked,
    Passed,
    Failed,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ValidationReport {
    pub(crate) passed: bool,
    #[serde(default)]
    pub(crate) checked: u64,
    /// None means the adapter cannot know the total: use an indeterminate bar.
    #[serde(default)]
    pub(crate) total: Option<u64>,
    #[serde(default)]
    pub(crate) phases: Vec<ValidationProgress>,
    #[serde(default)]
    pub(crate) diagnostics: Vec<Diagnostic>,
    #[serde(default)]
    pub(crate) loopback: LoopbackStatus,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CommitReport {
    pub(crate) imported: u32,
    pub(crate) skipped: u32,
    pub(crate) loopback_validated: bool,
    pub(crate) restore_failed: bool,
    pub(crate) restore_error_code: Option<String>,
    pub(crate) takeover_available: bool,
    pub(crate) undo_available: bool,
    /// True only after the host made the imported profile the active catalog entry.
    pub(crate) activated: bool,
    pub(crate) profile_id: Option<String>,
    pub(crate) profile_digest: Option<String>,
    pub(crate) profile_revision: u64,
}

/// Everything an adapter needs to activate exactly the profile it just imported.
#[derive(Clone, Debug)]
pub(crate) struct ActivationTarget {
    pub(crate) profile_id: String,
    pub(crate) digest: Option<String>,
    pub(crate) revision: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct UndoReport {
    // The snapshot keeps a boolean undone flag; the host's count remains part of
    // the adapter contract for a future multi-item migration undo.
    #[allow(
        dead_code,
        reason = "host report count is part of the adapter contract"
    )]
    pub(crate) undone: u32,
    pub(crate) restore_failed: bool,
}

/// The in-process seam through which 07 talks to 06 migration, 02 import and the
/// loopback validation service. Implementations own all parsing, writing and OS work.
pub(crate) trait OnboardingHost: Send {
    fn preview(&mut self, request: &SourceRequest) -> Result<SourceCandidate, HostError>;
    fn validate(
        &mut self,
        candidate: &SourceCandidate,
        selected: &[String],
        progress: &mut dyn FnMut(ValidationProgress),
    ) -> Result<ValidationReport, HostError>;
    /// Start the single replace transaction and return its committed report.
    fn commit(
        &mut self,
        tx_id: &str,
        candidate: &SourceCandidate,
        selected: &[String],
    ) -> Result<CommitReport, HostError>;
    /// Inspect or finish the transaction already identified by tx_id. No second write is allowed.
    fn resume(&mut self, tx_id: &str) -> Result<CommitReport, HostError>;
    /// Retry exactly the same transaction id. Adapters must make this idempotent.
    fn retry(&mut self, tx_id: &str) -> Result<CommitReport, HostError>;
    fn undo(&mut self, tx_id: &str) -> Result<UndoReport, HostError>;
    /// Explicit recovery reset: forget onboarding's own unfinished transaction record.
    /// Adapters must only remove their journal/stage files, never imported profiles or user
    /// preferences. The default is safe for hosts that keep no recoverable transaction.
    fn discard_transaction(&mut self, _tx_id: &str) -> Result<(), HostError> {
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct ImportResult {
    pub(crate) imported: u32,
    pub(crate) skipped: u32,
    pub(crate) loopback_validated: bool,
    /// The proxy was not, and must not be, taken over by onboarding. Kept explicit for hosts.
    pub(crate) takeover_available: bool,
    pub(crate) restore_failed: bool,
    #[serde(default)]
    pub(crate) restore_error_code: Option<String>,
    pub(crate) undo_available: bool,
    pub(crate) undone: bool,
    #[serde(default)]
    pub(crate) undo_error_code: Option<String>,
    /// Persisted activation outcome. Older states default to false and must not claim success.
    #[serde(default)]
    pub(crate) activated: bool,
    #[serde(default)]
    pub(crate) profile_id: Option<String>,
    #[serde(default)]
    pub(crate) profile_digest: Option<String>,
    #[serde(default)]
    pub(crate) profile_revision: u64,
}

impl ImportResult {
    pub(crate) fn from_report(r: CommitReport) -> Self {
        Self {
            imported: r.imported,
            skipped: r.skipped,
            loopback_validated: r.loopback_validated,
            takeover_available: r.takeover_available,
            restore_failed: r.restore_failed,
            restore_error_code: r.restore_error_code,
            undo_available: r.undo_available,
            undone: false,
            undo_error_code: None,
            activated: r.activated,
            profile_id: r.profile_id,
            profile_digest: r.profile_digest,
            profile_revision: r.profile_revision,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TxStatus {
    Committing,
    Completed,
    Failed,
    Undone,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct TxRecord {
    pub(crate) id: String,
    pub(crate) status: TxStatus,
    pub(crate) result: Option<ImportResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct Persisted {
    pub(crate) schema: u32,
    pub(crate) revision: u64,
    pub(crate) stage: Stage,
    pub(crate) presented: bool,
    pub(crate) skipped: bool,
    pub(crate) completion_version: u32,
    #[serde(default)]
    pub(crate) source: Option<SourceKind>,
    #[serde(default)]
    pub(crate) selection: Vec<String>,
    #[serde(default)]
    pub(crate) tx: Option<TxRecord>,
    #[serde(default)]
    pub(crate) result: Option<ImportResult>,
    #[serde(default)]
    pub(crate) seen: Vec<String>,
    /// Last user-facing failure, only a sanitized code; lets Error reopen after a restart.
    #[serde(default)]
    pub(crate) error: Option<ErrorView>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct SummaryRow {
    pub(crate) category: Category,
    pub(crate) selected: u32,
    pub(crate) total: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ChoiceView {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) category: Category,
    pub(crate) selected: bool,
    pub(crate) enabled: bool,
    pub(crate) danger: bool,
    pub(crate) requires: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct ReviewView {
    pub(crate) digest: String,
    pub(crate) blockers: Vec<Diagnostic>,
    pub(crate) warnings: Vec<Diagnostic>,
    pub(crate) rows: Vec<SummaryRow>,
    pub(crate) ready: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ValidationView {
    pub(crate) running: bool,
    pub(crate) passed: bool,
    pub(crate) checked: u64,
    pub(crate) total: Option<u64>,
    pub(crate) phases: Vec<ValidationProgress>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) loopback: LoopbackStatus,
    pub(crate) digest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ErrorView {
    pub(crate) code: String,
    pub(crate) retryable: bool,
    #[serde(default)]
    pub(crate) key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct Snapshot {
    pub(crate) schema: u32,
    pub(crate) revision: u64,
    pub(crate) stage: Stage,
    pub(crate) startup: Option<StartupKind>,
    pub(crate) recovery: Option<RecoveryKind>,
    pub(crate) auto_present: bool,
    pub(crate) source: Option<SourceKind>,
    pub(crate) candidate_name: Option<String>,
    pub(crate) candidate_revision: Option<u64>,
    pub(crate) candidate_diagnostics: Vec<Diagnostic>,
    pub(crate) snapshot_only: bool,
    pub(crate) takeover_available: bool,
    pub(crate) choices: Vec<ChoiceView>,
    pub(crate) rows: Vec<SummaryRow>,
    pub(crate) selected: u32,
    pub(crate) review: Option<ReviewView>,
    pub(crate) validation: Option<ValidationView>,
    pub(crate) tx_id: Option<String>,
    pub(crate) tx_status: Option<TxStatus>,
    pub(crate) busy: bool,
    pub(crate) result: Option<ImportResult>,
    pub(crate) error: Option<ErrorView>,
    pub(crate) notice: Option<String>,
    pub(crate) completion_version: u32,
    pub(crate) skipped: bool,
    /// True while the in-memory Result has not yet been saved; retry_completion only saves.
    #[serde(default)]
    pub(crate) completion_pending: bool,
    /// App data directory for the recovery "open data folder" action. No secrets.
    #[serde(default)]
    pub(crate) data_dir: String,
}
