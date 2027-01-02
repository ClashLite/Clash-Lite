//! Shared feature contracts and low-level encoding/hashing/compression primitives
//! reused across workspace crates.
//! In-memory messages are not logs: callers must never serialize request payloads into logs.
use serde::{Deserialize, Serialize};

pub mod helper_proto;

/// A user-visible pipeline stage. A stage is data, not a substitute for persisted progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeaturePhase {
    Waiting,
    Fetch,
    Parse,
    Enhance,
    Validate,
    Confirm,
    Apply,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
    Blocking,
}

/// A diagnostic location is a semantic field path, never invented line numbers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub path: String,
    pub severity: Severity,
    pub message: String,
    pub retryable: bool,
    pub needs_user: bool,
    pub redacted: bool,
}

impl Diagnostic {
    pub fn new(
        code: impl Into<String>,
        path: impl Into<String>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            path: path.into(),
            severity,
            message: message.into(),
            retryable: false,
            needs_user: false,
            redacted: true,
        }
    }
}

/// Identity and staleness data shared by every intent. IDs are stable storage IDs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RequestEnvelope {
    pub request_id: String,
    pub profile_id: Option<String>,
    pub base_revision: u64,
    pub phase: FeaturePhase,
    pub cancelled: bool,
}

impl RequestEnvelope {
    pub fn new(
        request_id: impl Into<String>,
        profile_id: Option<String>,
        base_revision: u64,
    ) -> Self {
        Self {
            request_id: request_id.into(),
            profile_id,
            base_revision,
            phase: FeaturePhase::Waiting,
            cancelled: false,
        }
    }
}

/// The only service message envelope. `payload` is module-owned JSON validated at the boundary.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FeatureCommand {
    pub module: String,
    pub action: String,
    pub envelope: RequestEnvelope,
    pub payload: serde_json::Value,
}

impl FeatureCommand {
    pub fn new(
        module: &str,
        action: &str,
        envelope: RequestEnvelope,
        payload: serde_json::Value,
    ) -> Self {
        Self {
            module: module.into(),
            action: action.into(),
            envelope,
            payload,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FeatureReply {
    pub module: String,
    pub envelope: RequestEnvelope,
    pub ok: bool,
    pub digest: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
    pub data: serde_json::Value,
}

impl FeatureReply {
    pub fn ok(envelope: RequestEnvelope, module: &str, data: serde_json::Value) -> Self {
        Self {
            module: module.into(),
            envelope,
            ok: true,
            digest: None,
            diagnostics: Vec::new(),
            data,
        }
    }
    pub fn error(envelope: RequestEnvelope, module: &str, code: &str, message: &str) -> Self {
        Self {
            module: module.into(),
            envelope,
            ok: false,
            digest: None,
            diagnostics: vec![Diagnostic::new(code, "", Severity::Error, message)],
            data: serde_json::Value::Null,
        }
    }
}

/// Feature editors stage changes. The service alone publishes them to the live catalog.
#[derive(Clone)]
pub struct Draft {
    pub key: String,
    pub name: String,
    pub yaml: String,
    pub digest: String,
}

/// Deserializes a JSON `Value` through `serde_json::from_slice` so feature types
/// only monomorphize one `serde_json` Deserializer (`SliceRead`) across the binary.
pub fn from_json_value<T: serde::de::DeserializeOwned>(
    value: &serde_json::Value,
) -> serde_json::Result<T> {
    let bytes = serde_json::to_vec(value)?;
    serde_json::from_slice(&bytes)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
    }
    Some(out)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex_encode(&Sha256::digest(bytes))
}

/// Case-insensitive substring check where `needle_lower` is already lowercased.
/// Zero-allocation fast path for ASCII strings; exact Unicode fallback otherwise.
#[inline]
pub fn contains_lowered(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        let first = n[0];
        let rest = &n[1..];
        let end = h.len() - n.len();
        let mut i = 0;
        while i <= end {
            if h[i].to_ascii_lowercase() == first {
                let mut matched = true;
                let mut j = 0;
                while j < rest.len() {
                    if h[i + 1 + j].to_ascii_lowercase() != rest[j] {
                        matched = false;
                        break;
                    }
                    j += 1;
                }
                if matched {
                    return true;
                }
            }
            i += 1;
        }
        return false;
    }
    haystack.to_lowercase().contains(needle_lower)
}

pub fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateError {
    Truncated,
    Corrupt,
    TooLarge,
}

/// Shared bounded RFC 1951 raw DEFLATE decoder backed by `flate2`.
pub fn inflate_raw(input: &[u8], max: usize) -> Result<Vec<u8>, InflateError> {
    use std::io::Read;
    let mut dec = flate2::read::DeflateDecoder::new(input);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match dec.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len().saturating_add(n) > max {
                    return Err(InflateError::TooLarge);
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Err(InflateError::Truncated);
            }
            Err(_) => return Err(InflateError::Corrupt),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn diagnostic_new_defaults_and_roundtrip() {
        let d = Diagnostic::new(
            "nodes.invalid",
            "nodes[0].server",
            Severity::Warning,
            "bad host",
        );
        assert_eq!(d.code, "nodes.invalid");
        assert_eq!(d.path, "nodes[0].server");
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.message, "bad host");
        assert!(!d.retryable);
        assert!(!d.needs_user);
        assert!(d.redacted);
        let json = serde_json::to_value(&d).unwrap();
        assert_eq!(json["severity"], "warning");
        let back: Diagnostic = serde_json::from_value(json).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn severity_and_phase_snake_case_names() {
        assert_eq!(serde_json::to_value(Severity::Info).unwrap(), "info");
        assert_eq!(
            serde_json::to_value(Severity::Blocking).unwrap(),
            "blocking"
        );
        assert_eq!(
            serde_json::to_value(FeaturePhase::Waiting).unwrap(),
            "waiting"
        );
        assert_eq!(
            serde_json::to_value(FeaturePhase::Cancelled).unwrap(),
            "cancelled"
        );
        assert_eq!(
            serde_json::from_value::<FeaturePhase>(serde_json::json!("fetch")).unwrap(),
            FeaturePhase::Fetch
        );
        assert_eq!(
            serde_json::from_value::<Severity>(serde_json::json!("error")).unwrap(),
            Severity::Error
        );
    }

    #[test]
    fn request_envelope_new_defaults_and_roundtrip() {
        let env = RequestEnvelope::new("req-1", Some("profile-a".into()), 7);
        assert_eq!(env.request_id, "req-1");
        assert_eq!(env.profile_id.as_deref(), Some("profile-a"));
        assert_eq!(env.base_revision, 7);
        assert_eq!(env.phase, FeaturePhase::Waiting);
        assert!(!env.cancelled);
        let back: RequestEnvelope =
            serde_json::from_value(serde_json::to_value(&env).unwrap()).unwrap();
        assert_eq!(back, env);
        let no_profile = RequestEnvelope::new("req-2", None, 0);
        assert_eq!(no_profile.profile_id, None);
    }

    #[test]
    fn feature_command_new_and_roundtrip() {
        let cmd = FeatureCommand::new(
            "nodes",
            "validate",
            RequestEnvelope::new("r1", None, 3),
            serde_json::json!({"yaml": "a: 1"}),
        );
        assert_eq!(cmd.module, "nodes");
        assert_eq!(cmd.action, "validate");
        let back: FeatureCommand =
            serde_json::from_value(serde_json::to_value(&cmd).unwrap()).unwrap();
        assert_eq!(back.module, cmd.module);
        assert_eq!(back.envelope, cmd.envelope);
        assert_eq!(back.payload, cmd.payload);
    }

    #[test]
    fn feature_reply_ok_defaults() {
        let reply = FeatureReply::ok(
            RequestEnvelope::new("r1", None, 1),
            "nodes",
            serde_json::json!({"count": 2}),
        );
        assert!(reply.ok);
        assert_eq!(reply.module, "nodes");
        assert_eq!(reply.digest, None);
        assert!(reply.diagnostics.is_empty());
        assert_eq!(reply.data["count"], 2);
    }

    #[test]
    fn feature_reply_error_has_single_diagnostic() {
        let reply = FeatureReply::error(
            RequestEnvelope::new("r1", None, 1),
            "nodes",
            "nodes.invalid",
            "boom",
        );
        assert!(!reply.ok);
        assert_eq!(reply.data, serde_json::Value::Null);
        assert_eq!(reply.diagnostics.len(), 1);
        let d = &reply.diagnostics[0];
        assert_eq!(d.code, "nodes.invalid");
        assert_eq!(d.path, "");
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.message, "boom");
        let back: FeatureReply =
            serde_json::from_value(serde_json::to_value(&reply).unwrap()).unwrap();
        assert_eq!(back.diagnostics, reply.diagnostics);
        assert!(!back.ok);
    }

    #[test]
    fn draft_fields_and_clone() {
        let draft = Draft {
            key: "k".into(),
            name: "n".into(),
            yaml: "a: 1".into(),
            digest: "d".into(),
        };
        let cloned = draft.clone();
        assert_eq!(cloned.key, draft.key);
        assert_eq!(cloned.name, draft.name);
        assert_eq!(cloned.yaml, draft.yaml);
        assert_eq!(cloned.digest, draft.digest);
    }

    #[test]
    fn from_json_value_decodes_and_rejects_mismatch() {
        #[derive(Debug, PartialEq, Deserialize)]
        struct Cfg {
            port: u16,
            name: String,
        }
        let cfg: Cfg = from_json_value(&serde_json::json!({"port": 7890, "name": "x"})).unwrap();
        assert_eq!(
            cfg,
            Cfg {
                port: 7890,
                name: "x".into()
            }
        );
        let bad = from_json_value::<Cfg>(&serde_json::json!({"port": "nope", "name": "x"}));
        assert!(bad.is_err());
        let missing = from_json_value::<Cfg>(&serde_json::json!({"name": "x"}));
        assert!(missing.is_err());
    }

    #[test]
    fn hex_encode_empty_and_known_bytes() {
        assert_eq!(hex_encode(&[]), "");
        assert_eq!(hex_encode(&[0x00, 0xff, 0x1a, 0x2b]), "00ff1a2b");
        assert_eq!(hex_encode(b"hi"), "6869");
    }

    #[test]
    fn hex_decode_roundtrip_and_uppercase() {
        assert_eq!(hex_decode("").unwrap(), Vec::<u8>::new());
        assert_eq!(
            hex_decode("00ff1a2b").unwrap(),
            vec![0x00, 0xff, 0x1a, 0x2b]
        );
        assert_eq!(
            hex_decode("00FF1A2B").unwrap(),
            vec![0x00, 0xff, 0x1a, 0x2b]
        );
        assert_eq!(
            hex_decode(&hex_encode(b"round trip")).unwrap(),
            b"round trip"
        );
    }

    #[test]
    fn hex_decode_rejects_odd_non_hex_and_non_ascii() {
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode("zz"), None);
        assert_eq!(hex_decode("0g"), None);
        assert_eq!(hex_decode("éé"), None);
    }

    #[test]
    fn inflate_raw_roundtrip() {
        let data: Vec<u8> = (0u32..10_000).map(|i| (i % 251) as u8).collect();
        let packed = deflate(&data);
        assert_eq!(inflate_raw(&packed, data.len()).unwrap(), data);
    }

    #[test]
    fn inflate_raw_exact_limit_ok_and_over_limit_rejected() {
        let data = b"hello hello hello";
        let packed = deflate(data);
        assert_eq!(inflate_raw(&packed, data.len()).unwrap(), data);
        assert_eq!(
            inflate_raw(&packed, data.len() - 1),
            Err(InflateError::TooLarge)
        );
        assert_eq!(inflate_raw(&packed, 0), Err(InflateError::TooLarge));
    }

    #[test]
    fn inflate_raw_truncated_input() {
        assert_eq!(inflate_raw(&[], 1024), Err(InflateError::Truncated));
        let data = b"some payload that will be cut in half some payload";
        let mut packed = deflate(data);
        packed.truncate(packed.len() / 2);
        assert_eq!(inflate_raw(&packed, 1 << 20), Err(InflateError::Truncated));
    }

    #[test]
    fn inflate_raw_corrupt_input() {
        // 0xFF starts a final block with the reserved BTYPE=3: invalid DEFLATE.
        assert_eq!(
            inflate_raw(&[0xff, 0xff, 0xff, 0xff], 1024),
            Err(InflateError::Corrupt)
        );
    }

    #[test]
    fn contains_lowered_matches_ascii_unicode_and_edges() {
        assert!(contains_lowered("Example.COM", ""));
        assert!(contains_lowered("Example.COM", "example"));
        assert!(contains_lowered("Example.COM", ".com"));
        assert!(!contains_lowered("Example.COM", "example.org"));
        assert!(!contains_lowered("abc", "abcd"));
        assert!(contains_lowered("香港节点 HK-01", "hk-01"));
        assert!(contains_lowered("香港节点 HK-01", "节点"));
        assert!(contains_lowered("İstanbul", "i"));
        assert!(!contains_lowered("", "a"));
    }

    #[test]
    fn inflate_raw_empty_payload() {
        let packed = deflate(b"");
        assert_eq!(inflate_raw(&packed, 0).unwrap(), Vec::<u8>::new());
        assert_eq!(inflate_raw(&packed, 16).unwrap(), Vec::<u8>::new());
    }
}
