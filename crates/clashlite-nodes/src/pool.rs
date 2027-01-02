//! Multi-source node pool aggregator.
//!
//! Combines nodes from multiple subscription sources and manual entries into a
//! single deterministic candidate tree with collision-safe disambiguation and a
//! composite digest for downstream pipeline caching.

use std::collections::{BTreeMap, HashSet};

use clashlite_common::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::compose::canonical_json;
use super::model::SourceBinding;

/// One subscription source feeding the unified node pool.
#[derive(Clone, Debug)]
pub struct PoolSource {
    pub source_id: String,
    pub source_name: String,
    pub source_revision: u64,
    pub source_digest: String,
    pub tree: Value,
}

/// Provenance record for each node merged into the pool (secret-free).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolNodeOrigin {
    pub final_name: String,
    pub original_name: String,
    pub source_id: String,
    pub source_name: String,
    pub renamed: bool,
}

/// Output of merging multiple sources and manual nodes into a single pool tree.
#[derive(Clone, Debug)]
pub struct PoolMergeOutcome {
    pub bindings: Vec<SourceBinding>,
    pub tree: Value,
    pub origins: Vec<PoolNodeOrigin>,
    pub pool_digest: String,
}

/// Merges `sources` (in order) plus `manual_proxies` into one candidate tree.
///
/// - Duplicate proxy names across sources are deterministically disambiguated
///   as `<name> [<source_name>]` (or with a numeric suffix if still colliding).
/// - Top-level non-proxy sections (e.g. `rules`, `proxy-groups`) are seeded from
///   the primary (first) source when present.
/// - Returns a secret-free `pool_digest` derived from sorted source bindings and
///   canonical manual proxy descriptors so unchanged pools skip recompilation.
pub fn merge_pool_sources(sources: &[PoolSource], manual_proxies: &[Value]) -> PoolMergeOutcome {
    let mut base = sources
        .first()
        .and_then(|s| s.tree.as_object())
        .cloned()
        .unwrap_or_default();

    let mut seen_names: HashSet<String> = HashSet::new();
    let mut merged_proxies: Vec<Value> = Vec::new();
    let mut origins: Vec<PoolNodeOrigin> = Vec::new();
    let mut bindings: Vec<SourceBinding> = Vec::with_capacity(sources.len());

    for src in sources {
        bindings.push(SourceBinding {
            source_id: src.source_id.clone(),
            source_revision: src.source_revision,
            source_digest: src.source_digest.clone(),
        });
        let Some(proxies) = src.tree.get("proxies").and_then(Value::as_array) else {
            continue;
        };
        for proxy in proxies {
            let Some(obj) = proxy.as_object() else {
                continue;
            };
            let Some(orig_name) = obj.get("name").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if orig_name.is_empty() {
                continue;
            }
            let (final_name, renamed) =
                allocate_unique_name(orig_name, &src.source_name, &mut seen_names);
            let mut cloned = obj.clone();
            if renamed {
                cloned.insert("name".into(), Value::String(final_name.clone()));
            }
            merged_proxies.push(Value::Object(cloned));
            origins.push(PoolNodeOrigin {
                final_name,
                original_name: orig_name.to_owned(),
                source_id: src.source_id.clone(),
                source_name: src.source_name.clone(),
                renamed,
            });
        }
    }

    for proxy in manual_proxies {
        let Some(obj) = proxy.as_object() else {
            continue;
        };
        let Some(orig_name) = obj.get("name").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if orig_name.is_empty() {
            continue;
        }
        let (final_name, renamed) = allocate_unique_name(orig_name, "manual", &mut seen_names);
        let mut cloned = obj.clone();
        if renamed {
            cloned.insert("name".into(), Value::String(final_name.clone()));
        }
        merged_proxies.push(Value::Object(cloned));
        origins.push(PoolNodeOrigin {
            final_name,
            original_name: orig_name.to_owned(),
            source_id: "manual".into(),
            source_name: "manual".into(),
            renamed,
        });
    }

    base.insert("proxies".into(), Value::Array(merged_proxies));
    base.entry("proxy-groups".to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    base.entry("rules".to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));

    let pool_digest = compute_pool_digest(&bindings, manual_proxies);
    PoolMergeOutcome {
        bindings,
        tree: Value::Object(base),
        origins,
        pool_digest,
    }
}

fn allocate_unique_name(original: &str, tag: &str, seen: &mut HashSet<String>) -> (String, bool) {
    if seen.insert(original.to_owned()) {
        return (original.to_owned(), false);
    }
    let clean_tag = tag.trim();
    let base = if clean_tag.is_empty() {
        format!("{original} (dup)")
    } else {
        format!("{original} [{clean_tag}]")
    };
    if seen.insert(base.clone()) {
        return (base, true);
    }
    let mut suffix = 2u32;
    loop {
        let candidate = format!("{base} #{suffix}");
        if seen.insert(candidate.clone()) {
            return (candidate, true);
        }
        suffix = suffix.saturating_add(1);
    }
}

fn compute_pool_digest(bindings: &[SourceBinding], manual_proxies: &[Value]) -> String {
    let mut sorted_sources: BTreeMap<&str, (&u64, &str)> = BTreeMap::new();
    for b in bindings {
        sorted_sources.insert(&b.source_id, (&b.source_revision, &b.source_digest));
    }
    let manual_canon = canonical_json(&Value::Array(manual_proxies.to_vec()));
    let mut payload = Map::new();
    payload.insert("sources".into(), json!(sorted_sources));
    payload.insert(
        "manual_digest".into(),
        json!(sha256_hex(manual_canon.as_bytes())),
    );
    sha256_hex(canonical_json(&Value::Object(payload)).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_source(id: &str, name: &str, rev: u64, proxies: Value) -> PoolSource {
        PoolSource {
            source_id: id.into(),
            source_name: name.into(),
            source_revision: rev,
            source_digest: sha256_hex(format!("{id}:{rev}").as_bytes()),
            tree: json!({
                "proxies": proxies,
                "proxy-groups": [{"name": "Proxy", "type": "select", "proxies": ["DIRECT"]}],
                "rules": ["MATCH,Proxy"]
            }),
        }
    }

    #[test]
    fn merges_multiple_sources_and_disambiguates_duplicate_names() {
        let s1 = sample_source(
            "catalog:1",
            "AirportA",
            1,
            json!([
                {"name": "HK-01", "type": "ss", "server": "a.example", "port": 443},
                {"name": "JP-01", "type": "ss", "server": "b.example", "port": 443}
            ]),
        );
        let s2 = sample_source(
            "catalog:2",
            "AirportB",
            2,
            json!([
                {"name": "HK-01", "type": "ss", "server": "c.example", "port": 443},
                {"name": "SG-01", "type": "ss", "server": "d.example", "port": 443}
            ]),
        );
        let manual =
            vec![json!({"name": "HK-01", "type": "socks5", "server": "127.0.0.1", "port": 1080})];

        let out = merge_pool_sources(&[s1, s2], &manual);
        assert_eq!(out.bindings.len(), 2);
        let names: Vec<&str> = out.origins.iter().map(|o| o.final_name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "HK-01",
                "JP-01",
                "HK-01 [AirportB]",
                "SG-01",
                "HK-01 [manual]"
            ]
        );
        assert!(!out.origins[0].renamed);
        assert!(out.origins[2].renamed);
        assert!(out.origins[4].renamed);
        assert_eq!(out.tree["proxies"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn pool_digest_is_stable_for_identical_inputs_and_changes_on_update() {
        let s1 = sample_source("catalog:1", "A", 1, json!([{"name": "N1", "type": "ss"}]));
        let s2 = sample_source("catalog:2", "B", 1, json!([{"name": "N2", "type": "ss"}]));
        let a = merge_pool_sources(&[s1.clone(), s2.clone()], &[]);
        let b = merge_pool_sources(&[s1, s2], &[]);
        assert_eq!(a.pool_digest, b.pool_digest);

        let s2_updated = sample_source("catalog:2", "B", 2, json!([{"name": "N2", "type": "ss"}]));
        let s1_again = sample_source("catalog:1", "A", 1, json!([{"name": "N1", "type": "ss"}]));
        let c = merge_pool_sources(&[s1_again, s2_updated], &[]);
        assert_ne!(a.pool_digest, c.pool_digest);
    }
}
