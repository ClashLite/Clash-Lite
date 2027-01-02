//! Shared redacted read-only projection layer.
//!
//! Feeds the local read-only MCP server, CLI inspection subcommands, and future
//! read-only web dashboard from a single redaction boundary so secrets
//! (subscription URLs, proxy server hosts/credentials, controller secrets,
//! WebDAV passwords) are never leaked.

use crate::service::failover::FailoverEvent;
use serde::{Deserialize, Serialize};

/// Secret-free summary of the live proxy service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactedStatus {
    pub running: bool,
    pub phase: String,
    pub version: String,
    pub http_port: Option<u16>,
    pub system_proxy: bool,
    pub tun: bool,
    pub active_profile_name: Option<String>,
    pub has_error: bool,
    pub has_network_error: bool,
}

/// Secret-free summary of one proxy group (no server addresses or credentials).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactedGroup {
    pub name: String,
    pub kind: String,
    pub now: String,
    pub node_count: usize,
    pub cached_delay_ms: Option<u16>,
}

/// Secret-free diagnostic check line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactedDiagnoseCheck {
    pub name: String,
    pub level: String,
    pub detail: String,
}

/// Redacted log entry safe for external local tooling.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactedLogEntry {
    pub time: u64,
    pub level: String,
    pub message: String,
}

/// Read-only provider implemented by the service layer (or mocked in tests).
pub trait ReadonlyProvider: Send + Sync + 'static {
    fn status(&self) -> RedactedStatus;
    fn diagnose(&self) -> Vec<RedactedDiagnoseCheck>;
    fn groups(&self) -> Vec<RedactedGroup>;
    fn redacted_config(&self) -> Result<String, String>;
    fn recent_logs(&self, limit: usize) -> Vec<RedactedLogEntry>;
    fn failover_history(&self) -> Vec<FailoverEvent>;
}

/// Scrubs URLs and common credential key/value pairs from free-form log lines.
pub fn redact_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (idx, token) in raw.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let lower = token.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("vmess://")
            || lower.starts_with("vless://")
            || lower.starts_with("trojan://")
            || lower.starts_with("ss://")
            || lower.starts_with("ssr://")
            || lower.starts_with("hysteria2://")
            || lower.starts_with("hy2://")
        {
            out.push_str("[REDACTED_URL]");
        } else if let Some((k, _)) = token.split_once('=')
            && is_secret_key(&k.to_ascii_lowercase())
        {
            out.push_str(k);
            out.push_str("=[REDACTED]");
        } else if let Some((k, _)) = token.split_once(':')
            && is_secret_key(&k.to_ascii_lowercase())
        {
            out.push_str(k);
            out.push_str(":[REDACTED]");
        } else {
            out.push_str(token);
        }
    }
    out
}

fn is_secret_key(key: &str) -> bool {
    let clean = key.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
    matches!(
        clean,
        "token"
            | "password"
            | "passwd"
            | "secret"
            | "uuid"
            | "auth"
            | "authorization"
            | "bearer"
            | "key"
            | "api_key"
            | "apikey"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_line_strips_urls_and_secret_parameters() {
        let raw = "fetch https://sub.example.com/api/v1?token=abc123 failed password=mysecret uuid:550e8400-e29b-41d4-a716-446655440000";
        let clean = redact_line(raw);
        assert!(!clean.contains("sub.example.com"));
        assert!(!clean.contains("abc123"));
        assert!(!clean.contains("mysecret"));
        assert!(!clean.contains("550e8400"));
        assert!(clean.contains("[REDACTED_URL]"));
        assert!(clean.contains("password=[REDACTED]"));
        assert!(clean.contains("uuid:[REDACTED]"));
    }

    #[test]
    fn redact_line_preserves_benign_diagnostic_tokens() {
        let raw = "core started on port 7890 mode=rule";
        assert_eq!(redact_line(raw), raw);
    }
}
