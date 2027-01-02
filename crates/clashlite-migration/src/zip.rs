//! Bounded ZIP container reader backed by the `zip` crate (`deflate-flate2`)
//! for migration archives. Enforces strict entry count, size, ratio, path
//! traversal, depth, and encryption limits.
use crate::model::{
    MAX_ARCHIVE_ENTRIES, MAX_ARCHIVE_ENTRY, MAX_ARCHIVE_RATIO, MAX_ARCHIVE_TOTAL, MAX_SOURCE_DEPTH,
    safe_name_depth, safe_relative_name,
};
use std::collections::BTreeSet;
use std::io::{Cursor, Read};
use zip::CompressionMethod;
use zip::result::ZipError as RawZipError;

#[derive(Debug, Clone)]
pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipError {
    Corrupt,
    Encrypted,
    Unsupported,
    Traversal,
    Depth,
    Duplicate,
    TooMany,
    TooLarge,
    EntryTooLarge,
    Ratio,
    UnsupportedMethod,
}

impl ZipError {
    pub fn code(self) -> &'static str {
        match self {
            ZipError::Corrupt => "archive_corrupt",
            ZipError::Encrypted => "archive_encrypted",
            ZipError::Unsupported => "archive_unsupported",
            ZipError::Traversal => "archive_traversal",
            ZipError::Depth => "archive_depth",
            ZipError::Duplicate => "archive_duplicate",
            ZipError::TooMany => "archive_too_many",
            ZipError::TooLarge => "archive_too_large",
            ZipError::EntryTooLarge => "archive_entry_too_large",
            ZipError::Ratio => "archive_ratio",
            ZipError::UnsupportedMethod => "archive_unsupported",
        }
    }
}

fn map_raw_error(err: RawZipError) -> ZipError {
    match err {
        RawZipError::UnsupportedArchive(msg) => {
            if msg.contains("Password") || msg.contains("encrypt") || msg.contains("Encrypt") {
                ZipError::Encrypted
            } else if msg.contains("Compression") || msg.contains("compression") {
                ZipError::UnsupportedMethod
            } else {
                ZipError::Unsupported
            }
        }
        _ => ZipError::Corrupt,
    }
}

fn eocd_entry_count(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 22 {
        return None;
    }
    let start = bytes.len().saturating_sub(22 + 65535);
    let mut i = bytes.len() - 22;
    loop {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let count = u16::from_le_bytes([bytes[i + 10], bytes[i + 11]]) as usize;
            return (count != 0xffff).then_some(count);
        }
        if i == start {
            return None;
        }
        i -= 1;
    }
}

pub fn read_zip(bytes: &[u8]) -> Result<Vec<ZipEntry>, ZipError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(map_raw_error)?;
    if let Some(declared) = eocd_entry_count(bytes) {
        if declared > MAX_ARCHIVE_ENTRIES {
            return Err(ZipError::TooMany);
        }
        // `zip` deduplicates exact duplicate entry names inside its map; reject them explicitly.
        if declared > archive.len() {
            return Err(ZipError::Duplicate);
        }
    }
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(ZipError::TooMany);
    }

    let mut seen = BTreeSet::new();
    let mut total_uncomp: u64 = 0;
    let mut out = Vec::with_capacity(archive.len());

    for i in 0..archive.len() {
        let entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(err) => return Err(map_raw_error(err)),
        };
        if entry.encrypted() {
            return Err(ZipError::Encrypted);
        }
        let name = entry.name().map_err(map_raw_error)?.into_owned();
        if entry.is_dir() || name.ends_with('/') {
            continue;
        }
        if !safe_relative_name(&name) {
            return Err(ZipError::Traversal);
        }
        if safe_name_depth(&name) > MAX_SOURCE_DEPTH {
            return Err(ZipError::Depth);
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(ZipError::Duplicate);
        }
        let expected_method: u16 = match entry.compression() {
            CompressionMethod::Stored => 0,
            CompressionMethod::Deflated => 8,
            _ => return Err(ZipError::UnsupportedMethod),
        };
        let lfh = entry.header_start() as usize;
        let local_method = bytes
            .get(lfh + 8..lfh + 10)
            .map(|b| u16::from_le_bytes([b[0], b[1]]));
        if local_method != Some(expected_method) {
            return Err(ZipError::Corrupt);
        }

        let declared_uncomp = entry.size();
        let comp = entry.compressed_size();
        if declared_uncomp > MAX_ARCHIVE_ENTRY {
            return Err(ZipError::EntryTooLarge);
        }
        total_uncomp = total_uncomp
            .checked_add(declared_uncomp)
            .ok_or(ZipError::TooLarge)?;
        if total_uncomp > MAX_ARCHIVE_TOTAL {
            return Err(ZipError::TooLarge);
        }
        if declared_uncomp > 1024 {
            if comp == 0 {
                return Err(ZipError::Ratio);
            }
            if declared_uncomp / comp.max(1) > MAX_ARCHIVE_RATIO {
                return Err(ZipError::Ratio);
            }
        }

        let mut data = Vec::with_capacity(declared_uncomp.min(64 * 1024) as usize);
        let mut limited = entry.take(MAX_ARCHIVE_ENTRY + 1);
        limited
            .read_to_end(&mut data)
            .map_err(|_| ZipError::Corrupt)?;
        if data.len() as u64 > MAX_ARCHIVE_ENTRY {
            return Err(ZipError::EntryTooLarge);
        }
        if data.len() as u64 != declared_uncomp {
            return Err(ZipError::Corrupt);
        }
        out.push(ZipEntry { name, data });
    }
    Ok(out)
}

pub use clashlite_common::crc32;

/// Inflate one raw deflate stream bounded to `limit` output bytes.
pub fn inflate(input: &[u8], limit: usize) -> Result<Vec<u8>, ZipError> {
    clashlite_common::inflate_raw(input, limit).map_err(|_| ZipError::Corrupt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_stored_zip(
        name: &str,
        data: &[u8],
        local_method: u16,
        central_method: u16,
    ) -> Vec<u8> {
        let crc = crc32(data);
        let name_bytes = name.as_bytes();
        let mut out = Vec::new();
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&local_method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&central_method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(name_bytes);
        let cd_size = out.len() as u32 - cd_offset;
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn rejects_mismatched_local_and_central_compression_method() {
        let valid = minimal_stored_zip("config.yaml", b"proxies: []", 0, 0);
        assert_eq!(read_zip(&valid).unwrap()[0].data, b"proxies: []");
        let tampered = minimal_stored_zip("config.yaml", b"proxies: []", 8, 0);
        assert_eq!(read_zip(&tampered).unwrap_err(), ZipError::Corrupt);
    }
}
