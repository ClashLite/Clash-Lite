//! Shared presentation helpers for the network editor.

use serde_json::{Value, json};

/// Send only leaves this render actually changed. The backend applies the
/// patch to its latest draft, so fast keystrokes from an older snapshot cannot
/// overwrite fields edited in another section.
pub fn diff_leaves(base: &Value, next: &Value, path: &mut Vec<String>, out: &mut Vec<Value>) {
    if let (Some(a), Some(b)) = (base.as_object(), next.as_object()) {
        for (key, old) in a {
            if let Some(new) = b.get(key) {
                path.push(key.clone());
                diff_leaves(old, new, path, out);
                path.pop();
            }
        }
        for (key, new) in b {
            if !a.contains_key(key) {
                path.push(key.clone());
                out.push(json!({"path": path, "value": new, "base": Value::Null}));
                path.pop();
            }
        }
    } else if base != next {
        // The backend compares this value with its latest draft, so a patch
        // rendered from an older snapshot cannot silently replace newer data.
        out.push(json!({"path": path, "value": next, "base": base}));
    }
}
