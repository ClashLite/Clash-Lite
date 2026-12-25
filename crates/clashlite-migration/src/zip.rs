//! Minimal bounded ZIP container reader (stored + raw deflate via `clashlite-common`)
//! for migration archives. Implements only what a config export archive needs and
//! rejects everything else.
use crate::model::{
    MAX_ARCHIVE_ENTRIES, MAX_ARCHIVE_ENTRY, MAX_ARCHIVE_RATIO, MAX_ARCHIVE_TOTAL, MAX_SOURCE_DEPTH,
    safe_name_depth, safe_relative_name,
};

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

fn u16le(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}
fn u32le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(at)?,
        *b.get(at + 1)?,
        *b.get(at + 2)?,
        *b.get(at + 3)?,
    ]))
}

pub fn read_zip(bytes: &[u8]) -> Result<Vec<ZipEntry>, ZipError> {
    if bytes.len() < 22 {
        return Err(ZipError::Corrupt);
    }
    let search_start = bytes.len().saturating_sub(22 + 65535);
    let mut eocd = None;
    let mut i = bytes.len() - 22;
    loop {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
        if i == search_start {
            break;
        }
        i -= 1;
    }
    let eocd = eocd.ok_or(ZipError::Corrupt)?;
    let entries_count = u16le(bytes, eocd + 10).ok_or(ZipError::Corrupt)? as usize;
    let cd_size = u32le(bytes, eocd + 12).ok_or(ZipError::Corrupt)? as usize;
    let cd_offset = u32le(bytes, eocd + 16).ok_or(ZipError::Corrupt)? as usize;
    if entries_count == 0xffff || cd_size == 0xffff_ffff || cd_offset == 0xffff_ffff {
        return Err(ZipError::Unsupported);
    }
    if entries_count > MAX_ARCHIVE_ENTRIES {
        return Err(ZipError::TooMany);
    }
    let cd_end = cd_offset.checked_add(cd_size).ok_or(ZipError::Corrupt)?;
    if cd_end > bytes.len() {
        return Err(ZipError::Corrupt);
    }

    struct Central {
        name: String,
        method: u16,
        flags: u16,
        crc: u32,
        comp: u64,
        uncomp: u64,
        offset: usize,
    }
    let mut centrals: Vec<Central> = Vec::new();
    let mut pos = cd_offset;
    let mut total_uncomp: u64 = 0;
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..entries_count {
        if pos + 46 > cd_end || bytes[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err(ZipError::Corrupt);
        }
        let flags = u16le(bytes, pos + 8).ok_or(ZipError::Corrupt)?;
        let method = u16le(bytes, pos + 10).ok_or(ZipError::Corrupt)?;
        let crc = u32le(bytes, pos + 16).ok_or(ZipError::Corrupt)?;
        let comp = u32le(bytes, pos + 20).ok_or(ZipError::Corrupt)? as u64;
        let uncomp = u32le(bytes, pos + 24).ok_or(ZipError::Corrupt)? as u64;
        let name_len = u16le(bytes, pos + 28).ok_or(ZipError::Corrupt)? as usize;
        let extra_len = u16le(bytes, pos + 30).ok_or(ZipError::Corrupt)? as usize;
        let comment_len = u16le(bytes, pos + 32).ok_or(ZipError::Corrupt)? as usize;
        let offset = u32le(bytes, pos + 42).ok_or(ZipError::Corrupt)? as usize;
        let name_start = pos + 46;
        let name_end = name_start.checked_add(name_len).ok_or(ZipError::Corrupt)?;
        if name_end > cd_end {
            return Err(ZipError::Corrupt);
        }
        let name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| ZipError::Corrupt)?
            .to_string();
        pos = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or(ZipError::Corrupt)?;
        if pos > cd_end {
            return Err(ZipError::Corrupt);
        }
        if comp == 0xffff_ffff || uncomp == 0xffff_ffff {
            return Err(ZipError::Unsupported);
        }
        if flags & 0x1 != 0 {
            return Err(ZipError::Encrypted);
        }
        if name.ends_with('/') {
            continue;
        } // directory entry
        if !safe_relative_name(&name) {
            return Err(ZipError::Traversal);
        }
        if safe_name_depth(&name) > MAX_SOURCE_DEPTH {
            return Err(ZipError::Depth);
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(ZipError::Duplicate);
        }
        if uncomp > MAX_ARCHIVE_ENTRY {
            return Err(ZipError::EntryTooLarge);
        }
        total_uncomp = total_uncomp.checked_add(uncomp).ok_or(ZipError::TooLarge)?;
        if total_uncomp > MAX_ARCHIVE_TOTAL {
            return Err(ZipError::TooLarge);
        }
        if uncomp > 1024 {
            if comp == 0 {
                return Err(ZipError::Ratio);
            }
            if uncomp / comp.max(1) > MAX_ARCHIVE_RATIO {
                return Err(ZipError::Ratio);
            }
        }
        if method != 0 && method != 8 {
            return Err(ZipError::UnsupportedMethod);
        }
        centrals.push(Central {
            name,
            method,
            flags,
            crc,
            comp,
            uncomp,
            offset,
        });
    }

    let mut out = Vec::with_capacity(centrals.len());
    for c in centrals {
        if c.offset + 30 > bytes.len() || bytes[c.offset..c.offset + 4] != [0x50, 0x4b, 0x03, 0x04]
        {
            return Err(ZipError::Corrupt);
        }
        let l_flags = u16le(bytes, c.offset + 6).ok_or(ZipError::Corrupt)?;
        if l_flags & 0x1 != 0 {
            return Err(ZipError::Encrypted);
        }
        let l_method = u16le(bytes, c.offset + 8).ok_or(ZipError::Corrupt)?;
        if l_method != c.method {
            return Err(ZipError::Corrupt);
        }
        let name_len = u16le(bytes, c.offset + 26).ok_or(ZipError::Corrupt)? as usize;
        let extra_len = u16le(bytes, c.offset + 28).ok_or(ZipError::Corrupt)? as usize;
        let data_start = c
            .offset
            .checked_add(30)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .ok_or(ZipError::Corrupt)?;
        let data_end = data_start
            .checked_add(c.comp as usize)
            .ok_or(ZipError::Corrupt)?;
        if data_end > bytes.len() {
            return Err(ZipError::Corrupt);
        }
        let raw = &bytes[data_start..data_end];
        let data = if c.method == 0 {
            if raw.len() as u64 != c.uncomp {
                return Err(ZipError::Corrupt);
            }
            raw.to_vec()
        } else {
            inflate(raw, c.uncomp as usize)?
        };
        if data.len() as u64 != c.uncomp {
            return Err(ZipError::Corrupt);
        }
        if crc32(&data) != c.crc {
            return Err(ZipError::Corrupt);
        }
        let _ = c.flags;
        out.push(ZipEntry { name: c.name, data });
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
        // Local file header
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes()); // version
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&local_method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        let cd_offset = out.len() as u32;
        // Central directory header
        out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        out.extend_from_slice(&20u16.to_le_bytes()); // ver made
        out.extend_from_slice(&20u16.to_le_bytes()); // ver needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&central_method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(&0u16.to_le_bytes()); // comment
        out.extend_from_slice(&0u16.to_le_bytes()); // disk
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        out.extend_from_slice(&0u32.to_le_bytes()); // external attr
        out.extend_from_slice(&0u32.to_le_bytes()); // local offset
        out.extend_from_slice(name_bytes);
        let cd_size = out.len() as u32 - cd_offset;
        // EOCD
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
