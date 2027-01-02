//! Bounded regular-expression wrapper for node filters backed by the official
//! `regex` crate. Preserves the crate's pattern length, nesting, repetition,
//! and syntax-subset bounds (`MAX_PATTERN_CHARS`, `MAX_PROGRAM_STATES`) while
//! delegating compilation and linear-time execution to `regex::Regex`.

pub const MAX_PATTERN_CHARS: usize = 256;
pub const MAX_PROGRAM_STATES: usize = 2048;
const MAX_REPEAT: usize = 100;
const MAX_DEPTH: usize = 16;
const MAX_GROUPS: usize = 64;
const MAX_COMPILED_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexError {
    pub code: &'static str,
    pub position: usize,
}

impl RegexError {
    fn new(code: &'static str, position: usize) -> Self {
        Self { code, position }
    }
}

#[derive(Clone, Debug)]
pub struct Regex(regex::Regex);

impl Regex {
    pub fn compile(pattern: &str) -> Result<Self, RegexError> {
        if pattern.trim().is_empty() {
            return Err(RegexError::new("regex_empty", 0));
        }
        if pattern.chars().count() > MAX_PATTERN_CHARS {
            return Err(RegexError::new("regex_too_long", MAX_PATTERN_CHARS));
        }
        preflight(pattern)?;
        let re = regex::RegexBuilder::new(pattern)
            .nest_limit(MAX_DEPTH as u32)
            .size_limit(MAX_COMPILED_BYTES)
            .build()
            .map_err(|err| map_compile_error(pattern, err))?;
        Ok(Self(re))
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.0.is_match(text)
    }
}

fn preflight(pattern: &str) -> Result<(), RegexError> {
    let chars: Vec<char> = pattern.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut depth = 0usize;
    let mut groups = 0usize;
    let mut in_class = false;
    let mut class_start = 0usize;

    while i < len {
        let ch = chars[i];
        if in_class {
            match ch {
                '\\' => {
                    check_escape(&chars, i, true)?;
                    i += 2;
                    continue;
                }
                '[' => return Err(RegexError::new("regex_unsupported", i)),
                ']' => {
                    in_class = false;
                    i += 1;
                    continue;
                }
                _ => {
                    if i + 2 < len && chars[i + 1] == '-' && chars[i + 2] != ']' {
                        if ch > chars[i + 2] {
                            return Err(RegexError::new("regex_invalid", i));
                        }
                        i += 3;
                        continue;
                    }
                    i += 1;
                    continue;
                }
            }
        }

        match ch {
            '\\' => {
                check_escape(&chars, i, false)?;
                i += 2;
            }
            '[' => {
                in_class = true;
                class_start = i;
                i += 1;
                if i < len && chars[i] == '^' {
                    i += 1;
                }
                if i < len && chars[i] == ']' {
                    i += 1;
                }
            }
            '(' => {
                depth += 1;
                groups += 1;
                if depth > MAX_DEPTH || groups > MAX_GROUPS {
                    return Err(RegexError::new("regex_too_complex", i));
                }
                if i + 1 < len && chars[i + 1] == '?' {
                    if i + 2 < len && chars[i + 2] == ':' {
                        i += 3;
                    } else {
                        return Err(RegexError::new("regex_unsupported", i + 1));
                    }
                } else {
                    i += 1;
                }
            }
            ')' => {
                if depth == 0 {
                    return Err(RegexError::new("regex_invalid", i));
                }
                depth -= 1;
                i += 1;
            }
            '{' => {
                let start = i;
                i = check_counted_repeat(&chars, start)?;
            }
            '*' | '+' | '?' if i == 0 => {
                return Err(RegexError::new("regex_invalid", i));
            }
            _ => i += 1,
        }
    }

    if in_class {
        return Err(RegexError::new("regex_invalid", class_start));
    }
    if depth != 0 {
        return Err(RegexError::new("regex_invalid", len));
    }
    Ok(())
}

fn check_escape(chars: &[char], pos: usize, in_class: bool) -> Result<(), RegexError> {
    let Some(&next) = chars.get(pos + 1) else {
        return Err(RegexError::new("regex_invalid", pos));
    };
    let ok = match next {
        'd' | 'D' | 'w' | 'W' | 's' | 'S' | 'n' | 'r' | 't' => true,
        '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|' => true,
        '-' if in_class => true,
        '1'..='9' => return Err(RegexError::new("regex_unsupported", pos)),
        _ => return Err(RegexError::new("regex_unsupported", pos)),
    };
    if ok {
        Ok(())
    } else {
        Err(RegexError::new("regex_unsupported", pos))
    }
}

fn check_counted_repeat(chars: &[char], start: usize) -> Result<usize, RegexError> {
    let mut i = start + 1;
    let min_start = i;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    if i == min_start {
        return Err(RegexError::new("regex_invalid", start));
    }
    let min = parse_bound(&chars[min_start..i], start)?;
    let max = if i < chars.len() && chars[i] == ',' {
        i += 1;
        let max_start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i == max_start {
            None
        } else {
            Some(parse_bound(&chars[max_start..i], start)?)
        }
    } else {
        Some(min)
    };
    if i >= chars.len() || chars[i] != '}' {
        return Err(RegexError::new("regex_invalid", start));
    }
    if let Some(hi) = max
        && hi < min
    {
        return Err(RegexError::new("regex_invalid", start));
    }
    Ok(i + 1)
}

fn parse_bound(digits: &[char], pos: usize) -> Result<usize, RegexError> {
    let mut value = 0usize;
    for &ch in digits {
        value = value
            .saturating_mul(10)
            .saturating_add((ch as u8 - b'0') as usize);
        if value > MAX_REPEAT {
            return Err(RegexError::new("regex_too_complex", pos));
        }
    }
    Ok(value)
}

fn map_compile_error(pattern: &str, err: regex::Error) -> RegexError {
    match err {
        regex::Error::CompiledTooBig(_) => RegexError::new("regex_too_complex", 0),
        regex::Error::Syntax(_) => RegexError::new("regex_invalid", pattern.chars().count()),
        _ => RegexError::new("regex_invalid", 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pattern: &str, text: &str) -> bool {
        Regex::compile(pattern).expect("compile").is_match(text)
    }

    #[test]
    fn basic_matching_and_alternation() {
        assert!(m("香港", "香港 01"));
        assert!(m("香港|日本", "日本 02"));
        assert!(!m("香港|日本", "新加坡 02"));
        assert!(m("^香港", "香港 01"));
        assert!(!m("^香港", "专线 香港 01"));
        assert!(m("01$", "香港 01"));
        assert!(!m("01$", "香港 02"));
        assert!(m("^香港0[0-9]$", "香港01"));
        assert!(!m("^香港0[0-9]$", "香港10"));
        assert!(m("^香港0[0-9]$", "香港09"));
        assert!(m("^(?:香港|澳门)(?:0[1-9])$", "澳门05"));
        assert!(m("^a{2,3}b$", "aab"));
        assert!(m("^a{2,3}b$", "aaab"));
        assert!(!m("^a{2,3}b$", "aaaab"));
        assert!(m("^a{2,}b$", "aaaaab"));
        assert!(m("^a{2}$", "aa"));
        assert!(m(r"^a\.b$", "a.b"));
        assert!(!m(r"^a\.b$", "axb"));
    }

    #[test]
    fn classes_and_negation() {
        assert!(m("^\\d+$", "12345"));
        assert!(!m("^\\d+$", "12a45"));
        assert!(m("^\\w+$", "hk_01"));
        assert!(m("^\\s$", " "));
        assert!(m("^\\D$", "a"));
        assert!(m("^[^0-9]+$", "abc"));
        assert!(!m("^[^0-9]+$", "ab1"));
        assert!(m("^[a-fA-F0-9]{2,4}$", "BeEf"));
        assert!(!m("^[a-fA-F0-9]{2,4}$", "BeEfG"));
    }

    #[test]
    fn empty_pattern_is_rejected() {
        assert_eq!(
            Regex::compile("").unwrap_err(),
            RegexError {
                code: "regex_empty",
                position: 0
            }
        );
        assert_eq!(Regex::compile("  ").unwrap_err().code, "regex_empty");
    }

    #[test]
    fn invalid_and_unsupported_report_offsets() {
        let cases = [
            ("香港(", "regex_invalid", 3),
            ("香港)", "regex_invalid", 2),
            ("a[b", "regex_invalid", 1),
            ("a{3,2}", "regex_invalid", 1),
            ("[z-a]", "regex_invalid", 1),
            ("*abc", "regex_invalid", 0),
            ("(?=abc)", "regex_unsupported", 1),
            ("(?!abc)", "regex_unsupported", 1),
            ("(?<x>a)", "regex_unsupported", 1),
            ("(a)\\1", "regex_unsupported", 3),
            ("a\\q", "regex_unsupported", 1),
            ("[a[b]", "regex_unsupported", 2),
        ];
        for (pattern, code, position) in cases {
            let err = Regex::compile(pattern).unwrap_err();
            assert_eq!((err.code, err.position), (code, position), "{pattern}");
        }
    }

    #[test]
    fn complexity_and_length_are_bounded() {
        let long = "a".repeat(MAX_PATTERN_CHARS + 1);
        assert_eq!(Regex::compile(&long).unwrap_err().code, "regex_too_long");
        assert_eq!(
            Regex::compile("a{500}").unwrap_err().code,
            "regex_too_complex"
        );
        let deep = format!("{}a{}", "(".repeat(40), ")".repeat(40));
        assert_eq!(Regex::compile(&deep).unwrap_err().code, "regex_too_complex");
        assert_eq!(
            Regex::compile("(a{90}){90}").unwrap_err().code,
            "regex_too_complex"
        );
    }

    #[test]
    fn nested_and_optional_groups() {
        assert!(m("^(?:(?:香港|日本)-0[1-9])$", "香港-01"));
        assert!(m("^ab?c$", "ac"));
        assert!(m("^ab?c$", "abc"));
        assert!(m("^a*b$", "b"));
        assert!(m("^a+b$", "aaaab"));
        assert!(!m("^a+b$", "b"));
        assert!(m("^(香港)?日本$", "日本"));
        assert!(m("^(香港)?日本$", "香港日本"));
        assert!(m("^$", ""));
        assert!(!m("^$", "a"));
    }
}
