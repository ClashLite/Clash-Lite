//! 标量与行内词法辅助：引号解析、注释截断、映射冒号定位与 plain 标量类型推断。

/// Returns the byte offset of the mapping colon, if this content is a mapping entry.
#[optimize(speed)]
pub(super) fn mapping_colon(content: &str) -> Option<usize> {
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

#[optimize(speed)]
pub(super) fn strip_comment(s: &str) -> &str {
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

#[optimize(speed)]
pub(super) fn parse_single_at(s: &str, start: usize) -> Result<(String, usize), String> {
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

#[optimize(speed)]
pub(super) fn parse_double_at(s: &str, start: usize) -> Result<(String, usize), String> {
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
pub(super) enum Plain {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    Float(f64),
    NonFinite,
    Str(String),
}

#[optimize(speed)]
pub(super) fn resolve_plain(raw: &str) -> Plain {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_quoted_doubled_quote_and_empty() {
        assert_eq!(parse_single_at("'it''s'", 0), Ok(("it's".to_string(), 7)));
        assert_eq!(parse_single_at("''", 0), Ok((String::new(), 2)));
        assert_eq!(parse_single_at("'a' tail", 0), Ok(("a".to_string(), 3)));
    }

    #[test]
    fn single_quoted_folds_newline_and_rejects_unterminated() {
        assert_eq!(parse_single_at("'a\n  b'", 0), Ok(("a b".to_string(), 7)));
        assert_eq!(
            parse_single_at("'abc", 0),
            Err("unterminated single-quoted scalar".to_string())
        );
        assert_eq!(
            parse_single_at("abc", 0),
            Err("expected single quote".to_string())
        );
        assert_eq!(
            parse_single_at("'a", 5),
            Err("expected single quote".to_string())
        );
    }

    #[test]
    fn double_quoted_escapes_and_hex() {
        assert_eq!(
            parse_double_at(r#""a\n\t\"\\""#, 0),
            Ok(("a\n\t\"\\".to_string(), 11))
        );
        assert_eq!(parse_double_at(r#""\x41é""#, 0), Ok(("Aé".to_string(), 8)));
        assert_eq!(parse_double_at(r#""\u00e9""#, 0), Ok(("é".to_string(), 8)));
        assert_eq!(parse_double_at("\"\"", 0), Ok((String::new(), 2)));
    }

    #[test]
    fn double_quoted_line_continuation_and_folding() {
        // 反斜杠换行吞掉续行空白且不产生空格；裸换行折叠为单个空格。
        assert_eq!(
            parse_double_at("\"a\\\n  b\"", 0),
            Ok(("ab".to_string(), 8))
        );
        assert_eq!(parse_double_at("\"a\n b\"", 0), Ok(("a b".to_string(), 6)));
    }

    #[test]
    fn double_quoted_rejects_bad_input() {
        assert_eq!(
            parse_double_at("\"abc", 0),
            Err("unterminated double-quoted scalar".to_string())
        );
        assert_eq!(
            parse_double_at("abc", 0),
            Err("expected double quote".to_string())
        );
        assert!(parse_double_at(r#""\q""#, 0).is_err());
        assert!(parse_double_at(r#""\xZZ""#, 0).is_err());
        assert!(parse_double_at(r#""\x4""#, 0).is_err());
        assert!(parse_double_at("\"\\", 0).is_err());
    }

    #[test]
    fn strip_comment_respects_quotes_and_preceding_space() {
        assert_eq!(strip_comment("a: 1 # note"), "a: 1");
        assert_eq!(strip_comment("a: '#x' # note"), "a: '#x'");
        assert_eq!(strip_comment(r##"a: "#x" # note"##), r##"a: "#x""##);
        assert_eq!(strip_comment("a#b"), "a#b");
        assert_eq!(strip_comment("# whole"), "");
        assert_eq!(strip_comment("a: 1  "), "a: 1");
        assert_eq!(strip_comment(r##""a\"#b" # c"##), r##""a\"#b""##);
    }

    #[test]
    fn mapping_colon_plain_and_quoted_keys() {
        assert_eq!(mapping_colon("a: 1"), Some(1));
        assert_eq!(mapping_colon("a:"), Some(1));
        assert_eq!(mapping_colon("a:\t1"), Some(1));
        assert_eq!(mapping_colon("'a:b': 1"), Some(5));
        assert_eq!(mapping_colon("\"a: b\": 1"), Some(6));
        assert_eq!(mapping_colon("key : value"), Some(4));
    }

    #[test]
    fn mapping_colon_rejects_non_mapping() {
        assert_eq!(mapping_colon("a:1"), None);
        assert_eq!(mapping_colon("http://example"), None);
        assert_eq!(mapping_colon("- item"), None);
        assert_eq!(mapping_colon("[a: b]"), None);
        assert_eq!(mapping_colon("{a: b}"), None);
        assert_eq!(mapping_colon(""), None);
        assert_eq!(mapping_colon("a # b: c"), None);
        assert_eq!(mapping_colon("'unterminated: 1"), None);
    }

    #[test]
    fn resolve_plain_null_and_bool() {
        for raw in ["", "~", "null", "Null", "NULL", "  null  "] {
            assert_eq!(resolve_plain(raw), Plain::Null, "raw={raw:?}");
        }
        assert_eq!(resolve_plain("true"), Plain::Bool(true));
        assert_eq!(resolve_plain("TRUE"), Plain::Bool(true));
        assert_eq!(resolve_plain("False"), Plain::Bool(false));
        assert_eq!(resolve_plain("yes"), Plain::Str("yes".to_string()));
    }

    #[test]
    fn resolve_plain_integers_and_overflow_boundary() {
        assert_eq!(resolve_plain("42"), Plain::Number(42i64.into()));
        assert_eq!(resolve_plain("-7"), Plain::Number((-7i64).into()));
        assert_eq!(resolve_plain("+7"), Plain::Number(7i64.into()));
        assert_eq!(resolve_plain(" 42 "), Plain::Number(42i64.into()));
        // 超出 i64/u64 的纯数字串保持字符串，不被当作浮点。
        assert_eq!(
            resolve_plain("99999999999999999999999"),
            Plain::Str("99999999999999999999999".to_string())
        );
        assert_eq!(resolve_plain("1_000"), Plain::Str("1_000".to_string()));
    }

    #[test]
    fn resolve_plain_floats_and_non_finite() {
        assert_eq!(resolve_plain("1.5"), Plain::Float(1.5));
        assert_eq!(resolve_plain("-0.25"), Plain::Float(-0.25));
        assert_eq!(resolve_plain("1e3"), Plain::Float(1000.0));
        assert_eq!(resolve_plain("5."), Plain::Float(5.0));
        assert_eq!(resolve_plain(".inf"), Plain::NonFinite);
        assert_eq!(resolve_plain("-.inf"), Plain::NonFinite);
        assert_eq!(resolve_plain(".NaN"), Plain::NonFinite);
    }

    #[test]
    fn resolve_plain_lookalikes_stay_strings() {
        assert_eq!(resolve_plain(".5"), Plain::Str(".5".to_string()));
        assert_eq!(resolve_plain("1.2.3"), Plain::Str("1.2.3".to_string()));
        assert_eq!(resolve_plain("NaN"), Plain::Str("NaN".to_string()));
        assert_eq!(
            resolve_plain("hello world"),
            Plain::Str("hello world".to_string())
        );
        assert_eq!(resolve_plain("12a"), Plain::Str("12a".to_string()));
    }
}
