//! Canonical tree diff. Mapping key order is irrelevant (keys are visited in
//! sorted order); sequence order is significant and reported explicitly.

use super::redact::{REDACTED, is_sensitive_path, redact_value};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DiffEntry {
    pub path: String,
    pub kind: String,
    pub stage: String,
    pub phase: String,
    pub reason: String,
    pub action: String,
    pub before: Value,
    pub after: Value,
    pub redacted: bool,
}

#[derive(Clone, Copy)]
struct DiffMeta<'a> {
    stage: &'a str,
    phase: &'a str,
    reason: &'a str,
    action: &'a str,
}

impl DiffEntry {
    fn new(
        path: &str,
        kind: &str,
        meta: &DiffMeta<'_>,
        before: Value,
        after: Value,
        redacted: bool,
    ) -> Self {
        Self {
            path: path.to_string(),
            kind: kind.to_string(),
            stage: meta.stage.to_string(),
            phase: meta.phase.to_string(),
            reason: meta.reason.to_string(),
            action: meta.action.to_string(),
            before,
            after,
            redacted,
        }
    }
}

/// Diff two semantic trees. The caller describes which stage/phase produced
/// the change; individual entries keep the default reason/action.
pub fn diff_trees(
    stage: &str,
    phase: &str,
    reason: &str,
    action: &str,
    before: &Value,
    after: &Value,
) -> Vec<DiffEntry> {
    let meta = DiffMeta {
        stage,
        phase,
        reason,
        action,
    };
    let mut out = Vec::new();
    walk("", &meta, before, after, &mut out);
    out
}

fn key_path(path: &str, key: &str) -> String {
    let simple = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !key.chars().next().is_some_and(|c| c.is_ascii_digit());
    if simple {
        if path.is_empty() {
            key.to_string()
        } else {
            format!("{path}.{key}")
        }
    } else if path.is_empty() {
        format!("[{key}]")
    } else {
        format!(
            "{path}[\"{}\"]",
            key.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

fn index_path(path: &str, i: usize) -> String {
    format!("{path}[{i}]")
}

fn canonical(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

fn redacted_placeholder(v: &Value) -> Value {
    match v {
        Value::Null => Value::Null,
        _ => Value::String(REDACTED.to_string()),
    }
}

fn walk(path: &str, meta: &DiffMeta<'_>, before: &Value, after: &Value, out: &mut Vec<DiffEntry>) {
    if before == after {
        return;
    }
    if is_sensitive_path(path) {
        out.push(DiffEntry::new(
            path,
            "changed",
            meta,
            redacted_placeholder(before),
            redacted_placeholder(after),
            true,
        ));
        return;
    }
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => {
            let keys: BTreeSet<&String> = b.keys().chain(a.keys()).collect();
            for k in keys {
                let cp = key_path(path, k);
                match (b.get(k), a.get(k)) {
                    (Some(bv), Some(av)) => walk(&cp, meta, bv, av, out),
                    (Some(bv), None) => {
                        let redacted = is_sensitive_path(&cp);
                        let remove = DiffMeta {
                            action: "remove",
                            ..*meta
                        };
                        out.push(DiffEntry::new(
                            &cp,
                            "removed",
                            &remove,
                            redact_value(&cp, bv),
                            Value::Null,
                            redacted,
                        ));
                    }
                    (None, Some(av)) => {
                        let redacted = is_sensitive_path(&cp);
                        let add = DiffMeta {
                            action: "add",
                            ..*meta
                        };
                        out.push(DiffEntry::new(
                            &cp,
                            "added",
                            &add,
                            Value::Null,
                            redact_value(&cp, av),
                            redacted,
                        ));
                    }
                    (None, None) => {}
                }
            }
        }
        (Value::Array(b), Value::Array(a)) => {
            if b.len() == a.len() {
                let mut bs: Vec<String> = b.iter().map(canonical).collect();
                let mut as_: Vec<String> = a.iter().map(canonical).collect();
                bs.sort_unstable();
                as_.sort_unstable();
                if bs == as_ {
                    let reorder = DiffMeta {
                        reason: "order_changed",
                        action: "reorder",
                        ..*meta
                    };
                    out.push(DiffEntry::new(
                        path,
                        "reordered",
                        &reorder,
                        redact_value(path, before),
                        redact_value(path, after),
                        is_sensitive_path(path),
                    ));
                    return;
                }
            }
            let max = b.len().max(a.len());
            for i in 0..max {
                let cp = index_path(path, i);
                match (b.get(i), a.get(i)) {
                    (Some(bv), Some(av)) => walk(&cp, meta, bv, av, out),
                    (Some(bv), None) => {
                        let redacted = is_sensitive_path(&cp);
                        let remove = DiffMeta {
                            action: "remove",
                            ..*meta
                        };
                        out.push(DiffEntry::new(
                            &cp,
                            "removed",
                            &remove,
                            redact_value(&cp, bv),
                            Value::Null,
                            redacted,
                        ));
                    }
                    (None, Some(av)) => {
                        let redacted = is_sensitive_path(&cp);
                        let add = DiffMeta {
                            action: "add",
                            ..*meta
                        };
                        out.push(DiffEntry::new(
                            &cp,
                            "added",
                            &add,
                            Value::Null,
                            redact_value(&cp, av),
                            redacted,
                        ));
                    }
                    (None, None) => {}
                }
            }
        }
        _ => {
            let redacted = is_sensitive_path(path);
            let (bv, av) = if redacted {
                (redacted_placeholder(before), redacted_placeholder(after))
            } else {
                (redact_value(path, before), redact_value(path, after))
            };
            let kind_action = if before.is_null() && !after.is_null() {
                "add"
            } else if after.is_null() && !before.is_null() {
                "remove"
            } else {
                meta.action
            };
            out.push(DiffEntry::new(
                path,
                "changed",
                &DiffMeta {
                    action: kind_action,
                    ..*meta
                },
                bv,
                av,
                redacted,
            ));
        }
    }
}

/// Group counts used by the compact UI summary.
pub fn summarize(diffs: &[DiffEntry]) -> Value {
    let mut by_kind: Map<String, Value> = Map::new();
    let mut by_stage: Map<String, Value> = Map::new();
    let mut by_action: Map<String, Value> = Map::new();
    let bump = |m: &mut Map<String, Value>, k: &str| {
        let n = m.get(k).and_then(Value::as_u64).unwrap_or(0) + 1;
        m.insert(k.to_string(), Value::from(n));
    };
    for d in diffs {
        bump(&mut by_kind, &d.kind);
        bump(&mut by_stage, &d.stage);
        bump(&mut by_action, &d.action);
    }
    serde_json::json!({
        "total": diffs.len(),
        "redacted": diffs.iter().filter(|d| d.redacted).count(),
        "by_kind": by_kind,
        "by_stage": by_stage,
        "by_action": by_action,
    })
}
