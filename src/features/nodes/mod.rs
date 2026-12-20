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
    let input = files
        .profiles
        .cards()
        .into_iter()
        .find(|c| c.active)
        .and_then(|card| {
            if cmd.payload["id"].as_u64() != Some(card.id) {
                return None;
            }
            let yaml = crate::subscriptions::read_snapshot(&files.yaml).ok()?;
            let tree: serde_json::Value = serde_yaml::from_str(&yaml).ok()?;
            Some((card, tree, yaml))
        });
    let Some((card, tree, yaml)) = input else {
        return FeatureReply::error(
            cmd.envelope,
            "nodes",
            "profile_changed",
            crate::i18n::t().studio.stale,
        );
    };
    let id = format!(
        "native-{}-{}",
        card.id,
        &model::sha256_hex(yaml.as_bytes())[..16]
    );
    cmd.envelope.profile_id = Some(id.clone());
    cmd.action = "compose".into();
    cmd.payload = serde_json::json!({"profile_id":id,"revision":card.updated,"name":card.name,"raw_yaml":yaml,"tree":tree,"activate":true});
    handle(cmd)
}
