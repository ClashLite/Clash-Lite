//! Thin glue to the `clashlite-enhance` crate: macOS remote-snapshot routing
//! and the localized draft display name stay in the host; the engine itself
//! (state, chain execution, worker) lives in the crate with no UI/i18n.
use super::common::{FeatureCommand, FeatureReply};

pub mod i18n;

/// Compatibility surface for existing `enhance::runtime::*` callers
/// (service.rs). Functions that need a display name inject the host's
/// localized `studio.enhance` label here.
pub(crate) mod runtime {
    pub use clashlite_enhance::runtime::{forget_source, observe_source, source_tree_digest};

    pub(crate) fn recompute_authorized(
        profile_id: &str,
        revision: u64,
        tree: &serde_json::Value,
    ) -> Result<Option<super::super::Draft>, String> {
        clashlite_enhance::recompute_authorized(
            profile_id,
            revision,
            tree,
            crate::i18n::t().studio.enhance,
        )
    }

    pub(crate) fn publication(
        cmd: &super::super::common::FeatureCommand,
    ) -> Option<super::super::Draft> {
        clashlite_enhance::publication(cmd, crate::i18n::t().studio.enhance)
    }
}

pub(crate) fn init(dir: &std::path::Path) {
    clashlite_enhance::init(dir);
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    clashlite_enhance::handle(command)
}

pub fn snapshot() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("enhance") {
        return snapshot;
    }
    clashlite_enhance::snapshot()
}

pub fn source_meta(profile_id: &str) -> serde_json::Value {
    clashlite_enhance::source_meta(profile_id)
}

pub fn dynamic_replace_preview(name: &str, pattern: &str, replacement: &str) -> Option<String> {
    clashlite_enhance::dynamic_replace_preview(name, pattern, replacement)
}

pub fn precheck_all(sources: Vec<(String, u64, serde_json::Value)>) -> serde_json::Value {
    clashlite_enhance::precheck_all(sources)
}

pub fn set_last_precheck(value: serde_json::Value) {
    clashlite_enhance::set_last_precheck(value);
}

/// Private process-entry hook. Call as the first statement of `main`, before
/// argument parsing or any app service/lock setup; in a worker child it becomes
/// the worker loop and exits, otherwise it only marks bootstrap complete.
pub fn worker_boot() {
    clashlite_enhance::worker_boot();
}

#[cfg(target_os = "android")]
pub use clashlite_enhance::runtime::install_android_worker;
