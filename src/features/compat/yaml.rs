//! Restricted YAML front-end for compatibility screening.
//!
//! The parser keeps the original document untouched, builds a JSON-like
//! semantic tree, records line/column for every node, and refuses inputs that
//! exceed the configured limits. Anchors, aliases and merge keys are resolved
//! here so downstream stages only reason about plain data.

use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_DOCUMENTS: usize = 1;
pub const MAX_DEPTH: usize = 64;
pub const MAX_NODES: usize = 200_000;
pub const MAX_ALIAS_EXPANSIONS: usize = 10_000;
pub const MAX_STRING_LEN: usize = 65_536;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bytes: usize,
    pub max_documents: usize,
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_alias_expansions: usize,
    pub max_string_len: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: MAX_BYTES,
            max_documents: MAX_DOCUMENTS,
            max_depth: MAX_DEPTH,
            max_nodes: MAX_NODES,
            max_alias_expansions: MAX_ALIAS_EXPANSIONS,
            max_string_len: MAX_STRING_LEN,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagLevel {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct ParseDiag {
    pub code: &'static str,
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub level: DiagLevel,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedDoc {
    pub value: Option<Value>,
    pub diagnostics: Vec<ParseDiag>,
    pub positions: HashMap<String, Position>,
    pub nodes: usize,
    pub alias_expansions: usize,
    pub documents: usize,
}

impl ParsedDoc {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.level == DiagLevel::Error)
    }
}

struct Fatal;

#[derive(Clone, Debug)]
struct Line {
    indent: usize,
    text: String,
    line_no: usize,
}

impl Line {
    fn ignorable(&self) -> bool {
        let t = self.text.trim();
        t.is_empty() || t.starts_with('#')
    }
}

#[derive(Clone, Copy)]
struct EntryStart {
    line_idx: usize,
    text_off: usize,
}

struct FlowText {
    s: String,
    line: usize,
    col: usize,
}

impl FlowText {
    fn pos(&self, idx: usize) -> Position {
        let upto = &self.s[..idx.min(self.s.len())];
        let mut line = self.line;
        let mut col = self.col;
        for ch in upto.chars() {
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        Position { line, column: col }
    }
    fn rest(&self, idx: usize) -> &str {
        self.s.get(idx..).unwrap_or("")
    }
    fn byte(&self, idx: usize) -> Option<u8> {
        self.s.as_bytes().get(idx).copied()
    }
}

fn child_key(path: &str, key: &str) -> String {
    let simple = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !key.chars().next().is_some_and(|c| c.is_ascii_digit());
    if simple {
        if path.is_empty() {
            key.to_string()
        } else {
            format!("{path}.{key}")
        }
    } else if path.is_empty() {
        format!("[{key}]")
    } else {
        format!(
            "{path}[\"{}\"]",
            key.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

pub fn child_index(path: &str, index: usize) -> String {
    format!("{path}[{index}]")
}

fn is_seq_entry(text: &str) -> bool {
    text == "-" || text.starts_with("- ") || text.starts_with("-\t")
}

fn is_doc_start(text: &str) -> bool {
    text == "---" || text.starts_with("--- ") || text.starts_with("---\t")
}

fn is_doc_end(text: &str) -> bool {
    text == "..." || text.starts_with("... ") || text.starts_with("...\t")
}

/// Returns the byte offset of the mapping colon, if this content is a mapping entry.
fn mapping_colon(content: &str) -> Option<usize> {
    let bytes = content.as_bytes();
    let first = *bytes.first()?;
    if first == b'"' || first == b'\'' {
        let end = if first == b'"' {
            parse_double_at(content, 0).ok().map(|(_, e)| e)?
        } else {
            parse_single_at(content, 0).ok().map(|(_, e)| e)?
        };
        let mut j = end;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b':' {
            let after = bytes.get(j + 1).copied();
            if after.is_none() || after.is_some_and(|b| b == b' ' || b == b'\t') {
                return Some(j);
            }
        }
        return None;
    }
    if first == b'['
        || first == b'{'
        || first == b'?'
        || first == b'&'
        || first == b'*'
        || first == b'!'
    {
        return None;
    }
    let mut flow_depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\'' => {
                let (_, e) = parse_single_at(content, i).ok()?;
                i = e;
                continue;
            }
            b'"' => {
                let (_, e) = parse_double_at(content, i).ok()?;
                i = e;
                continue;
            }
            b'#' if i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t' => return None,
            b'[' | b'{' => flow_depth += 1,
            b']' | b'}' => flow_depth -= 1,
            b':' if flow_depth <= 0 => {
                let after = bytes.get(i + 1).copied();
                if after.is_none() || after.is_some_and(|b| b == b' ' || b == b'\t') {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn strip_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut quote: u8 = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quote == b'"' {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                quote = 0;
            }
        } else if quote == b'\'' {
            if b == b'\'' {
                if bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'#' && (i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            return s[..i].trim_end();
        }
        i += 1;
    }
    s.trim_end()
}

fn parse_single_at(s: &str, start: usize) -> Result<(String, usize), String> {
    let bytes = s.as_bytes();
    if bytes.get(start) != Some(&b'\'') {
        return Err("expected single quote".into());
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            if bytes.get(i + 1) == Some(&b'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            return Ok((out, i + 1));
        }
        if b == b'\n' {
            while out.ends_with(' ') || out.ends_with('\t') {
                out.pop();
            }
            while bytes.get(i + 1).is_some_and(|c| *c == b' ' || *c == b'\t') {
                i += 1;
            }
            if !out.ends_with(' ') {
                out.push(' ');
            }
            i += 1;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Err("unterminated single-quoted scalar".into())
}

fn parse_double_at(s: &str, start: usize) -> Result<(String, usize), String> {
    let bytes = s.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return Err("expected double quote".into());
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            return Ok((out, i + 1));
        }
        if b == b'\\' {
            let esc = *bytes.get(i + 1).ok_or("unterminated escape")?;
            i += 2;
            match esc {
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                b'r' => out.push('\r'),
                b'0' => out.push('\0'),
                b'b' => out.push('\u{0008}'),
                b'f' => out.push('\u{000c}'),
                b'a' => out.push('\u{0007}'),
                b'v' => out.push('\u{000b}'),
                b'e' => out.push('\u{001b}'),
                b' ' => out.push(' '),
                b'"' => out.push('"'),
                b'/' => out.push('/'),
                b'\\' => out.push('\\'),
                b'N' => out.push('\u{0085}'),
                b'_' => out.push('\u{00a0}'),
                b'L' => out.push('\u{2028}'),
                b'P' => out.push('\u{2029}'),
                b'x' | b'u' | b'U' => {
                    let width = match esc {
                        b'x' => 2,
                        b'u' => 4,
                        _ => 8,
                    };
                    let hex = s.get(i..i + width).ok_or("short hex escape")?;
                    let cp = u32::from_str_radix(hex, 16).map_err(|_| "invalid hex escape")?;
                    let ch = char::from_u32(cp).ok_or("invalid unicode escape")?;
                    out.push(ch);
                    i += width;
                }
                b'\n' => {
                    while bytes.get(i).is_some_and(|c| *c == b' ' || *c == b'\t') {
                        i += 1;
                    }
                }
                _ => return Err(format!("invalid escape {}", esc as char)),
            }
            continue;
        }
        if b == b'\n' {
            while out.ends_with(' ') || out.ends_with('\t') {
                out.pop();
            }
            while bytes.get(i + 1).is_some_and(|c| *c == b' ' || *c == b'\t') {
                i += 1;
            }
            out.push(' ');
            i += 1;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Err("unterminated double-quoted scalar".into())
}

#[derive(Clone, Debug, PartialEq)]
enum Plain {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    Float(f64),
    NonFinite,
    Str(String),
}

fn resolve_plain(raw: &str) -> Plain {
    let s = raw.trim();
    if s.is_empty() || s == "~" || matches!(s, "null" | "Null" | "NULL") {
        return Plain::Null;
    }
    match s {
        "true" | "True" | "TRUE" => return Plain::Bool(true),
        "false" | "False" | "FALSE" => return Plain::Bool(false),
        _ => {}
    }
    let unsigned = s.strip_prefix(['+', '-']).unwrap_or(s);
    if !unsigned.is_empty() && unsigned.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(n) = s.parse::<i64>() {
            return Plain::Number(n.into());
        }
        if let Ok(n) = s.parse::<u64>() {
            return Plain::Number(n.into());
        }
    }
    let lower = unsigned.to_ascii_lowercase();
    if lower == ".nan" || lower == ".inf" {
        return Plain::NonFinite;
    }
    let looks_float = (unsigned.contains('.') || unsigned.contains('e') || unsigned.contains('E'))
        && !unsigned.is_empty()
        && unsigned.as_bytes()[0].is_ascii_digit()
        && unsigned
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'));
    if looks_float
        && let Ok(f) = s.parse::<f64>()
        && f.is_finite()
        && let Some(n) = serde_json::Number::from_f64(f)
    {
        return Plain::Float(n.as_f64().unwrap_or(f));
    }
    Plain::Str(s.to_string())
}

struct ScalarContext<'a> {
    depth: usize,
    path: &'a str,
    tag: Option<&'a str>,
    pos: Position,
}

struct Parser {
    lines: Vec<Line>,
    idx: usize,
    anchors: HashMap<String, Value>,
    active: HashSet<String>,
    diags: Vec<ParseDiag>,
    positions: HashMap<String, Position>,
    limits: Limits,
    nodes: usize,
    aliases: usize,
}

impl Parser {
    fn pos_of_line(&self, line_idx: usize, text_off: usize) -> Position {
        let line = &self.lines[line_idx];
        let chars = line
            .text
            .get(..text_off)
            .map(|s| s.chars().count())
            .unwrap_or(0);
        Position {
            line: line.line_no,
            column: line.indent + chars + 1,
        }
    }

    fn diag(
        &mut self,
        code: &'static str,
        path: &str,
        pos: Position,
        level: DiagLevel,
        message: impl Into<String>,
    ) {
        self.diags.push(ParseDiag {
            code,
            path: path.to_string(),
            line: pos.line,
            column: pos.column,
            level,
            message: message.into(),
        });
    }

    fn node(&mut self, depth: usize, path: &str, pos: Position) -> Result<(), Fatal> {
        if depth > self.limits.max_depth {
            self.diag(
                "yaml_limit_depth",
                path,
                pos,
                DiagLevel::Error,
                format!("nesting depth exceeds {}", self.limits.max_depth),
            );
            return Err(Fatal);
        }
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            self.diag(
                "yaml_limit_nodes",
                path,
                pos,
                DiagLevel::Error,
                format!("node count exceeds {}", self.limits.max_nodes),
            );
            return Err(Fatal);
        }
        Ok(())
    }

    fn check_string(&mut self, s: &str, path: &str, pos: Position) -> Result<(), Fatal> {
        if s.len() > self.limits.max_string_len {
            self.diag(
                "yaml_limit_string",
                path,
                pos,
                DiagLevel::Error,
                format!(
                    "string length {} exceeds {}",
                    s.len(),
                    self.limits.max_string_len
                ),
            );
            return Err(Fatal);
        }
        Ok(())
    }

    fn skip_ignorable(&mut self) {
        while self.idx < self.lines.len() && self.lines[self.idx].ignorable() {
            self.idx += 1;
        }
    }

    fn scalar_value(
        &mut self,
        raw: Option<&str>,
        quoted: Option<String>,
        tag: Option<&str>,
        path: &str,
        pos: Position,
        depth: usize,
    ) -> Result<Value, Fatal> {
        self.node(depth, path, pos)?;
        let (val, was_quoted) = if let Some(q) = quoted {
            self.check_string(&q, path, pos)?;
            (Value::String(q), true)
        } else {
            let raw = raw.unwrap_or("");
            match resolve_plain(raw) {
                Plain::NonFinite => {
                    self.diag(
                        "yaml_non_finite",
                        path,
                        pos,
                        DiagLevel::Error,
                        "NaN/Infinity values are not valid configuration numbers",
                    );
                    (Value::Null, false)
                }
                Plain::Null => (Value::Null, false),
                Plain::Bool(b) => (Value::Bool(b), false),
                Plain::Number(n) => (Value::Number(n), false),
                Plain::Float(f) => (Value::from(f), false),
                Plain::Str(s) => {
                    self.check_string(&s, path, pos)?;
                    (Value::String(s), false)
                }
            }
        };
        if val.is_null() && !was_quoted {
            self.diag(
                "yaml_null_value",
                path,
                pos,
                DiagLevel::Warning,
                "empty or null value",
            );
        }
        let src_text = match &val {
            Value::String(s) => Some(s.as_str()),
            _ => raw,
        };
        if let Some(t) = tag {
            return self.coerce_tag(t, val.clone(), src_text, path, pos);
        }
        Ok(val)
    }

    fn coerce_tag(
        &mut self,
        tag: &str,
        val: Value,
        src: Option<&str>,
        path: &str,
        pos: Position,
    ) -> Result<Value, Fatal> {
        match tag {
            "!!str" => Ok(Value::String(match val {
                Value::String(s) => s,
                Value::Null => src.unwrap_or("").to_string(),
                other => src.map(str::to_string).unwrap_or_else(|| other.to_string()),
            })),
            "!!int" => match val {
                Value::Number(n) if n.is_i64() || n.is_u64() => Ok(Value::Number(n)),
                Value::String(s) => match s.trim().parse::<i64>() {
                    Ok(n) => Ok(Value::Number(n.into())),
                    Err(_) => {
                        self.diag(
                            "yaml_tag_type",
                            path,
                            pos,
                            DiagLevel::Error,
                            "!!int tag applied to a non-integer",
                        );
                        Ok(Value::Null)
                    }
                },
                _ => {
                    self.diag(
                        "yaml_tag_type",
                        path,
                        pos,
                        DiagLevel::Error,
                        "!!int tag applied to a non-integer",
                    );
                    Ok(Value::Null)
                }
            },
            "!!float" => {
                let n = match &val {
                    Value::Number(n) => n.as_f64(),
                    Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
                    _ => None,
                };
                match n {
                    Some(f) => Ok(Value::from(f)),
                    None => {
                        self.diag(
                            "yaml_tag_type",
                            path,
                            pos,
                            DiagLevel::Error,
                            "!!float tag applied to a non-number",
                        );
                        Ok(Value::Null)
                    }
                }
            }
            "!!bool" => match &val {
                Value::Bool(_) => Ok(val),
                Value::String(s) => match s.as_str() {
                    "true" | "True" | "TRUE" => Ok(Value::Bool(true)),
                    "false" | "False" | "FALSE" => Ok(Value::Bool(false)),
                    _ => {
                        self.diag(
                            "yaml_tag_type",
                            path,
                            pos,
                            DiagLevel::Error,
                            "!!bool tag applied to a non-boolean",
                        );
                        Ok(Value::Null)
                    }
                },
                _ => {
                    self.diag(
                        "yaml_tag_type",
                        path,
                        pos,
                        DiagLevel::Error,
                        "!!bool tag applied to a non-boolean",
                    );
                    Ok(Value::Null)
                }
            },
            "!!null" => {
                if matches!(val, Value::Null) || matches!(&val, Value::String(s) if s.is_empty()) {
                    Ok(Value::Null)
                } else {
                    self.diag(
                        "yaml_tag_type",
                        path,
                        pos,
                        DiagLevel::Error,
                        "!!null tag applied to a non-null value",
                    );
                    Ok(Value::Null)
                }
            }
            "!!seq" => {
                if val.is_array() {
                    Ok(val)
                } else {
                    self.diag(
                        "yaml_tag_type",
                        path,
                        pos,
                        DiagLevel::Error,
                        "!!seq tag applied to a non-sequence",
                    );
                    Ok(Value::Null)
                }
            }
            "!!map" => {
                if val.is_object() {
                    Ok(val)
                } else {
                    self.diag(
                        "yaml_tag_type",
                        path,
                        pos,
                        DiagLevel::Error,
                        "!!map tag applied to a non-mapping",
                    );
                    Ok(Value::Null)
                }
            }
            "!!merge" | "!" => Ok(val),
            _ => {
                self.diag(
                    "yaml_tag_unsupported",
                    path,
                    pos,
                    DiagLevel::Error,
                    format!("tag {tag} is not allowed in configuration"),
                );
                Ok(val)
            }
        }
    }

    fn register_alias_use(
        &mut self,
        val: &Value,
        path: &str,
        pos: Position,
        depth: usize,
    ) -> Result<(), Fatal> {
        self.aliases += 1;
        if self.aliases > self.limits.max_alias_expansions {
            self.diag(
                "yaml_limit_aliases",
                path,
                pos,
                DiagLevel::Error,
                format!(
                    "alias expansions exceed {}",
                    self.limits.max_alias_expansions
                ),
            );
            return Err(Fatal);
        }
        let (nodes, rel_depth) = measure_value(val, 1);
        if depth + rel_depth > self.limits.max_depth {
            self.diag(
                "yaml_limit_depth",
                path,
                pos,
                DiagLevel::Error,
                format!("expanded alias depth exceeds {}", self.limits.max_depth),
            );
            return Err(Fatal);
        }
        self.nodes = self.nodes.saturating_add(nodes);
        if self.nodes > self.limits.max_nodes {
            self.diag(
                "yaml_limit_nodes",
                path,
                pos,
                DiagLevel::Error,
                format!("expanded node count exceeds {}", self.limits.max_nodes),
            );
            return Err(Fatal);
        }
        Ok(())
    }
}

fn measure_value(v: &Value, depth: usize) -> (usize, usize) {
    match v {
        Value::Array(a) => {
            let mut n = 1;
            let mut d = depth;
            for item in a {
                let (cn, cd) = measure_value(item, depth + 1);
                n += cn;
                d = d.max(cd);
            }
            (n, d)
        }
        Value::Object(m) => {
            let mut n = 1;
            let mut d = depth;
            for item in m.values() {
                let (cn, cd) = measure_value(item, depth + 1);
                n += cn;
                d = d.max(cd);
            }
            (n, d)
        }
        _ => (1, depth),
    }
}

/// Parse a restricted YAML document with limits and positional diagnostics.
pub fn parse_with(source: &str, limits: Limits) -> ParsedDoc {
    let mut doc = ParsedDoc::default();
    if source.len() > limits.max_bytes {
        doc.diagnostics.push(ParseDiag {
            code: "yaml_limit_bytes",
            path: String::new(),
            line: 1,
            column: 1,
            level: DiagLevel::Error,
            message: format!(
                "document is {} bytes; limit is {}",
                source.len(),
                limits.max_bytes
            ),
        });
        return doc;
    }
    let normalized = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines = Vec::new();
    let mut tab_diag: Option<Position> = None;
    for (n, raw) in normalized.split('\n').enumerate() {
        let bytes = raw.as_bytes();
        let mut indent = 0usize;
        while indent < bytes.len() && bytes[indent] == b' ' {
            indent += 1;
        }
        if bytes.get(indent) == Some(&b'\t')
            && tab_diag.is_none()
            && !raw[indent..].trim().is_empty()
        {
            tab_diag = Some(Position {
                line: n + 1,
                column: indent + 1,
            });
        }
        lines.push(Line {
            indent,
            text: raw[indent.min(raw.len())..].to_string(),
            line_no: n + 1,
        });
    }
    let mut parser = Parser {
        lines,
        idx: 0,
        anchors: HashMap::new(),
        active: HashSet::new(),
        diags: Vec::new(),
        positions: HashMap::new(),
        limits,
        nodes: 0,
        aliases: 0,
    };
    if let Some(pos) = tab_diag {
        parser.diag(
            "yaml_tab_indent",
            "",
            pos,
            DiagLevel::Error,
            "tab characters cannot be used for indentation",
        );
    }
    let result = parser.parse_document_tree();
    doc.diagnostics = parser.diags;
    doc.positions = parser.positions;
    doc.nodes = parser.nodes;
    doc.alias_expansions = parser.aliases;
    doc.documents = if doc
        .diagnostics
        .iter()
        .any(|d| d.code == "yaml_multi_document")
    {
        2
    } else if doc
        .diagnostics
        .iter()
        .any(|d| d.code == "yaml_empty_document")
    {
        0
    } else {
        1
    };
    match result {
        Ok(Some(v)) => {
            if !doc.has_errors() {
                doc.value = Some(v);
            }
        }
        Ok(None) => {}
        Err(Fatal) => {}
    }
    doc
}

impl Parser {
    fn parse_document_tree(&mut self) -> Result<Option<Value>, Fatal> {
        let mut documents = 0usize;
        let mut root: Option<Value> = None;
        loop {
            self.skip_ignorable();
            if self.idx >= self.lines.len() {
                break;
            }
            let li = self.idx;
            let (indent, text) = (self.lines[li].indent, self.lines[li].text.clone());
            if is_doc_start(&text) {
                if indent != 0 {
                    let pos = self.pos_of_line(li, 0);
                    self.diag(
                        "yaml_unexpected_indent",
                        "",
                        pos,
                        DiagLevel::Error,
                        "document marker must not be indented",
                    );
                }
                if documents >= self.limits.max_documents || root.is_some() {
                    let pos = self.pos_of_line(li, 0);
                    self.diag(
                        "yaml_multi_document",
                        "",
                        pos,
                        DiagLevel::Error,
                        format!(
                            "only {} YAML document is allowed",
                            self.limits.max_documents
                        ),
                    );
                    return Err(Fatal);
                }
                documents += 1;
                let after = text[3..].to_string();
                if after.trim().is_empty() || after.trim_start().starts_with('#') {
                    self.idx += 1;
                    continue;
                }
                let trimmed = after.trim_start_matches([' ', '\t']);
                let lead = after.len() - trimmed.len();
                let new_indent = indent + 3 + lead;
                self.lines[li].indent = new_indent;
                self.lines[li].text = trimmed.to_string();
                continue;
            }
            if is_doc_end(&text) {
                let pos = self.pos_of_line(li, 0);
                self.diag(
                    "yaml_trailing_content",
                    "",
                    pos,
                    DiagLevel::Error,
                    "document end marker without a document",
                );
                return Err(Fatal);
            }
            if root.is_some() {
                let pos = self.pos_of_line(li, 0);
                self.diag(
                    "yaml_trailing_content",
                    "",
                    pos,
                    DiagLevel::Error,
                    "unexpected content after the document root",
                );
                return Err(Fatal);
            }
            if documents == 0 {
                documents += 1;
                if documents > self.limits.max_documents {
                    let pos = self.pos_of_line(li, 0);
                    self.diag(
                        "yaml_multi_document",
                        "",
                        pos,
                        DiagLevel::Error,
                        "too many documents",
                    );
                    return Err(Fatal);
                }
            }
            self.positions.insert(
                String::new(),
                Position {
                    line: self.lines[li].line_no,
                    column: self.lines[li].indent + 1,
                },
            );
            let v = self.parse_block_at(indent, 0, "")?;
            root = Some(v);
            self.skip_ignorable();
            if self.idx < self.lines.len() && is_doc_end(&self.lines[self.idx].text) {
                self.idx += 1;
                self.skip_ignorable();
            }
            if self.idx >= self.lines.len() {
                break;
            }
        }
        match root {
            None => {
                let pos = self
                    .positions
                    .get("")
                    .copied()
                    .unwrap_or(Position { line: 1, column: 1 });
                self.diag(
                    "yaml_empty_document",
                    "",
                    pos,
                    DiagLevel::Error,
                    "document is empty",
                );
                Ok(None)
            }
            Some(v) => {
                if !v.is_object() {
                    let pos = self
                        .positions
                        .get("")
                        .copied()
                        .unwrap_or(Position { line: 1, column: 1 });
                    self.diag(
                        "yaml_root_not_mapping",
                        "",
                        pos,
                        DiagLevel::Error,
                        "top-level configuration must be a mapping",
                    );
                }
                Ok(Some(v))
            }
        }
    }

    fn parse_block_at(&mut self, indent: usize, depth: usize, path: &str) -> Result<Value, Fatal> {
        self.skip_ignorable();
        if self.idx >= self.lines.len() {
            return Ok(Value::Null);
        }
        let li = self.idx;
        let text = self.lines[li].text.clone();
        if is_seq_entry(&text) {
            return self.parse_block_seq(indent, depth, path);
        }
        if mapping_colon(&text).is_some() {
            return self.parse_block_map(
                indent,
                depth,
                path,
                Some(EntryStart {
                    line_idx: li,
                    text_off: 0,
                }),
            );
        }
        self.idx = li + 1;
        self.parse_value(li, 0, indent, depth, path)
    }

    fn parse_block_map(
        &mut self,
        indent: usize,
        depth: usize,
        path: &str,
        first: Option<EntryStart>,
    ) -> Result<Value, Fatal> {
        let start_pos = first
            .map(|f| self.pos_of_line(f.line_idx, f.text_off))
            .or_else(|| {
                self.lines.get(self.idx).map(|l| Position {
                    line: l.line_no,
                    column: l.indent + 1,
                })
            })
            .unwrap_or(Position { line: 1, column: 1 });
        self.node(depth, path, start_pos)?;
        let mut entries: BTreeMap<String, Value> = BTreeMap::new();
        let mut merged: BTreeMap<String, Value> = BTreeMap::new();
        let mut pending = first;
        loop {
            let (li, off) = if let Some(f) = pending.take() {
                (f.line_idx, f.text_off)
            } else {
                self.skip_ignorable();
                if self.idx >= self.lines.len() {
                    break;
                }
                let line = &self.lines[self.idx];
                if line.indent < indent {
                    break;
                }
                if line.indent == 0 && (is_doc_start(&line.text) || is_doc_end(&line.text)) {
                    break;
                }
                if line.indent > indent {
                    let pos = self.pos_of_line(self.idx, 0);
                    self.diag(
                        "yaml_unexpected_indent",
                        path,
                        pos,
                        DiagLevel::Error,
                        "unexpected indentation inside mapping",
                    );
                    self.idx += 1;
                    continue;
                }
                if is_seq_entry(&line.text) {
                    break;
                }
                let li = self.idx;
                (li, 0)
            };
            let text = self.lines[li].text.clone();
            if off > text.len() {
                break;
            }
            let rest = &text[off..];
            if rest.trim().is_empty() || rest.trim_start().starts_with('#') {
                break;
            }
            let Some(colon) = mapping_colon(rest) else {
                let pos = self.pos_of_line(li, off);
                self.diag(
                    "yaml_expected_mapping",
                    path,
                    pos,
                    DiagLevel::Error,
                    "expected a mapping entry of the form key: value",
                );
                self.idx = li + 1;
                continue;
            };
            let key_slice = &rest[..colon];
            let key_raw_full = key_slice.trim();
            let key_lead = key_slice.len() - key_slice.trim_start().len();
            let key_pos = self.pos_of_line(li, off + key_lead);
            let key_end_off = off + colon + 1;
            let after = text
                .get(key_end_off..)
                .unwrap_or("")
                .trim_start_matches([' ', '\t']);
            let value_off = text.len() - after.len();
            self.idx = li + 1;

            let mut key_ok = true;
            let key: String;
            if key_raw_full.starts_with('"') || key_raw_full.starts_with('\'') {
                let parsed = if key_raw_full.starts_with('"') {
                    parse_double_at(key_raw_full, 0)
                } else {
                    parse_single_at(key_raw_full, 0)
                };
                match parsed {
                    Ok((k, end)) if key_raw_full[end..].trim().is_empty() => key = k,
                    _ => {
                        self.diag(
                            "yaml_invalid_key",
                            path,
                            key_pos,
                            DiagLevel::Error,
                            "malformed quoted mapping key",
                        );
                        key = key_raw_full.to_string();
                        key_ok = false;
                    }
                }
            } else {
                match resolve_plain(key_raw_full) {
                    Plain::Str(s) => key = s,
                    _ => {
                        self.diag(
                            "yaml_non_string_key",
                            path,
                            key_pos,
                            DiagLevel::Error,
                            "mapping key must be a string",
                        );
                        key = key_raw_full.to_string();
                        key_ok = false;
                    }
                }
            }
            if key.is_empty() {
                self.diag(
                    "yaml_empty_key",
                    path,
                    key_pos,
                    DiagLevel::Error,
                    "mapping key must not be empty",
                );
                key_ok = false;
            }
            if self.check_string(&key, path, key_pos).is_err() {
                return Err(Fatal);
            }
            let child_path = child_key(path, &key);
            self.positions.insert(child_path.clone(), key_pos);

            if key == "<<" && key_ok {
                let v = self.parse_value(li, value_off, indent, depth + 1, &child_path)?;
                self.apply_block_merge(&v, key_pos, &entries, &mut merged, path);
                continue;
            }
            let duplicate = entries.contains_key(&key) || key == "<<";
            if duplicate {
                self.diag(
                    "yaml_duplicate_key",
                    &child_path,
                    key_pos,
                    DiagLevel::Error,
                    format!("duplicate mapping key {key:?}"),
                );
            }
            let v = self.parse_value(li, value_off, indent, depth + 1, &child_path)?;
            if duplicate || !key_ok {
                if !entries.contains_key(&key) && key_ok && !duplicate {
                    entries.insert(key, v);
                }
            } else {
                if merged.contains_key(&key) {
                    self.diag(
                        "yaml_anchor_merge_override",
                        &child_path,
                        key_pos,
                        DiagLevel::Info,
                        "explicit key overrides merged anchor value",
                    );
                }
                entries.insert(key, v);
            }
        }
        let mut map = Map::new();
        for (k, v) in merged {
            if !entries.contains_key(&k) {
                map.insert(k, v);
            }
        }
        for (k, v) in entries {
            map.insert(k, v);
        }
        Ok(Value::Object(map))
    }

    fn apply_block_merge(
        &mut self,
        v: &Value,
        pos: Position,
        entries: &BTreeMap<String, Value>,
        merged: &mut BTreeMap<String, Value>,
        path: &str,
    ) {
        let mut sources: Vec<Map<String, Value>> = Vec::new();
        match v {
            Value::Object(m) => sources.push(m.clone()),
            Value::Array(a) => {
                for item in a {
                    match item {
                        Value::Object(m) => sources.push(m.clone()),
                        _ => {
                            self.diag(
                                "yaml_merge_invalid",
                                path,
                                pos,
                                DiagLevel::Error,
                                "merge sequence entries must be mappings",
                            );
                        }
                    }
                }
            }
            _ => {
                self.diag(
                    "yaml_merge_invalid",
                    path,
                    pos,
                    DiagLevel::Error,
                    "merge value must be a mapping or a sequence of mappings",
                );
                return;
            }
        }
        for src in sources {
            for (k, val) in src {
                if entries.contains_key(&k) {
                    continue;
                }
                if let Some(prev) = merged.get(&k) {
                    if prev != &val {
                        let cp = child_key(path, &k);
                        self.diag(
                            "yaml_merge_conflict",
                            &cp,
                            pos,
                            DiagLevel::Error,
                            format!("anchors merged into key {k:?} disagree"),
                        );
                    }
                    continue;
                }
                merged.insert(k, val);
            }
        }
    }

    fn parse_block_seq(&mut self, indent: usize, depth: usize, path: &str) -> Result<Value, Fatal> {
        let start_pos = self
            .lines
            .get(self.idx)
            .map(|l| Position {
                line: l.line_no,
                column: l.indent + 1,
            })
            .unwrap_or(Position { line: 1, column: 1 });
        self.node(depth, path, start_pos)?;
        let mut arr: Vec<Value> = Vec::new();
        loop {
            self.skip_ignorable();
            if self.idx >= self.lines.len() {
                break;
            }
            let line = &self.lines[self.idx];
            if line.indent == 0 && (is_doc_start(&line.text) || is_doc_end(&line.text)) {
                break;
            }
            if line.indent != indent || !is_seq_entry(&line.text) {
                break;
            }
            let li = self.idx;
            let item_index = arr.len();
            let item_path = child_index(path, item_index);
            let text = self.lines[li].text.clone();
            let item_pos = Position {
                line: self.lines[li].line_no,
                column: indent + 1,
            };
            self.positions.insert(item_path.clone(), item_pos);
            let after = &text[1..];
            let trimmed = after.trim_start_matches([' ', '\t']);
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.idx = li + 1;
                self.skip_ignorable();
                let mut v = Value::Null;
                let mut nested = false;
                if self.idx < self.lines.len() && self.lines[self.idx].indent > indent {
                    let ni = self.lines[self.idx].indent;
                    v = self.parse_block_at(ni, depth + 1, &item_path)?;
                    nested = true;
                }
                if !nested {
                    self.node(depth + 1, &item_path, item_pos)?;
                    self.diag(
                        "yaml_null_value",
                        &item_path,
                        item_pos,
                        DiagLevel::Warning,
                        "empty or null sequence item",
                    );
                }
                arr.push(v);
                continue;
            }
            let rest_off = text.len() - trimmed.len();
            let rest_indent = indent + rest_off;
            if trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("-\t") {
                self.idx = li + 1;
                self.node(depth + 1, &item_path, item_pos)?;
                self.diag(
                    "yaml_unsupported_syntax",
                    &item_path,
                    item_pos,
                    DiagLevel::Error,
                    "nested inline sequence items are not supported; indent them on the next line",
                );
                arr.push(Value::Null);
                continue;
            }
            if mapping_colon(trimmed).is_some() {
                self.idx = li + 1;
                let v = self.parse_block_map(
                    rest_indent,
                    depth + 1,
                    &item_path,
                    Some(EntryStart {
                        line_idx: li,
                        text_off: rest_off,
                    }),
                )?;
                arr.push(v);
                continue;
            }
            self.idx = li + 1;
            let v = self.parse_value(li, rest_off, indent, depth + 1, &item_path)?;
            arr.push(v);
        }
        Ok(Value::Array(arr))
    }
}

impl Parser {
    fn parse_value(
        &mut self,
        line_idx: usize,
        offset: usize,
        key_indent: usize,
        depth: usize,
        path: &str,
    ) -> Result<Value, Fatal> {
        self.idx = line_idx + 1;
        let text = self.lines[line_idx].text.clone();
        let mut off = offset.min(text.len());
        let mut anchor: Option<String> = None;
        let mut tag: Option<String> = None;
        loop {
            let rest = &text[off..];
            let t = rest.trim_start_matches([' ', '\t']);
            off = text.len() - t.len();
            let rest = &text[off..];
            if rest.starts_with('&') && rest.len() > 1 && !rest[1..].starts_with(' ') {
                let name_end = rest[1..]
                    .find(|c: char| c.is_whitespace() || matches!(c, '[' | '{' | ']' | '}' | ','))
                    .map(|i| i + 1)
                    .unwrap_or(rest.len());
                let name = rest[1..name_end].to_string();
                let pos = self.pos_of_line(line_idx, off);
                if name.is_empty() {
                    self.diag(
                        "yaml_anchor_name",
                        path,
                        pos,
                        DiagLevel::Error,
                        "anchor name is empty",
                    );
                } else if anchor.is_some() {
                    self.diag(
                        "yaml_anchor_name",
                        path,
                        pos,
                        DiagLevel::Error,
                        "a node cannot carry two anchors",
                    );
                } else {
                    anchor = Some(name);
                }
                off += name_end;
                continue;
            }
            if rest.starts_with('!') {
                let tok_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let tok = rest[..tok_end].to_string();
                let pos = self.pos_of_line(line_idx, off);
                if !matches!(
                    tok.as_str(),
                    "!!str"
                        | "!!int"
                        | "!!float"
                        | "!!bool"
                        | "!!null"
                        | "!!seq"
                        | "!!map"
                        | "!!merge"
                        | "!"
                ) {
                    self.diag(
                        "yaml_tag_unsupported",
                        path,
                        pos,
                        DiagLevel::Error,
                        format!("tag {tok} is not allowed in configuration"),
                    );
                }
                tag = Some(tok);
                off += tok_end;
                continue;
            }
            break;
        }
        let active_name = anchor.clone();
        if let Some(a) = &active_name {
            self.active.insert(a.clone());
        }
        let result = self.parse_value_inner(line_idx, off, tag.as_deref(), key_indent, depth, path);
        if let Some(a) = &active_name {
            self.active.remove(a);
        }
        let val = result?;
        if let Some(a) = anchor {
            self.anchors.insert(a, val.clone());
        }
        Ok(val)
    }

    fn parse_value_inner(
        &mut self,
        line_idx: usize,
        off: usize,
        tag: Option<&str>,
        key_indent: usize,
        depth: usize,
        path: &str,
    ) -> Result<Value, Fatal> {
        let text = self.lines[line_idx].text.clone();
        let rest = text.get(off..).unwrap_or("");
        let pos = self.pos_of_line(line_idx, off);
        if rest.trim().is_empty() || rest.trim_start().starts_with('#') {
            self.idx = line_idx + 1;
            self.skip_ignorable();
            let mut nested = false;
            let mut val = Value::Null;
            let mut npos = pos;
            if self.idx < self.lines.len() {
                let ni = self.lines[self.idx].indent;
                let seq_same = is_seq_entry(&self.lines[self.idx].text) && ni == key_indent;
                if ni > key_indent || seq_same {
                    npos = Position {
                        line: self.lines[self.idx].line_no,
                        column: ni + 1,
                    };
                    val = self.parse_block_at(ni, depth + 1, path)?;
                    nested = true;
                }
            }
            if !nested {
                self.node(depth, path, pos)?;
                self.diag(
                    "yaml_null_value",
                    path,
                    pos,
                    DiagLevel::Warning,
                    "key has no value (null)",
                );
            }
            self.positions.insert(path.to_string(), npos);
            return if let Some(t) = tag {
                self.coerce_tag(t, val, None, path, pos)
            } else {
                Ok(val)
            };
        }
        let first = rest.as_bytes()[0];
        match first {
            b'|' | b'>' => self.parse_block_scalar(
                line_idx,
                off,
                key_indent,
                ScalarContext {
                    depth,
                    path,
                    tag,
                    pos,
                },
            ),
            b'[' | b'{' => self.parse_flow_span(line_idx, off, depth, path, tag, pos),
            b'*' => {
                let tok_end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
                let name = rest[1..tok_end].to_string();
                let tail = strip_comment(rest[tok_end..].trim());
                if !tail.is_empty() {
                    self.diag(
                        "yaml_trailing_content",
                        path,
                        pos,
                        DiagLevel::Error,
                        "unexpected content after alias",
                    );
                }
                self.idx = line_idx + 1;
                self.positions.insert(path.to_string(), pos);
                if self.active.contains(&name) {
                    self.diag(
                        "yaml_alias_cycle",
                        path,
                        pos,
                        DiagLevel::Error,
                        format!("anchor {name:?} refers to itself"),
                    );
                    return Ok(Value::Null);
                }
                match self.anchors.get(&name).cloned() {
                    Some(v) => {
                        self.register_alias_use(&v, path, pos, depth)?;
                        if let Some(t) = tag {
                            return self.coerce_tag(t, v, None, path, pos);
                        }
                        Ok(v)
                    }
                    None => {
                        self.diag(
                            "yaml_unknown_alias",
                            path,
                            pos,
                            DiagLevel::Error,
                            format!("alias *{name} has no preceding anchor"),
                        );
                        Ok(Value::Null)
                    }
                }
            }
            b'\'' | b'"' => {
                let parsed = if first == b'"' {
                    parse_double_at(rest, 0)
                } else {
                    parse_single_at(rest, 0)
                };
                self.idx = line_idx + 1;
                match parsed {
                    Ok((s, end)) => {
                        let tail = rest[end..].trim();
                        if !tail.is_empty() && !tail.starts_with('#') {
                            let tpos = self.pos_of_line(line_idx, off + end);
                            self.diag(
                                "yaml_trailing_content",
                                path,
                                tpos,
                                DiagLevel::Error,
                                "unexpected content after quoted scalar",
                            );
                        }
                        self.positions.insert(path.to_string(), pos);
                        self.scalar_value(None, Some(s), tag, path, pos, depth)
                    }
                    Err(e) => {
                        self.diag("yaml_unterminated_quoted", path, pos, DiagLevel::Error, e);
                        Ok(Value::Null)
                    }
                }
            }
            _ => {
                let val_text = strip_comment(rest).to_string();
                self.idx = line_idx + 1;
                self.positions.insert(path.to_string(), pos);
                self.scalar_value(Some(&val_text), None, tag, path, pos, depth)
            }
        }
    }

    fn parse_block_scalar(
        &mut self,
        line_idx: usize,
        off: usize,
        key_indent: usize,
        ctx: ScalarContext<'_>,
    ) -> Result<Value, Fatal> {
        let ScalarContext {
            depth,
            path,
            tag,
            pos,
        } = ctx;
        let header = strip_comment(self.lines[line_idx].text[off..].trim()).to_string();
        let folded = header.starts_with('>');
        let mut chomp = 0i8;
        let mut explicit_indent: Option<usize> = None;
        let mut bad_header = false;
        for ch in header.chars().skip(1) {
            match ch {
                '-' => chomp = -1,
                '+' => chomp = 1,
                '1'..='9' => explicit_indent = Some((ch as u8 - b'0') as usize),
                _ => {
                    bad_header = true;
                    break;
                }
            }
        }
        if bad_header {
            self.diag(
                "yaml_block_scalar_header",
                path,
                pos,
                DiagLevel::Error,
                "invalid block scalar header",
            );
        }
        self.idx = line_idx + 1;
        let mut raw_lines: Vec<(usize, String)> = Vec::new();
        let mut content_indent: Option<usize> = explicit_indent.map(|n| key_indent + n);
        if content_indent.is_none() {
            let mut probe = self.idx;
            while probe < self.lines.len() {
                let l = &self.lines[probe];
                if l.text.trim().is_empty() {
                    probe += 1;
                    continue;
                }
                if l.indent <= key_indent {
                    break;
                }
                content_indent = Some(l.indent);
                break;
            }
        }
        let Some(ci) = content_indent else {
            self.node(depth, path, pos)?;
            self.positions.insert(path.to_string(), pos);
            return self.scalar_value(None, Some(String::new()), tag, path, pos, depth);
        };
        while self.idx < self.lines.len() {
            let l = &self.lines[self.idx];
            if l.text.trim().is_empty() {
                raw_lines.push((usize::MAX, String::new()));
                self.idx += 1;
                continue;
            }
            if l.indent < ci {
                break;
            }
            let extra = " ".repeat(l.indent.saturating_sub(ci));
            raw_lines.push((l.indent, format!("{extra}{}", l.text)));
            self.idx += 1;
        }
        let mut body = String::new();
        if folded {
            let mut prev_blank = false;
            let mut prev_more_indented = false;
            let mut first = true;
            for (indent, line) in &raw_lines {
                if indent == &usize::MAX {
                    body.push('\n');
                    prev_blank = true;
                    continue;
                }
                let more_indented = *indent > ci;
                if !prev_blank && !first {
                    if prev_more_indented || more_indented {
                        body.push('\n');
                    } else {
                        body.push(' ');
                    }
                }
                body.push_str(line);
                prev_blank = false;
                prev_more_indented = more_indented;
                first = false;
            }
        } else {
            for (_, line) in &raw_lines {
                body.push_str(line);
                body.push('\n');
            }
        }
        match chomp {
            -1 => {
                let n = body.trim_end_matches('\n').len();
                body.truncate(n);
            }
            0 => {
                let n = body.trim_end_matches('\n').len();
                body.truncate(n);
                if !body.is_empty() {
                    body.push('\n');
                }
            }
            _ => {}
        }
        self.positions.insert(path.to_string(), pos);
        self.scalar_value(None, Some(body), tag, path, pos, depth)
    }

    fn parse_flow_span(
        &mut self,
        line_idx: usize,
        off: usize,
        depth: usize,
        path: &str,
        tag: Option<&str>,
        pos: Position,
    ) -> Result<Value, Fatal> {
        let start_line_no = self.lines[line_idx].line_no;
        let start_col = self.pos_of_line(line_idx, off).column;
        let mut combined = String::new();
        combined.push_str(&self.lines[line_idx].text[off..]);
        self.idx = line_idx + 1;
        loop {
            match flow_balanced_end(&combined) {
                Some(end) => {
                    let tail = strip_comment(combined[end..].trim());
                    if !tail.is_empty() {
                        let ftext = FlowText {
                            s: combined.clone(),
                            line: start_line_no,
                            col: start_col,
                        };
                        let tpos = ftext.pos(end);
                        self.diag(
                            "yaml_trailing_content",
                            path,
                            tpos,
                            DiagLevel::Error,
                            "unexpected content after flow collection",
                        );
                    }
                    break;
                }
                None => {
                    if self.idx >= self.lines.len() {
                        self.diag(
                            "yaml_flow_unterminated",
                            path,
                            pos,
                            DiagLevel::Error,
                            "flow collection is not closed",
                        );
                        return Ok(Value::Null);
                    }
                    let l = &self.lines[self.idx];
                    combined.push('\n');
                    combined.push_str(&" ".repeat(l.indent));
                    combined.push_str(&l.text);
                    self.idx += 1;
                }
            }
        }
        let ftext = FlowText {
            s: combined,
            line: start_line_no,
            col: start_col,
        };
        let mut i = 0usize;
        let val = self.flow_value(&ftext, &mut i, depth, path)?;
        self.positions.insert(path.to_string(), pos);
        if let Some(t) = tag {
            self.coerce_tag(t, val, None, path, pos)
        } else {
            Ok(val)
        }
    }
}

fn flow_skip(f: &FlowText, i: &mut usize) {
    loop {
        let b = f.s.as_bytes();
        while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r') {
            *i += 1;
        }
        if *i < b.len() && b[*i] == b'#' {
            while *i < b.len() && b[*i] != b'\n' {
                *i += 1;
            }
            continue;
        }
        break;
    }
}

fn flow_balanced_end(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut depth = 0i32;
    let mut started = false;
    let mut quote = 0u8;
    while i < b.len() {
        let c = b[i];
        if quote == b'"' {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if quote == b'\'' {
            if c == b'\'' {
                if b.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                quote = 0;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' | b'\'' => quote = c,
            b'#' if i == 0 || matches!(b[i - 1], b' ' | b'\t' | b'\n') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'[' | b'{' => {
                depth += 1;
                started = true;
            }
            b']' | b'}' => {
                depth -= 1;
                if started && depth == 0 {
                    return Some(i + 1);
                }
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn flow_plain_end(f: &FlowText, start: usize) -> usize {
    let b = f.s.as_bytes();
    let mut i = start;
    while i < b.len() {
        let c = b[i];
        match c {
            b',' | b']' | b'}' | b'\n' | b'\r' => break,
            b':' => {
                let next = b.get(i + 1).copied();
                if next.is_none() || matches!(next, Some(b' ' | b'\t' | b',' | b']' | b'}' | b'\n'))
                {
                    break;
                }
            }
            b'#' if i > start && matches!(b[i - 1], b' ' | b'\t') => break,
            _ => {}
        }
        i += 1;
    }
    i
}

impl Parser {
    fn flow_value(
        &mut self,
        f: &FlowText,
        i: &mut usize,
        depth: usize,
        path: &str,
    ) -> Result<Value, Fatal> {
        flow_skip(f, i);
        let mut anchor: Option<String> = None;
        let mut tag: Option<String> = None;
        loop {
            flow_skip(f, i);
            let rest = f.rest(*i);
            let first = rest.as_bytes().first().copied();
            if first == Some(b'&') {
                let len = rest[1..]
                    .find(|c: char| c.is_whitespace() || matches!(c, ',' | ']' | '}' | '[' | '{'))
                    .map(|n| n + 1)
                    .unwrap_or(rest.len());
                anchor = Some(rest[1..len].to_string());
                *i += len;
                continue;
            }
            if first == Some(b'!') {
                let len = rest
                    .find(|c: char| c.is_whitespace() || matches!(c, ',' | ']' | '}'))
                    .unwrap_or(rest.len());
                let tok = rest[..len].to_string();
                if !matches!(
                    tok.as_str(),
                    "!!str"
                        | "!!int"
                        | "!!float"
                        | "!!bool"
                        | "!!null"
                        | "!!seq"
                        | "!!map"
                        | "!!merge"
                        | "!"
                ) {
                    let pos = f.pos(*i);
                    self.diag(
                        "yaml_tag_unsupported",
                        path,
                        pos,
                        DiagLevel::Error,
                        format!("tag {tok} is not allowed in configuration"),
                    );
                }
                tag = Some(tok);
                *i += len;
                continue;
            }
            break;
        }
        flow_skip(f, i);
        let pos = f.pos(*i);
        let Some(first) = f.byte(*i) else {
            self.diag(
                "yaml_flow_syntax",
                path,
                pos,
                DiagLevel::Error,
                "unexpected end of flow collection",
            );
            return Ok(Value::Null);
        };
        let val = match first {
            b'[' => self.flow_seq(f, i, depth, path)?,
            b'{' => self.flow_map(f, i, depth, path)?,
            b'*' => {
                let rest = f.rest(*i);
                let len = rest[1..]
                    .find(|c: char| c.is_whitespace() || matches!(c, ',' | ']' | '}'))
                    .map(|n| n + 1)
                    .unwrap_or(rest.len());
                let name = rest[1..len].to_string();
                *i += len;
                self.positions.insert(path.to_string(), pos);
                if self.active.contains(&name) {
                    self.diag(
                        "yaml_alias_cycle",
                        path,
                        pos,
                        DiagLevel::Error,
                        format!("anchor {name:?} refers to itself"),
                    );
                    Value::Null
                } else {
                    match self.anchors.get(&name).cloned() {
                        Some(v) => {
                            self.register_alias_use(&v, path, pos, depth)?;
                            v
                        }
                        None => {
                            self.diag(
                                "yaml_unknown_alias",
                                path,
                                pos,
                                DiagLevel::Error,
                                format!("alias *{name} has no preceding anchor"),
                            );
                            Value::Null
                        }
                    }
                }
            }
            b'\'' | b'"' => {
                let parsed = if first == b'"' {
                    parse_double_at(f.rest(*i), 0)
                } else {
                    parse_single_at(f.rest(*i), 0)
                };
                match parsed {
                    Ok((s, end)) => {
                        *i += end;
                        self.positions.insert(path.to_string(), pos);
                        self.scalar_value(None, Some(s), tag.as_deref(), path, pos, depth)?
                    }
                    Err(e) => {
                        self.diag("yaml_unterminated_quoted", path, pos, DiagLevel::Error, e);
                        *i = f.s.len();
                        Value::Null
                    }
                }
            }
            _ => {
                let end = flow_plain_end(f, *i);
                let raw = f.rest(*i)[..end.saturating_sub(*i)].trim().to_string();
                *i = end;
                self.positions.insert(path.to_string(), pos);
                if raw.is_empty() {
                    self.node(depth, path, pos)?;
                    self.diag(
                        "yaml_flow_syntax",
                        path,
                        pos,
                        DiagLevel::Error,
                        "missing scalar value in flow collection",
                    );
                    Value::Null
                } else {
                    self.scalar_value(Some(&raw), None, tag.as_deref(), path, pos, depth)?
                }
            }
        };
        if let Some(a) = anchor {
            self.anchors.insert(a, val.clone());
        }
        Ok(val)
    }

    fn flow_seq(
        &mut self,
        f: &FlowText,
        i: &mut usize,
        depth: usize,
        path: &str,
    ) -> Result<Value, Fatal> {
        let pos = f.pos(*i);
        self.node(depth, path, pos)?;
        *i += 1;
        let mut arr = Vec::new();
        loop {
            flow_skip(f, i);
            match f.byte(*i) {
                Some(b']') => {
                    *i += 1;
                    break;
                }
                None => {
                    self.diag(
                        "yaml_flow_syntax",
                        path,
                        f.pos(*i),
                        DiagLevel::Error,
                        "unterminated flow sequence",
                    );
                    break;
                }
                _ => {}
            }
            let epath = child_index(path, arr.len());
            let epos = f.pos(*i);
            let v = self.flow_value(f, i, depth + 1, &epath)?;
            self.positions.insert(epath, epos);
            arr.push(v);
            flow_skip(f, i);
            match f.byte(*i) {
                Some(b',') => {
                    *i += 1;
                }
                Some(b']') => {
                    *i += 1;
                    break;
                }
                None => {
                    self.diag(
                        "yaml_flow_syntax",
                        path,
                        f.pos(*i),
                        DiagLevel::Error,
                        "unterminated flow sequence",
                    );
                    break;
                }
                _ => {
                    self.diag(
                        "yaml_flow_syntax",
                        path,
                        f.pos(*i),
                        DiagLevel::Error,
                        "expected a comma or closing bracket in flow sequence",
                    );
                    break;
                }
            }
        }
        Ok(Value::Array(arr))
    }

    fn flow_key(&mut self, f: &FlowText, i: &mut usize, path: &str) -> String {
        flow_skip(f, i);
        let pos = f.pos(*i);
        let Some(first) = f.byte(*i) else {
            self.diag(
                "yaml_flow_syntax",
                path,
                pos,
                DiagLevel::Error,
                "missing mapping key",
            );
            return String::new();
        };
        match first {
            b'\'' | b'"' => {
                let parsed = if first == b'"' {
                    parse_double_at(f.rest(*i), 0)
                } else {
                    parse_single_at(f.rest(*i), 0)
                };
                match parsed {
                    Ok((s, end)) => {
                        *i += end;
                        s
                    }
                    Err(e) => {
                        self.diag("yaml_unterminated_quoted", path, pos, DiagLevel::Error, e);
                        *i = f.s.len();
                        String::new()
                    }
                }
            }
            b'[' | b'{' | b'?' | b'&' | b'!' => {
                self.diag(
                    "yaml_unsupported_key",
                    path,
                    pos,
                    DiagLevel::Error,
                    "complex flow mapping keys are not supported",
                );
                // Skip to the colon or closing brace to keep parsing.
                while *i < f.s.len() && !matches!(f.s.as_bytes()[*i], b':' | b'}' | b'\n') {
                    *i += 1;
                }
                String::new()
            }
            _ => {
                let start = *i;
                let mut j = start;
                let b = f.s.as_bytes();
                while j < b.len() {
                    let c = b[j];
                    if c == b':' {
                        let next = b.get(j + 1).copied();
                        if next.is_none()
                            || matches!(next, Some(b' ' | b'\t' | b',' | b']' | b'}' | b'\n'))
                        {
                            break;
                        }
                    }
                    if matches!(c, b',' | b']' | b'}' | b'\n') {
                        break;
                    }
                    j += 1;
                }
                let raw = f.rest(start)[..j - start].trim().to_string();
                *i = j;
                match resolve_plain(&raw) {
                    Plain::Str(s) => s,
                    _ => {
                        self.diag(
                            "yaml_non_string_key",
                            path,
                            pos,
                            DiagLevel::Error,
                            "mapping key must be a string",
                        );
                        raw
                    }
                }
            }
        }
    }

    fn flow_map(
        &mut self,
        f: &FlowText,
        i: &mut usize,
        depth: usize,
        path: &str,
    ) -> Result<Value, Fatal> {
        let pos = f.pos(*i);
        self.node(depth, path, pos)?;
        *i += 1;
        let mut entries: BTreeMap<String, Value> = BTreeMap::new();
        let mut merged: BTreeMap<String, Value> = BTreeMap::new();
        loop {
            flow_skip(f, i);
            match f.byte(*i) {
                Some(b'}') => {
                    *i += 1;
                    break;
                }
                None => {
                    self.diag(
                        "yaml_flow_syntax",
                        path,
                        f.pos(*i),
                        DiagLevel::Error,
                        "unterminated flow mapping",
                    );
                    break;
                }
                _ => {}
            }
            let key_pos = f.pos(*i);
            let key = self.flow_key(f, i, path);
            flow_skip(f, i);
            let child_path = child_key(path, &key);
            self.positions.insert(child_path.clone(), key_pos);
            let v = if f.byte(*i) == Some(b':') {
                *i += 1;
                flow_skip(f, i);
                match f.byte(*i) {
                    Some(b',') | Some(b'}') | None => {
                        self.node(depth + 1, &child_path, key_pos)?;
                        self.diag(
                            "yaml_null_value",
                            &child_path,
                            key_pos,
                            DiagLevel::Warning,
                            "flow mapping value is missing (null)",
                        );
                        Value::Null
                    }
                    _ => self.flow_value(f, i, depth + 1, &child_path)?,
                }
            } else {
                self.node(depth + 1, &child_path, key_pos)?;
                self.diag(
                    "yaml_null_value",
                    &child_path,
                    key_pos,
                    DiagLevel::Warning,
                    "flow mapping value is missing (null)",
                );
                Value::Null
            };
            if key == "<<" {
                self.apply_block_merge(&v, key_pos, &entries, &mut merged, path);
            } else {
                match entries.entry(key) {
                    std::collections::btree_map::Entry::Occupied(occupied) => {
                        let duplicate = occupied.key().clone();
                        self.diag(
                            "yaml_duplicate_key",
                            &child_path,
                            key_pos,
                            DiagLevel::Error,
                            format!("duplicate mapping key {duplicate:?}"),
                        );
                    }
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        if slot.key().is_empty() {
                            self.diag(
                                "yaml_empty_key",
                                path,
                                key_pos,
                                DiagLevel::Error,
                                "mapping key must not be empty",
                            );
                        }
                        slot.insert(v);
                    }
                }
            }
            flow_skip(f, i);
            match f.byte(*i) {
                Some(b',') => {
                    *i += 1;
                }
                Some(b'}') => {
                    *i += 1;
                    break;
                }
                None => {
                    self.diag(
                        "yaml_flow_syntax",
                        path,
                        f.pos(*i),
                        DiagLevel::Error,
                        "unterminated flow mapping",
                    );
                    break;
                }
                _ => {
                    self.diag(
                        "yaml_flow_syntax",
                        path,
                        f.pos(*i),
                        DiagLevel::Error,
                        "expected a comma or closing brace in flow mapping",
                    );
                    break;
                }
            }
        }
        let mut map = Map::new();
        for (k, v) in merged {
            if !entries.contains_key(&k) {
                map.insert(k, v);
            }
        }
        for (k, v) in entries {
            map.insert(k, v);
        }
        Ok(Value::Object(map))
    }
}
