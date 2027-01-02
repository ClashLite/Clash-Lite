//! Versioned IPC protocol for the privileged TUN helper service.
//!
//! Kept independent from the desktop app version so routine app updates do not
//! force users to re-authorize or reinstall the privileged helper unless this
//! wire protocol changes.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Independent wire protocol version for the privileged TUN helper.
pub const HELPER_PROTO_VERSION: u32 = 1;

/// Maximum single NDJSON frame size accepted by the helper server or client.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

/// Loopback TCP endpoint descriptor written by the helper service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperEndpoint {
    pub port: u16,
    pub token: String,
    pub protocol: u32,
}

/// First-line authentication handshake sent by the client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperAuth {
    pub token: String,
    pub protocol: u32,
}

/// Minimal launch specification for starting the core in TUN mode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunLaunchSpec {
    pub core_exe: PathBuf,
    pub work_dir: PathBuf,
    pub config_path: PathBuf,
    pub epoch: u64,
}

/// Minimal privileged operations exposed by the helper service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HelperRequest {
    Ping,
    Status,
    StartTun(TunLaunchSpec),
    StopTun { epoch: u64 },
    RestoreNetwork,
}

/// Runtime status snapshot returned by the helper.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperStatus {
    pub protocol: u32,
    pub helper_version: String,
    pub tun_active: bool,
    pub active_epoch: Option<u64>,
}

/// Response returned for each authenticated helper request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HelperResponse {
    Pong {
        protocol: u32,
        helper_version: String,
        tun_active: bool,
    },
    Ok,
    Status(HelperStatus),
    Err {
        code: String,
        message: String,
    },
}

impl HelperResponse {
    pub fn err(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Err {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn protocol_mismatch(expected: u32, actual: u32) -> Self {
        Self::err(
            "protocol_mismatch",
            format!("helper protocol mismatch: expected v{expected}, got v{actual}"),
        )
    }
}

/// Constant-time comparison for authentication tokens.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Serializes a single NDJSON line and enforces [`MAX_FRAME_BYTES`].
pub fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, &'static str> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| "encode_failed")?;
    bytes.push(b'\n');
    if bytes.len() > MAX_FRAME_BYTES {
        return Err("frame_too_large");
    }
    Ok(bytes)
}

/// Deserializes a single NDJSON line while enforcing [`MAX_FRAME_BYTES`].
pub fn decode_frame<T: for<'de> Deserialize<'de>>(line: &[u8]) -> Result<T, &'static str> {
    if line.len() > MAX_FRAME_BYTES {
        return Err("frame_too_large");
    }
    serde_json::from_slice(line).map_err(|_| "decode_failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_requests_and_responses() {
        let req = HelperRequest::StartTun(TunLaunchSpec {
            core_exe: PathBuf::from("concord.exe"),
            work_dir: PathBuf::from("work"),
            config_path: PathBuf::from("config.yaml"),
            epoch: 7,
        });
        let frame = encode_frame(&req).unwrap();
        let back: HelperRequest = decode_frame(&frame).unwrap();
        assert_eq!(back, req);

        let resp = HelperResponse::Status(HelperStatus {
            protocol: HELPER_PROTO_VERSION,
            helper_version: "0.7.0".into(),
            tun_active: true,
            active_epoch: Some(7),
        });
        let frame = encode_frame(&resp).unwrap();
        let back: HelperResponse = decode_frame(&frame).unwrap();
        assert_eq!(back, resp);
    }

    #[test]
    fn rejects_oversized_frames() {
        let huge = vec![b'a'; MAX_FRAME_BYTES + 1];
        assert_eq!(decode_frame::<HelperRequest>(&huge), Err("frame_too_large"));
        let req = HelperRequest::StartTun(TunLaunchSpec {
            core_exe: PathBuf::from("a".repeat(MAX_FRAME_BYTES)),
            work_dir: PathBuf::from("w"),
            config_path: PathBuf::from("c"),
            epoch: 1,
        });
        assert_eq!(encode_frame(&req), Err("frame_too_large"));
    }

    #[test]
    fn constant_time_token_comparison() {
        assert!(constant_time_eq(b"secret-token-123", b"secret-token-123"));
        assert!(!constant_time_eq(b"secret-token-123", b"secret-token-124"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }
}
