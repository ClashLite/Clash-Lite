//! Small self-contained gzip decoder for subscription responses.
//!
//! The runtime links curl for transport, but curl is not a decompression
//! library.  Routing gzip through curl's `compressed` option would make
//! partial or oversized responses indistinguishable from ordinary transfer
//! errors, so we decode RFC 1952 locally with a hard output cap.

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

struct Bits<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    fn bit(&mut self) -> Result<u32, GzipError> {
        let idx = self.bit >> 3;
        if idx >= self.data.len() {
            return Err(GzipError::Truncated);
        }
        let b = (self.data[idx] >> (self.bit & 7)) & 1;
        self.bit += 1;
        Ok(b as u32)
    }

    fn bits(&mut self, n: u8) -> Result<u32, GzipError> {
        let mut v = 0u32;
        for i in 0..n {
            v |= self.bit()? << i;
        }
        Ok(v)
    }

    fn align(&mut self) {
        self.bit = (self.bit + 7) & !7;
    }

    fn byte_pos(&self) -> usize {
        self.bit >> 3
    }

    fn take_byte(&mut self) -> Result<u8, GzipError> {
        self.align();
        let p = self.byte_pos();
        if p >= self.data.len() {
            return Err(GzipError::Truncated);
        }
        self.bit += 8;
        Ok(self.data[p])
    }

    fn take_u16(&mut self) -> Result<u16, GzipError> {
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
    fn from_lengths(lengths: &[u8]) -> Result<Self, GzipError> {
        let mut count = [0u16; 16];
        for &l in lengths {
            if l as usize >= 16 {
                return Err(GzipError::Corrupt);
            }
            count[l as usize] += 1;
        }
        let mut left: i32 = 1;
        for &count_len in &count[1..=15] {
            left = (left << 1) - i32::from(count_len);
            if left < 0 {
                return Err(GzipError::Corrupt);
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

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, GzipError> {
        let mut code: i64 = 0;
        let mut first: i64 = 0;
        let mut index = 0usize;
        for len in 1..=15 {
            code |= bits.bit()? as i64;
            let count = self.count[len] as i64;
            if code - count < first {
                let at = index + (code - first) as usize;
                return self.symbols.get(at).copied().ok_or(GzipError::Corrupt);
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(GzipError::Corrupt)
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

fn fixed_tables() -> Result<(Huff, Huff), GzipError> {
    let mut lit = [0u8; 288];
    for item in &mut lit[..144] {
        *item = 8;
    }
    for item in &mut lit[144..256] {
        *item = 9;
    }
    for item in &mut lit[256..280] {
        *item = 7;
    }
    for item in &mut lit[280..288] {
        *item = 8;
    }
    Ok((Huff::from_lengths(&lit)?, Huff::from_lengths(&[5u8; 32])?))
}

fn push_byte(out: &mut Vec<u8>, b: u8, max: usize) -> Result<(), GzipError> {
    if out.len() >= max {
        return Err(GzipError::TooLarge);
    }
    out.push(b);
    Ok(())
}

fn dynamic_tables(bits: &mut Bits<'_>) -> Result<(Huff, Huff), GzipError> {
    let hlit = bits.bits(5)? as usize + 257;
    let hdist = bits.bits(5)? as usize + 1;
    let hclen = bits.bits(4)? as usize + 4;
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut clens = [0u8; 19];
    for i in 0..hclen {
        clens[ORDER[i]] = bits.bits(3)? as u8;
    }
    let code_len = Huff::from_lengths(&clens)?;
    let total = hlit + hdist;
    let mut lens = vec![0u8; total];
    let mut i = 0usize;
    while i < total {
        let sym = code_len.decode(bits)?;
        match sym {
            0..=15 => {
                lens[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err(GzipError::Corrupt);
                }
                let rep = 3 + bits.bits(2)? as usize;
                if i + rep > total {
                    return Err(GzipError::Corrupt);
                }
                let prev = lens[i - 1];
                for item in &mut lens[i..i + rep] {
                    *item = prev;
                }
                i += rep;
            }
            17 => {
                let rep = 3 + bits.bits(3)? as usize;
                if i + rep > total {
                    return Err(GzipError::Corrupt);
                }
                i += rep;
            }
            18 => {
                let rep = 11 + bits.bits(7)? as usize;
                if i + rep > total {
                    return Err(GzipError::Corrupt);
                }
                i += rep;
            }
            _ => return Err(GzipError::Corrupt),
        }
    }
    if lens[256] == 0 {
        return Err(GzipError::Corrupt);
    }
    Ok((
        Huff::from_lengths(&lens[..hlit])?,
        Huff::from_lengths(&lens[hlit..])?,
    ))
}

fn inflate(bits: &mut Bits<'_>, max: usize) -> Result<Vec<u8>, GzipError> {
    let mut out = Vec::new();
    loop {
        let last = bits.bit()?;
        let kind = bits.bits(2)?;
        match kind {
            0 => {
                bits.align();
                let len = bits.take_u16()? as usize;
                let nlen = bits.take_u16()? as usize;
                if len != (!nlen & 0xffff) {
                    return Err(GzipError::Corrupt);
                }
                for _ in 0..len {
                    let b = bits.take_byte()?;
                    push_byte(&mut out, b, max)?;
                }
            }
            1 | 2 => {
                let (lit, dist) = if kind == 1 {
                    fixed_tables()?
                } else {
                    dynamic_tables(bits)?
                };
                loop {
                    let sym = lit.decode(bits)?;
                    if sym < 256 {
                        push_byte(&mut out, sym as u8, max)?;
                    } else if sym == 256 {
                        break;
                    } else {
                        let idx = (sym as usize).checked_sub(257).ok_or(GzipError::Corrupt)?;
                        if idx >= LEN_BASE.len() {
                            return Err(GzipError::Corrupt);
                        }
                        let length = LEN_BASE[idx] as usize + bits.bits(LEN_EXTRA[idx])? as usize;
                        let dsym = dist.decode(bits)? as usize;
                        if dsym >= DIST_BASE.len() {
                            return Err(GzipError::Corrupt);
                        }
                        let distance =
                            DIST_BASE[dsym] as usize + bits.bits(DIST_EXTRA[dsym])? as usize;
                        if distance == 0 || distance > out.len() {
                            return Err(GzipError::Corrupt);
                        }
                        if out.len().saturating_add(length) > max {
                            return Err(GzipError::TooLarge);
                        }
                        for _ in 0..length {
                            let b = out[out.len() - distance];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err(GzipError::Corrupt),
        }
        if last == 1 {
            break;
        }
    }
    Ok(out)
}

fn crc32(data: &[u8]) -> u32 {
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
    let mut bits = Bits::new(&input[p..trailer]);
    let out = inflate(&mut bits, max_out)?;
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
