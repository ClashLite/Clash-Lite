//! Unified compilation pipeline & bounded static-profile cache.
//!
//! Orders global enhance items ahead of profile-scoped items into a single
//! deterministic pipeline and caches compiled outputs by
//! `(source_digest, nodes_digest, chain_digest, net_prefs_digest)` so static
//! profiles skip redundant YAML/JS compilation.

use std::collections::VecDeque;

use clashlite_common::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Item, ScopeKind};

/// Maximum cached compiled pipeline results kept in memory.
pub const MAX_CACHE_ENTRIES: usize = 16;

/// Composite cache key covering every input that can affect compiled output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineKey {
    pub source_digest: String,
    pub nodes_digest: String,
    pub chain_digest: String,
    pub net_prefs_digest: String,
}

impl PipelineKey {
    pub fn composite_digest(&self) -> String {
        let joined = format!(
            "{}:{}:{}:{}",
            self.source_digest, self.nodes_digest, self.chain_digest, self.net_prefs_digest
        );
        sha256_hex(joined.as_bytes())
    }
}

/// Cached output of one compiled pipeline run.
#[derive(Clone)]
pub struct PipelineOutput {
    pub composite_digest: String,
    pub draft: clashlite_common::Draft,
    pub diff: Value,
    pub steps: Value,
    pub cache_hit: bool,
}

/// Bounded FIFO/LRU cache preventing redundant recompilation of unchanged profiles.
#[derive(Default)]
pub struct PipelineCache {
    entries: VecDeque<(String, PipelineOutput)>,
}

impl PipelineCache {
    pub fn get(&mut self, key: &PipelineKey) -> Option<PipelineOutput> {
        let digest = key.composite_digest();
        let pos = self.entries.iter().position(|(k, _)| k == &digest)?;
        let (k, mut out) = self.entries.remove(pos)?;
        out.cache_hit = true;
        self.entries.push_back((k, out.clone()));
        Some(out)
    }

    pub fn insert(&mut self, key: &PipelineKey, mut out: PipelineOutput) {
        let digest = key.composite_digest();
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &digest) {
            self.entries.remove(pos);
        }
        if self.entries.len() >= MAX_CACHE_ENTRIES {
            self.entries.pop_front();
        }
        out.composite_digest = digest.clone();
        out.cache_hit = false;
        self.entries.push_back((digest, out));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Builds the ordered active pipeline for `profile_id`:
/// all enabled, trusted global items first (preserving order), followed by
/// enabled, trusted items scoped to `profile_id` (preserving order).
pub(crate) fn ordered_pipeline(items: &[Item], profile_id: &str) -> Vec<Item> {
    let mut global = Vec::new();
    let mut scoped = Vec::new();
    for item in items {
        if !item.enabled || !item.is_trusted() || !item.applies_to(profile_id) {
            continue;
        }
        match item.scope {
            ScopeKind::Global => global.push(item.clone()),
            ScopeKind::Profile => scoped.push(item.clone()),
        }
    }
    global.extend(scoped);
    global
}

/// Builds a deterministic [`PipelineKey`] from the four stage digests.
pub fn pipeline_key(
    source_digest: impl Into<String>,
    nodes_digest: impl Into<String>,
    chain_digest: impl Into<String>,
    net_prefs_digest: impl Into<String>,
) -> PipelineKey {
    PipelineKey {
        source_digest: source_digest.into(),
        nodes_digest: nodes_digest.into(),
        chain_digest: chain_digest.into(),
        net_prefs_digest: net_prefs_digest.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, chain_digest, item_digest};
    use serde_json::json;

    fn make_item(id: &str, scope: ScopeKind, target: Option<&str>, enabled: bool) -> Item {
        let mut item = Item {
            id: id.into(),
            name: id.into(),
            scope,
            profile_id: target.map(str::to_owned),
            kind: Kind::Merge,
            format_version: 1,
            enabled,
            trusted_digest: None,
            source: "manual".into(),
            definition: json!({"mode": "rule"}),
            digest: String::new(),
            history: Vec::new(),
            source_url: None,
            source_digest: None,
        };
        item.digest = item_digest(&item);
        item.trusted_digest = Some(item.digest.clone());
        item
    }

    #[test]
    fn ordered_pipeline_places_global_before_profile_and_skips_disabled() {
        let items = vec![
            make_item("p1", ScopeKind::Profile, Some("native-1"), true),
            make_item("g1", ScopeKind::Global, None, true),
            make_item("g2-off", ScopeKind::Global, None, false),
            make_item("p-other", ScopeKind::Profile, Some("native-2"), true),
            make_item("g3", ScopeKind::Global, None, true),
            make_item("p2", ScopeKind::Profile, Some("native-1"), true),
        ];
        let chain = ordered_pipeline(&items, "native-1");
        let ids: Vec<&str> = chain.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["g1", "g3", "p1", "p2"]);
    }

    #[test]
    fn cache_hits_on_identical_key_and_evicts_oldest_at_limit() {
        let mut cache = PipelineCache::default();
        let chain = vec![make_item("g1", ScopeKind::Global, None, true)];
        let cd = chain_digest(&chain);
        let key = pipeline_key("src1", "pool1", &cd, "net1");
        assert!(cache.get(&key).is_none());

        let out = PipelineOutput {
            composite_digest: String::new(),
            draft: clashlite_common::Draft {
                key: "enhanced:native-1".into(),
                name: "Sub".into(),
                yaml: "mode: rule\n".into(),
                digest: "d1".into(),
            },
            diff: json!([]),
            steps: json!([]),
            cache_hit: false,
        };
        cache.insert(&key, out.clone());
        let hit = cache.get(&key).unwrap();
        assert!(hit.cache_hit);
        assert_eq!(hit.draft.digest, "d1");

        // Changing any input digest misses cache.
        let key_changed = pipeline_key("src1", "pool2", &cd, "net1");
        assert!(cache.get(&key_changed).is_none());

        for i in 0..(MAX_CACHE_ENTRIES + 5) {
            let k = pipeline_key(format!("s{i}"), "p", &cd, "n");
            cache.insert(&k, out.clone());
        }
        assert_eq!(cache.len(), MAX_CACHE_ENTRIES);
    }
}
