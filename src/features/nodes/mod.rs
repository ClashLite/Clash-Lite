//! Nodes feature: stable identity, groups, selection, delay probes, local edits.
//! The engine lives in the `clashlite-nodes` crate; this module keeps the
//! host-only wiring (locale injection, remote snapshots, native loading).

pub use clashlite_nodes::group;
pub mod i18n;
pub use clashlite_nodes::localnode;
#[cfg(test)]
pub(crate) use clashlite_nodes::model;
#[cfg(test)]
pub(crate) use clashlite_nodes::runtime;
#[cfg(test)]
mod tests;

use super::common::{FeatureCommand, FeatureReply};
use clashlite_nodes::Runtime;
use std::sync::{Mutex, MutexGuard};

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

fn ensure_translator() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| clashlite_nodes::diag::set_translator(i18n::text_args));
}

fn runtime() -> MutexGuard<'static, Option<Runtime>> {
    ensure_translator();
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

pub fn snapshot() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("nodes") {
        return snapshot;
    }
    let mut guard = runtime();
    match guard.as_mut() {
        Some(rt) => rt.snapshot_value(),
        None => serde_json::Value::Null,
    }
}

pub(crate) fn publication(cmd: &FeatureCommand) -> Option<super::Draft> {
    runtime()
        .as_mut()?
        .publication(cmd, crate::i18n::t().studio.nodes)
}

/// Record the host's publish attempt so the page can distinguish a saved
/// draft from one the kernel catalog accepted.
pub(crate) fn record_publication(
    profile_id: &str,
    digest: &str,
    result: Result<(), String>,
) -> bool {
    let mut guard = runtime();
    match guard.as_mut() {
        Some(rt) => rt.record_publication(profile_id, digest, result),
        None => false,
    }
}

/// Reapply the latest source snapshot to every custom profile bound to
/// `source_id`. Each profile commits atomically; failures leave it untouched.
#[cfg(test)]
pub(crate) fn refresh_source(
    source_id: &str,
    source_revision: u64,
    source_digest: &str,
    raw_yaml: &str,
) -> runtime::SourceRefreshReport {
    let mut guard = runtime();
    match guard.as_mut() {
        Some(rt) => rt.refresh_source(source_id, source_revision, source_digest, raw_yaml),
        None => runtime::SourceRefreshReport::not_initialized(source_id, source_revision),
    }
}

pub(crate) fn load_native(mut cmd: FeatureCommand, files: &crate::core::Files) -> FeatureReply {
    let labels = &crate::i18n::t().studio;
    let catalog_id = cmd.payload.get("id").and_then(serde_json::Value::as_u64);
    let source = match catalog_id {
        None => Some((labels.nodes.to_owned(), BLANK.to_owned())),
        Some(id) => files.profiles.snapshot_for_copy(id),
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
    let (binding, revision) = match catalog_id {
        Some(catalog_id) => {
            let updated = files
                .profiles
                .cards()
                .into_iter()
                .find(|c| c.id == catalog_id)
                .map(|c| c.updated)
                .unwrap_or(1);
            let source_revision = cmd.payload["source_revision"]
                .as_u64()
                .unwrap_or(updated)
                .max(1);
            let source_id = cmd.payload["source_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("catalog:{catalog_id}"));
            (
                Some(serde_json::json!({
                    "source_id": source_id,
                    "source_revision": source_revision,
                    "source_digest": super::common::sha256_hex(yaml.as_bytes()),
                })),
                source_revision,
            )
        }
        None => (None, 1),
    };
    let mut payload = serde_json::json!({"profile_id":id,"revision":revision,"origin":"manual","stage":"custom","name":name,"raw_yaml":yaml,"tree":tree,"activate":true});
    if let Some(binding) = binding {
        payload["source_binding"] = binding;
    }
    cmd.envelope.profile_id = Some(id.clone());
    cmd.action = "compose".into();
    cmd.payload = payload;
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
