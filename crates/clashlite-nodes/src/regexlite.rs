//! Small, bounded regular-expression engine for node filters. It supports
//! alternation, grouping, common character classes, wildcards, anchors and
//! counted repetition, but deliberately rejects look-around, backreferences and
//! unknown escapes with the exact offending character offset. Execution uses a
//! Pike-style NFA simulation: linear in states and input for each start offset,
//! and immune to catastrophic backtracking. Patterns and programs are bounded
//! (`MAX_PATTERN_CHARS`, `MAX_PROGRAM_STATES`) so a saved filter cannot stall
//! the compose path.

pub const MAX_PATTERN_CHARS: usize = 256;
pub const MAX_PROGRAM_STATES: usize = 2048;
const MAX_REPEAT: usize = 100;
const MAX_DEPTH: usize = 16;
const MAX_GROUPS: usize = 64;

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
enum ClassKind {
    Digit,
    Word,
    Space,
}

#[derive(Clone, Debug)]
struct ClassItem {
    kind: Option<ClassKind>,
    negate: bool,
    single: Option<char>,
    range: Option<(char, char)>,
}

#[derive(Clone, Debug, Default)]
struct CharSet {
    negate: bool,
    items: Vec<ClassItem>,
}

impl CharSet {
    #[optimize(speed)]
    fn matches(&self, c: char) -> bool {
        let inside = self.items.iter().any(|item| match &item.kind {
            Some(kind) => {
                let mut raw = match kind {
                    ClassKind::Digit => c.is_ascii_digit(),
                    ClassKind::Word => c.is_alphanumeric() || c == '_',
                    ClassKind::Space => c.is_whitespace(),
                };
                if item.negate {
                    raw = !raw;
                }
                raw
            }
            None => {
                if let Some((lo, hi)) = item.range {
                    c >= lo && c <= hi
                } else {
                    item.single == Some(c)
                }
            }
        });
        inside != self.negate
    }
}

#[derive(Clone, Debug)]
enum Ast {
    Empty,
    Char(CharSet),
    Any,
    Start,
    End,
    Concat(Vec<Ast>),
    Alt(Vec<Ast>),
    Repeat(Box<Ast>, usize, Option<usize>),
}

#[derive(Clone, Debug)]
enum Inst {
    Char(CharSet),
    Any,
    Start,
    End,
    Split(usize, usize),
    Jump(usize),
    Match,
}

#[derive(Clone, Copy)]
enum Patch {
    Jump(usize),
    SplitB(usize),
}

struct Frag {
    start: usize,
    outs: Vec<Patch>,
}

enum Escape {
    Literal(char),
    Class(ClassKind, bool),
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    groups: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_alt(&mut self) -> Result<Ast, RegexError> {
        let mut branches = vec![self.parse_concat()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_concat()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap())
        } else {
            Ok(Ast::Alt(branches))
        }
    }

    fn parse_concat(&mut self) -> Result<Ast, RegexError> {
        let mut items = Vec::new();
        loop {
            match self.peek() {
                None | Some('|') => break,
                Some(')') => {
                    if self.depth == 0 {
                        return Err(RegexError::new("regex_invalid", self.pos));
                    }
                    break;
                }
                _ => items.push(self.parse_repeat()?),
            }
        }
        match items.len() {
            0 => Ok(Ast::Empty),
            1 => Ok(items.pop().unwrap()),
            _ => Ok(Ast::Concat(items)),
        }
    }

    fn parse_repeat(&mut self) -> Result<Ast, RegexError> {
        let atom_pos = self.pos;
        let atom = self.parse_atom()?;
        let quant = match self.peek() {
            Some('*') => {
                self.pos += 1;
                Some((0, None))
            }
            Some('+') => {
                self.pos += 1;
                Some((1, None))
            }
            Some('?') => {
                self.pos += 1;
                Some((0, Some(1)))
            }
            Some('{') => Some(self.parse_braces()?),
            _ => None,
        };
        match quant {
            None => Ok(atom),
            Some((min, max)) => {
                if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
                    return Err(RegexError::new("regex_invalid", self.pos));
                }
                if min > MAX_REPEAT || max.is_some_and(|n| n > MAX_REPEAT) {
                    return Err(RegexError::new("regex_too_complex", atom_pos));
                }
                Ok(Ast::Repeat(Box::new(atom), min, max))
            }
        }
    }

    fn parse_braces(&mut self) -> Result<(usize, Option<usize>), RegexError> {
        let open = self.pos;
        self.pos += 1;
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(RegexError::new("regex_invalid", open));
        }
        let min: usize = self.chars[start..self.pos]
            .iter()
            .collect::<String>()
            .parse()
            .map_err(|_| RegexError::new("regex_too_complex", open))?;
        let max = match self.peek() {
            Some('}') => {
                self.pos += 1;
                Some(min)
            }
            Some(',') => {
                self.pos += 1;
                let start = self.pos;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
                let max = if self.pos == start {
                    None
                } else {
                    Some(
                        self.chars[start..self.pos]
                            .iter()
                            .collect::<String>()
                            .parse::<usize>()
                            .map_err(|_| RegexError::new("regex_too_complex", open))?,
                    )
                };
                if self.peek() != Some('}') {
                    return Err(RegexError::new("regex_invalid", open));
                }
                self.pos += 1;
                max
            }
            _ => return Err(RegexError::new("regex_invalid", open)),
        };
        if max.is_some_and(|n| n < min) {
            return Err(RegexError::new("regex_invalid", open));
        }
        Ok((min, max))
    }

    fn parse_escape(&mut self) -> Result<Escape, RegexError> {
        let at = self.pos;
        self.pos += 1;
        let Some(ch) = self.bump() else {
            return Err(RegexError::new("regex_invalid", at));
        };
        let item = match ch {
            'd' => Escape::Class(ClassKind::Digit, false),
            'D' => Escape::Class(ClassKind::Digit, true),
            'w' => Escape::Class(ClassKind::Word, false),
            'W' => Escape::Class(ClassKind::Word, true),
            's' => Escape::Class(ClassKind::Space, false),
            'S' => Escape::Class(ClassKind::Space, true),
            'n' => Escape::Literal('\n'),
            'r' => Escape::Literal('\r'),
            't' => Escape::Literal('\t'),
            '.' | '\\' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '$'
            | '-' => Escape::Literal(ch),
            '1'..='9' => return Err(RegexError::new("regex_unsupported", at)),
            c if c.is_ascii_alphabetic() => {
                return Err(RegexError::new("regex_unsupported", at));
            }
            other => Escape::Literal(other),
        };
        Ok(item)
    }

    fn parse_atom(&mut self) -> Result<Ast, RegexError> {
        let at = self.pos;
        let Some(ch) = self.bump() else {
            return Err(RegexError::new("regex_invalid", at));
        };
        match ch {
            '(' => {
                if self.peek() == Some('?') {
                    let q = self.pos;
                    if self.peek_at(1) == Some(':') {
                        self.pos += 2;
                    } else {
                        return Err(RegexError::new("regex_unsupported", q));
                    }
                }
                if self.depth >= MAX_DEPTH {
                    return Err(RegexError::new("regex_too_complex", at));
                }
                self.groups += 1;
                if self.groups > MAX_GROUPS {
                    return Err(RegexError::new("regex_too_complex", at));
                }
                self.depth += 1;
                let inner = self.parse_alt()?;
                self.depth -= 1;
                let close_pos = self.pos;
                if self.bump() != Some(')') {
                    return Err(RegexError::new("regex_invalid", close_pos));
                }
                Ok(inner)
            }
            '[' => self.parse_class(at),
            '.' => Ok(Ast::Any),
            '^' => Ok(Ast::Start),
            '$' => Ok(Ast::End),
            '\\' => {
                self.pos -= 1;
                match self.parse_escape()? {
                    Escape::Literal(c) => Ok(Ast::Char(CharSet {
                        negate: false,
                        items: vec![ClassItem {
                            kind: None,
                            negate: false,
                            single: Some(c),
                            range: None,
                        }],
                    })),
                    Escape::Class(kind, negate) => Ok(Ast::Char(CharSet {
                        negate: false,
                        items: vec![ClassItem {
                            kind: Some(kind),
                            negate,
                            single: None,
                            range: None,
                        }],
                    })),
                }
            }
            '*' | '+' | '?' | '{' | '}' | ']' => Err(RegexError::new("regex_invalid", at)),
            other => Ok(Ast::Char(CharSet {
                negate: false,
                items: vec![ClassItem {
                    kind: None,
                    negate: false,
                    single: Some(other),
                    range: None,
                }],
            })),
        }
    }

    fn parse_class(&mut self, open: usize) -> Result<Ast, RegexError> {
        let mut set = CharSet::default();
        if self.peek() == Some('^') {
            set.negate = true;
            self.pos += 1;
        }
        let mut first = true;
        loop {
            let Some(ch) = self.peek() else {
                return Err(RegexError::new("regex_invalid", open));
            };
            if ch == ']' {
                if first {
                    return Err(RegexError::new("regex_invalid", self.pos));
                }
                self.pos += 1;
                break;
            }
            first = false;
            if ch == '[' {
                return Err(RegexError::new("regex_unsupported", self.pos));
            }
            let item_pos = self.pos;
            let mut range_start: Option<char> = None;
            if ch == '\\' {
                match self.parse_escape()? {
                    Escape::Class(kind, negate) => {
                        set.items.push(ClassItem {
                            kind: Some(kind),
                            negate,
                            single: None,
                            range: None,
                        });
                    }
                    Escape::Literal(c) => range_start = Some(c),
                }
            } else {
                self.pos += 1;
                range_start = Some(ch);
            }
            let Some(lo) = range_start else { continue };
            if self.peek() == Some('-') && self.peek_at(1).is_some_and(|c| c != ']') {
                let dash = self.pos;
                self.pos += 1;
                let hi = match self.peek() {
                    Some('\\') => match self.parse_escape()? {
                        Escape::Literal(c) => c,
                        Escape::Class(..) => return Err(RegexError::new("regex_invalid", dash)),
                    },
                    Some(c) if c != '[' => {
                        self.pos += 1;
                        c
                    }
                    _ => return Err(RegexError::new("regex_invalid", dash)),
                };
                if hi < lo {
                    return Err(RegexError::new("regex_invalid", item_pos));
                }
                set.items.push(ClassItem {
                    kind: None,
                    negate: false,
                    single: None,
                    range: Some((lo, hi)),
                });
            } else {
                set.items.push(ClassItem {
                    kind: None,
                    negate: false,
                    single: Some(lo),
                    range: None,
                });
            }
        }
        Ok(Ast::Char(set))
    }
}

fn push_inst(prog: &mut Vec<Inst>, inst: Inst) -> Result<usize, RegexError> {
    if prog.len() >= MAX_PROGRAM_STATES {
        return Err(RegexError::new("regex_too_complex", 0));
    }
    prog.push(inst);
    Ok(prog.len() - 1)
}

fn patch(prog: &mut [Inst], outs: &[Patch], target: usize) {
    for hole in outs {
        match *hole {
            Patch::Jump(at) => prog[at] = Inst::Jump(target),
            Patch::SplitB(at) => {
                if let Inst::Split(a, _) = prog[at] {
                    prog[at] = Inst::Split(a, target);
                }
            }
        }
    }
}

fn concat_frags(prog: &mut [Inst], left: Option<Frag>, right: Frag) -> Frag {
    match left {
        None => right,
        Some(left) => {
            patch(prog, &left.outs, right.start);
            Frag {
                start: left.start,
                outs: right.outs,
            }
        }
    }
}

/// Compile a terminal instruction followed by a placeholder jump; the jump is
/// the fragment's outgoing hole so concatenation can redirect it.
fn terminal(prog: &mut Vec<Inst>, inst: Inst) -> Result<Frag, RegexError> {
    let start = push_inst(prog, inst)?;
    let jump = push_inst(prog, Inst::Jump(usize::MAX))?;
    Ok(Frag {
        start,
        outs: vec![Patch::Jump(jump)],
    })
}

fn compile_ast(ast: &Ast, prog: &mut Vec<Inst>) -> Result<Frag, RegexError> {
    match ast {
        Ast::Empty => {
            let at = push_inst(prog, Inst::Jump(usize::MAX))?;
            Ok(Frag {
                start: at,
                outs: vec![Patch::Jump(at)],
            })
        }
        Ast::Char(set) => terminal(prog, Inst::Char(set.clone())),
        Ast::Any => terminal(prog, Inst::Any),
        Ast::Start => terminal(prog, Inst::Start),
        Ast::End => terminal(prog, Inst::End),
        Ast::Concat(items) => {
            let mut acc: Option<Frag> = None;
            for item in items {
                let frag = compile_ast(item, prog)?;
                acc = Some(concat_frags(prog, acc, frag));
            }
            match acc {
                Some(frag) => Ok(frag),
                None => compile_ast(&Ast::Empty, prog),
            }
        }
        Ast::Alt(branches) => {
            let mut acc: Option<Frag> = None;
            for branch in branches {
                let frag = compile_ast(branch, prog)?;
                acc = Some(match acc {
                    None => frag,
                    Some(left) => {
                        let split = push_inst(prog, Inst::Split(left.start, frag.start))?;
                        let mut outs = left.outs;
                        outs.extend(frag.outs);
                        Frag { start: split, outs }
                    }
                });
            }
            match acc {
                Some(frag) => Ok(frag),
                None => compile_ast(&Ast::Empty, prog),
            }
        }
        Ast::Repeat(atom, min, max) => {
            let mut acc: Option<Frag> = None;
            for _ in 0..*min {
                let frag = compile_ast(atom, prog)?;
                acc = Some(concat_frags(prog, acc, frag));
            }
            match max {
                Some(max) => {
                    for _ in *min..*max {
                        let frag = compile_ast(atom, prog)?;
                        let split = push_inst(prog, Inst::Split(frag.start, usize::MAX))?;
                        let mut outs = frag.outs;
                        outs.push(Patch::SplitB(split));
                        let optional = Frag { start: split, outs };
                        acc = Some(concat_frags(prog, acc, optional));
                    }
                }
                None => {
                    let frag = compile_ast(atom, prog)?;
                    let split = push_inst(prog, Inst::Split(frag.start, usize::MAX))?;
                    let jump = push_inst(prog, Inst::Jump(split))?;
                    patch(prog, &frag.outs, jump);
                    let star = Frag {
                        start: split,
                        outs: vec![Patch::SplitB(split)],
                    };
                    acc = Some(concat_frags(prog, acc, star));
                }
            }
            match acc {
                Some(frag) => Ok(frag),
                None => compile_ast(&Ast::Empty, prog),
            }
        }
    }
}

/// A compiled filter program. Cloning is cheap enough for preview reuse.
#[derive(Clone, Debug)]
pub struct Regex {
    prog: Vec<Inst>,
    start: usize,
}

impl Regex {
    pub fn compile(pattern: &str) -> Result<Self, RegexError> {
        if pattern.trim().is_empty() {
            return Err(RegexError::new("regex_empty", 0));
        }
        let chars: Vec<char> = pattern.chars().collect();
        if chars.len() > MAX_PATTERN_CHARS {
            return Err(RegexError::new("regex_too_long", MAX_PATTERN_CHARS));
        }
        let mut parser = Parser {
            chars,
            pos: 0,
            depth: 0,
            groups: 0,
        };
        let ast = parser.parse_alt()?;
        if parser.pos != parser.chars.len() {
            return Err(RegexError::new("regex_invalid", parser.pos));
        }
        let mut prog = Vec::new();
        let frag = compile_ast(&ast, &mut prog)?;
        let patch_target = prog.len();
        prog.push(Inst::Match);
        patch(&mut prog, &frag.outs, patch_target);
        Ok(Regex {
            prog,
            start: frag.start,
        })
    }

    /// True when the pattern matches anywhere in `text`.
    #[optimize(speed)]
    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let prog_len = self.prog.len();
        let mut states = Vec::new();
        let mut next = Vec::new();
        let mut stack = Vec::new();
        let mut seen = vec![0u32; prog_len];
        let mut stamp = 0u32;
        for start in 0..=chars.len() {
            if self.run_from(
                &chars,
                start,
                &mut states,
                &mut next,
                &mut stack,
                &mut seen,
                &mut stamp,
            ) {
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    #[optimize(speed)]
    fn run_from(
        &self,
        chars: &[char],
        start: usize,
        states: &mut Vec<usize>,
        next: &mut Vec<usize>,
        stack: &mut Vec<usize>,
        seen: &mut [u32],
        stamp: &mut u32,
    ) -> bool {
        let len = chars.len();
        states.clear();
        next_stamp(seen, stamp);
        self.add_state(self.start, start, len, states, stack, seen, *stamp);
        let mut pos = start;
        loop {
            if states
                .iter()
                .any(|&pc| matches!(self.prog[pc], Inst::Match))
            {
                return true;
            }
            if pos == len || states.is_empty() {
                return false;
            }
            let ch = chars[pos];
            next.clear();
            next_stamp(seen, stamp);
            let cur_stamp = *stamp;
            for &pc in states.iter() {
                let advance = match &self.prog[pc] {
                    Inst::Char(set) => set.matches(ch),
                    Inst::Any => true,
                    _ => false,
                };
                if advance {
                    self.add_state(pc + 1, pos + 1, len, next, stack, seen, cur_stamp);
                }
            }
            std::mem::swap(states, next);
            pos += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[optimize(speed)]
    fn add_state(
        &self,
        pc: usize,
        pos: usize,
        len: usize,
        out: &mut Vec<usize>,
        stack: &mut Vec<usize>,
        seen: &mut [u32],
        stamp: u32,
    ) {
        stack.clear();
        stack.push(pc);
        while let Some(pc) = stack.pop() {
            if pc >= self.prog.len() || seen[pc] == stamp {
                continue;
            }
            seen[pc] = stamp;
            match &self.prog[pc] {
                Inst::Jump(target) => stack.push(*target),
                Inst::Split(a, b) => {
                    stack.push(*b);
                    stack.push(*a);
                }
                Inst::Start => {
                    if pos == 0 {
                        stack.push(pc + 1);
                    }
                }
                Inst::End => {
                    if pos == len {
                        stack.push(pc + 1);
                    }
                }
                Inst::Char(_) | Inst::Any | Inst::Match => out.push(pc),
            }
        }
    }
}

#[optimize(speed)]
fn next_stamp(seen: &mut [u32], stamp: &mut u32) {
    if *stamp == u32::MAX {
        seen.fill(0);
        *stamp = 1;
    } else {
        *stamp += 1;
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
        assert!(m("^$", ""));
        assert!(!m("^$", "a"));
    }
}
