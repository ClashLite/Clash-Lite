//! Node renames and deletes. Only the identified node names, group member
//! entries and the target segment of parsed rules are touched; comments, URLs
//! and regex filter text are left alone. Dynamic membership belongs to module 01.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::model::{Issue, issue_code};

const MAX_NAMES: usize = 10_000;
const MAX_NAME_CHARS: usize = 300;

pub(crate) fn validate_definition(definition: &Value, format_version: u32) -> Vec<Issue> {
    let mut issues = Vec::new();
    let Some(object) = definition.as_object() else {
        issues.push(Issue::new(
            issue_code("issue.nodes.invalid"),
            "/definition",
            "The node definition must be an object.",
        ));
        return issues;
    };
    match object.get("format").and_then(Value::as_u64) {
        Some(version) if version == u64::from(format_version) => {}
        _ => issues.push(Issue::new(
            issue_code("issue.nodes.format"),
            "/definition/format",
            "The node definition format is missing or unsupported.",
        )),
    }
    match object.get("op").and_then(Value::as_str) {
        Some("rename") => match object.get("rename").and_then(Value::as_object) {
            None => issues.push(Issue::new(
                issue_code("issue.nodes.rename_missing"),
                "/definition/rename",
                "A rename map is required.",
            )),
            Some(map) => {
                if map.is_empty() {
                    issues.push(Issue::new(
                        issue_code("issue.nodes.rename_empty"),
                        "/definition/rename",
                        "The rename map is empty.",
                    ));
                }
                if map.len() > MAX_NAMES {
                    issues.push(Issue::new(
                        issue_code("issue.nodes.too_many"),
                        "/definition/rename",
                        "The rename map is too large.",
                    ));
                }
                for (old, new) in map {
                    let prefix = format!("/definition/rename/{}", escape(old));
                    if old.trim().is_empty() || old.chars().any(char::is_control) {
                        issues.push(Issue::new(
                            issue_code("issue.nodes.old_invalid"),
                            &prefix,
                            "The old node name is invalid.",
                        ));
                    }
                    match new.as_str() {
                        Some(text) if valid_new_name(text) => {}
                        _ => issues.push(Issue::new(
                            issue_code("issue.nodes.new_invalid"),
                            &prefix,
                            "A new name must be non-empty, trimmed and free of commas and control characters.",
                        )),
                    }
                }
            }
        },
        Some("delete") => match object.get("names").and_then(Value::as_array) {
            None => issues.push(Issue::new(
                issue_code("issue.nodes.names_missing"),
                "/definition/names",
                "A names array is required.",
            )),
            Some(names) => {
                if names.is_empty() {
                    issues.push(Issue::new(
                        issue_code("issue.nodes.names_empty"),
                        "/definition/names",
                        "The delete list is empty.",
                    ));
                }
                if names.len() > MAX_NAMES {
                    issues.push(Issue::new(
                        issue_code("issue.nodes.too_many"),
                        "/definition/names",
                        "The delete list is too large.",
                    ));
                }
                for (index, name) in names.iter().enumerate() {
                    if !name.as_str().is_some_and(|text| {
                        !text.trim().is_empty() && !text.chars().any(char::is_control)
                    }) {
                        issues.push(Issue::new(
                            issue_code("issue.nodes.name_invalid"),
                            format!("/definition/names/{index}"),
                            "A node name must be non-empty and free of control characters.",
                        ));
                    }
                }
            }
        },
        Some(other) => issues.push(Issue::new(
            issue_code("issue.nodes.op_unknown"),
            "/definition/op",
            format!("Unsupported node operation: {other}"),
        )),
        None => issues.push(Issue::new(
            issue_code("issue.nodes.op_missing"),
            "/definition/op",
            "The node operation is required.",
        )),
    }
    issues
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn valid_new_name(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && text.chars().count() <= MAX_NAME_CHARS
        && !text.chars().any(char::is_control)
        && !text.contains(',')
}

struct RuleSplit {
    target: Option<(usize, usize)>,
}

/// Splits a rule at top-level commas. Parentheses group logic-rule payloads.
/// A missing target or unbalanced parentheses is unknown syntax, not a guess.
fn split_rule(rule: &str) -> Option<RuleSplit> {
    let mut segments = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    for (index, ch) in rule.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if depth == 0 => {
                segments.push(&rule[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    segments.push(&rule[start..]);
    if segments.iter().any(|part| part.trim().is_empty()) {
        return None;
    }
    let head = segments[0].trim();
    let target_index = if head.eq_ignore_ascii_case("MATCH") {
        if segments.len() != 2 {
            return None;
        }
        1
    } else {
        if segments.len() < 3 {
            return None;
        }
        2
    };
    let target = segments[target_index];
    let start = target.as_ptr() as usize - rule.as_ptr() as usize;
    Some(RuleSplit {
        target: Some((start, start + target.len())),
    })
}

fn require_array<'a>(
    tree: &'a Value,
    key: &str,
    issues: &mut Vec<Issue>,
) -> Option<&'a Vec<Value>> {
    match tree.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::Array(array)) => Some(array),
        Some(_) => {
            issues.push(Issue::new(
                issue_code("nodes.invalid_structure"),
                format!("/{key}"),
                "The configuration section has an unexpected type; it was left unchanged.",
            ));
            None
        }
    }
}

fn proxy_entries<'a>(tree: &'a Value, issues: &mut Vec<Issue>) -> Vec<(usize, &'a str, String)> {
    let mut out = Vec::new();
    let Some(proxies) = require_array(tree, "proxies", issues) else {
        return out;
    };
    for (index, proxy) in proxies.iter().enumerate() {
        let name = proxy.get("name").and_then(Value::as_str);
        match name {
            Some(name) => out.push((index, name, format!("/proxies/{index}/name"))),
            None => issues.push(Issue::new(
                issue_code("nodes.invalid_structure"),
                format!("/proxies/{index}/name"),
                "A proxy entry has no string name; it was left unchanged.",
            )),
        }
    }
    out
}

struct GroupEntry<'a> {
    index: usize,
    name: &'a str,
    proxies: &'a [Value],
}

fn group_entries<'a>(tree: &'a Value, issues: &mut Vec<Issue>) -> Vec<GroupEntry<'a>> {
    let mut out = Vec::new();
    let Some(groups) = require_array(tree, "proxy-groups", issues) else {
        return out;
    };
    for (index, group) in groups.iter().enumerate() {
        let name = group.get("name").and_then(Value::as_str);
        let Some(name) = name else {
            issues.push(Issue::new(
                issue_code("nodes.invalid_structure"),
                format!("/proxy-groups/{index}/name"),
                "A proxy group has no string name; it was left unchanged.",
            ));
            continue;
        };
        let proxies = match group.get("proxies") {
            None => &[][..],
            Some(Value::Array(array)) => array.as_slice(),
            Some(_) => {
                issues.push(Issue::new(
                    issue_code("nodes.invalid_structure"),
                    format!("/proxy-groups/{index}/proxies"),
                    "A proxy group member list has an unexpected type; it was left unchanged.",
                ));
                continue;
            }
        };
        for (member_index, member) in proxies.iter().enumerate() {
            if !member.is_string() {
                issues.push(Issue::new(
                    issue_code("nodes.invalid_structure"),
                    format!("/proxy-groups/{index}/proxies/{member_index}"),
                    "A proxy group member is not a string; it was left unchanged.",
                ));
            }
        }
        out.push(GroupEntry {
            index,
            name,
            proxies,
        });
    }
    out
}

fn collect_rule_refs(
    rules: &Value,
    renames: &BTreeMap<String, String>,
    deletes: &BTreeSet<String>,
    issues: &mut Vec<Issue>,
) -> Option<Value> {
    let Some(array) = rules.as_array() else {
        return Some(rules.clone());
    };
    let mut out = Vec::with_capacity(array.len());
    for (index, rule) in array.iter().enumerate() {
        let Some(text) = rule.as_str() else {
            issues.push(Issue::new(
                issue_code("nodes.unknown_rule"),
                format!("/rules/{index}"),
                "The rule is not a string and its target cannot be checked; fix or remove it before renaming.",
            ));
            return None;
        };
        let Some(split) = split_rule(text) else {
            issues.push(Issue::new(
                issue_code("nodes.unknown_rule"),
                format!("/rules/{index}"),
                "The rule uses unknown syntax; fix it before renaming or deleting nodes.",
            ));
            return None;
        };
        let (start, end) = split.target?;
        let target = &text[start..end];
        let trimmed = target.trim();
        if deletes.contains(trimmed) {
            issues.push(Issue::new(
                issue_code("nodes.referenced"),
                format!("/rules/{index}"),
                "A rule still points at the node being deleted; retarget or remove the rule first.",
            ));
            return None;
        }
        if let Some(replacement) = renames.get(trimmed) {
            let mut updated = String::with_capacity(text.len() + replacement.len());
            updated.push_str(&text[..start]);
            updated.push_str(replacement);
            updated.push_str(&text[end..]);
            out.push(Value::String(updated));
        } else {
            out.push(rule.clone());
        }
    }
    Some(Value::Array(out))
}

/// Applies a rename or delete to a clone of the tree. On any diagnostic the
/// caller must discard the clone and keep the previous configuration.
pub(crate) fn apply(tree: &Value, definition: &Value) -> Result<Value, Vec<Issue>> {
    let Some(object) = definition.as_object() else {
        return Err(vec![Issue::new(
            issue_code("issue.nodes.invalid"),
            "/definition",
            "The node definition must be an object.",
        )]);
    };
    let op = object.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "rename" => apply_rename(tree, object.get("rename").and_then(Value::as_object)),
        "delete" => apply_delete(tree, object.get("names").and_then(Value::as_array)),
        _ => Err(vec![Issue::new(
            issue_code("issue.nodes.op_unknown"),
            "/definition/op",
            "The node operation is unsupported.",
        )]),
    }
}

fn apply_rename(
    tree: &Value,
    map: Option<&serde_json::Map<String, Value>>,
) -> Result<Value, Vec<Issue>> {
    let mut issues = Vec::new();
    let Some(map) = map else {
        return Err(vec![Issue::new(
            issue_code("issue.nodes.rename_missing"),
            "/definition/rename",
            "A rename map is required.",
        )]);
    };
    let mut renames = BTreeMap::new();
    for (old, new) in map {
        let Some(new) = new.as_str() else {
            return Err(vec![Issue::new(
                issue_code("issue.nodes.new_invalid"),
                "/definition/rename",
                "A rename target must be a string.",
            )]);
        };
        renames.insert(old.clone(), new.to_owned());
    }
    let mut out = tree.clone();
    let proxies = proxy_entries(tree, &mut issues);
    let groups = group_entries(tree, &mut issues);
    if !issues.is_empty() {
        return Err(issues);
    }
    let known: BTreeSet<&str> = proxies
        .iter()
        .map(|(_, name, _)| *name)
        .chain(groups.iter().map(|g| g.name))
        .collect();
    for old in renames.keys() {
        if !known.contains(old.as_str()) {
            issues.push(Issue::new(
                issue_code("nodes.missing"),
                "/definition/rename",
                "A name in the rename map is not present in proxies or proxy groups.",
            ));
            return Err(issues);
        }
    }
    // Collect references before mutating anything so unknown rules block the whole step.
    let deletes = BTreeSet::new();
    let rules = match tree.get("rules") {
        None | Some(Value::Null) => None,
        Some(rules) => {
            let replaced = collect_rule_refs(rules, &renames, &deletes, &mut issues);
            if !issues.is_empty() {
                return Err(issues);
            }
            Some(replaced.expect("rules replaced"))
        }
    };
    if !issues.is_empty() {
        return Err(issues);
    }
    // Names after renaming, including paths for duplicate diagnostics.
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut duplicate = None;
    for (index, (_, name, path)) in proxies.iter().enumerate() {
        let next = renames
            .get(*name)
            .cloned()
            .unwrap_or_else(|| (*name).to_owned());
        if let Some(first) = seen.insert(next, path.clone()) {
            duplicate = Some((path.clone(), first));
            break;
        }
        let _ = index;
    }
    if duplicate.is_none() {
        for group in &groups {
            let next = renames
                .get(group.name)
                .cloned()
                .unwrap_or_else(|| group.name.to_owned());
            let path = format!("/proxy-groups/{}/name", group.index);
            if let Some(first) = seen.insert(next, path.clone()) {
                duplicate = Some((path, first));
                break;
            }
        }
    }
    if let Some((path, _first)) = duplicate {
        return Err(vec![
            Issue::new(
                issue_code("nodes.name_conflict"),
                path,
                "Renaming would produce duplicate names; choose a unique new name first.",
            )
            .needs_user(),
        ]);
    }
    // Validate group members are strings before deciding to rewrite.
    for group in &groups {
        for (member_index, member) in group.proxies.iter().enumerate() {
            if !member.is_string() {
                issues.push(Issue::new(
                    issue_code("nodes.invalid_structure"),
                    format!("/proxy-groups/{}/proxies/{member_index}", group.index),
                    "A proxy group member is not a string; it was left unchanged.",
                ));
            }
        }
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    // Apply to proxies.
    let proxy_slots: Vec<usize> = proxies.iter().map(|(index, _, _)| *index).collect();
    let proxy_names: Vec<String> = proxies
        .iter()
        .map(|(_, name, _)| (*name).to_owned())
        .collect();
    if let Some(Value::Array(array)) = out.get_mut("proxies") {
        for (slot, old) in proxy_slots.iter().zip(proxy_names) {
            if let Some(next) = renames.get(&old)
                && let Some(entry) = array.get_mut(*slot)
            {
                entry["name"] = Value::String(next.clone());
            }
        }
    }
    let group_snapshot: Vec<(usize, String, Vec<Option<String>>)> = groups
        .iter()
        .map(|group| {
            (
                group.index,
                group.name.to_owned(),
                group
                    .proxies
                    .iter()
                    .map(|member| member.as_str().map(str::to_owned))
                    .collect(),
            )
        })
        .collect();
    if let Some(Value::Array(array)) = out.get_mut("proxy-groups") {
        for (index, old_name, members) in group_snapshot {
            let next_name = renames.get(&old_name).cloned().unwrap_or(old_name);
            let Some(group) = array.get_mut(index) else {
                continue;
            };
            group["name"] = Value::String(next_name);
            if let Some(Value::Array(existing)) = group.get_mut("proxies") {
                for (member_index, member) in members.into_iter().enumerate() {
                    if let Some(member) = member
                        && let Some(replacement) = renames.get(&member)
                        && let Some(slot) = existing.get_mut(member_index)
                    {
                        *slot = Value::String(replacement.clone());
                    }
                }
            }
        }
    }
    if let Some(rules) = rules {
        out["rules"] = rules;
    }
    Ok(out)
}

fn apply_delete(tree: &Value, names: Option<&Vec<Value>>) -> Result<Value, Vec<Issue>> {
    let mut issues = Vec::new();
    let Some(names) = names else {
        return Err(vec![Issue::new(
            issue_code("issue.nodes.names_missing"),
            "/definition/names",
            "A names array is required.",
        )]);
    };
    let mut deletes = BTreeSet::new();
    for name in names {
        let Some(text) = name.as_str() else {
            return Err(vec![Issue::new(
                issue_code("issue.nodes.name_invalid"),
                "/definition/names",
                "A node name must be a string.",
            )]);
        };
        deletes.insert(text.to_owned());
    }
    let proxies = proxy_entries(tree, &mut issues);
    let groups = group_entries(tree, &mut issues);
    if !issues.is_empty() {
        return Err(issues);
    }
    let known: BTreeSet<&str> = proxies.iter().map(|(_, name, _)| *name).collect();
    for name in &deletes {
        if !known.contains(name.as_str()) {
            issues.push(Issue::new(
                issue_code("nodes.missing"),
                "/definition/names",
                "A name in the delete list is not present in proxies.",
            ));
            return Err(issues);
        }
    }
    // Group membership references.
    for group in &groups {
        for (member_index, member) in group.proxies.iter().enumerate() {
            let Some(member) = member.as_str() else {
                continue;
            };
            if deletes.contains(member) {
                issues.push(Issue::new(
                    issue_code("nodes.referenced"),
                    format!("/proxy-groups/{}/proxies/{member_index}", group.index),
                    "A proxy group still contains the node being deleted; remove it from the group first.",
                ));
            }
        }
        if !group.proxies.is_empty()
            && group
                .proxies
                .iter()
                .all(|member| member.as_str().is_some_and(|name| deletes.contains(name)))
        {
            issues.push(Issue::new(
                issue_code("nodes.empty_group"),
                format!("/proxy-groups/{}/proxies", group.index),
                "Deleting these nodes would leave an empty proxy group; keep a member or remove the group first.",
            ));
        }
    }
    if let Some(rules) = tree.get("rules")
        && !matches!(rules, Value::Null)
    {
        let renames = BTreeMap::new();
        let _ = collect_rule_refs(rules, &renames, &deletes, &mut issues);
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    let mut out = tree.clone();
    let deletion_set: BTreeSet<usize> = proxies
        .iter()
        .filter(|(_, name, _)| deletes.contains(*name))
        .map(|(index, _, _)| *index)
        .collect();
    if let Some(Value::Array(array)) = out.get_mut("proxies") {
        let mut kept = Vec::with_capacity(array.len() - deletion_set.len());
        for (index, entry) in array.iter().enumerate() {
            if !deletion_set.contains(&index) {
                kept.push(entry.clone());
            }
        }
        *array = kept;
    }
    Ok(out)
}
