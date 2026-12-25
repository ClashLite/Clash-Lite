//! 流式（flow）语法解析：FlowText、括号平衡扫描与 Parser 的流式值解析。

use super::scalar::{Plain, parse_double_at, parse_single_at, resolve_plain};
use super::{DiagLevel, Fatal, Parser, Position, child_index, child_key};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub(super) struct FlowText {
    pub(super) s: String,
    pub(super) line: usize,
    pub(super) col: usize,
}

impl FlowText {
    pub(super) fn pos(&self, idx: usize) -> Position {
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

pub(super) fn flow_balanced_end(s: &str) -> Option<usize> {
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
    pub(super) fn flow_value(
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

#[cfg(test)]
mod tests {
    use super::super::{Limits, ParsedDoc};
    use super::*;

    fn parse(src: &str) -> ParsedDoc {
        super::super::parse_with(src, Limits::default())
    }

    fn has_code(doc: &ParsedDoc, code: &str) -> bool {
        doc.diagnostics.iter().any(|d| d.code == code)
    }

    fn text(s: &str) -> FlowText {
        FlowText {
            s: s.to_string(),
            line: 1,
            col: 1,
        }
    }

    #[test]
    fn balanced_end_nested_and_quoted_brackets() {
        let nested = "[1, [2], {a: b}]";
        assert_eq!(flow_balanced_end(nested), Some(nested.len()));
        let quoted = "['}', \"{\"]";
        assert_eq!(flow_balanced_end(quoted), Some(quoted.len()));
        assert_eq!(flow_balanced_end("[1] tail"), Some(3));
        assert_eq!(flow_balanced_end("[1, # ]\n 2]"), Some(11));
    }

    #[test]
    fn balanced_end_unterminated_and_stray_closer() {
        assert_eq!(flow_balanced_end(""), None);
        assert_eq!(flow_balanced_end("abc"), None);
        assert_eq!(flow_balanced_end("[1,"), None);
        assert_eq!(flow_balanced_end("]"), None);
        // 任意闭合括号都减少深度，平衡扫描本身不区分 ] 与 }。
        assert_eq!(flow_balanced_end("[1}"), Some(3));
        assert_eq!(flow_balanced_end("{a: [1, 2}"), None);
        assert_eq!(flow_balanced_end("{a: [1, 2}}"), Some(11));
    }

    #[test]
    fn flow_skip_whitespace_and_comment() {
        let f = text(" \t # note\n  x");
        let mut i = 0;
        flow_skip(&f, &mut i);
        assert_eq!(i, 12);
        assert_eq!(f.byte(i), Some(b'x'));

        let plain = text("x ");
        let mut j = 0;
        flow_skip(&plain, &mut j);
        assert_eq!(j, 0);
    }

    #[test]
    fn flow_plain_end_boundaries() {
        assert_eq!(flow_plain_end(&text("a: b"), 0), 1);
        assert_eq!(flow_plain_end(&text("x:y, z"), 0), 3);
        assert_eq!(flow_plain_end(&text("a # c"), 0), 2);
        assert_eq!(flow_plain_end(&text("a#c"), 0), 3);
        assert_eq!(flow_plain_end(&text("a]"), 0), 1);
        assert_eq!(flow_plain_end(&text("a:"), 0), 1);
        assert_eq!(flow_plain_end(&text("a\nb"), 0), 1);
    }

    #[test]
    fn flow_text_position_and_accessors() {
        let f = FlowText {
            s: "ab\ncd".to_string(),
            line: 3,
            col: 5,
        };
        assert_eq!(f.pos(0), Position { line: 3, column: 5 });
        assert_eq!(f.pos(2), Position { line: 3, column: 7 });
        assert_eq!(f.pos(3), Position { line: 4, column: 1 });
        assert_eq!(f.pos(5), Position { line: 4, column: 3 });
        assert_eq!(f.pos(99), Position { line: 4, column: 3 });
        assert_eq!(f.rest(3), "cd");
        assert_eq!(f.rest(99), "");
        assert_eq!(f.byte(99), None);
    }

    #[test]
    fn flow_nested_collections_and_quoted_keys() {
        let doc = parse("a: [1, [2, 3], {b: c, 'k:1': \"v\"}]\n");
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        let a = &doc.value.clone().unwrap()["a"];
        assert_eq!(a[0], serde_json::json!(1));
        assert_eq!(a[1], serde_json::json!([2, 3]));
        assert_eq!(a[2]["b"], serde_json::json!("c"));
        assert_eq!(a[2]["k:1"], serde_json::json!("v"));
    }

    #[test]
    fn flow_empty_collections_and_trailing_commas() {
        let doc = parse("a: []\nb: {}\nc: [1, 2,]\nd: {x: 1,}\n");
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        let v = doc.value.clone().unwrap();
        assert_eq!(v["a"], serde_json::json!([]));
        assert_eq!(v["b"], serde_json::json!({}));
        assert_eq!(v["c"], serde_json::json!([1, 2]));
        assert_eq!(v["d"], serde_json::json!({"x": 1}));
    }

    #[test]
    fn flow_multiline_and_comment_inside() {
        let doc = parse("a: [1, # note\n  2]\n");
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        assert_eq!(doc.value.clone().unwrap()["a"], serde_json::json!([1, 2]));

        let doc = parse("a: [\n  1,\n  2,\n]\n");
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        assert_eq!(doc.value.clone().unwrap()["a"], serde_json::json!([1, 2]));
    }

    #[test]
    fn flow_mismatched_and_extra_closers_are_errors() {
        let doc = parse("a: [1, 2}\n");
        assert!(has_code(&doc, "yaml_flow_syntax"), "{:?}", doc.diagnostics);
        assert!(doc.value.is_none());

        let doc = parse("a: [1]]\n");
        assert!(
            has_code(&doc, "yaml_trailing_content"),
            "{:?}",
            doc.diagnostics
        );
        assert!(doc.value.is_none());
    }

    #[test]
    fn flow_unterminated_and_missing_comma_are_errors() {
        let doc = parse("a: [1, 2\n");
        assert!(
            has_code(&doc, "yaml_flow_unterminated"),
            "{:?}",
            doc.diagnostics
        );

        let doc = parse("a: ['x' 'y']\n");
        assert!(has_code(&doc, "yaml_flow_syntax"), "{:?}", doc.diagnostics);

        let doc = parse("a: {x: 1 y: 2}\n");
        assert!(has_code(&doc, "yaml_flow_syntax"), "{:?}", doc.diagnostics);
    }

    #[test]
    fn flow_duplicate_and_bad_keys() {
        let doc = parse("a: {x: 1, x: 2}\n");
        assert!(
            has_code(&doc, "yaml_duplicate_key"),
            "{:?}",
            doc.diagnostics
        );

        let doc = parse("a: {1: x}\n");
        assert!(
            has_code(&doc, "yaml_non_string_key"),
            "{:?}",
            doc.diagnostics
        );

        let doc = parse("a: {: 1}\n");
        assert!(has_code(&doc, "yaml_empty_key"), "{:?}", doc.diagnostics);
    }

    #[test]
    fn flow_missing_value_is_null_warning() {
        for src in ["a: {x:}\n", "a: {x}\n"] {
            let doc = parse(src);
            assert!(!doc.has_errors(), "{src}: {:?}", doc.diagnostics);
            assert!(has_code(&doc, "yaml_null_value"), "{src}");
            assert_eq!(
                doc.value.clone().unwrap()["a"]["x"],
                serde_json::Value::Null,
                "{src}"
            );
        }
    }

    #[test]
    fn flow_anchor_alias_and_unknown_alias() {
        let doc = parse("a: [&x 1, *x]\n");
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        assert_eq!(doc.value.clone().unwrap()["a"], serde_json::json!([1, 1]));

        let doc = parse("a: [*nope]\n");
        assert!(
            has_code(&doc, "yaml_unknown_alias"),
            "{:?}",
            doc.diagnostics
        );
    }

    #[test]
    fn flow_depth_limit_still_applies() {
        let limits = Limits {
            max_depth: 2,
            ..Limits::default()
        };
        let doc = super::super::parse_with("a: [[[[1]]]]\n", limits);
        assert!(has_code(&doc, "yaml_limit_depth"), "{:?}", doc.diagnostics);
    }
}
