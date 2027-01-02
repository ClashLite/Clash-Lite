//! Shared typed helpers for feature module commands and JSON snapshot access.
//!
//! Both desktop frontends (`ui` and `ui_cpui`) talk to `clashlite::features`
//! through `FeatureCommand` + `RequestEnvelope` and read JSON snapshots.
//! Centralizing request construction and typed field extraction here removes
//! duplicated ad-hoc `serde_json::Value` boilerplate across both UIs.

use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::service::Message;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};

static FEATURE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Generates a monotonically increasing request identifier scoped to a feature
/// module and frontend tag (e.g. `"network-nsh-..."` or `"enhance-cpui-..."`).
pub fn next_request_id(module: &str, frontend: &str) -> String {
    let seq = FEATURE_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{module}-{frontend}-{ts}-{seq}")
}

/// Builds and dispatches a `Message::Feature` command through the shared
/// session bus, returning the generated `request_id`.
pub fn send_command(
    module: &str,
    frontend: &str,
    action: &str,
    profile_id: Option<String>,
    revision: u64,
    payload: Value,
) -> String {
    let request_id = next_request_id(module, frontend);
    let cmd = FeatureCommand::new(
        module,
        action,
        RequestEnvelope::new(request_id.clone(), profile_id, revision),
        payload,
    );
    clashlite::session::send(Message::Feature(cmd));
    request_id
}

/// Typed read-only view over a feature JSON snapshot object.
#[derive(Clone, Copy)]
pub struct SnapshotView<'a>(pub &'a Value);

impl<'a> SnapshotView<'a> {
    #[inline]
    pub fn str(self, key: &str) -> &'a str {
        self.0.get(key).and_then(Value::as_str).unwrap_or("")
    }

    #[inline]
    pub fn string(self, key: &str) -> String {
        self.str(key).to_owned()
    }

    #[inline]
    pub fn bool(self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    #[inline]
    pub fn u64(self, key: &str) -> u64 {
        self.0.get(key).and_then(Value::as_u64).unwrap_or(0)
    }

    #[inline]
    pub fn array(self, key: &str) -> &'a [Value] {
        self.0
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    #[inline]
    pub fn revision(self) -> u64 {
        self.u64("revision").max(self.u64("global_revision"))
    }

    /// Walks a dot-separated path (supporting numeric array indices) and
    /// returns `&Value::Null` when any segment is missing.
    pub fn path(self, path: &str) -> &'a Value {
        let mut cur = self.0;
        for part in path.split('.') {
            let next = match part.parse::<usize>() {
                Ok(i) => cur.get(i),
                Err(_) => cur.get(part),
            };
            cur = next.unwrap_or(&Value::Null);
        }
        cur
    }
}

/// Splits multiline text into trimmed, non-empty `String` lines.
pub fn parse_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Splits multiline text into trimmed, non-empty JSON string values.
pub fn parse_lines_values(text: &str) -> Vec<Value> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| Value::String(l.to_owned()))
        .collect()
}

/// Formats a JSON string or array of scalars as newline-separated text.
pub fn join_lines(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| x.to_string())
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_else(|| v.as_str().unwrap_or("").to_owned())
}

/// Renders a JSON scalar as plain text (`null` becomes empty string).
pub fn scalar_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
