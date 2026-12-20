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
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InflateError {
    Truncated,
    Corrupt,
    TooLarge,
}

/// Shared bounded RFC 1951 raw DEFLATE decoder used by both `profiles::gzip` and `migration::zip`.
pub(crate) fn inflate_raw(input: &[u8], max: usize) -> Result<Vec<u8>, InflateError> {
    struct Bits<'a> {
        data: &'a [u8],
        bit: usize,
    }
    impl<'a> Bits<'a> {
        fn bit(&mut self) -> Result<u32, InflateError> {
            let idx = self.bit >> 3;
            if idx >= self.data.len() {
                return Err(InflateError::Truncated);
            }
            let b = (self.data[idx] >> (self.bit & 7)) & 1;
            self.bit += 1;
            Ok(b as u32)
        }
        fn bits(&mut self, n: u8) -> Result<u32, InflateError> {
            let mut v = 0u32;
            for i in 0..n {
                v |= self.bit()? << i;
            }
            Ok(v)
        }
        fn align(&mut self) {
            self.bit = (self.bit + 7) & !7;
        }
        fn take_byte(&mut self) -> Result<u8, InflateError> {
            self.align();
            let p = self.bit >> 3;
            if p >= self.data.len() {
                return Err(InflateError::Truncated);
            }
            self.bit += 8;
            Ok(self.data[p])
        }
        fn take_u16(&mut self) -> Result<u16, InflateError> {
            let a = self.take_byte()? as u16;
            let b = self.take_byte()? as u16;
            Ok(a | (b << 8))
        }
    }
    struct Huff {
        count: [u16; 16],
        symbols: Vec<u16>,
    }
    impl Huff {
        fn from_lengths(lengths: &[u8]) -> Result<Self, InflateError> {
            let mut count = [0u16; 16];
            for &l in lengths {
                if l as usize >= 16 {
                    return Err(InflateError::Corrupt);
                }
                count[l as usize] += 1;
            }
            let mut left: i32 = 1;
            for &count_len in &count[1..=15] {
                left = (left << 1) - i32::from(count_len);
                if left < 0 {
                    return Err(InflateError::Corrupt);
                }
            }
            let mut offsets = [0u16; 16];
            let mut sum = 0u16;
            for len in 1..=15 {
                offsets[len] = sum;
                sum += count[len];
            }
            let mut symbols = vec![0u16; sum as usize];
            for (sym, &l) in lengths.iter().enumerate() {
                if l != 0 {
                    let slot = offsets[l as usize] as usize;
                    symbols[slot] = sym as u16;
                    offsets[l as usize] += 1;
                }
            }
            Ok(Self { count, symbols })
        }
        fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, InflateError> {
            let mut code: i64 = 0;
            let mut first: i64 = 0;
            let mut index = 0usize;
            for len in 1..=15 {
                code |= bits.bit()? as i64;
                let count = self.count[len] as i64;
                if code - count < first {
                    let at = index + (code - first) as usize;
                    return self.symbols.get(at).copied().ok_or(InflateError::Corrupt);
                }
                index += count as usize;
                first = (first + count) << 1;
                code <<= 1;
            }
            Err(InflateError::Corrupt)
        }
    }
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    let mut bits = Bits {
        data: input,
        bit: 0,
    };
    let mut out = Vec::new();
    loop {
        let last = bits.bit()?;
        let kind = bits.bits(2)?;
        match kind {
            0 => {
                let len = bits.take_u16()? as usize;
                let nlen = bits.take_u16()?;
                if (len as u16) != !nlen {
                    return Err(InflateError::Corrupt);
                }
                if out.len().saturating_add(len) > max {
                    return Err(InflateError::TooLarge);
                }
                for _ in 0..len {
                    out.push(bits.take_byte()?);
                }
            }
            1 | 2 => {
                let (lit, dist) = if kind == 1 {
                    let mut lengths = [8u8; 288];
                    lengths[144..256].fill(9);
                    lengths[256..280].fill(7);
                    (
                        Huff::from_lengths(&lengths)?,
                        Huff::from_lengths(&[5u8; 32])?,
                    )
                } else {
                    let hlit = bits.bits(5)? as usize + 257;
                    let hdist = bits.bits(5)? as usize + 1;
                    let hclen = bits.bits(4)? as usize + 4;
                    if hlit > 286 || hdist > 30 {
                        return Err(InflateError::Corrupt);
                    }
                    let mut clens = [0u8; 19];
                    for &slot in &ORDER[..hclen] {
                        clens[slot] = bits.bits(3)? as u8;
                    }
                    let code_len = Huff::from_lengths(&clens)?;
                    let total = hlit + hdist;
                    let mut lens = vec![0u8; total];
                    let mut i = 0usize;
                    while i < total {
                        let sym = code_len.decode(&mut bits)?;
                        match sym {
                            0..=15 => {
                                lens[i] = sym as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err(InflateError::Corrupt);
                                }
                                let rep = 3 + bits.bits(2)? as usize;
                                if i + rep > total {
                                    return Err(InflateError::Corrupt);
                                }
                                let prev = lens[i - 1];
                                lens[i..i + rep].fill(prev);
                                i += rep;
                            }
                            17 => {
                                let rep = 3 + bits.bits(3)? as usize;
                                if i + rep > total {
                                    return Err(InflateError::Corrupt);
                                }
                                i += rep;
                            }
                            18 => {
                                let rep = 11 + bits.bits(7)? as usize;
                                if i + rep > total {
                                    return Err(InflateError::Corrupt);
                                }
                                i += rep;
                            }
                            _ => return Err(InflateError::Corrupt),
                        }
                    }
                    if lens[256] == 0 {
                        return Err(InflateError::Corrupt);
                    }
                    (
                        Huff::from_lengths(&lens[..hlit])?,
                        Huff::from_lengths(&lens[hlit..])?,
                    )
                };
                loop {
                    let sym = lit.decode(&mut bits)? as usize;
                    if sym < 256 {
                        if out.len() >= max {
                            return Err(InflateError::TooLarge);
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let lidx = sym.checked_sub(257).ok_or(InflateError::Corrupt)?;
                        if lidx >= LEN_BASE.len() {
                            return Err(InflateError::Corrupt);
                        }
                        let length = LEN_BASE[lidx] as usize + bits.bits(LEN_EXTRA[lidx])? as usize;
                        let dsym = dist.decode(&mut bits)? as usize;
                        if dsym >= DIST_BASE.len() {
                            return Err(InflateError::Corrupt);
                        }
                        let distance =
                            DIST_BASE[dsym] as usize + bits.bits(DIST_EXTRA[dsym])? as usize;
                        if distance == 0 || distance > out.len() {
                            return Err(InflateError::Corrupt);
                        }
                        if out.len().saturating_add(length) > max {
                            return Err(InflateError::TooLarge);
                        }
                        for _ in 0..length {
                            let b = out[out.len() - distance];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err(InflateError::Corrupt),
        }
        if last == 1 {
            break;
        }
    }
    Ok(out)
}
