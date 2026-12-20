//! Clash Lite 7 configuration compatibility module: machine-readable table, restricted YAML
//! parsing, decisions/enforcement, digest diff and optional kernel -t verification helper.
use super::common::{FeatureCommand, FeatureReply};
mod diff;
mod engine;
mod kernel;
pub(crate) mod redact;
mod screen;
#[cfg(test)]
mod tests;
mod yaml;

pub(crate) fn init(dir: &std::path::Path) {
    engine::init(dir);
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    engine::handle(command)
}

pub(crate) fn snapshot() -> serde_json::Value {
    engine::snapshot()
}
