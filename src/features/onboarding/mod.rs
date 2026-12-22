//! Onboarding module root. All state is owned by the Rust backend; the view is read-only.
mod engine;
mod host;
mod store;
mod types;

use super::common::{FeatureCommand, FeatureReply};

#[cfg(test)]
pub(crate) use engine::{install_host, set_observer};
#[allow(
    unused_imports,
    reason = "the service bootstrap installs activation hooks; isolated modules use it in integration"
)]
pub(crate) use host::{install_service_activation, install_service_draft_cleanup};
pub(crate) use types::{
    Category, ChoiceView, ErrorView, LoopbackStatus, RecoveryKind, Snapshot, SourceKind, Stage,
    TxStatus,
};
// The adapter contract is re-exported for the real host wiring and for tests.
#[allow(
    unused_imports,
    reason = "adapter contract is used by host implementations outside this module"
)]
pub(crate) use types::{
    ActivationTarget, Choice, CommitReport, HostError, ImportResult, OnboardingHost, ReviewView,
    SourceCandidate, SourceRequest, StartupKind, SummaryRow, UndoReport, ValidationProgress,
    ValidationReport, ValidationView,
};

pub(crate) fn init(dir: &std::path::Path) {
    init_for_startup(dir, true);
}

/// Startup variant for tray / autostart launches. A fresh empty profile is not written or
/// presented until the first visible window is opened and `init(dir)` is called again.
pub(crate) fn init_for_startup(dir: &std::path::Path, window_open: bool) {
    engine::init_with(dir, window_open);
}

/// Service entry: returns after the action is complete. Use snapshot() concurrently to observe
/// validation progress and busy flags. Request payloads are never logged or persisted.
pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    engine::handle(command)
}

pub(crate) fn snapshot() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("onboarding") {
        return snapshot;
    }
    engine::snapshot_value()
}

pub(crate) fn snapshot_typed() -> Snapshot {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("onboarding")
        && let Ok(snapshot) = serde_json::from_value(snapshot)
    {
        return snapshot;
    }
    engine::snapshot_typed()
}

pub(crate) fn has_other_client_files() -> bool {
    store::has_other_client_files()
}

#[cfg(test)]
pub(crate) mod engine_tests;
#[cfg(test)]
mod tests;
