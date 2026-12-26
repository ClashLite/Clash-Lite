use super::JsError;

#[derive(Clone, Debug)]
pub(super) enum TokenKind {
    Ident(String),
    Number(f64),
    Str(String),
    Punct(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
pub(super) struct Token {
    pub(super) kind: TokenKind,
    pub(super) line: u32,
    pub(super) column: u32,
}

#[optimize(speed)]
fn matches_at(chars: &[char], at: usize, text: &str) -> bool {
    text.chars()
        .enumerate()
        .all(|(offset, ch)| chars.get(at + offset).copied() == Some(ch))
}

const PUNCTS: &[&str] = &[
    "===", "!==", ">>>", "**=", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&", "||",
    "??", "++", "--", "+=", "-=", "*=", "/=", "%=", "**", "?.", "...", "<<", ">>", "{", "}", "[",
    "]", "(", ")", ";", ",", ".", ":", "?", "+", "-", "*", "/", "%", "!", "<", ">", "=", "&", "|",
    "^", "~",
];

#[optimize(speed)]
pub(super) fn lex(source: &str) -> Result<Vec<Token>, JsError> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut column = 1u32;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\n' {
            i += 1;
            line = line.saturating_add(1);
            column = 1;
            continue;
        }
        if ch == ' ' || ch == '\t' || ch == '\r' || ch == '\u{feff}' {
            i += 1;
            column += 1;
            continue;
        }
        if ch == '/' && matches_at(&chars, i, "//") {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                column += 1;
            }
            continue;
        }
        if ch == '/' && matches_at(&chars, i, "/*") {
            let start_line = line;
            let start_col = column;
            i += 2;
            column += 2;
            let mut closed = false;
            while i < chars.len() {
                if matches_at(&chars, i, "*/") {
                    i += 2;
                    column += 2;
                    closed = true;
                    break;
                }
                if chars[i] == '\n' {
                    line = line.saturating_add(1);
                    column = 1;
                } else {
                    column += 1;
                }
                i += 1;
            }
            if !closed {
                return Err(JsError::new(
                    "syntax_error",
                    "unterminated block comment",
                    start_line,
                    start_col,
                ));
            }
            continue;
        }
        let start_line = line;
        let start_col = column;
        if ch == '~' && false {
            unreachable!();
        }
        if ch == '\u{0060}' {
            return Err(JsError::new(
                "unsupported_syntax",
                "template literals are not supported; use string concatenation",
                start_line,
                start_col,
            ));
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += 1;
            column += 1;
            let mut out = String::new();
            let mut closed = false;
            while i < chars.len() {
                let c = chars[i];
                if c == quote {
                    i += 1;
                    column += 1;
                    closed = true;
                    break;
                }
                if c == '\n' || c == '\r' {
                    return Err(JsError::new(
                        "syntax_error",
                        "unterminated string literal",
                        start_line,
                        start_col,
                    ));
                }
                if c == '\\' {
                    i += 1;
                    column += 1;
                    if i >= chars.len() {
                        return Err(JsError::new(
                            "syntax_error",
                            "unterminated string escape",
                            start_line,
                            start_col,
                        ));
                    }
                    let esc = chars[i];
                    i += 1;
                    column += 1;
                    match esc {
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'v' => out.push('\u{b}'),
                        '0' => out.push('\0'),
                        '\\' => out.push('\\'),
                        '\'' => out.push('\''),
                        '"' => out.push('"'),
                        'x' => {
                            let value =
                                read_hex(&chars, &mut i, &mut column, 2).ok_or_else(|| {
                                    JsError::new(
                                        "syntax_error",
                                        "invalid hex escape",
                                        start_line,
                                        start_col,
                                    )
                                })?;
                            out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                        }
                        'u' => {
                            let value =
                                read_hex(&chars, &mut i, &mut column, 4).ok_or_else(|| {
                                    JsError::new(
                                        "syntax_error",
                                        "invalid unicode escape",
                                        start_line,
                                        start_col,
                                    )
                                })?;
                            out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                        }
                        '\n' => {
                            line = line.saturating_add(1);
                            column = 1;
                        }
                        other => out.push(other),
                    }
                    continue;
                }
                out.push(c);
                i += 1;
                column += 1;
            }
            if !closed {
                return Err(JsError::new(
                    "syntax_error",
                    "unterminated string literal",
                    start_line,
                    start_col,
                ));
            }
            tokens.push(Token {
                kind: TokenKind::Str(out),
                line: start_line,
                column: start_col,
            });
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let mut number_text = String::new();
            if ch == '0' && chars.get(i + 1).is_some_and(|c| *c == 'x' || *c == 'X') {
                i += 2;
                column += 2;
                let digits_start = i;
                while i < chars.len() && chars[i].is_ascii_hexdigit() {
                    number_text.push(chars[i]);
                    i += 1;
                    column += 1;
                }
                if i == digits_start {
                    return Err(JsError::new(
                        "syntax_error",
                        "invalid hexadecimal literal",
                        start_line,
                        start_col,
                    ));
                }
                let value = u64::from_str_radix(&number_text, 16)
                    .map(|v| v as f64)
                    .map_err(|_| {
                        JsError::new(
                            "syntax_error",
                            "invalid hexadecimal literal",
                            start_line,
                            start_col,
                        )
                    })?;
                if !value.is_finite() {
                    return Err(JsError::new(
                        "range_error",
                        "number is not finite",
                        start_line,
                        start_col,
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::Number(value),
                    line: start_line,
                    column: start_col,
                });
                continue;
            }
            while i < chars.len() && chars[i].is_ascii_digit() {
                number_text.push(chars[i]);
                i += 1;
                column += 1;
            }
            if i < chars.len() && chars[i] == '.' {
                number_text.push('.');
                i += 1;
                column += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    number_text.push(chars[i]);
                    i += 1;
                    column += 1;
                }
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                number_text.push(chars[i]);
                i += 1;
                column += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    number_text.push(chars[i]);
                    i += 1;
                    column += 1;
                }
                let exp_start = i;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    number_text.push(chars[i]);
                    i += 1;
                    column += 1;
                }
                if i == exp_start {
                    return Err(JsError::new(
                        "syntax_error",
                        "invalid exponent",
                        start_line,
                        start_col,
                    ));
                }
            }
            if i < chars.len() && (chars[i].is_alphabetic() || chars[i] == '_' || chars[i] == '$') {
                return Err(JsError::new(
                    "syntax_error",
                    "invalid number literal",
                    start_line,
                    start_col,
                ));
            }
            let value: f64 = number_text.parse().map_err(|_| {
                JsError::new(
                    "syntax_error",
                    "invalid number literal",
                    start_line,
                    start_col,
                )
            })?;
            if !value.is_finite() {
                return Err(JsError::new(
                    "range_error",
                    "number is not finite",
                    start_line,
                    start_col,
                ));
            }
            tokens.push(Token {
                kind: TokenKind::Number(value),
                line: start_line,
                column: start_col,
            });
            continue;
        }
        if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let mut out = String::new();
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                out.push(chars[i]);
                i += 1;
                column += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Ident(out),
                line: start_line,
                column: start_col,
            });
            continue;
        }
        let mut found = None;
        for punct in PUNCTS {
            if matches_at(&chars, i, punct) {
                found = Some(*punct);
                break;
            }
        }
        if let Some(punct) = found {
            i += punct.chars().count();
            column += punct.chars().count() as u32;
            tokens.push(Token {
                kind: TokenKind::Punct(punct),
                line: start_line,
                column: start_col,
            });
            continue;
        }
        return Err(JsError::new(
            "syntax_error",
            "unexpected character in script",
            start_line,
            start_col,
        ));
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
        column,
    });
    Ok(tokens)
}

fn read_hex(chars: &[char], i: &mut usize, column: &mut u32, count: usize) -> Option<u32> {
    let mut value = 0u32;
    for _ in 0..count {
        let digit = chars.get(*i)?.to_digit(16)?;
        value = value * 16 + digit;
        *i += 1;
        *column += 1;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::{TokenKind, lex};

    fn puncts(source: &str) -> Vec<&'static str> {
        lex(source)
            .expect("source should lex")
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Punct(punct) => Some(punct),
                _ => None,
            })
            .collect()
    }

    fn numbers(source: &str) -> Vec<f64> {
        lex(source)
            .expect("source should lex")
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Number(value) => Some(value),
                _ => None,
            })
            .collect()
    }

    fn assert_error(source: &str, code: &str, message: &str, line: u32, column: u32) {
        let error = lex(source).expect_err("source should not lex");
        assert_eq!(
            (error.code, error.message, error.line, error.column),
            (code, message, line, column),
            "source: {source:?}"
        );
    }

    #[test]
    fn lexes_identifiers_numbers_and_positions() {
        let tokens = lex("let total_1 = 0x10 + 1.5e2;").expect("source should lex");
        assert_eq!(tokens.len(), 8);
        assert!(matches!(&tokens[0].kind, TokenKind::Ident(name) if name == "let"));
        assert_eq!((tokens[0].line, tokens[0].column), (1, 1));
        assert!(matches!(&tokens[1].kind, TokenKind::Ident(name) if name == "total_1"));
        assert_eq!((tokens[1].line, tokens[1].column), (1, 5));
        assert!(matches!(&tokens[2].kind, TokenKind::Punct("=")));
        assert_eq!((tokens[2].line, tokens[2].column), (1, 13));
        assert!(matches!(&tokens[3].kind, TokenKind::Number(value) if *value == 16.0));
        assert_eq!((tokens[3].line, tokens[3].column), (1, 15));
        assert!(matches!(&tokens[4].kind, TokenKind::Punct("+")));
        assert!(matches!(&tokens[5].kind, TokenKind::Number(value) if *value == 150.0));
        assert_eq!((tokens[5].line, tokens[5].column), (1, 22));
        assert!(matches!(&tokens[6].kind, TokenKind::Punct(";")));
        // `$`, `_` and non-ASCII alphabetic characters continue an identifier.
        let tokens = lex("$caf\u{e9}_9 \u{53d8}\u{91cf}").expect("source should lex");
        assert!(matches!(&tokens[0].kind, TokenKind::Ident(name) if name == "$caf\u{e9}_9"));
        assert!(matches!(&tokens[1].kind, TokenKind::Ident(name) if name == "\u{53d8}\u{91cf}"));
    }

    #[test]
    fn lexes_number_forms() {
        assert_eq!(
            numbers("42 0XFF 0xff .5 5. 1e-2 1E+3"),
            vec![42.0, 255.0, 255.0, 0.5, 5.0, 0.01, 1000.0]
        );
    }

    #[test]
    fn lexes_multi_character_operators_by_longest_match() {
        assert_eq!(
            puncts("a===b!==c>>>d**=e&&=f||=g??=h=>i++j--k?.l...m<<n>>o**p"),
            vec![
                "===", "!==", ">>>", "**=", "&&=", "||=", "??=", "=>", "++", "--", "?.", "...",
                "<<", ">>", "**",
            ]
        );
        assert_eq!(
            puncts("a==b<=c>=d&&e||f??g+=h"),
            vec!["==", "<=", ">=", "&&", "||", "??", "+=",]
        );
    }

    #[test]
    fn skips_line_and_block_comments_and_tracks_lines() {
        let tokens = lex("// lead\nlet /* mid\nblock */ x = 1; // end").expect("source should lex");
        assert_eq!(tokens.len(), 6);
        assert!(matches!(&tokens[0].kind, TokenKind::Ident(name) if name == "let"));
        assert_eq!((tokens[0].line, tokens[0].column), (2, 1));
        assert!(matches!(&tokens[1].kind, TokenKind::Ident(name) if name == "x"));
        assert_eq!((tokens[1].line, tokens[1].column), (3, 10));
        assert!(matches!(&tokens[2].kind, TokenKind::Punct("=")));
        assert!(matches!(&tokens[3].kind, TokenKind::Number(value) if *value == 1.0));
        assert!(matches!(&tokens[5].kind, TokenKind::Eof));
        // A line comment may run to the end of input without a newline.
        let tokens = lex("x // tail").expect("source should lex");
        assert_eq!(tokens.len(), 2);
        assert!(matches!(&tokens[1].kind, TokenKind::Eof));
    }

    #[test]
    fn lexes_string_escapes_including_hex_and_unicode() {
        let tokens = lex("\"a\\n\\t\\x41\\u0042\\u00E9\\\\\\\"\\'\"").expect("source should lex");
        assert!(matches!(&tokens[0].kind, TokenKind::Str(value) if value == "a\n\tAB\u{e9}\\\"'"));
        assert_eq!((tokens[0].line, tokens[0].column), (1, 1));

        let tokens = lex("'\\0\\b\\f\\v\\r\\x4a'").expect("source should lex");
        assert!(
            matches!(&tokens[0].kind, TokenKind::Str(value) if value == "\0\u{8}\u{c}\u{b}\rJ")
        );

        let tokens = lex("'it\\'s' \"say \\\"hi\\\"\"").expect("source should lex");
        assert!(matches!(&tokens[0].kind, TokenKind::Str(value) if value == "it's"));
        assert!(matches!(&tokens[1].kind, TokenKind::Str(value) if value == "say \"hi\""));
        assert_eq!((tokens[1].line, tokens[1].column), (1, 9));
    }

    #[test]
    fn lexes_string_line_continuation_and_following_line() {
        let tokens = lex("\"a\\\nb\" c").expect("source should lex");
        assert!(matches!(&tokens[0].kind, TokenKind::Str(value) if value == "ab"));
        assert!(matches!(&tokens[1].kind, TokenKind::Ident(name) if name == "c"));
        assert_eq!((tokens[1].line, tokens[1].column), (2, 4));
    }

    #[test]
    fn rejects_unterminated_strings_at_their_start() {
        assert_error(
            "let s = \"abc",
            "syntax_error",
            "unterminated string literal",
            1,
            9,
        );
        assert_error(
            "\"abc\ndef\"",
            "syntax_error",
            "unterminated string literal",
            1,
            1,
        );
        assert_error(
            "\n  'abc",
            "syntax_error",
            "unterminated string literal",
            2,
            3,
        );
        assert_error(
            "\"abc\\",
            "syntax_error",
            "unterminated string escape",
            1,
            1,
        );
    }

    #[test]
    fn rejects_unterminated_block_comment_at_its_start() {
        assert_error(
            "let x; /* abc\ndef",
            "syntax_error",
            "unterminated block comment",
            1,
            8,
        );
        assert_error("\n/*", "syntax_error", "unterminated block comment", 2, 1);
    }

    #[test]
    fn rejects_invalid_hex_and_unicode_escapes_at_the_string_start() {
        assert_error("\"\\xG1\"", "syntax_error", "invalid hex escape", 1, 1);
        assert_error("\"\\x1\"", "syntax_error", "invalid hex escape", 1, 1);
        assert_error(
            "\"\\u12G4\"",
            "syntax_error",
            "invalid unicode escape",
            1,
            1,
        );
        assert_error("\"\\u123\"", "syntax_error", "invalid unicode escape", 1, 1);
        assert_error(
            "\n\"\\uZZZZ\"",
            "syntax_error",
            "invalid unicode escape",
            2,
            1,
        );
    }

    #[test]
    fn rejects_unexpected_characters_and_template_literals() {
        assert_error(
            "let @ = 1;",
            "syntax_error",
            "unexpected character in script",
            1,
            5,
        );
        assert_error(
            "\n\n  #",
            "syntax_error",
            "unexpected character in script",
            3,
            3,
        );
        assert_error(
            "let s = `x`;",
            "unsupported_syntax",
            "template literals are not supported; use string concatenation",
            1,
            9,
        );
    }

    #[test]
    fn rejects_invalid_number_literals() {
        assert_error("0x;", "syntax_error", "invalid hexadecimal literal", 1, 1);
        assert_error("0xZ", "syntax_error", "invalid hexadecimal literal", 1, 1);
        assert_error("1e;", "syntax_error", "invalid exponent", 1, 1);
        assert_error("1e+", "syntax_error", "invalid exponent", 1, 1);
        assert_error("12abc", "syntax_error", "invalid number literal", 1, 1);
        assert_error("\n999e999", "range_error", "number is not finite", 2, 1);
    }
}
