//! Feature editors stage changes. The service alone publishes them to the live catalog.
pub use clashlite_common::Draft;
pub mod common;
pub mod compat;
pub mod enhance;
pub mod migration;
pub mod network;

pub(crate) fn init(dir: &std::path::Path) {
    enhance::init(dir);
    migration::init(dir);
}

/// Only a regular feature command writes to the shared reply slot. A mobile
/// review uses its own channel, dropped as soon as the reader leaves.
pub(crate) enum Work {
    Command(common::FeatureCommand),
    Precheck(enhance::review::Batch),
}

impl Work {
    pub(crate) fn run(self) {
        match self {
            Self::Command(command) => dispatch(command),
            Self::Precheck(batch) => batch.run(),
        }
    }
}

/// Called on the single service thread. A module owns its validation and persists its snapshot before replying.
pub(crate) fn dispatch(command: common::FeatureCommand) {
    let reply = match command.module.as_str() {
        "enhance" => enhance::handle(command),
        "migration" => migration::handle(command),
        _ => common::FeatureReply::error(
            command.envelope,
            "unknown",
            "unknown_module",
            "Unknown feature module.",
        ),
    };
    common::remember_reply(reply);
    crate::session::poke();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(Default)]
struct RemoteFeatures {
    snapshots: std::collections::BTreeMap<String, serde_json::Value>,
    reply: Option<common::FeatureReply>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
static REMOTE: std::sync::OnceLock<std::sync::Mutex<RemoteFeatures>> = std::sync::OnceLock::new();

/// A lightweight window uses the snapshots produced by the process that owns
/// the service thread. Keeping this cache at the module boundary avoids
/// initializing a second backend in the UI process.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn remote_snapshot(module: &str) -> Option<serde_json::Value> {
    REMOTE
        .get()?
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .snapshots
        .get(module)
        .cloned()
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn remote_wire() -> serde_json::Value {
    let mut snapshots = serde_json::Map::new();
    snapshots.insert("enhance".into(), enhance::snapshot());
    snapshots.insert("migration".into(), migration::snapshot());
    serde_json::json!({
        "snapshots": snapshots,
        "reply": common::last_reply(),
    })
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_wire(value: serde_json::Value) {
    let Some(fields) = value.as_object() else {
        return;
    };
    let mut remote = REMOTE
        .get_or_init(|| std::sync::Mutex::new(RemoteFeatures::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    remote.snapshots.clear();
    if let Some(snapshots) = fields.get("snapshots").and_then(|value| value.as_object()) {
        for (module, snapshot) in snapshots {
            remote.snapshots.insert(module.clone(), snapshot.clone());
        }
    }
    remote.reply = fields
        .get("reply")
        .and_then(|reply| clashlite_common::from_json_value(reply).ok());
    if let Some(reply) = remote.reply.clone() {
        common::remember_reply(reply);
    }
}
