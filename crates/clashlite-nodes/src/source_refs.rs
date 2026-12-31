//! Subscription rules and groups use names, while edits and undo use stable node IDs.
//! Resolve the original policy only when rendering. Never change the source
//! snapshot, a rule's condition, or a provider/sub-rule set name.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use clashlite_common::Diagnostic;
use serde_json::{Map, Value};

use super::diag::error;
use super::model::{NodeOrigin, Profile};

pub(super) fn fallback(kind: &str) -> bool {
    kind.trim().eq_ignore_ascii_case("MATCH") || kind.trim().eq_ignore_ascii_case("FINAL")
}

// Locate the policy in the original UTF-8 line, preserving whitespace and flags.
// Commas in logical predicates belong to the condition, not to the outer rule.
fn policy(line: &str) -> Option<Range<usize>> {
    let (kind, rest) = line.split_once(',')?;
    if kind.trim().is_empty() || kind.trim().eq_ignore_ascii_case("SUB-RULE") {
        return None;
    }
    let tail = if fallback(kind) {
        rest
    } else {
        let mut depth = 0usize;
        let comma = rest.bytes().position(|c| {
            match c {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => return true,
                _ => {}
            }
            false
        })?;
        &rest[comma + 1..]
    };
    let field = tail.split(',').next()?;
    let name = field.trim();
    let start = line.len() - tail.len() + field.len() - field.trim_start().len();
    (!name.is_empty()).then_some(start..start + name.len())
}

fn bindings(p: &Profile) -> impl Iterator<Item = (&str, &str)> {
    p.nodes
        .values()
        .filter(|n| n.origin == NodeOrigin::Subscription && n.present)
        .map(|n| {
            let name = n
                .baseline
                .as_ref()
                .and_then(|v| v.get("name")?.as_str())
                .map(str::trim)
                .unwrap_or(&n.name);
            let id = p
                .local
                .source_replacements
                .get(&n.node_id)
                .unwrap_or(&n.node_id);
            (name, id.as_str())
        })
}

// Build once per batch. A subscription can contain many more rules than nodes.
pub(super) fn counts(p: &Profile) -> BTreeMap<String, usize> {
    // An older draft can contain a deleted node without a redirect. Its own
    // source references must not prevent the user from restoring it.
    let routes: BTreeMap<_, _> = bindings(p)
        .filter(|(_, id)| p.nodes.get(*id).is_some_and(|n| !n.deleted))
        .collect();
    let mut result = BTreeMap::<&str, usize>::new();
    let top = p.source_tree.get("rules").into_iter();
    let sub = p
        .source_tree
        .get("sub-rules")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|m| m.values());
    for rules in top.chain(sub).filter_map(Value::as_array) {
        for line in rules.iter().filter_map(Value::as_str) {
            if let Some(range) = policy(line)
                && let Some(id) = routes.get(&line[range])
            {
                *result.entry(id).or_default() += 1;
            }
        }
    }
    for rule in &p.local_rules {
        if let Some(id) = rule.target.strip_prefix("n:") {
            *result.entry(id).or_default() += 1;
        }
    }
    result
        .into_iter()
        .map(|(id, count)| (id.to_owned(), count))
        .collect()
}

pub(super) fn redirect<'a>(p: &mut Profile, from: impl Iterator<Item = &'a str>, to: &str) {
    // A → B followed by B → C must still work after a reload or a rename of C.
    let ids: BTreeSet<_> = from.collect();
    for target in p.local.source_replacements.values_mut() {
        if ids.contains(target.as_str()) {
            to.clone_into(target);
        }
    }
    for id in ids {
        if p.nodes[id].origin == NodeOrigin::Subscription {
            p.local
                .source_replacements
                .insert(id.to_owned(), to.to_owned());
        }
    }
}

/// A missing key is unchanged. None means the subscription node is unavailable.
pub(super) type Changes<'a> = BTreeMap<&'a str, Option<&'a str>>;

pub(super) fn changes(p: &Profile) -> Changes<'_> {
    let mut changes = Changes::new();
    if p.local.edits.is_empty() && p.local.deleted.is_empty() && p.local.disabled.is_empty() {
        return changes;
    }
    for (original, id) in bindings(p) {
        let target = p
            .nodes
            .get(id)
            .filter(|n| n.active())
            .map(|n| n.name.as_str());
        if target != Some(original) {
            changes.insert(original, target);
        }
    }
    changes
}

pub(super) fn members<'a>(names: &'a [Value], changes: &Changes<'a>) -> Vec<&'a str> {
    // A group may contain both the old and the new member. Keep its first position.
    let mut seen = BTreeSet::new();
    names
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .filter_map(|name| changes.get(name).copied().unwrap_or(Some(name)))
        .filter(|name| changes.is_empty() || seen.insert(*name))
        .collect()
}

pub(super) fn render(
    changed: &Changes<'_>,
    tree: &mut Map<String, Value>,
) -> Result<(), Vec<Diagnostic>> {
    if changed.is_empty() {
        return Ok(());
    }
    for (scope, value) in tree.iter_mut() {
        match scope.as_str() {
            "rules" => apply(value, changed)?,
            "sub-rules" => {
                if let Some(sub) = value.as_object_mut() {
                    for rules in sub.values_mut() {
                        apply(rules, changed)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn apply(rules: &mut Value, changed: &Changes<'_>) -> Result<(), Vec<Diagnostic>> {
    let Some(rows) = rules.as_array_mut() else {
        return Ok(());
    };
    for row in rows {
        let Value::String(line) = row else { continue };
        let Some(range) = policy(line) else { continue };
        let old = &line[range.clone()];
        let Some(target) = changed.get(old) else {
            continue;
        };
        if let Some(new) = target {
            line.replace_range(range, new);
        } else {
            return Err(vec![error(
                "rule_invalid_target",
                "rules.target",
                "err.rule_invalid_target",
                &[("target", old.to_owned())],
            )]);
        }
    }
    Ok(())
}
