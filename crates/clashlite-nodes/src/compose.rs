//! Candidate composition: parse the frozen candidate envelope, preserve
//! stable node identities across subscription/provider updates, apply local
//! overlays, validate groups and selections, and render the composed Clash
//! configuration (tree + YAML + digest).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::diag::{error, has_blocking, info, warning};
use super::group::{self, GroupEval};
use super::identity::{IncomingNode, Rename, fingerprint, match_nodes, node_kind, node_name};
use super::localnode::{check_node_name, compose_rule, fields_for};
use super::model::*;
use super::regions::node_region;
use clashlite_common::Diagnostic;

const TRACKED_KEYS: [&str; 5] = [
    "proxies",
    "proxy-groups",
    "proxy-providers",
    "rules",
    "sub-rules",
];

fn warn(
    out: &mut Vec<Diagnostic>,
    code: &str,
    path: impl Into<String>,
    key: &str,
    args: &[(&str, String)],
) {
    out.push(warning(code, path.into(), key, args));
}

fn candidate_error(
    code: &str,
    path: impl AsRef<str>,
    key: &str,
    args: &[(&str, String)],
) -> Vec<Diagnostic> {
    vec![error(code, path.as_ref(), key, args)]
}

/// Deterministic JSON with recursively sorted object keys.
pub fn canonical_json(value: &Value) -> String {
    fn write(value: &Value, out: &mut String) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (i, key) in keys.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::to_string(key).unwrap_or_default());
                    out.push(':');
                    write(&map[*key], out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
        }
    }
    let mut out = String::new();
    write(value, &mut out);
    out
}

fn sorted_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                out.insert(key.clone(), sorted_value(&map[key]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_value).collect()),
        other => other.clone(),
    }
}

fn parse_renames(payload: &Value) -> Result<Vec<Rename>, Vec<Diagnostic>> {
    let mut out = Vec::new();
    match payload.get("renames") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            for item in items {
                match (
                    item.get("from").and_then(Value::as_str),
                    item.get("to").and_then(Value::as_str),
                ) {
                    (Some(from), Some(to)) if !from.is_empty() && !to.is_empty() => {
                        out.push(Rename {
                            from: from.to_owned(),
                            to: to.to_owned(),
                        })
                    }
                    _ => {
                        return Err(candidate_error(
                            "candidate_field_type",
                            "renames",
                            "err.renames_invalid",
                            &[],
                        ));
                    }
                }
            }
        }
        Some(Value::Object(map)) => {
            for (from, to) in map {
                match to.as_str() {
                    Some(to) if !to.is_empty() => out.push(Rename {
                        from: from.clone(),
                        to: to.to_owned(),
                    }),
                    _ => {
                        return Err(candidate_error(
                            "candidate_field_type",
                            "renames",
                            "err.renames_invalid",
                            &[],
                        ));
                    }
                }
            }
        }
        Some(_) => {
            return Err(candidate_error(
                "candidate_field_type",
                "renames",
                "err.renames_invalid",
                &[],
            ));
        }
    }
    Ok(out)
}

fn list_nodes(value: Option<&Value>, path: &str, diags: &mut Vec<Diagnostic>) -> Vec<Value> {
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(_) => {
            diags.push(error(
                "candidate_field_type",
                path,
                "err.expected_list",
                &[],
            ));
            Vec::new()
        }
    }
}

fn clean_incoming(
    raw: &Value,
    provider: Option<String>,
    path: &str,
    diags: &mut Vec<Diagnostic>,
) -> Option<IncomingNode> {
    let Some(obj) = raw.as_object() else {
        diags.push(error(
            "candidate_field_type",
            path,
            "err.node_object_required",
            &[],
        ));
        return None;
    };
    if !obj.get("name").is_some_and(Value::is_string)
        || !obj.get("type").is_some_and(Value::is_string)
    {
        diags.push(error(
            "node_name_invalid",
            path,
            "err.node_name_invalid",
            &[("max", super::localnode::MAX_NODE_NAME_CHARS.to_string())],
        ));
        return None;
    }
    let source_id = obj
        .get("_source_id")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let mut cleaned = obj.clone();
    cleaned.remove("_source_id");
    Some(IncomingNode {
        object: Value::Object(cleaned),
        provider,
        source_id,
    })
}

fn fresh_node_id(
    provider: Option<&str>,
    source_id: Option<&str>,
    obj: &Value,
    used: &mut BTreeSet<String>,
) -> String {
    let seed_base = source_id
        .map(|s| format!("sid:{s}"))
        .unwrap_or_else(|| fingerprint(&provider.map(str::to_owned), obj));
    for counter in 0u32.. {
        let seed = format!(
            "{}\u{0}{seed_base}\u{0}{}\u{0}{counter}",
            node_name(obj),
            node_kind(obj)
        );
        let digest = sha256_hex(seed.as_bytes());
        let id = format!("n-{}", &digest[..20]);
        if used.insert(id.clone()) {
            return id;
        }
    }
    unreachable!()
}

struct ScopeResult {
    records: Vec<NodeRecord>,
    review: Vec<String>,
    warnings: Vec<Diagnostic>,
}

fn apply_scope(
    old_records: &[&NodeRecord],
    incoming: Vec<IncomingNode>,
    provider: Option<String>,
    renames: &[Rename],
    used_ids: &mut BTreeSet<String>,
) -> ScopeResult {
    let mut warnings = Vec::new();
    let plan = match_nodes(old_records, &incoming, renames);
    let old_by_id: BTreeMap<&str, &NodeRecord> = old_records
        .iter()
        .map(|r| (r.node_id.as_str(), *r))
        .collect();
    let mut matched_by_new: BTreeMap<usize, &super::identity::MatchedNode> = BTreeMap::new();
    for m in &plan.matched {
        matched_by_new.insert(m.new_index, m);
    }
    let mut review = Vec::new();
    let mut records: Vec<NodeRecord> = Vec::new();
    for (index, inode) in incoming.iter().enumerate() {
        let obj = &inode.object;
        let name = node_name(obj);
        let kind = node_kind(obj);
        let region = node_region(&name, Some(kind.as_str())).unwrap_or_default();
        let fp = fingerprint(&provider, obj);
        if let Some(m) = matched_by_new.get(&index) {
            let Some(old) = old_by_id.get(m.old_id.as_str()) else {
                continue;
            };
            if m.review_required {
                review.push(old.node_id.clone());
            }
            records.push(NodeRecord {
                node_id: old.node_id.clone(),
                name,
                kind,
                provider: provider.clone(),
                source_id: inode.source_id.clone().or_else(|| old.source_id.clone()),
                fp,
                origin: NodeOrigin::Subscription,
                region,
                object: obj.clone(),
                baseline: Some(obj.clone()),
                present: true,
                deleted: old.deleted,
                disabled: old.disabled,
            });
        } else {
            let node_id = fresh_node_id(
                provider.as_deref(),
                inode.source_id.as_deref(),
                obj,
                used_ids,
            );
            records.push(NodeRecord {
                node_id,
                name,
                kind,
                provider: provider.clone(),
                source_id: inode.source_id.clone(),
                fp,
                origin: NodeOrigin::Subscription,
                region,
                object: obj.clone(),
                baseline: Some(obj.clone()),
                present: true,
                deleted: false,
                disabled: false,
            });
        }
    }
    for ambiguous in &plan.ambiguous {
        if let Some(old) = old_by_id.get(ambiguous.old_id.as_str()) {
            warnings.push(error(
                "ambiguous_identity",
                "nodes",
                "err.ambiguous_identity",
                &[("name", old.name.clone())],
            ));
        }
    }
    // Old records that were not matched are retained as unavailable; deleted
    // tombstones for nodes gone from the source are dropped.
    let matched_old: BTreeSet<&str> = plan.matched.iter().map(|m| m.old_id.as_str()).collect();
    for old in old_records {
        if matched_old.contains(old.node_id.as_str()) {
            continue;
        }
        if old.deleted && !old.present {
            continue;
        }
        if old.deleted {
            continue;
        }
        let mut missing = (*old).clone();
        missing.present = false;
        missing.deleted = false;
        missing.disabled = old.disabled;
        warn(
            &mut warnings,
            "node_missing",
            "nodes",
            "err.node_missing_from_source",
            &[("name", old.name.clone())],
        );
        records.push(missing);
    }
    for (from, to) in &plan.rename_misses {
        warn(
            &mut warnings,
            "rename_miss",
            "renames",
            "err.rename_miss",
            &[("from", from.clone()), ("to", to.clone())],
        );
    }
    ScopeResult {
        records,
        review,
        warnings,
    }
}

fn apply_overlays(record: &mut NodeRecord, overlay: &LocalOverlay) {
    if record.origin != NodeOrigin::Subscription {
        return;
    }
    if let Some(edit) = overlay.edits.get(&record.node_id) {
        record.object = edit.clone();
        record.name = node_name(edit);
        record.kind = node_kind(edit);
        record.region = node_region(&record.name, Some(record.kind.as_str())).unwrap_or_default();
        record.fp = record
            .baseline
            .as_ref()
            .map(|b| fingerprint(&record.provider, b))
            .unwrap_or_else(|| fingerprint(&record.provider, edit));
    }
    record.disabled = overlay.disabled.contains(&record.node_id);
    record.deleted = overlay.deleted.contains(&record.node_id) && record.present;
}

fn validate_active_names(profile: &Profile) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for name in profile.groups.keys() {
        seen.insert(name.clone(), format!("group:{}", name));
    }
    for name in &profile.group_order {
        seen.insert(name.clone(), format!("group:{name}"));
    }
    for record in profile.nodes.values() {
        if !record.present || record.deleted {
            continue;
        }
        if let Err(mut d) = check_node_name(&record.name, "nodes") {
            d.path = format!("nodes.{}", record.node_id);
            diags.push(d);
            continue;
        }
        if profile.groups.contains_key(&record.name) {
            diags.push(error(
                "name_conflict",
                format!("nodes.{}", record.node_id),
                "err.node_name_group_conflict",
                &[("name", record.name.clone())],
            ));
            continue;
        }
        if let Some(previous) = seen.insert(record.name.clone(), record.node_id.clone())
            && !previous.starts_with("group:")
        {
            diags.push(error(
                "node_name_duplicate",
                format!("nodes.{}", record.node_id),
                "err.node_name_duplicate",
                &[("name", record.name.clone())],
            ));
        }
    }
    if !diags.is_empty() {
        return diags;
    }
    if profile.groups.len() > MAX_GROUPS {
        diags.push(error(
            "group_limit",
            "groups",
            "err.group_limit",
            &[("max", MAX_GROUPS.to_string())],
        ));
    }
    diags
}

fn prefix_group_path(name: &str, path: &str) -> String {
    let rest = path.strip_prefix("group.").unwrap_or(path);
    if rest.is_empty() {
        format!("groups.{name}")
    } else {
        format!("groups.{name}.{rest}")
    }
}

pub type GroupEvalResult = (BTreeMap<String, GroupEval>, Vec<Diagnostic>);

/// Validate every managed group against the current nodes and detect cycles.
/// Returns evaluated members keyed by group name plus non-blocking warnings.
pub fn evaluate_all_groups(profile: &Profile) -> Result<GroupEvalResult, Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let mut warnings = Vec::new();
    let mut evals = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut seen_order = BTreeSet::new();
    for name in &profile.group_order {
        if profile.groups.contains_key(name) && seen_order.insert(name.clone()) {
            order.push(name.clone());
        }
    }
    for name in profile.groups.keys() {
        if seen_order.insert(name.clone()) {
            order.push(name.clone());
        }
    }
    for name in &order {
        let Some(def) = profile.groups.get(name) else {
            continue;
        };
        let eval = group::evaluate_group(def, profile);
        for d in eval.invalid.iter().chain(eval.diagnostics_extra.iter()) {
            let mut d = d.clone();
            d.path = prefix_group_path(name, &d.path);
            if has_blocking(std::slice::from_ref(&d)) {
                diags.push(d);
            } else {
                warnings.push(d);
            }
        }
        evals.insert(name.clone(), eval);
    }
    // Cycle detection: report each distinct cycle once.
    let mut cycles: BTreeSet<Vec<String>> = BTreeSet::new();
    for name in &order {
        let Some(def) = profile.groups.get(name) else {
            continue;
        };
        if let Some(cycle) = group::cycle_for_profile(profile, Some(def)) {
            let mut sorted = cycle.clone();
            sorted.sort_unstable();
            sorted.dedup();
            if cycles.insert(sorted) {
                let path = cycle.join(" -> ");
                diags.push(super::diag::blocking(
                    "group_cycle",
                    format!("groups.{name}.sources"),
                    "err.group_cycle",
                    &[("path", path)],
                ));
            }
        }
    }
    if has_blocking(&diags) {
        Err(diags)
    } else {
        Ok((evals, warnings))
    }
}

fn resolve_selection_member(
    profile: &Profile,
    evals: &BTreeMap<String, GroupEval>,
    group_name: &str,
    rec: &SelectionRecord,
    review: &BTreeSet<String>,
    previous_state: &SelectionState,
) -> (SelectionState, String, String) {
    let Some(eval) = evals.get(group_name) else {
        return (
            SelectionState::InvalidMissing,
            rec.member_name.clone(),
            rec.member_kind.clone(),
        );
    };
    let in_members = eval.members.iter().any(|m| m.member_id == rec.member_id);
    let Some((kind, key)) = group::split_ref(&rec.member_id) else {
        return (
            SelectionState::InvalidMissing,
            rec.member_name.clone(),
            "unknown".into(),
        );
    };
    match kind {
        "node" => {
            let Some(record) = profile.nodes.get(key) else {
                return (
                    SelectionState::InvalidMissing,
                    rec.member_name.clone(),
                    "node".into(),
                );
            };
            if !record.present || record.deleted {
                return (
                    SelectionState::InvalidMissing,
                    record.name.clone(),
                    "node".into(),
                );
            }
            let name = record.name.clone();
            if review.contains(&record.node_id) {
                return (SelectionState::NeedsReview, name, "node".into());
            }
            if record.disabled || !in_members {
                return (SelectionState::InvalidNotMember, name, "node".into());
            }
            if *previous_state == SelectionState::NeedsReview {
                return (SelectionState::NeedsReview, name, "node".into());
            }
            (SelectionState::Valid, name, "node".into())
        }
        "group" => {
            let exists = profile.groups.contains_key(key)
                || key == "GLOBAL"
                || group::unmanaged_groups(profile)
                    .iter()
                    .any(|(n, _)| n == key);
            if !exists {
                return (
                    SelectionState::InvalidMissing,
                    rec.member_name.clone(),
                    "group".into(),
                );
            }
            if *previous_state == SelectionState::NeedsReview && in_members {
                return (SelectionState::NeedsReview, key.to_owned(), "group".into());
            }
            if in_members {
                (SelectionState::Valid, key.to_owned(), "group".into())
            } else {
                (
                    SelectionState::InvalidNotMember,
                    key.to_owned(),
                    "group".into(),
                )
            }
        }
        "builtin" => {
            let exists = BUILTIN_MEMBERS.contains(&key) || key == "GLOBAL";
            if !exists {
                return (
                    SelectionState::InvalidMissing,
                    rec.member_name.clone(),
                    "builtin".into(),
                );
            }
            if *previous_state == SelectionState::NeedsReview && in_members {
                return (
                    SelectionState::NeedsReview,
                    key.to_owned(),
                    "builtin".into(),
                );
            }
            if in_members {
                (SelectionState::Valid, key.to_owned(), "builtin".into())
            } else {
                (
                    SelectionState::InvalidNotMember,
                    key.to_owned(),
                    "builtin".into(),
                )
            }
        }
        _ => (
            SelectionState::InvalidMissing,
            rec.member_name.clone(),
            rec.member_kind.clone(),
        ),
    }
}

/// Recompute persisted selections after identity/group/membership changes.
/// Invalid selections fall back to the group's automatic choice and produce
/// a warning; the record itself is retained so the UI can explain the state.
pub fn refresh_selections(
    profile: &mut Profile,
    evals: &BTreeMap<String, GroupEval>,
    review: &BTreeSet<String>,
) -> Vec<Diagnostic> {
    let old = std::mem::take(&mut profile.selections);
    let mut next = BTreeMap::new();
    let mut warnings = Vec::new();
    for (group_name, rec) in old {
        let Some(def) = profile.groups.get(&group_name) else {
            continue;
        };
        // Automatic groups never own a manual choice. Drop records left by
        // older builds or a type switch rather than presenting a state the
        // kernel cannot honor.
        if def.kind != "select" {
            warn(
                &mut warnings,
                "selection_auto_group",
                format!("selections.{group_name}"),
                "err.selection_auto_group",
                &[("group", group_name.clone()), ("kind", def.kind.clone())],
            );
            continue;
        }
        let (state, member_name, member_kind) =
            resolve_selection_member(profile, evals, &group_name, &rec, review, &rec.state);
        let updated = SelectionRecord {
            group: group_name.clone(),
            member_id: rec.member_id.clone(),
            member_name,
            member_kind,
            state,
        };
        if updated.state != SelectionState::Valid {
            warn(
                &mut warnings,
                "selection_fallback",
                format!("selections.{group_name}"),
                "err.selection_fallback",
                &[
                    ("group", group_name.clone()),
                    ("member", updated.member_name.clone()),
                ],
            );
        }
        next.insert(group_name, updated);
    }
    profile.selections = next;
    warnings
}

fn add_rules_and_compose_tree(
    profile: &Profile,
    evals: &BTreeMap<String, GroupEval>,
) -> Result<(Value, String), Vec<Diagnostic>> {
    let Some(source) = profile.source_tree.as_object() else {
        return Err(vec![error(
            "tree_not_object",
            "source_tree",
            "err.tree_not_object",
            &[],
        )]);
    };
    let mut tree = source.clone();
    let active_nodes: Vec<&NodeRecord> = profile
        .node_order
        .iter()
        .filter_map(|id| profile.nodes.get(id))
        .filter(|r| r.present && !r.deleted && !r.disabled)
        .collect();
    let proxies: Vec<Value> = active_nodes.iter().map(|r| r.object.clone()).collect();
    tree.insert("proxies".into(), Value::Array(proxies));

    let changed = super::source_refs::changes(profile);
    // A local copy has no provider fetch step. Keep its original definitions and references.
    let keep_providers = profile.stage == "custom";
    let mut combined_groups: Vec<Value> = Vec::new();
    if let Some(Value::Array(groups)) = source.get("proxy-groups") {
        for raw in groups {
            let Some(gobj) = raw.as_object() else {
                continue;
            };
            let Some(name) = gobj.get("name").and_then(Value::as_str) else {
                continue;
            };
            if profile.groups.contains_key(name) {
                continue;
            }
            let mut obj = gobj.clone();
            // Expand provider-backed groups since providers are inlined.
            let mut proxies_out: Vec<Value> = Vec::new();
            if let Some(Value::Array(proxies)) = gobj.get("proxies") {
                proxies_out.extend(
                    super::source_refs::members(proxies, &changed)
                        .into_iter()
                        .map(Value::from),
                );
            }
            if !keep_providers && let Some(Value::Array(uses)) = gobj.get("use") {
                for item in uses {
                    let Some(provider) = item.as_str() else {
                        continue;
                    };
                    for record in profile.nodes.values() {
                        if record.provider.as_deref() == Some(provider)
                            && record.active()
                            && !proxies_out
                                .iter()
                                .any(|v| v.as_str() == Some(record.name.as_str()))
                        {
                            proxies_out.push(Value::String(record.name.clone()));
                        }
                    }
                }
                obj.remove("use");
            }
            // A group with no remaining explicit members is only usable when it
            // can still get members dynamically. Refuse the edit before activation.
            if proxies_out.is_empty()
                && !changed.is_empty()
                && gobj
                    .get("proxies")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
                && !gobj
                    .get("use")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
                && ![
                    "include-all",
                    "include-all-proxies",
                    "include-all-providers",
                ]
                .iter()
                .any(|key| gobj.get(*key).and_then(Value::as_bool) == Some(true))
            {
                return Err(vec![error(
                    "group_empty",
                    "group.members",
                    "err.group_empty.members_unavailable",
                    &[],
                )]);
            }
            obj.insert("proxies".into(), Value::Array(proxies_out));
            combined_groups.push(Value::Object(obj));
        }
    }
    for name in &profile.group_order {
        let Some(def) = profile.groups.get(name) else {
            continue;
        };
        let Some(eval) = evals.get(name) else {
            continue;
        };
        let mut wire_names: Vec<String> = Vec::new();
        for member in &eval.members {
            let Some((kind, key)) = group::split_ref(&member.member_id) else {
                continue;
            };
            let label = match kind {
                "node" => profile
                    .nodes
                    .get(key)
                    .filter(|r| r.present && !r.deleted && !r.disabled)
                    .map(|r| r.name.clone()),
                "group" => Some(key.to_owned()),
                "builtin" => Some(key.to_owned()),
                _ => None,
            };
            if let Some(label) = label
                && !wire_names.contains(&label)
            {
                wire_names.push(label);
            }
        }
        if def.kind == "select"
            && let Some(sel) = profile.selections.get(name)
            && sel.state == SelectionState::Valid
            && let Some(selected) =
                group::split_ref(&sel.member_id).and_then(|(kind, key)| match kind {
                    "node" => profile.nodes.get(key).map(|r| r.name.clone()),
                    "group" | "builtin" => Some(key.to_owned()),
                    _ => None,
                })
            && let Some(pos) = wire_names.iter().position(|n| *n == selected)
        {
            let item = wire_names.remove(pos);
            wire_names.insert(0, item);
        }
        let mut obj = Map::new();
        obj.insert("name".into(), Value::String(def.name.clone()));
        obj.insert("type".into(), Value::String(def.kind.clone()));
        obj.insert(
            "proxies".into(),
            Value::Array(wire_names.into_iter().map(Value::String).collect()),
        );
        for cap in group::capabilities(&def.kind) {
            if !cap.applicable {
                continue;
            }
            match cap.field {
                "url" => {
                    obj.insert("url".into(), Value::String(def.url_effective().to_owned()));
                }
                "interval" => {
                    obj.insert("interval".into(), Value::from(def.interval_effective()));
                }
                "tolerance" => {
                    obj.insert("tolerance".into(), Value::from(def.tolerance_effective()));
                }
                "strategy" => {
                    obj.insert(
                        "strategy".into(),
                        Value::String(def.strategy_effective().to_owned()),
                    );
                }
                _ => {}
            }
        }
        combined_groups.push(Value::Object(obj));
    }
    tree.insert("proxy-groups".into(), Value::Array(combined_groups));
    if !keep_providers {
        tree.remove("proxy-providers");
    }

    // Specific subscription rules keep priority. Resolve their policy IDs first.
    super::source_refs::render(&changed, &mut tree)?;
    let mut rules: Vec<Value> = match tree.remove("rules") {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    let mut local_lines: Vec<Value> = Vec::new();
    for (i, rule) in profile.local_rules.iter().enumerate() {
        match compose_rule(profile, rule) {
            Ok(line) => local_lines.push(Value::String(line)),
            Err(mut e) => {
                for d in &mut e {
                    d.path = format!("local_rules[{i}].target");
                }
                return Err(e);
            }
        }
    }
    if !local_lines.is_empty() {
        let position = rules
            .iter()
            .position(|rule| {
                rule.as_str()
                    .and_then(|s| s.split_once(','))
                    .is_some_and(|(kind, _)| super::source_refs::fallback(kind))
            })
            .unwrap_or(rules.len());
        // A local fallback supersedes the subscription fallback. Publishing both
        // would strand a second MATCH/FINAL and can fail core validation.
        if position < rules.len()
            && profile
                .local_rules
                .last()
                .is_some_and(|r| r.kind == "MATCH")
        {
            rules.remove(position);
        }
        rules.splice(position..position, local_lines);
    }
    if !rules.is_empty() {
        tree.insert("rules".into(), Value::Array(rules));
    }
    let tree = sorted_value(&Value::Object(tree));
    let yaml = serde_yaml::to_string(&tree)
        .map_err(|_| vec![error("internal", "composed", "err.internal", &[])])?;
    Ok((tree, yaml))
}

fn finalize_profile(
    profile: &mut Profile,
    evals: &BTreeMap<String, GroupEval>,
    review: &BTreeSet<String>,
    warnings: &mut Vec<Diagnostic>,
) -> Result<(), Vec<Diagnostic>> {
    let selection_warnings = refresh_selections(profile, evals, review);
    let (tree, yaml) = add_rules_and_compose_tree(profile, evals)?;
    profile.composed_tree = tree;
    profile.composed_yaml = yaml;
    profile.composed_digest = sha256_hex(profile.composed_yaml.as_bytes());
    warnings.extend(selection_warnings);
    Ok(())
}

struct ProviderInput {
    status: ProviderStatus,
    incoming: Vec<Value>,
    explicit_nodes: bool,
}

fn parse_candidate(payload: &Value) -> Result<Value, Vec<Diagnostic>> {
    if payload.as_object().is_none() {
        return Err(candidate_error(
            "candidate_not_object",
            "candidate",
            "err.candidate_not_object",
            &[],
        ));
    }
    let Some(profile_id) = payload
        .get("profile_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Err(candidate_error(
            "candidate_field_missing",
            "candidate.profile_id",
            "err.candidate_field_missing",
            &[("field", "profile_id".into())],
        ));
    };
    if profile_id.chars().count() > 128 || profile_id.chars().any(|c| c.is_control()) {
        return Err(candidate_error(
            "candidate_field_type",
            "candidate.profile_id",
            "err.candidate_field_type",
            &[("field", "profile_id".into())],
        ));
    }
    let Some(_revision) = payload.get("revision").and_then(Value::as_u64) else {
        return Err(candidate_error(
            "candidate_field_missing",
            "candidate.revision",
            "err.candidate_field_missing",
            &[("field", "revision".into())],
        ));
    };
    if let Some(origin) = payload.get("origin")
        && !origin
            .as_str()
            .is_some_and(|s| matches!(s, "profile" | "migration" | "manual"))
    {
        return Err(candidate_error(
            "candidate_field_type",
            "candidate.origin",
            "err.candidate_field_type",
            &[("field", "origin".into())],
        ));
    }
    if let Some(stage) = payload.get("stage")
        && !stage.as_str().is_some_and(|s| {
            !s.is_empty() && s.chars().count() <= 64 && !s.chars().any(|c| c.is_control())
        })
    {
        return Err(candidate_error(
            "candidate_field_type",
            "candidate.stage",
            "err.candidate_field_type",
            &[("field", "stage".into())],
        ));
    }
    for flag in ["enhanced", "network_planned"] {
        if let Some(value) = payload.get(flag)
            && !value.is_boolean()
        {
            return Err(candidate_error(
                "candidate_field_type",
                format!("candidate.{flag}"),
                "err.candidate_field_type",
                &[("field", flag.into())],
            ));
        }
    }
    let Some(tree) = payload.get("tree") else {
        return Err(candidate_error(
            "candidate_field_missing",
            "candidate.tree",
            "err.candidate_field_missing",
            &[("field", "tree".into())],
        ));
    };
    if !tree.is_object() {
        return Err(candidate_error(
            "tree_not_object",
            "candidate.tree",
            "err.tree_not_object",
            &[],
        ));
    }
    if let Some(Value::Array(proxies)) = tree.get("proxies") {
        let _ = proxies;
    } else if tree.get("proxies").is_some() && !tree.get("proxies").unwrap().is_null() {
        return Err(candidate_error(
            "candidate_field_type",
            "candidate.tree.proxies",
            "err.expected_list",
            &[],
        ));
    }
    if let Some(providers) = tree.get("proxy-providers")
        && !providers.is_object()
    {
        return Err(candidate_error(
            "candidate_field_type",
            "candidate.tree.proxy-providers",
            "err.expected_object",
            &[],
        ));
    }
    if let Some(groups) = tree.get("proxy-groups")
        && !groups.is_array()
    {
        return Err(candidate_error(
            "candidate_field_type",
            "candidate.tree.proxy-groups",
            "err.expected_list",
            &[],
        ));
    }
    if let Some(raw_yaml) = payload.get("raw_yaml")
        && !raw_yaml.is_null()
    {
        let Some(raw_yaml) = raw_yaml.as_str() else {
            return Err(candidate_error(
                "candidate_field_type",
                "candidate.raw_yaml",
                "err.candidate_field_type",
                &[("field", "raw_yaml".into())],
            ));
        };
        let parsed: Value = serde_yaml::from_str(raw_yaml).map_err(|_| {
            candidate_error(
                "source_yaml_invalid",
                "candidate.raw_yaml",
                "err.source_yaml_invalid",
                &[],
            )
        })?;
        if !parsed.is_object() {
            return Err(candidate_error(
                "source_yaml_invalid",
                "candidate.raw_yaml",
                "err.source_yaml_invalid",
                &[],
            ));
        }
        for key in TRACKED_KEYS {
            if parsed.get(key) != tree.get(key) {
                return Err(candidate_error(
                    "source_yaml_invalid",
                    "candidate.raw_yaml",
                    "err.source_yaml_mismatch",
                    &[("field", key.to_owned())],
                ));
            }
        }
    }
    Ok(payload.clone())
}

pub struct ComposeOutcome {
    pub profile: Profile,
    pub warnings: Vec<Diagnostic>,
}

/// Apply a candidate to a cloned module state. The caller bumps global state
/// revision, persists, and only then publishes.
pub fn apply_candidate(
    state: &ModuleState,
    payload: &Value,
) -> Result<ComposeOutcome, Vec<Diagnostic>> {
    let payload = parse_candidate(payload)?;
    let profile_id = payload
        .get("profile_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let revision = payload.get("revision").and_then(Value::as_u64).unwrap_or(0);
    let tree = payload.get("tree").cloned().unwrap_or_else(|| json!({}));
    let mut diags: Vec<Diagnostic> = Vec::new();
    let raw_yaml = payload.get("raw_yaml").and_then(Value::as_str);
    let source_digest = match raw_yaml {
        Some(raw) => sha256_hex(raw.as_bytes()),
        None => sha256_hex(canonical_json(&tree).as_bytes()),
    };
    let binding_update: Option<Option<SourceBinding>> = match payload.get("source_binding") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(raw) => {
            let binding = serde_json::from_value::<SourceBinding>(raw.clone()).map_err(|_| {
                candidate_error(
                    "candidate_field_type",
                    "candidate.source_binding",
                    "err.expected_object",
                    &[],
                )
            })?;
            if binding.source_id.trim().is_empty() || binding.source_digest != source_digest {
                return Err(candidate_error(
                    "source_digest_mismatch",
                    "candidate.source_binding.source_digest",
                    "err.source_digest_mismatch",
                    &[],
                ));
            }
            Some(Some(binding))
        }
    };
    let renames = parse_renames(&payload)?;
    let old = state.profiles.get(&profile_id);
    if let Some(old) = old
        && revision < old.source_revision
    {
        return Err(candidate_error(
            "candidate_revision_stale",
            "candidate.revision",
            "err.candidate_revision_stale",
            &[
                ("base", revision.to_string()),
                ("current", old.source_revision.to_string()),
            ],
        ));
    }
    // Provider statuses and incoming provider nodes.
    let mut provider_inputs: BTreeMap<String, ProviderInput> = BTreeMap::new();
    let mut declared: Vec<String> = tree
        .get("proxy-providers")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    declared.sort_unstable();
    for name in &declared {
        provider_inputs.insert(
            name.clone(),
            ProviderInput {
                status: ProviderStatus::Pending,
                incoming: Vec::new(),
                explicit_nodes: false,
            },
        );
    }
    if let Some(statuses) = payload.get("provider_statuses")
        && !statuses.is_null()
    {
        let Some(map) = statuses.as_object() else {
            return Err(candidate_error(
                "candidate_field_type",
                "candidate.provider_statuses",
                "err.expected_object",
                &[],
            ));
        };
        for (name, raw) in map {
            if !provider_inputs.contains_key(name) {
                return Err(candidate_error(
                    "provider_unknown",
                    format!("candidate.provider_statuses.{name}"),
                    "err.provider_unknown",
                    &[("name", name.clone())],
                ));
            }
            match raw
                .as_str()
                .map(|s| parse_provider_status(Some(&Value::String(s.to_owned()))))
            {
                Some(Ok(status)) => provider_inputs.get_mut(name).unwrap().status = status,
                _ => {
                    return Err(candidate_error(
                        "candidate_field_type",
                        format!("candidate.provider_statuses.{name}"),
                        "err.provider_status_invalid",
                        &[("name", name.clone())],
                    ));
                }
            }
        }
    }
    if let Some(providers) = payload.get("providers")
        && !providers.is_null()
    {
        let Some(map) = providers.as_object() else {
            return Err(candidate_error(
                "candidate_field_type",
                "candidate.providers",
                "err.expected_object",
                &[],
            ));
        };
        for (name, value) in map {
            if !provider_inputs.contains_key(name) {
                return Err(candidate_error(
                    "provider_unknown",
                    format!("candidate.providers.{name}"),
                    "err.provider_unknown",
                    &[("name", name.clone())],
                ));
            }
            let input = provider_inputs.get_mut(name).unwrap();
            if let Some(status) = value.get("status") {
                match status.as_str() {
                    Some(s) => match parse_provider_status(Some(&Value::String(s.to_owned()))) {
                        Ok(status) => input.status = status,
                        Err(_) => {
                            return Err(candidate_error(
                                "candidate_field_type",
                                format!("candidate.providers.{name}.status"),
                                "err.provider_status_invalid",
                                &[("name", name.clone())],
                            ));
                        }
                    },
                    None => {
                        return Err(candidate_error(
                            "candidate_field_type",
                            format!("candidate.providers.{name}.status"),
                            "err.provider_status_invalid",
                            &[("name", name.clone())],
                        ));
                    }
                }
            }
            if let Some(nodes) = value.get("nodes") {
                input.incoming = list_nodes(
                    Some(nodes),
                    &format!("candidate.providers.{name}.nodes"),
                    &mut diags,
                );
                input.explicit_nodes = true;
            }
        }
    }
    if let Some(nodes) = payload.get("provider_nodes")
        && !nodes.is_null()
    {
        let Some(map) = nodes.as_object() else {
            return Err(candidate_error(
                "candidate_field_type",
                "candidate.provider_nodes",
                "err.expected_object",
                &[],
            ));
        };
        for (name, value) in map {
            if !provider_inputs.contains_key(name) {
                return Err(candidate_error(
                    "provider_unknown",
                    format!("candidate.provider_nodes.{name}"),
                    "err.provider_unknown",
                    &[("name", name.clone())],
                ));
            }
            let list = match value {
                Value::Array(items) => items.clone(),
                Value::Object(obj) => list_nodes(
                    obj.get("nodes"),
                    &format!("candidate.provider_nodes.{name}.nodes"),
                    &mut diags,
                ),
                _ => {
                    diags.push(error(
                        "candidate_field_type",
                        format!("candidate.provider_nodes.{name}"),
                        "err.expected_list",
                        &[],
                    ));
                    Vec::new()
                }
            };
            let input = provider_inputs.get_mut(name).unwrap();
            if !input.explicit_nodes {
                input.incoming = list;
            }
        }
    }
    if !diags.is_empty() {
        return Err(diags);
    }

    let mut new_profile = match old {
        Some(old) => old.clone(),
        None => Profile::new(&profile_id, &profile_id),
    };
    new_profile.profile_id = profile_id.clone();
    new_profile.origin = payload
        .get("origin")
        .and_then(Value::as_str)
        .unwrap_or("profile")
        .to_owned();
    new_profile.stage = payload
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("stage")
        .to_owned();
    new_profile.enhanced = payload
        .get("enhanced")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    new_profile.network_planned = payload
        .get("network_planned")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if new_profile.stage == "custom"
        && let Some(name) = payload.get("name").and_then(Value::as_str)
    {
        new_profile.name = name.to_owned();
    }
    new_profile.source_revision = revision;
    new_profile.source_digest = source_digest;
    new_profile.source_tree = tree.clone();
    if let Some(binding) = binding_update {
        new_profile.source_binding = binding;
    }
    new_profile.schema_version = SCHEMA_VERSION;
    new_profile.module_revision = old.map(|p| p.module_revision + 1).unwrap_or(1);

    let overlay: LocalOverlay = old.map(|p| p.local.clone()).unwrap_or_default();
    let mut warnings: Vec<Diagnostic> = Vec::new();
    let mut used_ids: BTreeSet<String> = old
        .map(|p| p.nodes.keys().cloned().collect())
        .unwrap_or_default();
    let mut new_nodes: BTreeMap<String, NodeRecord> = BTreeMap::new();
    let mut node_order: Vec<String> = Vec::new();
    let mut review: BTreeSet<String> = BTreeSet::new();

    // Root subscription nodes.
    let root_incoming_raw = tree
        .get("proxies")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut root_incoming = Vec::new();
    for (i, raw) in root_incoming_raw.iter().enumerate() {
        if let Some(node) = clean_incoming(
            raw,
            None,
            &format!("candidate.tree.proxies[{i}]"),
            &mut diags,
        ) {
            root_incoming.push(node);
        }
    }
    if !diags.is_empty() {
        return Err(diags);
    }
    let root_old: Vec<&NodeRecord> = old
        .map(|p| {
            p.nodes
                .values()
                .filter(|r| r.origin == NodeOrigin::Subscription && r.provider.is_none())
                .collect()
        })
        .unwrap_or_default();
    let root_scope = apply_scope(&root_old, root_incoming, None, &renames, &mut used_ids);
    warnings.extend(root_scope.warnings.clone());
    for id in &root_scope.review {
        review.insert(id.clone());
    }
    for mut record in root_scope.records {
        apply_overlays(&mut record, &overlay);
        if new_nodes.contains_key(&record.node_id) {
            return Err(candidate_error(
                "node_identity_collision",
                "nodes",
                "err.internal",
                &[],
            ));
        }
        node_order.push(record.node_id.clone());
        new_nodes.insert(record.node_id.clone(), record);
    }

    // Provider nodes.
    let mut provider_states: BTreeMap<String, ProviderState> = BTreeMap::new();
    let mut provider_order = declared.clone();
    provider_order.sort_unstable();
    for name in &provider_order {
        let input = provider_inputs.get(name).unwrap();
        let provider_old: Vec<&NodeRecord> = old
            .map(|p| {
                p.nodes
                    .values()
                    .filter(|r| {
                        r.origin == NodeOrigin::Subscription
                            && r.provider.as_deref() == Some(name.as_str())
                    })
                    .collect()
            })
            .unwrap_or_default();
        match input.status {
            ProviderStatus::Pending | ProviderStatus::Failed => {
                let key = if input.status == ProviderStatus::Pending {
                    "err.provider_not_loaded_retained"
                } else {
                    "err.provider_failed_retained"
                };
                warn(
                    &mut warnings,
                    "provider_retained",
                    format!("providers.{name}"),
                    key,
                    &[("name", name.clone())],
                );
                for rec in provider_old {
                    let mut record = rec.clone();
                    apply_overlays(&mut record, &overlay);
                    if new_nodes.contains_key(&record.node_id) {
                        return Err(candidate_error(
                            "node_identity_collision",
                            "nodes",
                            "err.internal",
                            &[],
                        ));
                    }
                    node_order.push(record.node_id.clone());
                    new_nodes.insert(record.node_id.clone(), record);
                }
                provider_states.insert(
                    name.clone(),
                    ProviderState {
                        name: name.clone(),
                        status: input.status,
                        node_count: 0,
                    },
                );
            }
            ProviderStatus::Loaded | ProviderStatus::Empty => {
                let raw_nodes = if input.status == ProviderStatus::Empty {
                    Vec::new()
                } else {
                    input.incoming.clone()
                };
                let mut incoming = Vec::new();
                for (i, raw) in raw_nodes.iter().enumerate() {
                    if let Some(node) = clean_incoming(
                        raw,
                        Some(name.clone()),
                        &format!("provider_nodes.{name}[{i}]"),
                        &mut diags,
                    ) {
                        incoming.push(node);
                    }
                }
                if !diags.is_empty() {
                    return Err(diags);
                }
                let scope = apply_scope(
                    &provider_old,
                    incoming,
                    Some(name.clone()),
                    &renames,
                    &mut used_ids,
                );
                warnings.extend(scope.warnings.clone());
                for id in &scope.review {
                    review.insert(id.clone());
                }
                let mut status = input.status;
                let incoming_count = scope.records.iter().filter(|r| r.present).count();
                if status == ProviderStatus::Loaded && incoming_count == 0 {
                    status = ProviderStatus::Empty;
                    warn(
                        &mut warnings,
                        "provider_loaded_empty",
                        format!("providers.{name}"),
                        "err.provider_loaded_empty",
                        &[("name", name.clone())],
                    );
                }
                for mut record in scope.records {
                    apply_overlays(&mut record, &overlay);
                    if new_nodes.contains_key(&record.node_id) {
                        return Err(candidate_error(
                            "node_identity_collision",
                            "nodes",
                            "err.internal",
                            &[],
                        ));
                    }
                    node_order.push(record.node_id.clone());
                    new_nodes.insert(record.node_id.clone(), record);
                }
                provider_states.insert(
                    name.clone(),
                    ProviderState {
                        name: name.clone(),
                        status,
                        node_count: 0,
                    },
                );
            }
        }
    }
    if let Some(old) = old {
        for record in old.nodes.values() {
            if record.origin == NodeOrigin::Subscription
                && record
                    .provider
                    .as_deref()
                    .is_some_and(|p| !provider_states.contains_key(p))
                && let Some(provider) = &record.provider
            {
                warnings.push(info(
                    "provider_removed",
                    format!("providers.{provider}"),
                    "err.provider_removed",
                    &[("name", provider.clone())],
                ));
            }
        }
    }

    // Local nodes (existing local destinations not yet in map: impossible unless
    // they were added in this state, which the caller never mutates directly).
    let mut local_order: Vec<String> = Vec::new();
    for id in &overlay.added_order {
        if overlay.added.contains_key(id) && !new_nodes.contains_key(id) {
            local_order.push(id.clone());
        }
    }
    for id in overlay.added.keys() {
        if !new_nodes.contains_key(id) && !local_order.contains(id) {
            local_order.push(id.clone());
        }
    }
    for id in local_order {
        let Some(wire) = overlay.added.get(&id) else {
            continue;
        };
        let name = node_name(wire);
        let kind = node_kind(wire);
        let mut record = NodeRecord {
            node_id: id.clone(),
            name: name.clone(),
            kind: kind.clone(),
            provider: None,
            source_id: None,
            fp: fingerprint(&None, wire),
            origin: NodeOrigin::Local,
            region: node_region(&name, Some(kind.as_str())).unwrap_or_default(),
            object: wire.clone(),
            baseline: None,
            present: true,
            deleted: false,
            disabled: overlay.disabled.contains(&id),
        };
        if record.disabled {
            record.disabled = true;
        }
        node_order.push(id.clone());
        new_nodes.insert(id, record);
    }

    new_profile.nodes = new_nodes;
    new_profile.node_order = node_order;
    new_profile.providers = provider_states;
    new_profile.local = overlay;
    // Prune overlay bookkeeping to nodes that still exist and classify.
    new_profile.local.added.retain(|id, _| {
        new_profile
            .nodes
            .get(id)
            .is_some_and(|r| r.origin == NodeOrigin::Local)
    });
    new_profile
        .local
        .added_order
        .retain(|id| new_profile.local.added.contains_key(id));
    let sub_ids: BTreeSet<String> = new_profile
        .nodes
        .values()
        .filter(|r| r.origin == NodeOrigin::Subscription)
        .map(|r| r.node_id.clone())
        .collect();
    new_profile.local.edits.retain(|id, _| sub_ids.contains(id));
    new_profile
        .local
        .disabled
        .retain(|id| new_profile.nodes.contains_key(id));
    new_profile
        .local
        .deleted
        .retain(|id| sub_ids.contains(id) && new_profile.nodes.get(id).is_some_and(|r| r.deleted));
    new_profile
        .local
        .source_replacements
        .retain(|id, _| new_profile.local.deleted.contains(id));
    for record in new_profile.nodes.values_mut() {
        record.disabled = new_profile.local.disabled.contains(&record.node_id);
        if record.origin == NodeOrigin::Subscription {
            record.deleted = new_profile.local.deleted.contains(&record.node_id);
        }
    }
    for state in new_profile.providers.values_mut() {
        state.node_count = new_profile
            .nodes
            .values()
            .filter(|r| r.active() && r.provider.as_deref() == Some(state.name.as_str()))
            .count();
    }

    let name_diags = validate_active_names(&new_profile);
    if !name_diags.is_empty() {
        return Err(name_diags);
    }
    let (evals, eval_warnings) = evaluate_all_groups(&new_profile)?;
    warnings.extend(eval_warnings);
    finalize_profile(&mut new_profile, &evals, &review, &mut warnings)?;
    Ok(ComposeOutcome {
        profile: new_profile,
        warnings,
    })
}

/// Validate and rebuild derived artifacts after a local mutation.
pub fn rebuild_after_edit(
    profile: &mut Profile,
    review: &BTreeSet<String>,
) -> Result<Vec<Diagnostic>, Vec<Diagnostic>> {
    let name_diags = validate_active_names(profile);
    if !name_diags.is_empty() {
        return Err(name_diags);
    }
    let (evals, mut warnings) = evaluate_all_groups(profile)?;
    finalize_profile(profile, &evals, review, &mut warnings)?;
    Ok(warnings)
}

/// Re-render derived groups, YAML, and digest after a selection-only click.
/// Reuses the caller's cached evaluation at the unchanged module revision so
/// the interactive path does not re-scan nodes and groups from scratch.
pub fn recompose_for_selection(
    profile: &mut Profile,
    evals: &BTreeMap<String, GroupEval>,
) -> Result<Vec<Diagnostic>, Vec<Diagnostic>> {
    let mut warnings = Vec::new();
    finalize_profile(profile, evals, &BTreeSet::new(), &mut warnings)?;
    Ok(warnings)
}

/// Total count of masked wire objects for snapshots without leaking content.
pub fn masked_fields(wire: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    if let Some(obj) = wire.as_object() {
        for (k, v) in obj {
            if k == "name" || k == "type" {
                continue;
            }
            if let Some(spec) = fields_for(&node_kind(wire))
                .and_then(|fields| fields.into_iter().find(|f| f.key == k.as_str()))
            {
                let shown = if spec.secret {
                    Value::String(super::localnode::MASK.to_owned())
                } else {
                    v.clone()
                };
                out.push((k.clone(), shown));
            }
        }
    }
    out
}
