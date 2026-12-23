//! Module root owned by its team owner; shared contracts live in `super::common`.
use super::common::{FeatureCommand, FeatureReply};

mod diff;
#[cfg(test)]
mod fixtures;
pub(crate) mod i18n;
mod js;
mod merge;
mod model;
mod nodes;
pub(crate) mod runtime;

pub(crate) fn init(dir: &std::path::Path) {
    runtime::init(dir);
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    runtime::handle(command)
}

pub(crate) fn snapshot() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("enhance") {
        return snapshot;
    }
    runtime::snapshot()
}

/// Private process-entry hook. Call as the first statement of `main`, before
/// argument parsing or any app service/lock setup; in a worker child it becomes
/// the worker loop and exits, otherwise it only marks bootstrap complete.
pub(crate) fn worker_boot() {
    runtime::worker_boot();
}
