//! Migration runtime.
//!
//! Default production builds run `native` directly against `crate::backup::Bundle`,
//! live `Files`, and `subscriptions::Catalog` (no standalone `TargetDoc` store or journal).
//! Legacy `plan`/`txn`/`TargetDoc` workbench code is gated behind `experimental-workbenches` / `test`.
use crate::features::common::{FeatureCommand, FeatureReply};
#[cfg(any(test, feature = "experimental-workbenches"))]
use crate::features::common::{FeaturePhase, RequestEnvelope};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(any(test, feature = "experimental-workbenches"))]
use serde_json::json;
use std::path::Path;
#[cfg(any(test, feature = "experimental-workbenches"))]
use std::path::PathBuf;
#[cfg(any(test, feature = "experimental-workbenches"))]
use std::sync::Mutex;
#[cfg(any(test, feature = "experimental-workbenches"))]
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod crypto;
pub(crate) mod locale;
pub(crate) mod model;
pub(crate) mod native;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) mod plan;
pub(crate) mod source;
pub(crate) mod sqlite;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) mod txn;
pub(crate) mod webdav;
pub(crate) mod zip;

#[cfg(any(test, feature = "experimental-workbenches"))]
use model::*;

#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) const MODULE: &str = "migration";

#[cfg(any(test, feature = "experimental-workbenches"))]
#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct Job {
    pub id: String,
    pub kind: String,
    pub stage: String,
    pub phase: FeaturePhase,
    pub done: usize,
    pub total: usize,
    pub started: u64,
    pub updated: u64,
    #[serde(default)]
    pub finished: Option<u64>,
    #[serde(default)]
    pub cancellable: bool,
    #[serde(default)]
    pub cancel_requested: bool,
    #[serde(default)]
    pub error: Option<ErrorView>,
    #[serde(default)]
    pub result: Option<Value>,
}

#[cfg(any(test, feature = "experimental-workbenches"))]
impl Job {
    fn active(&self) -> bool {
        !matches!(
            self.phase,
            FeaturePhase::Done | FeaturePhase::Failed | FeaturePhase::Cancelled
        )
    }
}

#[cfg(any(test, feature = "experimental-workbenches"))]
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct HistoryEntry {
    pub at: u64,
    pub kind: String,
    pub imported: usize,
    pub before_revision: u64,
    pub after_revision: u64,
}

#[cfg(any(test, feature = "experimental-workbenches"))]
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct LastApply {
    pub at: u64,
    pub before_hash: String,
    pub after_hash: String,
    pub before_revision: u64,
    pub after_revision: u64,
    pub restore_point: String,
    pub imported: usize,
}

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

#[cfg(not(any(test, feature = "experimental-workbenches")))]
pub(crate) fn init(dir: &Path) {
    native::init(dir);
}

#[cfg(not(any(test, feature = "experimental-workbenches")))]
pub(crate) fn snapshot() -> Value {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = super::remote_snapshot("migration") {
        return snapshot;
    }
    native::snapshot()
}

#[cfg(not(any(test, feature = "experimental-workbenches")))]
pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    native::handle(command)
}

#[cfg(any(test, feature = "experimental-workbenches"))]
mod legacy;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) use legacy::*;
