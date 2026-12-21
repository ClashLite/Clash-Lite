//! Shared normalization and bounded helpers for the migration module.
#[cfg(any(test, feature = "experimental-workbenches"))]
use crate::features::common::{Diagnostic, Severity};
#[cfg(any(test, feature = "experimental-workbenches"))]
use crate::features::migration::locale::diag;
#[cfg(any(test, feature = "experimental-workbenches"))]
use serde::Deserialize;
use serde::Serialize;
#[cfg(any(test, feature = "experimental-workbenches"))]
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;

pub(crate) const MAX_BUNDLE_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_SOURCE_FILE: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_SOURCE_FILES: usize = 512;
pub(crate) const MAX_SOURCE_TOTAL: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_SOURCE_DEPTH: usize = 4;
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_ARCHIVE_ENTRIES: usize = 512;
pub(crate) const MAX_ARCHIVE_TOTAL: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_ARCHIVE_ENTRY: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_ARCHIVE_RATIO: u64 = 100;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) const MAX_TARGET_BYTES: u64 = 64 * 1024 * 1024;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) const MAX_CONFIG_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_TARGET_PROFILES: usize = 200;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) const MAX_ITEMS: usize = 1200;
pub(crate) const MAX_NAME_CHARS: usize = 64;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) const MAX_RESTORE_POINTS: usize = 12;
pub(crate) const MIN_INTERVAL: u32 = 1;
pub(crate) const MAX_INTERVAL: u32 = 10080;
pub(crate) const MAX_WEBDAV_KEEP: u32 = 50;
pub(crate) const BUNDLE_FORMAT: &str = "clash-lite-backup";
pub(crate) const BUNDLE_VERSION: u32 = 1;

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) use crate::features::common::{hex_decode, hex_encode, sha256_hex};

/// Deterministic JSON for digests and semantic comparisons.
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_unstable();
            let mut out = String::from("{");
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                out.push_str(&canonical(&map[*k]));
            }
            out.push('}');
            out
        }
        Value::Array(items) => {
            let mut out = String::from("[");
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&canonical(v));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn parse_config(config: &str) -> Option<Value> {
    let yaml: serde_yaml::Value = serde_yaml::from_str(config).ok()?;
    serde_json::to_value(yaml).ok()
}

/// Non-secret description of a Clash snapshot config, used for the preview cards.
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn config_summary(config: &str) -> Value {
    let Some(value) = parse_config(config) else {
        return json!({"valid": false});
    };
    let Some(obj) = value.as_object() else {
        return json!({"valid": false});
    };
    let count = |key: &str| {
        obj.get(key)
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0)
    };
    let mut tunes = Vec::new();
    if !obj.get("dns").map(Value::is_null).unwrap_or(true) {
        tunes.push("dns");
    }
    if !obj.get("tun").map(Value::is_null).unwrap_or(true) {
        tunes.push("tun");
    }
    if obj.contains_key("mixed-port") || obj.contains_key("port") || obj.contains_key("socks-port")
    {
        tunes.push("ports");
    }
    if obj.contains_key("profile") {
        tunes.push("profile");
    }
    json!({
        "valid": true,
        "proxies": count("proxies"),
        "groups": count("proxy-groups"),
        "rules": count("rules"),
        "providers": count("proxy-providers"),
        "rule_providers": count("rule-providers"),
        "network_keys": tunes,
    })
}

/// Mask a subscription URL into a host-level summary. The URL never reaches a snapshot or log.
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn link_summary(link: &str) -> Value {
    match url::Url::parse(link) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => json!({
            "available": true,
            "scheme": u.scheme(),
            "host": u.host_str().unwrap_or(""),
            "port": u.port(),
            "has_query": u.query().is_some(),
            "has_fragment": u.fragment().is_some(),
        }),
        _ => json!({"available": false}),
    }
}

pub(crate) fn sanitize_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(trimmed.chars().take(MAX_NAME_CHARS).collect())
}

/// Clamp a source update interval (minutes) into the range the app accepts.
/// Returns the normalized value and whether conversion changed it.
pub(crate) fn normalize_interval(raw: Option<f64>) -> (Option<u32>, bool) {
    let Some(v) = raw else {
        return (None, false);
    };
    if !v.is_finite() || v <= 0.0 {
        return (None, true);
    }
    let rounded = v.round();
    let clamped = rounded.clamp(MIN_INTERVAL as f64, MAX_INTERVAL as f64) as u32;
    (
        Some(clamped),
        (rounded - v).abs() > f64::EPSILON || clamped as f64 != rounded,
    )
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("no parent"))?;
    std::fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub(crate) fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    atomic_write(path, &bytes)
}

#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("os random");
    hex_encode(&buf)
}

#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn short_id(prefix: &str) -> String {
    format!("{prefix}-{}-{}", now_secs(), &random_hex(4)[..8])
}

#[cfg(any(test, feature = "experimental-workbenches"))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ErrorView {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub needs_user: bool,
    pub at: u64,
}

#[cfg(any(test, feature = "experimental-workbenches"))]
impl ErrorView {
    pub(crate) fn from_diag(d: &Diagnostic) -> Self {
        Self {
            code: d.code.clone(),
            message: d.message.clone(),
            retryable: d.retryable,
            needs_user: d.needs_user,
            at: now_secs(),
        }
    }
}

#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn error_from(code: &str, path: &str, sev: Severity) -> Diagnostic {
    diag(code, path, sev)
}

#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn mark_retry(mut d: Diagnostic, retryable: bool, needs_user: bool) -> Diagnostic {
    d.retryable = retryable;
    d.needs_user = needs_user;
    d
}

#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) fn diagnostic(
    code: &str,
    path: &str,
    severity: Severity,
    retryable: bool,
    needs_user: bool,
) -> Diagnostic {
    mark_retry(diag(code, path, severity), retryable, needs_user)
}

/// Recursively ensure no path component escapes or addresses another volume.
pub(crate) fn safe_relative_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 240 {
        return false;
    }
    if name.contains('\\') || name.contains(':') || name.chars().any(|c| c.is_control()) {
        return false;
    }
    if name.starts_with('/') {
        return false;
    }
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
    }
    true
}

pub(crate) fn safe_name_depth(name: &str) -> usize {
    name.split('/').count()
}
