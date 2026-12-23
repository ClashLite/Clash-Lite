//! Stable node identity. Persistent source IDs win; otherwise matching uses a
//! fingerprint of non-display, non-secret attributes (provider, protocol,
//! endpoint, transport shape), explicit rename mappings and finally the unique
//! same-source name. Name collisions, display order, latency and credentials
//! never act as identity.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

pub(crate) use super::model::Rename;
use super::model::{NodeRecord, sha256_hex};

/// One subscription-supplied node before it has been assigned a stable record.
#[derive(Clone, Debug)]
pub struct IncomingNode {
    pub object: Value,
    pub provider: Option<String>,
    pub source_id: Option<String>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchVia {
    SourceId,
    Fingerprint,
    Rename,
    SameSourceName,
}

#[derive(Clone, Debug)]
pub struct MatchedNode {
    pub old_id: String,
    pub new_index: usize,
    #[cfg(test)]
    pub via: MatchVia,
    /// Same source name but a different endpoint fingerprint: selection may not
    /// silently follow without an explicit review acknowledgement.
    pub review_required: bool,
}

#[derive(Clone, Debug)]
pub struct AmbiguousOld {
    pub old_id: String,
}

#[derive(Clone, Debug, Default)]
pub struct MatchPlan {
    pub matched: Vec<MatchedNode>,
    pub added: Vec<usize>,
    pub missing: Vec<String>,
    pub ambiguous: Vec<AmbiguousOld>,
    pub review: Vec<MatchedNode>,
    pub rename_misses: Vec<(String, String)>,
}

fn text_field(obj: &Value, key: &str) -> String {
    obj.get(key)
        .map(|v| match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

fn nested_path<'a>(obj: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = obj;
    for key in path {
        cur = cur.get(*key)?;
    }
    Some(cur)
}

/// Non-display, non-secret identity attributes used for the fingerprint.
fn shape_attributes(provider: &Option<String>, obj: &Value) -> Vec<(&'static str, String)> {
    let mut out = vec![
        ("provider", provider.clone().unwrap_or_default()),
        ("type", text_field(obj, "type")),
        ("server", text_field(obj, "server")),
        ("port", text_field(obj, "port")),
        ("network", text_field(obj, "network")),
        ("tls", text_field(obj, "tls")),
        ("sni", text_field(obj, "sni")),
        ("serde", text_field(obj, "serde")),
        ("cipher", text_field(obj, "cipher")),
        ("flow", text_field(obj, "flow")),
        ("obfs", text_field(obj, "obfs")),
    ];
    if let Some(path) = nested_path(obj, &["ws-opts", "path"]) {
        out.push(("ws-path", path.as_str().unwrap_or_default().to_owned()));
    }
    if let Some(host) = nested_path(obj, &["ws-opts", "headers", "Host"])
        .or_else(|| nested_path(obj, &["ws-opts", "headers", "host"]))
    {
        out.push(("ws-host", host.as_str().unwrap_or_default().to_owned()));
    }
    if let Some(service) = nested_path(obj, &["grpc-opts", "grpc-service-name"]) {
        out.push((
            "grpc-service",
            service.as_str().unwrap_or_default().to_owned(),
        ));
    }
    if let Some(public_key) = nested_path(obj, &["reality-opts", "public-key"]) {
        out.push((
            "reality-pk",
            public_key.as_str().unwrap_or_default().to_owned(),
        ));
    }
    out
}

/// SHA-256 over canonical non-secret identity attributes. Credentials (uuid,
/// password, keys, headers, auth), display name, order, region and probes are
/// deliberately excluded.
pub fn fingerprint(provider: &Option<String>, obj: &Value) -> String {
    let mut canonical = String::new();
    for (key, value) in shape_attributes(provider, obj) {
        canonical.push_str(key);
        canonical.push('\x1f');
        canonical.push_str(&value);
        canonical.push('\x1e');
    }
    sha256_hex(canonical.as_bytes())
}

pub fn node_name(obj: &Value) -> String {
    text_field(obj, "name")
}

pub fn node_kind(obj: &Value) -> String {
    text_field(obj, "type")
}

fn compatible(old: &NodeRecord, new: &IncomingNode) -> bool {
    !matches!((&old.source_id, &new.source_id), (Some(a), Some(b)) if a != b)
}

/// Match previous subscription records to the nodes supplied by a new candidate.
/// Deterministic; never mutates inputs.
pub fn match_nodes(
    old: &[&NodeRecord],
    incoming: &[IncomingNode],
    renames: &[Rename],
) -> MatchPlan {
    let fps: Vec<String> = incoming
        .iter()
        .map(|node| fingerprint(&node.provider, &node.object))
        .collect();
    let names: Vec<String> = incoming.iter().map(|n| node_name(&n.object)).collect();
    let mut plan = MatchPlan::default();
    let mut old_done = vec![false; old.len()];
    let mut new_done = vec![false; incoming.len()];
    let mut ambiguous: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut ambiguous_new: BTreeSet<usize> = BTreeSet::new();

    // 1. Persistent source IDs. Duplicate IDs on either side are ambiguous and
    // are never resolved by picking the first entry.
    let mut old_by_sid: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut new_by_sid: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, node) in old.iter().enumerate() {
        if let Some(sid) = node.source_id.as_deref().filter(|s| !s.is_empty()) {
            old_by_sid.entry(sid).or_default().push(i);
        }
    }
    for (i, node) in incoming.iter().enumerate() {
        if let Some(sid) = node.source_id.as_deref().filter(|s| !s.is_empty()) {
            new_by_sid.entry(sid).or_default().push(i);
        }
    }
    let mut ambiguous_sids: BTreeSet<String> = BTreeSet::new();
    for (sid, olds) in &old_by_sid {
        if olds.len() > 1 {
            ambiguous_sids.insert((*sid).to_owned());
            for &oi in olds {
                ambiguous
                    .entry(old[oi].node_id.clone())
                    .or_default()
                    .extend(0..incoming.len());
            }
        }
    }
    for (sid, news) in &new_by_sid {
        if news.len() > 1 {
            ambiguous_sids.insert((*sid).to_owned());
            for &ni in news {
                ambiguous_new.insert(ni);
                for oi in 0..old.len() {
                    if !old_done[oi] && compatible(old[oi], &incoming[ni]) {
                        ambiguous
                            .entry(old[oi].node_id.clone())
                            .or_default()
                            .insert(ni);
                    }
                }
            }
        }
    }
    for (sid, olds) in &old_by_sid {
        if ambiguous_sids.contains(*sid) {
            continue;
        }
        if let Some(news) = new_by_sid.get(*sid)
            && news.len() == 1
            && olds.len() == 1
        {
            let oi = olds[0];
            let ni = news[0];
            if !old_done[oi] && !new_done[ni] {
                old_done[oi] = true;
                new_done[ni] = true;
                plan.matched.push(MatchedNode {
                    old_id: old[oi].node_id.clone(),
                    new_index: ni,
                    #[cfg(test)]
                    via: MatchVia::SourceId,
                    review_required: false,
                });
            }
        }
    }

    // 2. Explicit rename mapping (old display name -> new display name). An
    // operator-provided mapping resolves repeated endpoints and wins over the
    // fingerprint heuristic; it must still respect source ID conflicts.
    let mut rename_map: BTreeMap<&str, &str> = BTreeMap::new();
    for rename in renames {
        rename_map.insert(rename.from.as_str(), rename.to.as_str());
    }
    let mut old_by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, node) in old.iter().enumerate() {
        old_by_name.entry(node.name.as_str()).or_default().push(i);
    }
    for (from, to) in &rename_map {
        let Some(olds) = old_by_name.get(from) else {
            plan.rename_misses.push((String::new(), (*to).to_owned()));
            continue;
        };
        let remaining_olds: Vec<usize> = olds
            .iter()
            .copied()
            .filter(|&oi| !old_done[oi] && !ambiguous.contains_key(&old[oi].node_id))
            .collect();
        if remaining_olds.is_empty() {
            continue;
        }
        let targets: Vec<usize> = (0..incoming.len())
            .filter(|&ni| !new_done[ni] && !ambiguous_new.contains(&ni) && names[ni] == *to)
            .collect();
        if remaining_olds.len() == 1 && targets.len() == 1 {
            let oi = remaining_olds[0];
            let ni = targets[0];
            if compatible(old[oi], &incoming[ni]) {
                old_done[oi] = true;
                new_done[ni] = true;
                plan.matched.push(MatchedNode {
                    old_id: old[oi].node_id.clone(),
                    new_index: ni,
                    #[cfg(test)]
                    via: MatchVia::Rename,
                    review_required: false,
                });
            } else {
                plan.rename_misses
                    .push((old[oi].node_id.clone(), (*to).to_owned()));
            }
        } else if targets.is_empty() || remaining_olds.len() != 1 || targets.len() != 1 {
            for oi in remaining_olds {
                plan.rename_misses
                    .push((old[oi].node_id.clone(), (*to).to_owned()));
            }
        }
    }

    // 3. Fingerprint groups. Only an unambiguous one-to-one pair may follow.
    // Repeated fingerprints (for example two nodes on the same endpoint whose
    // display names were swapped) are reported as ambiguous, never resolved by
    // order or by display name.
    let mut old_by_fp: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut new_by_fp: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, node) in old.iter().enumerate() {
        if !old_done[i] && !ambiguous.contains_key(&node.node_id) {
            old_by_fp.entry(node.fp.as_str()).or_default().push(i);
        }
    }
    for (i, node) in incoming.iter().enumerate() {
        if !new_done[i]
            && !ambiguous_new.contains(&i)
            && !ambiguous_sids.contains(node.source_id.as_deref().unwrap_or(""))
        {
            new_by_fp.entry(fps[i].as_str()).or_default().push(i);
        }
    }
    for (fp, olds) in &old_by_fp {
        let Some(news) = new_by_fp.get(fp) else {
            continue;
        };
        let compat_olds: Vec<usize> = olds
            .iter()
            .copied()
            .filter(|&oi| {
                news.iter()
                    .any(|&ni| compatible(old[oi], &incoming[ni]) && !new_done[ni])
            })
            .collect();
        let has_edge = compat_olds
            .iter()
            .any(|&oi| news.iter().any(|&ni| compatible(old[oi], &incoming[ni])));
        if !has_edge {
            continue;
        }
        if compat_olds.len() == 1
            && news.len() == 1
            && compatible(old[compat_olds[0]], &incoming[news[0]])
        {
            let oi = compat_olds[0];
            let ni = news[0];
            if old_done[oi] || new_done[ni] {
                continue;
            }
            old_done[oi] = true;
            new_done[ni] = true;
            plan.matched.push(MatchedNode {
                old_id: old[oi].node_id.clone(),
                new_index: ni,
                #[cfg(test)]
                via: MatchVia::Fingerprint,
                review_required: false,
            });
            continue;
        }
        for &oi in &compat_olds {
            for &ni in news {
                if compatible(old[oi], &incoming[ni]) {
                    ambiguous
                        .entry(old[oi].node_id.clone())
                        .or_default()
                        .insert(ni);
                    ambiguous_new.insert(ni);
                }
            }
        }
    }

    // 4. Unique same-source (provider + name) match. A changed fingerprint is
    // flagged for review; the caller must not silently follow it.
    let mut old_groups: BTreeMap<(Option<String>, String), Vec<usize>> = BTreeMap::new();
    let mut new_groups: BTreeMap<(Option<String>, String), Vec<usize>> = BTreeMap::new();
    for (i, node) in old.iter().enumerate() {
        if !old_done[i] && !ambiguous.contains_key(&node.node_id) {
            old_groups
                .entry((node.provider.clone(), node.name.clone()))
                .or_default()
                .push(i);
        }
    }
    for (i, node) in incoming.iter().enumerate() {
        if !new_done[i] && !ambiguous_new.contains(&i) {
            new_groups
                .entry((node.provider.clone(), names[i].clone()))
                .or_default()
                .push(i);
        }
    }
    for (key, olds) in &old_groups {
        let Some(news) = new_groups.get(key) else {
            continue;
        };
        if olds.len() != 1 || news.len() != 1 {
            continue;
        }
        let oi = olds[0];
        let ni = news[0];
        if old_done[oi] || new_done[ni] || !compatible(old[oi], &incoming[ni]) {
            continue;
        }
        old_done[oi] = true;
        new_done[ni] = true;
        let review_required = old[oi].fp != fps[ni];
        let entry = MatchedNode {
            old_id: old[oi].node_id.clone(),
            new_index: ni,
            #[cfg(test)]
            via: MatchVia::SameSourceName,
            review_required,
        };
        if review_required {
            plan.review.push(entry.clone());
        }
        plan.matched.push(entry);
    }

    // 5. Anything left that shares a fingerprint or same-source name with an
    // unmatched new node is ambiguous. Do not guess.
    for (oi, node) in old.iter().enumerate() {
        if old_done[oi] || ambiguous.contains_key(&node.node_id) {
            continue;
        }
        for (ni, new) in incoming.iter().enumerate() {
            if new_done[ni] || ambiguous_new.contains(&ni) || !compatible(node, new) {
                continue;
            }
            let same_fp = node.fp == fps[ni];
            let same_name = node.name == names[ni] && node.provider == new.provider;
            if same_fp || same_name {
                ambiguous
                    .entry(node.node_id.clone())
                    .or_default()
                    .insert(ni);
            }
        }
    }
    for old_id in ambiguous.into_keys() {
        plan.ambiguous.push(AmbiguousOld { old_id });
    }
    for (i, node) in old.iter().enumerate() {
        if !old_done[i] && !plan.ambiguous.iter().any(|a| a.old_id == node.node_id) {
            plan.missing.push(node.node_id.clone());
        }
    }
    for (i, _) in incoming.iter().enumerate() {
        if !new_done[i] {
            plan.added.push(i);
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::nodes::model::NodeOrigin;
    use serde_json::json;

    fn obj(name: &str, server: &str, port: u16, extra: Value) -> Value {
        let mut base = json!({
            "name": name, "type": "Shadowsocks", "server": server, "port": port,
            "cipher": "aes-128-gcm", "password": "secret-one"
        });
        if let Value::Object(extra) = extra {
            for (k, v) in extra {
                base[k] = v;
            }
        }
        base
    }

    fn rec(id: &str, name: &str, obj: &Value, source_id: Option<&str>) -> NodeRecord {
        NodeRecord {
            node_id: id.into(),
            name: name.into(),
            kind: "Shadowsocks".into(),
            provider: None,
            source_id: source_id.map(str::to_owned),
            fp: fingerprint(&None, obj),
            origin: NodeOrigin::Subscription,
            region: String::new(),
            object: obj.clone(),
            baseline: Some(obj.clone()),
            present: true,
            deleted: false,
            disabled: false,
        }
    }

    fn inc(obj: Value, source_id: Option<&str>) -> IncomingNode {
        IncomingNode {
            object: obj,
            provider: None,
            source_id: source_id.map(str::to_owned),
        }
    }

    #[test]
    fn fingerprint_ignores_name_password_and_order_sensitive_display_fields() {
        let a = obj("香港01", "hk.example.test", 443, json!({}));
        let b = obj(
            "Renamed",
            "hk.example.test",
            443,
            json!({"password": "other-secret", "udp": true}),
        );
        assert_eq!(fingerprint(&None, &a), fingerprint(&None, &b));
        let c = obj("香港01", "hk.example.test", 8443, json!({}));
        assert_ne!(fingerprint(&None, &a), fingerprint(&None, &c));
        let d = obj("香港01", "hk.example.test", 443, json!({"network": "ws"}));
        assert_ne!(fingerprint(&None, &a), fingerprint(&None, &d));
        let e = obj("香港01", "hk.example.test", 443, json!({}));
        assert_ne!(fingerprint(&Some("p1".into()), &a), fingerprint(&None, &e));
    }

    #[test]
    fn source_id_wins_and_rename_follows() {
        let old_obj = obj("香港01", "hk.example.test", 443, json!({}));
        let old = rec("n1", "香港01", &old_obj, Some("sid-1"));
        let new_obj = obj("香港01 改名", "jp.example.test", 443, json!({}));
        let incoming = vec![inc(new_obj, Some("sid-1"))];
        let plan = match_nodes(&[&old], &incoming, &[]);
        assert_eq!(plan.matched.len(), 1);
        assert_eq!(plan.matched[0].via, MatchVia::SourceId);
        assert!(plan.review.is_empty());

        // Same endpoint renamed in the new source, matched through explicit map.
        let renamed = obj("香港01 改名", "hk.example.test", 443, json!({}));
        let incoming = vec![inc(renamed, None)];
        let plan = match_nodes(
            &[&old],
            &incoming,
            &[Rename {
                from: "香港01".into(),
                to: "香港01 改名".into(),
            }],
        );
        assert_eq!(plan.matched.len(), 1);
        assert_eq!(plan.matched[0].via, MatchVia::Rename);
    }

    #[test]
    fn same_fingerprint_matches_by_non_display_attributes() {
        let old_obj = obj("香港01", "hk.example.test", 443, json!({}));
        let old = rec("n1", "香港01", &old_obj, None);
        let renamed = obj(
            "HK-01",
            "hk.example.test",
            443,
            json!({"password": "rotated"}),
        );
        let plan = match_nodes(&[&old], &[inc(renamed, None)], &[]);
        assert_eq!(plan.matched.len(), 1);
        assert_eq!(plan.matched[0].via, MatchVia::Fingerprint);
        assert!(!plan.matched[0].review_required);
    }

    #[test]
    fn same_source_name_with_new_endpoint_requires_review() {
        let old_obj = obj("香港01", "hk.example.test", 443, json!({}));
        let old = rec("n1", "香港01", &old_obj, None);
        let moved = obj("香港01", "hk2.example.test", 443, json!({}));
        let plan = match_nodes(&[&old], &[inc(moved, None)], &[]);
        assert_eq!(plan.matched.len(), 1);
        assert_eq!(plan.matched[0].via, MatchVia::SameSourceName);
        assert!(plan.matched[0].review_required);
        assert_eq!(plan.review.len(), 1);
        assert!(plan.ambiguous.is_empty());
    }

    #[test]
    fn duplicate_fingerprints_with_swapped_names_are_ambiguous() {
        let old_a = obj("A", "same.example.test", 443, json!({}));
        let old_b = obj("B", "same.example.test", 443, json!({}));
        let oa = rec("oa", "A", &old_a, None);
        let ob = rec("ob", "B", &old_b, None);
        let new_a = obj("B", "same.example.test", 443, json!({}));
        let new_b = obj("A", "same.example.test", 443, json!({}));
        let plan = match_nodes(&[&oa, &ob], &[inc(new_a, None), inc(new_b, None)], &[]);
        assert!(plan.matched.is_empty());
        assert_eq!(plan.ambiguous.len(), 2);
        assert!(plan.added.len() == 2 || !plan.ambiguous.is_empty());

        // Explicit rename map removes the ambiguity.
        let plan = match_nodes(
            &[&oa, &ob],
            &[
                inc(obj("B", "same.example.test", 443, json!({})), None),
                inc(obj("A", "same.example.test", 443, json!({})), None),
            ],
            &[
                Rename {
                    from: "A".into(),
                    to: "B".into(),
                },
                Rename {
                    from: "B".into(),
                    to: "A".into(),
                },
            ],
        );
        assert!(plan.ambiguous.is_empty());
        assert_eq!(plan.matched.len(), 2);
        assert!(plan.matched.iter().all(|m| m.via == MatchVia::Rename));
    }

    #[test]
    fn distinct_names_and_endpoints_are_missing_and_added() {
        let old_obj = obj("香港01", "hk.example.test", 443, json!({}));
        let old = rec("n1", "香港01", &old_obj, None);
        let new_obj = obj("香港02", "hk2.example.test", 443, json!({}));
        let plan = match_nodes(&[&old], &[inc(new_obj, None)], &[]);
        assert_eq!(plan.missing, vec!["n1".to_string()]);
        assert_eq!(plan.added, vec![0]);
        assert!(plan.ambiguous.is_empty());
    }

    #[test]
    fn explicit_source_id_conflict_is_not_matched_by_fingerprint() {
        let old_obj = obj("香港01", "hk.example.test", 443, json!({}));
        let old = rec("n1", "香港01", &old_obj, Some("sid-a"));
        let new_obj = obj("香港01", "hk.example.test", 443, json!({}));
        let plan = match_nodes(&[&old], &[inc(new_obj, Some("sid-b"))], &[]);
        assert!(plan.matched.is_empty());
        assert_eq!(plan.missing, vec!["n1".to_string()]);
        assert_eq!(plan.added, vec![0]);
    }
}
