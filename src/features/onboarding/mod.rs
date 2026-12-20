//! Onboarding module root. All state is owned by the Rust backend; the view is read-only.
mod engine;
mod host;
mod store;
mod types;

use super::common::{FeatureCommand, FeatureReply};

// Installation and observer hooks are the service integration seam. They are
// exercised by the module's host/UI tests and must stay reachable after merge.
#[allow(
    unused_imports,
    reason = "host integration exports are called by the service wiring"
)]
pub(crate) use engine::{install_host, set_observer};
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
    Choice, CommitReport, HostError, ImportResult, OnboardingHost, ReviewView, SourceCandidate,
    SourceRequest, StartupKind, SummaryRow, UndoReport, ValidationProgress, ValidationReport,
    ValidationView,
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
    engine::snapshot_value()
}

#[cfg(test)]
pub(crate) mod engine_tests;
#[cfg(test)]
mod tests;
