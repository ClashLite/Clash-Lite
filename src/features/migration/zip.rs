//! Minimal bounded ZIP reader (stored + raw deflate) for migration archives.
//! No external crate is available in this project for ZIP/deflate, so this file
//! implements only what a config export archive needs and rejects everything else.
use crate::features::migration::model::{
    MAX_ARCHIVE_ENTRIES, MAX_ARCHIVE_ENTRY, MAX_ARCHIVE_RATIO, MAX_ARCHIVE_TOTAL, MAX_SOURCE_DEPTH,
    safe_name_depth, safe_relative_name,
};

#[derive(Debug, Clone)]
pub(crate) struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZipError {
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
    pub(crate) fn code(self) -> &'static str {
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

pub(crate) fn read_zip(bytes: &[u8]) -> Result<Vec<ZipEntry>, ZipError> {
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
        pos = name_end + extra_len + comment_len;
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
        let _l_method = u16le(bytes, c.offset + 8).ok_or(ZipError::Corrupt)?;
        let name_len = u16le(bytes, c.offset + 26).ok_or(ZipError::Corrupt)? as usize;
        let extra_len = u16le(bytes, c.offset + 28).ok_or(ZipError::Corrupt)? as usize;
        let data_start = c.offset + 30 + name_len + extra_len;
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

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }
    fn fill(&mut self) {
        while self.bits <= 56 && self.pos < self.data.len() {
            self.buf |= (self.data[self.pos] as u64) << self.bits;
            self.pos += 1;
            self.bits += 8;
        }
    }
    fn take(&mut self, n: u32) -> Result<u32, ZipError> {
        if n == 0 {
            return Ok(0);
        }
        self.fill();
        if self.bits < n {
            return Err(ZipError::Corrupt);
        }
        let v = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.bits -= n;
        Ok(v)
    }
    fn align(&mut self) {
        let drop = self.bits % 8;
        self.buf >>= drop;
        self.bits -= drop;
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn build(lengths: &[u8]) -> Result<Self, ZipError> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 15 {
                return Err(ZipError::Corrupt);
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut left: i32 = 1;
        for (_, &count) in counts.iter().enumerate().skip(1) {
            left <<= 1;
            left -= count as i32;
            if left < 0 {
                return Err(ZipError::Corrupt);
            }
        }
        let mut offs = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offs[bits] = total;
            total += counts[bits];
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                symbols[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(Huffman { counts, symbols })
    }
    fn decode(&self, br: &mut Bits) -> Result<u16, ZipError> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=15 {
            code |= br.take(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                let idx = (index + (code - first)) as usize;
                return self.symbols.get(idx).copied().ok_or(ZipError::Corrupt);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(ZipError::Corrupt)
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CLEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Inflate one raw deflate stream bounded to `limit` output bytes.
pub(crate) fn inflate(input: &[u8], limit: usize) -> Result<Vec<u8>, ZipError> {
    let mut br = Bits::new(input);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = br.take(1)?;
        let kind = br.take(2)?;
        match kind {
            0 => {
                br.align();
                let len = br.take(16)? as usize;
                let nlen = br.take(16)? as usize;
                if len != (!nlen & 0xffff) {
                    return Err(ZipError::Corrupt);
                }
                for _ in 0..len {
                    if out.len() >= limit {
                        return Err(ZipError::Corrupt);
                    }
                    out.push(br.take(8)? as u8);
                }
            }
            1 | 2 => {
                let (lit, dist): (Huffman, Option<Huffman>) = if kind == 1 {
                    let mut lengths = vec![0u8; 288];
                    for (i, item) in lengths.iter_mut().enumerate() {
                        *item = match i {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        };
                    }
                    let lit = Huffman::build(&lengths)?;
                    let dist = Huffman::build(&[5u8; 32])?;
                    (lit, Some(dist))
                } else {
                    let hlit = br.take(5)? as usize + 257;
                    let hdist = br.take(5)? as usize + 1;
                    let hclen = br.take(4)? as usize + 4;
                    if hlit > 286 || hdist > 30 {
                        return Err(ZipError::Corrupt);
                    }
                    let mut cl = [0u8; 19];
                    for k in 0..hclen {
                        cl[CLEN_ORDER[k]] = br.take(3)? as u8;
                    }
                    let clh = Huffman::build(&cl)?;
                    let total = hlit + hdist;
                    let mut lens = vec![0u8; total];
                    let mut i = 0;
                    while i < total {
                        let sym = clh.decode(&mut br)?;
                        match sym {
                            0..=15 => {
                                lens[i] = sym as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err(ZipError::Corrupt);
                                }
                                let repeat = br.take(2)? as usize + 3;
                                let prev = lens[i - 1];
                                if i + repeat > total {
                                    return Err(ZipError::Corrupt);
                                }
                                for _ in 0..repeat {
                                    lens[i] = prev;
                                    i += 1;
                                }
                            }
                            17 => {
                                let repeat = br.take(3)? as usize + 3;
                                if i + repeat > total {
                                    return Err(ZipError::Corrupt);
                                }
                                i += repeat;
                            }
                            18 => {
                                let repeat = br.take(7)? as usize + 11;
                                if i + repeat > total {
                                    return Err(ZipError::Corrupt);
                                }
                                i += repeat;
                            }
                            _ => return Err(ZipError::Corrupt),
                        }
                    }
                    let lit = Huffman::build(&lens[..hlit])?;
                    let dist = Huffman::build(&lens[hlit..])?;
                    (lit, Some(dist))
                };
                loop {
                    let sym = lit.decode(&mut br)? as usize;
                    if sym < 256 {
                        if out.len() >= limit {
                            return Err(ZipError::Corrupt);
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let idx = sym - 257;
                        if idx >= LEN_BASE.len() {
                            return Err(ZipError::Corrupt);
                        }
                        let len = LEN_BASE[idx] as usize + br.take(LEN_EXTRA[idx] as u32)? as usize;
                        let dsym =
                            dist.as_ref().ok_or(ZipError::Corrupt)?.decode(&mut br)? as usize;
                        if dsym >= DIST_BASE.len() {
                            return Err(ZipError::Corrupt);
                        }
                        let distance =
                            DIST_BASE[dsym] as usize + br.take(DIST_EXTRA[dsym] as u32)? as usize;
                        if distance == 0 || distance > out.len() {
                            return Err(ZipError::Corrupt);
                        }
                        if out.len() + len > limit {
                            return Err(ZipError::Corrupt);
                        }
                        for _ in 0..len {
                            let b = out[out.len() - distance];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err(ZipError::Corrupt),
        }
        if last == 1 {
            break;
        }
    }
    Ok(out)
}
