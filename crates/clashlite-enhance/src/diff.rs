//! Structural diff summaries for preview. Only paths and change kinds are
//! returned, never config values or node addresses.
use serde_json::{Value, json};

use super::model::pointer;

const MAX_ENTRIES: usize = 200;

#[derive(Default)]
struct Summary {
    entries: Vec<Value>,
    added: usize,
    removed: usize,
    changed: usize,
}

impl Summary {
    fn push(&mut self, path: &[Value], change: &'static str) {
        if self.entries.len() < MAX_ENTRIES {
            self.entries
                .push(json!({ "path": pointer(path), "change": change }));
        }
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
                    (Some(_), None) => {
                        out.removed += 1;
                        out.push(path, "removed");
                    }
                    (None, Some(_)) => {
                        out.added += 1;
                        out.push(path, "added");
                    }
                    (None, None) => {}
                }
                path.pop();
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            let common = left.len().min(right.len());
            for index in 0..common {
                path.push(Value::Number(index.into()));
                walk(&left[index], &right[index], path, out);
                path.pop();
            }
            for index in common..right.len() {
                path.push(Value::Number(index.into()));
                out.added += 1;
                out.push(path, "added");
                path.pop();
            }
            for index in common..left.len() {
                path.push(Value::Number(index.into()));
                out.removed += 1;
                out.push(path, "removed");
                path.pop();
            }
        }
        (left, right) if same_kind(left, right) => {
            out.changed += 1;
            out.push(path, "changed");
        }
        _ => {
            out.changed += 1;
            out.push(path, "type_changed");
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
        "truncated": out.added + out.removed + out.changed > out.entries.len(),
        "entries": out.entries,
    })
}
