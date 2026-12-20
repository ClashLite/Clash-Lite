//! Redaction and scrubbing helpers. Nothing in compat may expose secrets,
//! credentials, node addresses, authentication headers or provider paths.

use serde_json::Value;

pub const REDACTED: &str = "<redacted>";

const SENSITIVE_TOKENS: &[&str] = &[
    "secret",
    "password",
    "passwd",
    "pass",
    "uuid",
    "token",
    "key",
    "auth",
    "authorization",
    "cookie",
    "url",
    "urls",
    "server",
    "host",
    "hosts",
    "listen",
    "bind",
    "address",
    "path",
    "dns",
    "nameserver",
    "sni",
    "header",
    "headers",
    "username",
    "user",
    "short-id",
    "obfs",
    "reason",
    "payload",
    "interface",
    "interface-name",
    "tls",
    "certificate",
    "private-key",
];

/// Tokenize a diagnostic path and decide whether its values must be masked.
pub fn is_sensitive_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    for raw in lower.split(['.', '[', ']', '"', '\'', '-', '_', ' ']) {
        if raw.is_empty() {
            continue;
        }
        if SENSITIVE_TOKENS.contains(&raw) {
            return true;
        }
    }
    false
}

/// Strip userinfo and query/fragment from URL-looking strings.
pub fn sanitize_url(s: &str) -> String {
    if !s.contains("://") {
        return s.to_string();
    }
    if let Ok(mut u) = url::Url::parse(s) {
        let _ = u.set_username("");
        let _ = u.set_password(None);
        u.set_query(None);
        u.set_fragment(None);
        return u.to_string();
    }
    let mut out = s.to_string();
    if let Some(q) = out.find('?') {
        out.truncate(q);
    }
    if let Some(f) = out.find('#') {
        out.truncate(f);
    }
    out
}

/// Return a copy of a value suitable for diagnostics: sensitive subtrees are
/// replaced by a single placeholder so their shape is not disclosed either.
pub fn redact_value(path: &str, value: &Value) -> Value {
    if is_sensitive_path(path) {
        return match value {
            Value::Null => Value::Null,
            _ => Value::String(REDACTED.to_string()),
        };
    }
    match value {
        Value::Array(a) => {
            let mut out = Vec::with_capacity(a.len());
            for (i, item) in a.iter().enumerate() {
                out.push(redact_leaf(&format!("{path}[{i}]"), item));
            }
            Value::Array(out)
        }
        Value::Object(m) => {
            let mut out = serde_json::Map::new();
            for (k, v) in m {
                let cp = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                out.insert(k.clone(), redact_leaf(&cp, v));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn redact_leaf(path: &str, value: &Value) -> Value {
    if is_sensitive_path(path) {
        return match value {
            Value::Null => Value::Null,
            _ => Value::String(REDACTED.to_string()),
        };
    }
    match value {
        Value::String(s) => Value::String(sanitize_url(s)),
        Value::Array(a) => {
            let mut out = Vec::with_capacity(a.len());
            for (i, item) in a.iter().enumerate() {
                out.push(redact_leaf(&format!("{path}[{i}]"), item));
            }
            Value::Array(out)
        }
        Value::Object(m) => {
            let mut out = serde_json::Map::new();
            for (k, v) in m {
                let cp = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                out.insert(k.clone(), redact_leaf(&cp, v));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Collects known sensitive scalar values from profile trees and state so that
/// they can be scrubbed from any serialized output, even outside their path.
#[derive(Clone, Debug, Default)]
pub struct Scrubber {
    secrets: Vec<String>,
}

impl Scrubber {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_secret(&mut self, s: &str) {
        let s = s.trim();
        if s.len() < 4 {
            return;
        }
        if matches!(
            s.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "system" | "always" | "silent"
        ) {
            return;
        }
        if !self.secrets.iter().any(|x| x == s) {
            self.secrets.push(s.to_string());
            self.secrets
                .sort_unstable_by_key(|x| std::cmp::Reverse(x.len()));
        }
    }

    pub fn collect_from(&mut self, value: &Value) {
        self.walk("", value);
    }

    fn walk(&mut self, path: &str, value: &Value) {
        match value {
            Value::String(s) => {
                if is_sensitive_path(path) && s.contains("://") {
                    self.add_secret(&sanitize_url(s));
                }
                if is_sensitive_path(path) {
                    self.add_secret(s);
                }
            }
            Value::Array(a) => {
                for (i, item) in a.iter().enumerate() {
                    let cp = format!("{path}[{i}]");
                    self.walk(&cp, item);
                }
            }
            Value::Object(m) => {
                for (k, v) in m {
                    let cp = if path.is_empty() {
                        k.clone()
                    } else {
                        format!("{path}.{k}")
                    };
                    self.walk(&cp, v);
                }
            }
            _ => {}
        }
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    pub fn scrub_text(&self, text: &str) -> String {
        let mut out = text.to_string();
        for s in &self.secrets {
            if out.contains(s.as_str()) {
                out = out.replace(s.as_str(), REDACTED);
            }
        }
        out
    }

    pub fn scrub_value(&self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.scrub_text(s)),
            Value::Array(a) => Value::Array(a.iter().map(|v| self.scrub_value(v)).collect()),
            Value::Object(m) => {
                let mut out = serde_json::Map::new();
                for (k, v) in m {
                    out.insert(self.scrub_text(k), self.scrub_value(v));
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    }
}

/// Remove any accidentally carried private values from text destined for disk.
pub fn last_resort_scrub(text: &str, secret: Option<&str>) -> String {
    let mut out = text.to_string();
    if let Some(s) = secret
        && !s.is_empty()
    {
        out = out.replace(s, REDACTED);
    }
    out
}
