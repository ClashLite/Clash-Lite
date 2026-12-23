//! Minimal, zero-dependency read-only SQLite 3 table reader for importing
//! newer FlClash `database.sqlite` backups.
//!
//! Only table B-trees (interior `0x05` and leaf `0x0D`), overflow chains,
//! UTF-8 text encoding and `sqlite_master` DDL column discovery are needed.
use std::collections::{BTreeMap, HashSet};

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";
const MAX_VISITED_PAGES: usize = 8192;
const MAX_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS_PER_TABLE: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SqlValue {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl SqlValue {
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            SqlValue::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            SqlValue::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

pub(crate) type Row = BTreeMap<String, SqlValue>;

#[derive(Clone, Debug)]
struct TableDef {
    root_page: u32,
    columns: Vec<String>,
    rowid_alias: Option<usize>,
}

pub(crate) struct SqliteDb<'a> {
    bytes: &'a [u8],
    page_size: usize,
    usable_size: usize,
    page_count: usize,
    tables: BTreeMap<String, TableDef>,
}

impl<'a> SqliteDb<'a> {
    pub(crate) fn open(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() < 100 || &bytes[0..16] != SQLITE_MAGIC {
            return Err("flclash_db_invalid".into());
        }
        let raw_ps = u16::from_be_bytes([bytes[16], bytes[17]]) as usize;
        let page_size = if raw_ps == 1 { 65536 } else { raw_ps };
        if !(512..=65536).contains(&page_size) || !page_size.is_power_of_two() {
            return Err("flclash_db_invalid".into());
        }
        let reserved = bytes[20] as usize;
        let usable_size = page_size
            .checked_sub(reserved)
            .ok_or_else(|| "flclash_db_invalid".to_string())?;
        if usable_size < 480 || bytes.len() < page_size {
            return Err("flclash_db_invalid".into());
        }
        let encoding = u32::from_be_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]);
        if encoding != 0 && encoding != 1 {
            return Err("flclash_db_invalid".into());
        }
        let page_count = bytes.len() / page_size;
        let mut db = Self {
            bytes,
            page_size,
            usable_size,
            page_count,
            tables: BTreeMap::new(),
        };
        let master_rows = db.read_btree_rows(1)?;
        for (_rowid, values) in master_rows {
            if values.len() < 5 {
                continue;
            }
            let kind = values[0].as_str().unwrap_or("");
            if !kind.eq_ignore_ascii_case("table") {
                continue;
            }
            let name = values[1].as_str().unwrap_or("").to_ascii_lowercase();
            let root = values[3].as_i64().unwrap_or(0);
            let sql = values[4].as_str().unwrap_or("");
            if name.is_empty() || root <= 0 || root as usize > db.page_count {
                continue;
            }
            let (columns, rowid_alias) = parse_create_table_columns(sql);
            db.tables.insert(
                name,
                TableDef {
                    root_page: root as u32,
                    columns,
                    rowid_alias,
                },
            );
        }
        Ok(db)
    }

    pub(crate) fn has_table(&self, name: &str) -> bool {
        self.tables.contains_key(&name.to_ascii_lowercase())
    }

    pub(crate) fn read_table(&self, name: &str) -> Result<Vec<Row>, String> {
        let Some(def) = self.tables.get(&name.to_ascii_lowercase()) else {
            return Ok(Vec::new());
        };
        let raw_rows = self.read_btree_rows(def.root_page)?;
        let mut out = Vec::with_capacity(raw_rows.len());
        for (rowid, values) in raw_rows {
            let mut map = BTreeMap::new();
            for (idx, col) in def.columns.iter().enumerate() {
                let val = if def.rowid_alias == Some(idx) {
                    match values.get(idx) {
                        Some(SqlValue::Null) | None => SqlValue::Int(rowid),
                        Some(other) => other.clone(),
                    }
                } else {
                    values.get(idx).cloned().unwrap_or(SqlValue::Null)
                };
                map.insert(col.clone(), val);
            }
            out.push(map);
        }
        Ok(out)
    }

    fn page(&self, pgno: u32) -> Result<&'a [u8], String> {
        if pgno == 0 || (pgno as usize) > self.page_count {
            return Err("flclash_db_invalid".into());
        }
        let start = (pgno as usize - 1) * self.page_size;
        let end = start + self.page_size;
        self.bytes
            .get(start..end)
            .ok_or_else(|| "flclash_db_invalid".to_string())
    }

    fn read_btree_rows(&self, root_page: u32) -> Result<Vec<(i64, Vec<SqlValue>)>, String> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        self.visit_table_page(root_page, &mut visited, &mut out)?;
        Ok(out)
    }

    fn visit_table_page(
        &self,
        pgno: u32,
        visited: &mut HashSet<u32>,
        out: &mut Vec<(i64, Vec<SqlValue>)>,
    ) -> Result<(), String> {
        if visited.len() >= MAX_VISITED_PAGES || !visited.insert(pgno) {
            return Err("flclash_db_invalid".into());
        }
        let page = self.page(pgno)?;
        let hdr = if pgno == 1 { 100 } else { 0 };
        if hdr + 8 > self.usable_size {
            return Err("flclash_db_invalid".into());
        }
        let page_type = page[hdr];
        let cell_count = u16::from_be_bytes([page[hdr + 3], page[hdr + 4]]) as usize;
        match page_type {
            0x05 => {
                // Interior table B-tree page.
                if hdr + 12 > self.usable_size {
                    return Err("flclash_db_invalid".into());
                }
                let right_most = u32::from_be_bytes([
                    page[hdr + 8],
                    page[hdr + 9],
                    page[hdr + 10],
                    page[hdr + 11],
                ]);
                let ptr_start = hdr + 12;
                let ptr_end = ptr_start
                    .checked_add(cell_count * 2)
                    .ok_or_else(|| "flclash_db_invalid".to_string())?;
                if ptr_end > self.usable_size {
                    return Err("flclash_db_invalid".into());
                }
                for i in 0..cell_count {
                    let off =
                        u16::from_be_bytes([page[ptr_start + i * 2], page[ptr_start + i * 2 + 1]])
                            as usize;
                    if off + 4 > self.usable_size {
                        return Err("flclash_db_invalid".into());
                    }
                    let left_child = u32::from_be_bytes([
                        page[off],
                        page[off + 1],
                        page[off + 2],
                        page[off + 3],
                    ]);
                    self.visit_table_page(left_child, visited, out)?;
                }
                self.visit_table_page(right_most, visited, out)?;
                Ok(())
            }
            0x0D => {
                // Leaf table B-tree page.
                let ptr_start = hdr + 8;
                let ptr_end = ptr_start
                    .checked_add(cell_count * 2)
                    .ok_or_else(|| "flclash_db_invalid".to_string())?;
                if ptr_end > self.usable_size {
                    return Err("flclash_db_invalid".into());
                }
                for i in 0..cell_count {
                    if out.len() >= MAX_ROWS_PER_TABLE {
                        break;
                    }
                    let off =
                        u16::from_be_bytes([page[ptr_start + i * 2], page[ptr_start + i * 2 + 1]])
                            as usize;
                    if off >= self.usable_size {
                        return Err("flclash_db_invalid".into());
                    }
                    let (payload_len_u64, n1) = read_varint(&page[off..self.usable_size])?;
                    let payload_len = usize::try_from(payload_len_u64)
                        .map_err(|_| "flclash_db_invalid".to_string())?;
                    if payload_len > MAX_PAYLOAD_BYTES {
                        return Err("flclash_db_invalid".into());
                    }
                    let after_len = off + n1;
                    let (rowid_u64, n2) = read_varint(&page[after_len..self.usable_size])?;
                    let rowid = rowid_u64 as i64;
                    let payload_start = after_len + n2;
                    let payload = self.read_cell_payload(page, payload_start, payload_len)?;
                    let values = decode_record(&payload)?;
                    out.push((rowid, values));
                }
                Ok(())
            }
            _ => Err("flclash_db_invalid".into()),
        }
    }

    fn read_cell_payload(
        &self,
        page: &'a [u8],
        start: usize,
        payload_len: usize,
    ) -> Result<Vec<u8>, String> {
        let u = self.usable_size;
        let x = u.saturating_sub(35);
        if payload_len <= x {
            let end = start
                .checked_add(payload_len)
                .ok_or_else(|| "flclash_db_invalid".to_string())?;
            if end > u {
                return Err("flclash_db_invalid".into());
            }
            return Ok(page[start..end].to_vec());
        }
        let m = ((u - 12) * 32 / 255).saturating_sub(23);
        let k = m + ((payload_len - m) % (u - 4));
        let local = if k <= x { k } else { m };
        let ov_ptr_off = start
            .checked_add(local)
            .ok_or_else(|| "flclash_db_invalid".to_string())?;
        if ov_ptr_off + 4 > u {
            return Err("flclash_db_invalid".into());
        }
        let mut buf = Vec::with_capacity(payload_len);
        buf.extend_from_slice(&page[start..ov_ptr_off]);
        let mut next_pg = u32::from_be_bytes([
            page[ov_ptr_off],
            page[ov_ptr_off + 1],
            page[ov_ptr_off + 2],
            page[ov_ptr_off + 3],
        ]);
        let mut seen = HashSet::new();
        while buf.len() < payload_len {
            if next_pg == 0 || seen.len() >= MAX_VISITED_PAGES || !seen.insert(next_pg) {
                return Err("flclash_db_invalid".into());
            }
            let ov = self.page(next_pg)?;
            next_pg = u32::from_be_bytes([ov[0], ov[1], ov[2], ov[3]]);
            let take = (payload_len - buf.len()).min(u - 4);
            buf.extend_from_slice(&ov[4..4 + take]);
        }
        Ok(buf)
    }
}

fn read_varint(slice: &[u8]) -> Result<(u64, usize), String> {
    let mut val: u64 = 0;
    for (i, &b) in slice.iter().take(9).enumerate() {
        if i == 8 {
            val = (val << 8) | (b as u64);
            return Ok((val, 9));
        }
        val = (val << 7) | ((b & 0x7F) as u64);
        if b & 0x80 == 0 {
            return Ok((val, i + 1));
        }
    }
    Err("flclash_db_invalid".into())
}

fn decode_signed_be(bytes: &[u8]) -> i64 {
    let sign = if bytes[0] & 0x80 != 0 { -1i64 } else { 0i64 };
    let mut v = sign;
    for &b in bytes {
        v = (v << 8) | (b as i64);
    }
    v
}

fn decode_record(payload: &[u8]) -> Result<Vec<SqlValue>, String> {
    if payload.is_empty() {
        return Ok(Vec::new());
    }
    let (hdr_len_u64, mut hdr_pos) = read_varint(payload)?;
    let hdr_len = usize::try_from(hdr_len_u64).map_err(|_| "flclash_db_invalid".to_string())?;
    if hdr_len < hdr_pos || hdr_len > payload.len() {
        return Err("flclash_db_invalid".into());
    }
    let mut serials = Vec::new();
    while hdr_pos < hdr_len {
        let (st, n) = read_varint(&payload[hdr_pos..hdr_len])?;
        hdr_pos += n;
        serials.push(st);
    }
    let mut body_pos = hdr_len;
    let mut out = Vec::with_capacity(serials.len());
    for st in serials {
        let val = match st {
            0 => SqlValue::Null,
            1 => {
                let s = take_bytes(payload, &mut body_pos, 1)?;
                SqlValue::Int(decode_signed_be(s))
            }
            2 => {
                let s = take_bytes(payload, &mut body_pos, 2)?;
                SqlValue::Int(decode_signed_be(s))
            }
            3 => {
                let s = take_bytes(payload, &mut body_pos, 3)?;
                SqlValue::Int(decode_signed_be(s))
            }
            4 => {
                let s = take_bytes(payload, &mut body_pos, 4)?;
                SqlValue::Int(decode_signed_be(s))
            }
            5 => {
                let s = take_bytes(payload, &mut body_pos, 6)?;
                SqlValue::Int(decode_signed_be(s))
            }
            6 => {
                let s = take_bytes(payload, &mut body_pos, 8)?;
                SqlValue::Int(decode_signed_be(s))
            }
            7 => {
                let s = take_bytes(payload, &mut body_pos, 8)?;
                SqlValue::Float(f64::from_be_bytes([
                    s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
                ]))
            }
            8 => SqlValue::Int(0),
            9 => SqlValue::Int(1),
            10 | 11 => return Err("flclash_db_invalid".into()),
            n if n >= 12 && n % 2 == 0 => {
                let len =
                    usize::try_from((n - 12) / 2).map_err(|_| "flclash_db_invalid".to_string())?;
                let s = take_bytes(payload, &mut body_pos, len)?;
                SqlValue::Blob(s.to_vec())
            }
            n => {
                let len =
                    usize::try_from((n - 13) / 2).map_err(|_| "flclash_db_invalid".to_string())?;
                let s = take_bytes(payload, &mut body_pos, len)?;
                let text = String::from_utf8_lossy(s).into_owned();
                SqlValue::Text(text)
            }
        };
        out.push(val);
    }
    Ok(out)
}

fn take_bytes<'a>(payload: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(len)
        .ok_or_else(|| "flclash_db_invalid".to_string())?;
    if end > payload.len() {
        return Err("flclash_db_invalid".into());
    }
    let slice = &payload[*pos..end];
    *pos = end;
    Ok(slice)
}

/// Extracts column names in definition order from a `CREATE TABLE` DDL string,
/// plus the index of any `INTEGER PRIMARY KEY` column (which aliases `rowid`).
fn parse_create_table_columns(sql: &str) -> (Vec<String>, Option<usize>) {
    let Some(open) = sql.find('(') else {
        return (Vec::new(), None);
    };
    let rest = &sql[open + 1..];
    let mut depth = 1usize;
    let mut in_quote: Option<char> = None;
    let mut end_idx = rest.len();
    let chars: Vec<(usize, char)> = rest.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (byte_i, c) = chars[i];
        if let Some(q) = in_quote {
            if c == q {
                if q != ']' && i + 1 < chars.len() && chars[i + 1].1 == q {
                    i += 2;
                    continue;
                }
                in_quote = None;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' | '"' | '`' => in_quote = Some(c),
            '[' => in_quote = Some(']'),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end_idx = byte_i;
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let without_rowid = rest[end_idx..]
        .to_ascii_uppercase()
        .contains("WITHOUT ROWID");
    let body = &rest[..end_idx];

    let mut items = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut in_quote: Option<char> = None;
    let body_chars: Vec<(usize, char)> = body.char_indices().collect();
    let mut j = 0;
    while j < body_chars.len() {
        let (byte_j, c) = body_chars[j];
        if let Some(q) = in_quote {
            if c == q {
                if q != ']' && j + 1 < body_chars.len() && body_chars[j + 1].1 == q {
                    j += 2;
                    continue;
                }
                in_quote = None;
            }
            j += 1;
            continue;
        }
        match c {
            '\'' | '"' | '`' => in_quote = Some(c),
            '[' => in_quote = Some(']'),
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(body[start..byte_j].trim());
                start = byte_j + 1;
            }
            _ => {}
        }
        j += 1;
    }
    if start < body.len() {
        items.push(body[start..].trim());
    }

    let mut cols = Vec::new();
    let mut col_types = Vec::new();
    let mut inline_pk: Option<usize> = None;
    let mut table_pk_single: Option<String> = None;

    for raw in items {
        let item = strip_leading_sql_comments(raw).trim();
        if item.is_empty() {
            continue;
        }
        let upper = item.to_ascii_uppercase();
        if upper.starts_with("PRIMARY KEY") {
            if let Some(inner) = extract_paren_inner(item)
                && !inner.contains(',')
                && let Some((pk_name, _)) = parse_ident(inner.trim())
            {
                table_pk_single = Some(pk_name.to_ascii_lowercase());
            }
            continue;
        }
        if upper.starts_with("CONSTRAINT ")
            || upper.starts_with("UNIQUE")
            || upper.starts_with("CHECK")
            || upper.starts_with("FOREIGN KEY")
        {
            if upper.contains("PRIMARY KEY")
                && let Some(pos) = upper.find("PRIMARY KEY")
                && let Some(inner) = extract_paren_inner(&item[pos..])
                && !inner.contains(',')
                && let Some((pk_name, _)) = parse_ident(inner.trim())
            {
                table_pk_single = Some(pk_name.to_ascii_lowercase());
            }
            continue;
        }
        let Some((name, after)) = parse_ident(item) else {
            continue;
        };
        let col_idx = cols.len();
        let after_upper = after.to_ascii_uppercase();
        let first_type = after_upper.split_whitespace().next().unwrap_or("");
        let is_integer = first_type == "INTEGER";
        if is_integer && after_upper.contains("PRIMARY KEY") && !after_upper.contains("DESC") {
            inline_pk = Some(col_idx);
        }
        cols.push(name.to_ascii_lowercase());
        col_types.push(is_integer);
    }

    let rowid_alias = if without_rowid {
        None
    } else if inline_pk.is_some() {
        inline_pk
    } else if let Some(pk) = table_pk_single {
        cols.iter()
            .position(|c| c == &pk)
            .filter(|&idx| col_types.get(idx).copied().unwrap_or(false))
    } else {
        None
    };

    (cols, rowid_alias)
}

fn strip_leading_sql_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("--") {
            match rest.find('\n') {
                Some(nl) => s = &rest[nl + 1..],
                None => return "",
            }
        } else if let Some(rest) = s.strip_prefix("/*") {
            match rest.find("*/") {
                Some(end) => s = &rest[end + 2..],
                None => return "",
            }
        } else {
            return s;
        }
    }
}

fn extract_paren_inner(s: &str) -> Option<&str> {
    let open = s.find('(')?;
    let close = s[open + 1..].find(')')?;
    Some(&s[open + 1..open + 1 + close])
}

fn parse_ident(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start();
    let first = s.chars().next()?;
    if matches!(first, '"' | '`' | '\'' | '[') {
        let close = if first == '[' { ']' } else { first };
        let mut out = String::new();
        let mut chars = s[first.len_utf8()..].char_indices().peekable();
        while let Some((idx, c)) = chars.next() {
            if c == close {
                if close != ']'
                    && let Some(&(_, next_c)) = chars.peek()
                    && next_c == close
                {
                    out.push(close);
                    chars.next();
                    continue;
                }
                let rest = &s[first.len_utf8() + idx + c.len_utf8()..];
                return Some((out, rest));
            }
            out.push(c);
        }
        None
    } else {
        let end = s
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
            .unwrap_or(s.len());
        if end == 0 {
            return None;
        }
        Some((s[..end].to_string(), &s[end..]))
    }
}

#[cfg(test)]
pub(crate) mod test_builder {
    //! Builds genuine SQLite 3 binary images for unit tests without external tools.
    use super::SqlValue;

    const PAGE_SIZE: usize = 4096;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        if v <= 0x7F {
            out.push(v as u8);
            return;
        }
        let mut tmp = [0u8; 9];
        let mut n;
        if v & (0xFFu64 << 56) != 0 {
            tmp[0] = (v & 0xFF) as u8;
            v >>= 8;
            n = 1;
            while n < 9 {
                tmp[n] = ((v & 0x7F) as u8) | 0x80;
                v >>= 7;
                n += 1;
            }
        } else {
            tmp[0] = (v & 0x7F) as u8;
            v >>= 7;
            n = 1;
            while v > 0 {
                tmp[n] = ((v & 0x7F) as u8) | 0x80;
                v >>= 7;
                n += 1;
            }
        }
        for i in (0..n).rev() {
            out.push(tmp[i]);
        }
    }

    fn encode_record(values: &[SqlValue]) -> Vec<u8> {
        let mut types = Vec::new();
        let mut body = Vec::new();
        for v in values {
            match v {
                SqlValue::Null => encode_varint(0, &mut types),
                SqlValue::Int(0) => encode_varint(8, &mut types),
                SqlValue::Int(1) => encode_varint(9, &mut types),
                SqlValue::Int(x) => {
                    encode_varint(6, &mut types);
                    body.extend_from_slice(&x.to_be_bytes());
                }
                SqlValue::Float(f) => {
                    encode_varint(7, &mut types);
                    body.extend_from_slice(&f.to_be_bytes());
                }
                SqlValue::Text(s) => {
                    encode_varint((s.len() as u64) * 2 + 13, &mut types);
                    body.extend_from_slice(s.as_bytes());
                }
                SqlValue::Blob(b) => {
                    encode_varint((b.len() as u64) * 2 + 12, &mut types);
                    body.extend_from_slice(b);
                }
            }
        }
        let mut hdr_len = types.len() + 1;
        let mut hdr_var = Vec::new();
        encode_varint(hdr_len as u64, &mut hdr_var);
        if hdr_var.len() + types.len() != hdr_len {
            hdr_len = hdr_var.len() + types.len();
            hdr_var.clear();
            encode_varint(hdr_len as u64, &mut hdr_var);
        }
        let mut rec = Vec::with_capacity(hdr_var.len() + types.len() + body.len());
        rec.extend_from_slice(&hdr_var);
        rec.extend_from_slice(&types);
        rec.extend_from_slice(&body);
        rec
    }

    fn build_leaf_page(
        is_page_1: bool,
        rows: &[(i64, Vec<SqlValue>)],
        next_overflow_page: &mut u32,
        overflow_pages: &mut Vec<Vec<u8>>,
    ) -> Vec<u8> {
        let mut page = vec![0u8; PAGE_SIZE];
        let hdr = if is_page_1 { 100 } else { 0 };
        page[hdr] = 0x0D;
        page[hdr + 3..hdr + 5].copy_from_slice(&(rows.len() as u16).to_be_bytes());
        let mut cursor = PAGE_SIZE;
        let max_local = PAGE_SIZE - 35;
        let min_local = ((PAGE_SIZE - 12) * 32 / 255) - 23;
        for (idx, (rowid, vals)) in rows.iter().enumerate() {
            let rec = encode_record(vals);
            let mut cell = Vec::new();
            encode_varint(rec.len() as u64, &mut cell);
            encode_varint(*rowid as u64, &mut cell);
            if rec.len() <= max_local {
                cell.extend_from_slice(&rec);
            } else {
                let k = min_local + ((rec.len() - min_local) % (PAGE_SIZE - 4));
                let local = if k <= max_local { k } else { min_local };
                cell.extend_from_slice(&rec[..local]);
                let first_ov = *next_overflow_page;
                cell.extend_from_slice(&first_ov.to_be_bytes());
                let mut rest = &rec[local..];
                while !rest.is_empty() {
                    let take = rest.len().min(PAGE_SIZE - 4);
                    let chunk = &rest[..take];
                    rest = &rest[take..];
                    *next_overflow_page += 1;
                    let next_ptr = if rest.is_empty() {
                        0u32
                    } else {
                        *next_overflow_page
                    };
                    let mut ov = vec![0u8; PAGE_SIZE];
                    ov[0..4].copy_from_slice(&next_ptr.to_be_bytes());
                    ov[4..4 + take].copy_from_slice(chunk);
                    overflow_pages.push(ov);
                }
            }
            cursor -= cell.len();
            page[cursor..cursor + cell.len()].copy_from_slice(&cell);
            let ptr_off = hdr + 8 + idx * 2;
            page[ptr_off..ptr_off + 2].copy_from_slice(&(cursor as u16).to_be_bytes());
        }
        page[hdr + 5..hdr + 7].copy_from_slice(&(cursor as u16).to_be_bytes());
        page
    }

    pub(crate) type TableSpec<'a> = (&'a str, &'a str, Vec<(i64, Vec<SqlValue>)>);

    pub(crate) fn build_db(tables: &[TableSpec<'_>]) -> Vec<u8> {
        let mut master_rows = Vec::new();
        let mut extra_pages: Vec<Vec<u8>> = Vec::new();
        let mut next_pg: u32 = 2;
        for (i, (name, sql, rows)) in tables.iter().enumerate() {
            let root = next_pg;
            next_pg += 1;
            let mut ov_pages = Vec::new();
            let leaf = build_leaf_page(false, rows, &mut next_pg, &mut ov_pages);
            extra_pages.push(leaf);
            extra_pages.extend(ov_pages);
            master_rows.push((
                (i + 1) as i64,
                vec![
                    SqlValue::Text("table".into()),
                    SqlValue::Text((*name).into()),
                    SqlValue::Text((*name).into()),
                    SqlValue::Int(root as i64),
                    SqlValue::Text((*sql).into()),
                ],
            ));
        }
        let mut master_ov = Vec::new();
        let mut page1 = build_leaf_page(true, &master_rows, &mut next_pg, &mut master_ov);
        extra_pages.extend(master_ov);

        let total_pages = (1 + extra_pages.len()) as u32;
        page1[0..16].copy_from_slice(b"SQLite format 3\0");
        page1[16..18].copy_from_slice(&(PAGE_SIZE as u16).to_be_bytes());
        page1[18] = 1;
        page1[19] = 1;
        page1[20] = 0;
        page1[21] = 64;
        page1[22] = 32;
        page1[23] = 32;
        page1[28..32].copy_from_slice(&total_pages.to_be_bytes());
        page1[56..60].copy_from_slice(&1u32.to_be_bytes()); // UTF-8

        let mut out = Vec::with_capacity(total_pages as usize * PAGE_SIZE);
        out.extend_from_slice(&page1);
        for p in extra_pages {
            out.extend_from_slice(&p);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_builder::build_db;
    use super::*;

    #[test]
    fn reads_table_with_rowid_alias_and_overflow_payload() {
        let long_url = format!("https://example.test/sub?token={}", "a".repeat(5200));
        let db_bytes = build_db(&[(
            "profiles",
            r#"CREATE TABLE "profiles" ("id" INTEGER NOT NULL, "label" TEXT NOT NULL, "url" TEXT NOT NULL, "order" INTEGER NULL, PRIMARY KEY ("id"))"#,
            vec![
                (
                    10,
                    vec![
                        SqlValue::Null,
                        SqlValue::Text("Work".into()),
                        SqlValue::Text(long_url.clone()),
                        SqlValue::Int(2),
                    ],
                ),
                (
                    20,
                    vec![
                        SqlValue::Null,
                        SqlValue::Text("Home".into()),
                        SqlValue::Text("".into()),
                        SqlValue::Int(1),
                    ],
                ),
            ],
        )]);
        let db = SqliteDb::open(&db_bytes).expect("valid sqlite");
        assert!(db.has_table("profiles"));
        let rows = db.read_table("profiles").expect("read profiles");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].get("id").and_then(SqlValue::as_i64), Some(10));
        assert_eq!(
            rows[0].get("label").and_then(SqlValue::as_str),
            Some("Work")
        );
        assert_eq!(
            rows[0].get("url").and_then(SqlValue::as_str),
            Some(long_url.as_str())
        );
        assert_eq!(rows[1].get("id").and_then(SqlValue::as_i64), Some(20));
        assert_eq!(rows[1].get("order").and_then(SqlValue::as_i64), Some(1));
    }

    #[test]
    fn rejects_corrupted_sqlite_bytes() {
        assert_eq!(
            SqliteDb::open(b"SQLite format 3\0synthetic")
                .err()
                .as_deref(),
            Some("flclash_db_invalid")
        );
    }
}
