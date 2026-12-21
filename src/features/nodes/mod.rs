//! Nodes feature: stable identity, groups, selection, delay probes, local edits.
pub(crate) mod compose;
pub(crate) mod diag;
pub(crate) mod group;
pub(crate) mod i18n;
pub(crate) mod identity;
pub(crate) mod localnode;
pub(crate) mod model;
pub(crate) mod regexlite;
pub(crate) mod regions;
mod runtime;
#[cfg(test)]
mod tests;

use super::common::{FeatureCommand, FeatureReply};
use runtime::Runtime;
use std::sync::{Mutex, MutexGuard};

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

fn runtime() -> MutexGuard<'static, Option<Runtime>> {
    RUNTIME.lock().unwrap_or_else(|e| e.into_inner())
}

/// Select the store directory. Repeated calls switch stores without touching any other directory.
pub(crate) fn init(dir: &std::path::Path) {
    *runtime() = Some(Runtime::load(dir));
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    let mut guard = runtime();
    match guard.as_mut() {
        Some(rt) => rt.handle(command),
        None => FeatureReply::error(
            command.envelope,
            "nodes",
            "not_initialized",
            "Nodes store is not initialized.",
        ),
    }
}

pub(crate) fn snapshot() -> serde_json::Value {
    let mut guard = runtime();
    match guard.as_mut() {
        Some(rt) => rt.snapshot_value(),
        None => serde_json::Value::Null,
    }
}

pub(crate) fn publication(cmd: &FeatureCommand) -> Option<super::Draft> {
    runtime().as_mut()?.publication(cmd)
}

pub(crate) fn load_native(mut cmd: FeatureCommand, files: &crate::core::Files) -> FeatureReply {
    let labels = &crate::i18n::t().studio;
    let source = match cmd.payload.get("id") {
        None | Some(serde_json::Value::Null) => Some((labels.nodes.to_owned(), BLANK.to_owned())),
        Some(id) => id
            .as_u64()
            .and_then(|id| files.profiles.snapshot_for_copy(id)),
    };
    let Some((default_name, yaml)) = source else {
        return FeatureReply::error(cmd.envelope, "nodes", "profile_changed", labels.stale);
    };
    let name = cmd.payload["name"].as_str().unwrap_or(&default_name).trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return FeatureReply::error(
            cmd.envelope,
            "nodes",
            "invalid_name",
            labels.invalid_custom_name,
        );
    }
    let Ok(tree) = serde_yaml::from_str::<serde_json::Value>(&yaml) else {
        return FeatureReply::error(cmd.envelope, "nodes", "invalid_yaml", labels.custom_failed);
    };
    // A second copy of the same subscription must not reuse the first editor's overlays.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let id = format!("custom-{stamp}-{}", cmd.envelope.base_revision);
    cmd.envelope.profile_id = Some(id.clone());
    cmd.action = "compose".into();
    cmd.payload = serde_json::json!({"profile_id":id,"revision":1,"origin":"manual","stage":"custom","name":name,"raw_yaml":yaml,"tree":tree,"activate":true});
    handle(cmd)
}

// Collect subsequently added nodes without requiring a subscription or a placeholder server.
const BLANK: &str = "proxies: []
proxy-groups:
  - name: PROXY
    type: select
    include-all: true
rules:
  - MATCH,PROXY
";
