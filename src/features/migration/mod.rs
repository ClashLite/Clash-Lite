//! Migration runtime: the native transaction over `crate::backup::Bundle`, the live
//! `Files` and `subscriptions::Catalog`, plus the source adapters and WebDAV backup.
use crate::features::common::{FeatureCommand, FeatureReply};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(crate) mod crypto;
pub mod locale;
#[cfg(test)]
pub(crate) use clashlite_migration::sqlite;
pub(crate) use clashlite_migration::{model, source};
// Kept reachable for the common re-export surface; the ZIP reader that consumed
// these now lives in clashlite-migration and uses clashlite-common directly.
#[allow(unused_imports)]
pub(crate) use crate::features::common::{crc32, inflate_raw};
pub mod native;
pub(crate) mod webdav;

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct WebDavConfig {
    pub endpoint: String,
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    pub remote: String,
    #[serde(default = "default_keep")]
    pub keep: u32,
}

fn default_keep() -> u32 {
    10
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct WebDavVersion {
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
    pub at: u64,
}

pub(crate) fn init(dir: &Path) {
    native::init(dir);
}

pub fn snapshot() -> serde_json::Value {
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    if let Some(snapshot) = super::remote_snapshot("migration") {
        return snapshot;
    }
    native::snapshot()
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    native::handle(command)
}

/// Serializes tests that touch the shared native migration store.
#[cfg(test)]
pub(crate) mod test_lock {
    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    pub(crate) fn guard() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod webdav_tests;
