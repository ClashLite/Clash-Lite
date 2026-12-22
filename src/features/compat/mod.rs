//! Clash Lite 7 configuration compatibility module: machine-readable table, restricted YAML
//! parsing, decisions/enforcement, digest diff and optional kernel -t verification helper.
use super::common::{FeatureCommand, FeatureReply};
mod diff;
mod engine;
mod host;
mod kernel;
pub(crate) mod redact;
mod screen;
#[cfg(test)]
mod tests;
mod yaml;

pub(crate) fn init(dir: &std::path::Path) {
    match host::installed_applier() {
        Some(applier) => engine::init_with_applier(dir, applier),
        None => engine::init(dir),
    }
}

pub(crate) fn install_host_bridge(tx: std::sync::mpsc::Sender<crate::service::Message>) {
    host::install(tx);
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    engine::handle(command)
}

pub(crate) fn snapshot() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("compat") {
        return snapshot;
    }
    engine::snapshot()
}
