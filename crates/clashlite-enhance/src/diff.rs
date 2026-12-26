//! Structural and redacted semantic diff summaries for preview.
//! Only paths, change kinds, categories, and strictly redacted non-sensitive
//! values (rule summaries, node display names, group names, safe scalar keys)
//! are returned — never passwords, tokens, UUIDs, server addresses, or URLs.
use serde_json::{Value, json};

use super::model::pointer;

const MAX_ENTRIES: usize = 200;
const MAX_VALUE_CHARS: usize = 160;

/// Top-level scalar configuration keys that are safe to show verbatim in diffs.
const SAFE_SCALAR_KEYS: &[&str] = &[
    "log-level",
    "mode",
    "allow-lan",
    "ipv6",
    "mixed-port",
    "port",
    "socks-port",
    "redir-port",
    "tproxy-port",
    "find-process-mode",
    "geodata-mode",
    "unified-delay",
    "tcp-concurrent",
    "bind-address",
    "global-client-fingerprint",
    "keep-alive-interval",
    "lan-allowed-ips",
    "lan-disallowed-ips",
];

#[derive(Default)]
struct Summary {
    entries: Vec<Value>,
    added: usize,
    removed: usize,
    changed: usize,
    business_changes: usize,
    structural_changes: usize,
}

impl Summary {
    fn push(
        &mut self,
        path: &[Value],
        change: &'static str,
        category: &'static str,
        before: Option<String>,
        after: Option<String>,
        structural: bool,
    ) {
        if structural {
            self.structural_changes += 1;
        } else {
            self.business_changes += 1;
        }
        if self.entries.len() < MAX_ENTRIES {
            let mut obj = json!({
                "path": pointer(path),
                "change": change,
                "category": category,
            });
            if let Some(b) = before {
                obj["before"] = Value::String(b);
            }
            if let Some(a) = after {
                obj["after"] = Value::String(a);
            }
            if structural {
                obj["structural"] = Value::Bool(true);
            }
            self.entries.push(obj);
        }
    }
}

fn clip(text: &str) -> String {
    if text.chars().count() <= MAX_VALUE_CHARS {
        text.to_owned()
    } else {
        format!(
            "{}…",
            text.chars().take(MAX_VALUE_CHARS).collect::<String>()
        )
    }
}

fn is_secret_like(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("://")
        || lower.contains("bearer ")
        || lower.contains("token=")
        || lower.contains("password=")
        || lower.contains("secret=")
        || lower.contains("key=")
        || lower.contains("uuid=")
}

fn redact_rule(val: &Value) -> Option<String> {
    let text = val.as_str()?.trim();
    if is_secret_like(text) {
        return Some("<redacted rule>".to_owned());
    }
    Some(clip(text))
}

fn redact_scalar_if_safe(path: &[Value], val: &Value) -> Option<String> {
    let top_key = path.first().and_then(Value::as_str)?;
    if path.len() == 1 && SAFE_SCALAR_KEYS.contains(&top_key) {
        return match val {
            Value::String(s) if !is_secret_like(s) => Some(clip(s)),
            Value::Bool(b) => Some(b.to_string()),
            Value::Number(n) => Some(n.to_string()),
            Value::Null => Some("null".to_owned()),
            _ => None,
        };
    }
    None
}

fn classify_path(path: &[Value]) -> (&'static str, bool) {
    match path.first().and_then(Value::as_str) {
        Some("rules") => ("rule", false),
        Some("proxies") => {
            if path.len() == 2 || (path.len() == 3 && path[2].as_str() == Some("name")) {
                ("node", false)
            } else {
                ("config", true)
            }
        }
        Some("proxy-groups") => ("group", false),
        _ => ("config", false),
    }
}

fn redact_value_for(path: &[Value], val: &Value) -> Option<String> {
    match path.first().and_then(Value::as_str) {
        Some("rules") if path.len() == 2 => redact_rule(val),
        Some("proxies") if path.len() == 3 && path[2].as_str() == Some("name") => {
            val.as_str().map(clip)
        }
        Some("proxies") if path.len() == 2 => val
            .get("name")
            .and_then(Value::as_str)
            .map(clip)
            .or_else(|| Some("<node>".to_owned())),
        Some("proxy-groups") => {
            if path.len() == 2 {
                val.get("name")
                    .and_then(Value::as_str)
                    .map(clip)
                    .or_else(|| Some("<group>".to_owned()))
            } else if (path.len() == 3 && path[2].as_str() == Some("name"))
                || (path.len() == 4 && path[2].as_str() == Some("proxies"))
            {
                val.as_str().map(clip)
            } else {
                None
            }
        }
        _ => redact_scalar_if_safe(path, val).or_else(|| match val {
            Value::Null => Some("null".to_owned()),
            Value::Bool(_) => Some("<bool>".to_owned()),
            Value::Number(_) => Some("<number>".to_owned()),
            Value::String(_) => Some("<string>".to_owned()),
            Value::Array(_) => Some("<array>".to_owned()),
            Value::Object(_) => Some("<object>".to_owned()),
        }),
    }
}

fn same_kind(a: &Value, b: &Value) -> bool {
    matches!(
        (a, b),
        (Value::Null, Value::Null)
            | (Value::Bool(_), Value::Bool(_))
            | (Value::Number(_), Value::Number(_))
            | (Value::String(_), Value::String(_))
            | (Value::Array(_), Value::Array(_))
            | (Value::Object(_), Value::Object(_))
    )
}

fn walk_array_set_diff(
    left: &[Value],
    right: &[Value],
    path: &mut Vec<Value>,
    out: &mut Summary,
    category: &'static str,
) {
    // When rules/proxies are prepended or removed, positional diffing creates
    // noisy index shifts across every subsequent element. Detect pure prepend /
    // append / removal semantics using string identity keys.
    let key_of = |v: &Value| -> Option<String> {
        if category == "rule" {
            v.as_str().map(str::to_owned)
        } else if category == "node" {
            v.get("name").and_then(Value::as_str).map(str::to_owned)
        } else {
            None
        }
    };
    let left_keys: Option<Vec<String>> = left.iter().map(key_of).collect();
    let right_keys: Option<Vec<String>> = right.iter().map(key_of).collect();
    if let (Some(lk), Some(rk)) = (left_keys, right_keys)
        && left.len() != right.len()
        && !lk.is_empty()
        && !rk.is_empty()
    {
        use std::collections::BTreeSet;
        let ls: BTreeSet<&str> = lk.iter().map(String::as_str).collect();
        let rs: BTreeSet<&str> = rk.iter().map(String::as_str).collect();
        let added_items: Vec<(usize, &Value)> = right
            .iter()
            .enumerate()
            .filter(|(i, _)| !ls.contains(rk[*i].as_str()))
            .collect();
        let removed_items: Vec<(usize, &Value)> = left
            .iter()
            .enumerate()
            .filter(|(i, _)| !rs.contains(lk[*i].as_str()))
            .collect();
        if added_items.len() + removed_items.len() < left.len().max(right.len()) {
            for (idx, item) in added_items {
                path.push(Value::Number(idx.into()));
                out.added += 1;
                let after = redact_value_for(path, item);
                out.push(path, "added", category, None, after, false);
                path.pop();
            }
            for (idx, item) in removed_items {
                path.push(Value::Number(idx.into()));
                out.removed += 1;
                let before = redact_value_for(path, item);
                out.push(path, "removed", category, before, None, false);
                path.pop();
            }
            // Count any shifted indices separately without polluting entries.
            if out.structural_changes == 0 && left.len().min(right.len()) > 0 {
                let common_shifted = lk.iter().filter(|k| rs.contains(k.as_str())).count();
                if common_shifted > 0 {
                    out.structural_changes +=
                        common_shifted.min(left.len().abs_diff(right.len()) * common_shifted);
                }
            }
            return;
        }
    }

    let common = left.len().min(right.len());
    for index in 0..common {
        path.push(Value::Number(index.into()));
        walk(&left[index], &right[index], path, out);
        path.pop();
    }
    for (index, item) in right.iter().enumerate().skip(common) {
        path.push(Value::Number(index.into()));
        out.added += 1;
        let (cat, structural) = classify_path(path);
        let after = redact_value_for(path, item);
        out.push(path, "added", cat, None, after, structural);
        path.pop();
    }
    for (index, item) in left.iter().enumerate().skip(common) {
        path.push(Value::Number(index.into()));
        out.removed += 1;
        let (cat, structural) = classify_path(path);
        let before = redact_value_for(path, item);
        out.push(path, "removed", cat, before, None, structural);
        path.pop();
    }
}

fn walk(before: &Value, after: &Value, path: &mut Vec<Value>, out: &mut Summary) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(left), Value::Object(right)) => {
            let mut keys: Vec<&String> = left.keys().chain(right.keys()).collect();
            keys.sort_unstable();
            keys.dedup();
            for key in keys {
                path.push(Value::String(key.clone()));
                match (left.get(key), right.get(key)) {
                    (Some(a), Some(b)) => walk(a, b, path, out),
                    (Some(a), None) => {
                        out.removed += 1;
                        let (cat, structural) = classify_path(path);
                        let bv = redact_value_for(path, a);
                        out.push(path, "removed", cat, bv, None, structural);
                    }
                    (None, Some(b)) => {
                        out.added += 1;
                        let (cat, structural) = classify_path(path);
                        let av = redact_value_for(path, b);
                        out.push(path, "added", cat, None, av, structural);
                    }
                    (None, None) => {}
                }
                path.pop();
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            let top = path.first().and_then(Value::as_str);
            if path.len() == 1 && matches!(top, Some("rules" | "proxies")) {
                let cat = if top == Some("rules") { "rule" } else { "node" };
                walk_array_set_diff(left, right, path, out, cat);
            } else {
                let common = left.len().min(right.len());
                for index in 0..common {
                    path.push(Value::Number(index.into()));
                    walk(&left[index], &right[index], path, out);
                    path.pop();
                }
                for (index, item) in right.iter().enumerate().skip(common) {
                    path.push(Value::Number(index.into()));
                    out.added += 1;
                    let (cat, structural) = classify_path(path);
                    let av = redact_value_for(path, item);
                    out.push(path, "added", cat, None, av, structural);
                    path.pop();
                }
                for (index, item) in left.iter().enumerate().skip(common) {
                    path.push(Value::Number(index.into()));
                    out.removed += 1;
                    let (cat, structural) = classify_path(path);
                    let bv = redact_value_for(path, item);
                    out.push(path, "removed", cat, bv, None, structural);
                    path.pop();
                }
            }
        }
        (left, right) if same_kind(left, right) => {
            out.changed += 1;
            let (cat, structural) = classify_path(path);
            let bv = redact_value_for(path, left);
            let av = redact_value_for(path, right);
            out.push(path, "changed", cat, bv, av, structural);
        }
        (left, right) => {
            out.changed += 1;
            let (cat, structural) = classify_path(path);
            let bv = redact_value_for(path, left);
            let av = redact_value_for(path, right);
            out.push(path, "type_changed", cat, bv, av, structural);
        }
    }
}

pub(crate) fn summary(before: &Value, after: &Value) -> Value {
    let mut out = Summary::default();
    let mut path = Vec::new();
    walk(before, after, &mut path, &mut out);
    json!({
        "added": out.added,
        "removed": out.removed,
        "changed": out.changed,
        "business_changes": out.business_changes,
        "structural_changes": out.structural_changes,
        "truncated": out.added + out.removed + out.changed > out.entries.len(),
        "entries": out.entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_diff_redacts_secrets_and_detects_rule_prepend() {
        let before = json!({
            "log-level": "debug",
            "proxies": [
                {"name": "HK 01", "server": "secret.node.example", "password": "pw1"}
            ],
            "rules": [
                "MATCH,PROXY"
            ]
        });
        let after = json!({
            "log-level": "info",
            "proxies": [
                {"name": "香港 01", "server": "secret.node.example", "password": "pw2"}
            ],
            "rules": [
                "DOMAIN-SUFFIX,office.example,DIRECT",
                "MATCH,PROXY"
            ]
        });
        let diff = summary(&before, &after);
        assert_eq!(diff["added"], 1);
        assert!(diff["entries"].as_array().unwrap().iter().any(|e| {
            e["category"] == "rule"
                && e["change"] == "added"
                && e["after"] == "DOMAIN-SUFFIX,office.example,DIRECT"
        }));
        assert!(diff["entries"].as_array().unwrap().iter().any(|e| {
            e["category"] == "node" && e["before"] == "HK 01" && e["after"] == "香港 01"
        }));
        let serialized = diff.to_string();
        assert!(!serialized.contains("pw1"));
        assert!(!serialized.contains("pw2"));
        assert!(!serialized.contains("secret.node.example"));
    }
}
