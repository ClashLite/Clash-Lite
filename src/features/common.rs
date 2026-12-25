//! Shared contracts for the seven feature modules. Only the lead edits this file.
//! In-memory messages are not logs: callers must never serialize request payloads into logs.
//! The platform-free contracts and helpers live in the `clashlite-common` crate;
//! this module thinly re-exports them (keeping the original visibility) and keeps
//! only the process-local last-reply state.
pub use clashlite_common::{
    Diagnostic, FeatureCommand, FeaturePhase, FeatureReply, InflateError, RequestEnvelope, Severity,
};
pub(crate) use clashlite_common::{
    crc32, from_json_value, hex_decode, hex_encode, inflate_raw, sha256_hex,
};

static LAST_REPLY: std::sync::Mutex<Option<FeatureReply>> = std::sync::Mutex::new(None);

pub(crate) fn remember_reply(reply: FeatureReply) {
    *LAST_REPLY.lock().unwrap_or_else(|e| e.into_inner()) = Some(reply);
}

/// Stable read-only snapshot entry for a view that needs the last command error.
pub fn last_reply() -> Option<FeatureReply> {
    LAST_REPLY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
