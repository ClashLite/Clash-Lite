//! Small self-contained gzip decoder for subscription responses.
//!
//! The runtime links curl for transport, but curl is not a decompression
//! library.  Routing gzip through curl's `compressed` option would make
//! partial or oversized responses indistinguishable from ordinary transfer
//! errors, so we decode RFC 1952 locally with a hard output cap.

use crate::features::common::{InflateError, crc32, inflate_raw};
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GzipError {
    Truncated,
    Corrupt,
    TooLarge,
    Unsupported,
}

impl GzipError {
    pub(super) fn code(self) -> &'static str {
        match self {
            GzipError::Truncated => "content.truncated",
            GzipError::Corrupt => "content.corrupt_gzip",
            GzipError::TooLarge => "content.too_large",
            GzipError::Unsupported => "content.unsupported_encoding",
        }
    }
}

impl From<InflateError> for GzipError {
    fn from(value: InflateError) -> Self {
        match value {
            InflateError::Truncated => GzipError::Truncated,
            InflateError::Corrupt => GzipError::Corrupt,
            InflateError::TooLarge => GzipError::TooLarge,
        }
    }
}

/// Decode one complete RFC 1952 member.  The input must carry the full gzip
/// bytes including its CRC and size trailer; transport-level truncation is
/// therefore reported instead of silently accepting a prefix.
pub(super) fn decode_gzip(input: &[u8], max_out: usize) -> Result<Vec<u8>, GzipError> {
    if input.len() < 18 {
        return Err(GzipError::Truncated);
    }
    if input[0] != 0x1f || input[1] != 0x8b || input[2] != 8 {
        return Err(GzipError::Unsupported);
    }
    let flg = input[3];
    if flg & 0xe0 != 0 {
        return Err(GzipError::Unsupported);
    }
    let mut p = 10usize;
    if flg & 0x04 != 0 {
        if p + 2 > input.len() {
            return Err(GzipError::Truncated);
        }
        let xlen = u16::from_le_bytes([input[p], input[p + 1]]) as usize;
        p += 2;
        if p + xlen > input.len() {
            return Err(GzipError::Truncated);
        }
        p += xlen;
    }
    for flag in [0x08u8, 0x10u8] {
        if flg & flag != 0 {
            while p < input.len() && input[p] != 0 {
                p += 1;
            }
            if p >= input.len() {
                return Err(GzipError::Truncated);
            }
            p += 1;
        }
    }
    if flg & 0x02 != 0 {
        if p + 2 > input.len() {
            return Err(GzipError::Truncated);
        }
        p += 2;
    }
    let trailer = input.len() - 8;
    if p > trailer {
        return Err(GzipError::Truncated);
    }
    let out = inflate_raw(&input[p..trailer], max_out)?;
    let want_crc = u32::from_le_bytes([
        input[trailer],
        input[trailer + 1],
        input[trailer + 2],
        input[trailer + 3],
    ]);
    let want_size = u32::from_le_bytes([
        input[trailer + 4],
        input[trailer + 5],
        input[trailer + 6],
        input[trailer + 7],
    ]);
    if crc32(&out) != want_crc || out.len() as u32 != want_size {
        return Err(GzipError::Corrupt);
    }
    Ok(out)
}

impl From<GzipError> for io::Error {
    fn from(value: GzipError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, value.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..clean.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).unwrap())
            .collect()
    }

    const FIXTURE: &str = "1f8b080000000000000acbcd4f49b552282acd49e5e52a28caafc84c2db6e2e55250d055c84bcc4db55278d1d5f4bc69e7931d0d2041058592ca82542b85e26208af38b5a82cb5c84ac1d0c85ccf40cf40cf10225c905f5462a560616c6101e127671664809425a616eb1a1a59e8a627e7421526161797e717a5582914a72617a596e89625e694a6f272819c037386af6388b3878e8b6790ab73082f17003ddcd004af000000";

    #[test]
    fn decodes_real_dynamic_huffman_fixture() {
        let out = decode_gzip(&hex(FIXTURE), 1 << 20).unwrap();
        let text = String::from_utf8(out).unwrap().replace("\r\n", "\n");
        assert!(text.starts_with("mode: rule\nproxies:\n"));
        assert!(text.contains("节点一"));
        assert!(text.contains("secret-value"));
        assert!(text.trim_end().ends_with("  - MATCH,DIRECT"));
    }

    fn crc32_t(data: &[u8]) -> u32 {
        super::crc32(data)
    }

    fn stored_gzip(parts: &[&[u8]]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
        for (i, part) in parts.iter().enumerate() {
            assert!(part.len() <= 65535);
            out.push(u8::from(i + 1 == parts.len()));
            let len = part.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(part);
        }
        let all: Vec<u8> = parts.concat();
        out.extend_from_slice(&crc32_t(&all).to_le_bytes());
        out.extend_from_slice(&(all.len() as u32).to_le_bytes());
        out
    }

    #[test]
    fn stored_blocks_and_concatenated_blocks() {
        let gz = stored_gzip(&[b"hello ", b"world\n"]);
        assert_eq!(decode_gzip(&gz, 100).unwrap(), b"hello world\n");
    }

    #[test]
    fn detects_truncation_corruption_and_cap() {
        let gz = stored_gzip(&[b"abcdef"]);
        assert_eq!(
            decode_gzip(&gz[..gz.len() - 4], 100).unwrap_err(),
            GzipError::Truncated
        );
        let mut bad = gz.clone();
        bad[11] ^= 0xff;
        assert_eq!(decode_gzip(&bad, 100).unwrap_err(), GzipError::Corrupt);
        assert_eq!(decode_gzip(&gz, 5).unwrap_err(), GzipError::TooLarge);
        assert_eq!(decode_gzip(&gz[..4], 5).unwrap_err(), GzipError::Truncated);
        assert_eq!(
            decode_gzip(&[0u8; 20], 5).unwrap_err(),
            GzipError::Unsupported
        );
    }
}
