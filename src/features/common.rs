//! Shared contracts for the seven feature modules. Only the lead edits this file.
//! In-memory messages are not logs: callers must never serialize request payloads into logs.
use serde::{Deserialize, Serialize};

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

static LAST_REPLY: std::sync::Mutex<Option<FeatureReply>> = std::sync::Mutex::new(None);

pub(crate) fn remember_reply(reply: FeatureReply) {
    *LAST_REPLY.lock().unwrap_or_else(|e| e.into_inner()) = Some(reply);
}

/// Stable read-only snapshot entry for a view that needs the last command error.
pub(crate) fn last_reply() -> Option<FeatureReply> {
    LAST_REPLY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Deserializes a JSON `Value` through `serde_json::from_slice` so feature types
/// only monomorphize one `serde_json` Deserializer (`SliceRead`) across the binary.
pub(crate) fn from_json_value<T: serde::de::DeserializeOwned>(
    value: &serde_json::Value,
) -> serde_json::Result<T> {
    let bytes = serde_json::to_vec(value)?;
    serde_json::from_slice(&bytes)
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn hex_decode(text: &str) -> Option<Vec<u8>> {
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

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex_encode(&Sha256::digest(bytes))
}

pub(crate) fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InflateError {
    Truncated,
    Corrupt,
    TooLarge,
}

/// Shared bounded RFC 1951 raw DEFLATE decoder backed by `flate2`.
pub(crate) fn inflate_raw(input: &[u8], max: usize) -> Result<Vec<u8>, InflateError> {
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
