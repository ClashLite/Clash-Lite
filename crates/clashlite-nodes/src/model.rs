//! Wire and persistence types for the nodes module. The persisted state holds
//! wire-level node objects (which may contain credentials) and is written only
//! inside the module's private state directory; snapshots and diagnostics are
//! built from redacted views, never by serializing these types directly.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA_VERSION: u32 = 1;
pub const GROUP_KINDS: [&str; 4] = ["select", "url-test", "fallback", "load-balance"];
pub const RESERVED_GROUP_NAMES: [&str; 3] = ["DIRECT", "REJECT", "GLOBAL"];
pub const BUILTIN_MEMBERS: [&str; 5] = ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"];
pub const DEFAULT_TEST_URL: &str = "https://www.gstatic.com/generate_204";
pub const DEFAULT_INTERVAL: u64 = 300;
pub const MIN_INTERVAL: u64 = 30;
pub const MAX_INTERVAL: u64 = 86400;
pub const DEFAULT_TOLERANCE: u64 = 50;
pub const MAX_TOLERANCE: u64 = 60000;
pub const DEFAULT_STRATEGY: &str = "round-robin";
pub const STRATEGIES: [&str; 2] = ["round-robin", "consistent-hashing"];
pub const MAX_MEMBERS_PER_SOURCE: usize = 5000;
pub const MAX_GROUP_SOURCES: usize = 64;
pub const MAX_GROUPS: usize = 256;
pub const MAX_LOCAL_NODES: usize = 5000;
pub const MAX_RULE_VALUE_CHARS: usize = 512;
pub const MAX_GROUP_NAME_CHARS: usize = 64;
pub const MAX_FILTER_CHARS: usize = 128;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rename {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemberSource {
    Hand {
        #[serde(default)]
        members: Vec<String>,
    },
    Region {
        #[serde(default)]
        region: String,
    },
    Keyword {
        #[serde(default)]
        keyword: String,
    },
    Regex {
        #[serde(default)]
        pattern: String,
    },
    Providers {
        #[serde(default)]
        names: Vec<String>,
    },
}

// Flat helper avoids serde's internally-tagged Content buffering state machine (~40 symbols).
impl<'de> Deserialize<'de> for MemberSource {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            kind: String,
            #[serde(default)]
            members: Vec<String>,
            #[serde(default)]
            region: String,
            #[serde(default)]
            keyword: String,
            #[serde(default)]
            pattern: String,
            #[serde(default)]
            names: Vec<String>,
        }
        let raw = Raw::deserialize(deserializer)?;
        match raw.kind.as_str() {
            "hand" => Ok(Self::Hand {
                members: raw.members,
            }),
            "region" => Ok(Self::Region { region: raw.region }),
            "keyword" => Ok(Self::Keyword {
                keyword: raw.keyword,
            }),
            "regex" => Ok(Self::Regex {
                pattern: raw.pattern,
            }),
            "providers" => Ok(Self::Providers { names: raw.names }),
            other => Err(serde::de::Error::unknown_variant(
                other,
                &["hand", "region", "keyword", "regex", "providers"],
            )),
        }
    }
}

impl MemberSource {
    pub fn kind(&self) -> &'static str {
        match self {
            MemberSource::Hand { .. } => "hand",
            MemberSource::Region { .. } => "region",
            MemberSource::Keyword { .. } => "keyword",
            MemberSource::Regex { .. } => "regex",
            MemberSource::Providers { .. } => "providers",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupDef {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub sources: Vec<MemberSource>,
    #[serde(default)]
    pub excludes: Vec<MemberSource>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub interval: Option<u64>,
    #[serde(default)]
    pub tolerance: Option<u64>,
    #[serde(default)]
    pub strategy: Option<String>,
}

impl GroupDef {
    pub fn url_effective(&self) -> &str {
        self.url.as_deref().unwrap_or(DEFAULT_TEST_URL)
    }
    pub fn interval_effective(&self) -> u64 {
        self.interval.unwrap_or(DEFAULT_INTERVAL)
    }
    pub fn tolerance_effective(&self) -> u64 {
        self.tolerance.unwrap_or(DEFAULT_TOLERANCE)
    }
    pub fn strategy_effective(&self) -> &str {
        self.strategy.as_deref().unwrap_or(DEFAULT_STRATEGY)
    }
    pub fn has_auto_sources(&self) -> bool {
        self.sources
            .iter()
            .any(|s| !matches!(s, MemberSource::Hand { .. }))
            || !self.excludes.is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SelectionState {
    Valid,
    InvalidMissing,
    InvalidNotMember,
    NeedsReview,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SelectionRecord {
    pub group: String,
    /// Canonical member reference: `n:<node_id>`, `g:<group name>` or `b:<builtin>`.
    pub member_id: String,
    pub member_name: String,
    pub member_kind: String,
    pub state: SelectionState,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalRule {
    pub kind: String,
    pub value: String,
    pub target: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeOrigin {
    Subscription,
    Local,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeRecord {
    pub node_id: String,
    pub name: String,
    /// Protocol `type` field of the wire object.
    pub kind: String,
    pub provider: Option<String>,
    pub source_id: Option<String>,
    /// Fingerprint of non-display attributes: provider + protocol endpoint and
    /// transport shape (never name, order, delay or credentials).
    pub fp: String,
    pub origin: NodeOrigin,
    /// ISO region code, empty when unknown.
    pub region: String,
    /// Wire object after any local edit (contains credentials for some protocols).
    pub object: Value,
    /// Unedited wire object supplied by the subscription/provider; kept so
    /// resetting a local overlay restores the original credentials without
    /// exposing them in snapshots.
    #[serde(default)]
    pub baseline: Option<Value>,
    /// Whether the subscription/provider currently supplies this node.
    pub present: bool,
    /// Subscription node hidden by a local deletion tombstone.
    pub deleted: bool,
    /// Locally disabled node (still present, excluded from composition).
    pub disabled: bool,
}

impl NodeRecord {
    pub fn active(&self) -> bool {
        self.present && !self.deleted && !self.disabled
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalOverlay {
    /// Local-only node wire objects keyed by stable node id (`local:...`).
    #[serde(default)]
    pub added: BTreeMap<String, Value>,
    #[serde(default)]
    pub added_order: Vec<String>,
    /// Full replacement wire objects for subscription nodes after local edits.
    #[serde(default)]
    pub edits: BTreeMap<String, Value>,
    #[serde(default)]
    pub disabled: BTreeSet<String>,
    #[serde(default)]
    pub deleted: BTreeSet<String>,
    /// Original subscription node ID → active replacement. Never store a URL or a rule here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_replacements: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    Pending,
    Loaded,
    Empty,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderState {
    pub name: String,
    pub status: ProviderStatus,
    pub node_count: usize,
}

/// A completed delay probe bound to the exact profile/source/module revision
/// and batch it was started for. A record whose binding no longer matches the
/// profile is stale and must never be shown as a current measurement.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DelayRecord {
    pub node_id: String,
    pub batch_id: String,
    /// `measured`, `timeout` or `failed`; absence of a record means untested.
    pub status: String,
    pub delay_ms: Option<u64>,
    pub measured_at: u64,
    pub profile_id: String,
    pub source_revision: u64,
    pub module_revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub schema_version: u32,
    pub profile_id: String,
    pub name: String,
    pub origin: String,
    pub stage: String,
    pub enhanced: bool,
    pub network_planned: bool,
    pub source_revision: u64,
    pub module_revision: u64,
    /// SHA-256 of the raw candidate YAML (or canonical candidate tree JSON when
    /// only a tree was supplied). Secret-free digest only.
    pub source_digest: String,
    /// SHA-256 of the last successfully composed YAML.
    pub composed_digest: String,
    /// Source tree (wire objects). Contains credentials; never snapshotted.
    pub source_tree: Value,
    /// Catalog profile this custom editor was copied from. Refreshes update
    /// only profiles still bound to the same stable source identity.
    #[serde(default)]
    pub source_binding: Option<SourceBinding>,
    /// Additional subscription sources contributing nodes to this pool profile.
    #[serde(default)]
    pub extra_sources: Vec<SourceBinding>,
    /// Last successfully composed config tree/YAML; contains credentials and
    /// is persisted for the host but never included in snapshots.
    #[serde(default)]
    pub composed_tree: Value,
    #[serde(default)]
    pub composed_yaml: String,
    pub nodes: BTreeMap<String, NodeRecord>,
    /// Display/composition order of node ids (subscription order then local order).
    #[serde(default)]
    pub node_order: Vec<String>,
    pub providers: BTreeMap<String, ProviderState>,
    pub groups: BTreeMap<String, GroupDef>,
    pub group_order: Vec<String>,
    pub selections: BTreeMap<String, SelectionRecord>,
    pub local: LocalOverlay,
    pub local_rules: Vec<LocalRule>,
    #[serde(default)]
    pub delay_results: BTreeMap<String, DelayRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceBinding {
    pub source_id: String,
    pub source_revision: u64,
    pub source_digest: String,
}

/// Last publication attempt reported by the host service. Kept in memory so a
/// failed publish never looks like a saved-but-live profile.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PublishOutcome {
    pub profile_id: String,
    pub digest: String,
    pub ok: bool,
    pub error: Option<String>,
    pub at_ms: u64,
}

impl Profile {
    pub fn new(profile_id: &str, name: &str) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            profile_id: profile_id.to_owned(),
            name: name.to_owned(),
            origin: "profile".to_owned(),
            stage: "stage".to_owned(),
            enhanced: false,
            network_planned: false,
            source_revision: 0,
            module_revision: 0,
            source_digest: String::new(),
            composed_digest: String::new(),
            source_tree: Value::Object(serde_json::Map::new()),
            source_binding: None,
            extra_sources: Vec::new(),
            composed_tree: Value::Object(serde_json::Map::new()),
            composed_yaml: String::new(),
            nodes: BTreeMap::new(),
            node_order: Vec::new(),
            providers: BTreeMap::new(),
            groups: BTreeMap::new(),
            group_order: Vec::new(),
            selections: BTreeMap::new(),
            local: LocalOverlay::default(),
            local_rules: Vec::new(),
            delay_results: BTreeMap::new(),
        }
    }

    /// Returns all bound subscription sources (primary first, then extra pool sources).
    pub fn all_sources(&self) -> Vec<&SourceBinding> {
        let mut out = Vec::with_capacity(self.extra_sources.len() + 1);
        if let Some(primary) = self.source_binding.as_ref() {
            out.push(primary);
        }
        out.extend(self.extra_sources.iter());
        out
    }

    /// Whether this profile pulls nodes from `source_id` (either primary or pool extra).
    pub fn binds_source(&self, source_id: &str) -> bool {
        self.all_sources().iter().any(|s| s.source_id == source_id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleState {
    pub schema_version: u32,
    pub global_revision: u64,
    pub active_profile: Option<String>,
    pub profiles: BTreeMap<String, Profile>,
}

impl Default for ModuleState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            global_revision: 0,
            active_profile: None,
            profiles: BTreeMap::new(),
        }
    }
}

impl ModuleState {
    pub fn bump(&mut self) {
        self.global_revision = self.global_revision.saturating_add(1);
    }
}

/// Requested provider status update in a compose payload. Unknown providers
/// default to `Pending` so a provider that has not arrived yet is never
/// mistaken for an intentionally empty one.
pub fn parse_provider_status(value: Option<&Value>) -> Result<ProviderStatus, String> {
    match value.and_then(Value::as_str).unwrap_or("pending") {
        "pending" | "loading" | "not_loaded" => Ok(ProviderStatus::Pending),
        "loaded" | "ready" => Ok(ProviderStatus::Loaded),
        "empty" => Ok(ProviderStatus::Empty),
        "failed" | "error" => Ok(ProviderStatus::Failed),
        other => Err(format!("unknown provider status: {other}")),
    }
}

pub use clashlite_common::sha256_hex;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_source_tagging_is_stable() {
        let parsed: MemberSource = serde_json::from_value(serde_json::json!({
            "kind": "regex", "pattern": "^香港"
        }))
        .unwrap();
        assert_eq!(
            parsed,
            MemberSource::Regex {
                pattern: "^香港".into()
            }
        );
        let round = serde_json::to_value(&parsed).unwrap();
        assert_eq!(round["kind"], "regex");
    }

    #[test]
    fn provider_status_aliases_and_errors() {
        assert_eq!(
            parse_provider_status(None).unwrap(),
            ProviderStatus::Pending
        );
        assert_eq!(
            parse_provider_status(Some(&Value::String("loaded".into()))).unwrap(),
            ProviderStatus::Loaded
        );
        assert_eq!(
            parse_provider_status(Some(&Value::String("empty".into()))).unwrap(),
            ProviderStatus::Empty
        );
        assert!(parse_provider_status(Some(&Value::String("wat".into()))).is_err());
    }

    #[test]
    fn sha256_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
