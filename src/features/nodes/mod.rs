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
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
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

pub use clashlite_nodes::model::{GroupDef, LocalRule, MemberSource};
pub use clashlite_nodes::runtime::panel::Pane;

/// Only a narrow projection is available to mobile callers. A running script
/// or catalog transaction must never block a Binder query on this mutex.
pub fn panel(
    view: Pane<'_>,
    offset: usize,
    query: &str,
) -> Result<serde_json::Value, &'static str> {
    ensure_translator();
    let mut guard = RUNTIME.try_lock().map_err(|_| "busy")?;
    guard.as_mut().ok_or("busy")?.panel(view, offset, query)
}

pub fn identity() -> Result<(u64, Option<String>), &'static str> {
    let guard = RUNTIME.try_lock().map_err(|_| "busy")?;
    let (version, id) = guard.as_ref().ok_or("busy")?.panel_identity();
    Ok((version, id.map(str::to_owned)))
}

pub fn rules(revision: u64, profile: &str) -> Result<Vec<LocalRule>, &'static str> {
    let guard = RUNTIME.try_lock().map_err(|_| "busy")?;
    let rt = guard.as_ref().ok_or("busy")?;
    if rt.panel_identity() != (revision, Some(profile)) {
        return Err("stale");
    }
    rt.panel_rules().ok_or("stale")
}

pub(crate) struct Task {
    command: FeatureCommand,
    reply: async_channel::Sender<FeatureReply>,
    source: Option<(String, std::path::PathBuf, u64)>,
}

impl Task {
    pub(crate) fn prepare(
        command: FeatureCommand,
        reply: async_channel::Sender<FeatureReply>,
        catalog: &crate::subscriptions::Catalog,
    ) -> Self {
        let source = if command.action == "load_native" {
            command.payload["id"]
                .as_u64()
                .and_then(|id| catalog.editor_source(id))
        } else {
            None
        };
        Self {
            command,
            reply,
            source,
        }
    }
    pub(crate) fn run(self) {
        if self.command.action == "close_editor" {
            if let Some(rt) = runtime().as_mut() {
                rt.close_panel();
            }
            return;
        }
        if self.reply.is_closed() {
            return;
        }
        let result = if self.command.action == "load_native" {
            load_copy(self.command, self.source)
        } else {
            handle(self.command)
        };
        let _ = self.reply.try_send(result);
    }
}

pub(crate) fn load_native(cmd: FeatureCommand, files: &crate::core::Files) -> FeatureReply {
    let source = cmd.payload["id"]
        .as_u64()
        .and_then(|id| files.profiles.editor_source(id));
    load_copy(cmd, source)
}

fn load_copy(
    mut cmd: FeatureCommand,
    source: Option<(String, std::path::PathBuf, u64)>,
) -> FeatureReply {
    let labels = &crate::i18n::t().studio;
    let catalog_id = cmd.payload["id"].as_u64();
    let snapshot = match catalog_id {
        None => Some((labels.nodes.to_owned(), BLANK.to_owned(), 1)),
        Some(_) => source.and_then(|(name, path, stamp)| {
            Some((
                name,
                crate::subscriptions::read_snapshot(&path).ok()?,
                stamp,
            ))
        }),
    };
    let Some((default_name, yaml, updated)) = snapshot else {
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
