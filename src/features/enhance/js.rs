//! A capability-free JavaScript subset interpreter for enhancement scripts.
//!
//! The approved dependency set contains no embeddable JavaScript engine, so
//! this module accepts a documented subset of ECMAScript: functions and
//! arrows, let/const/var, if/while/for/for-of/for-in, arrays, objects, calls,
//! member access, arithmetic/comparison/logical operators and throw.
//! It has no host objects. Regex, classes, modules, async/await, generators,
//! eval, template literals, optional chaining, spread, destructuring and
//! try/catch are rejected explicitly. The interpreter always runs in a fresh
//! child process (runtime.rs) with anonymous pipes and OS limits.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Instant;

use serde_json::Value as JsonValue;

use super::model::{Issue, MAX_SCRIPT_BYTES, issue_code};

const MAX_STEPS: u64 = 5_000_000;
// Rust frames in a debug build are large; keep the interpreter's recursive
// calls well below the native test-thread stack so the limit is observable.
const MAX_DEPTH: usize = 32;
const MAX_OUTPUT_DEPTH: usize = 128;

#[derive(Clone, Debug)]
pub(crate) struct JsError {
    pub code: &'static str,
    pub message: &'static str,
    pub line: u32,
    pub column: u32,
}

impl JsError {
    fn new(code: &'static str, message: &'static str, line: u32, column: u32) -> Self {
        Self {
            code,
            message,
            line,
            column,
        }
    }
}

// Lexer ---------------------------------------------------------------------

#[derive(Clone, Debug)]
enum TokenKind {
    Ident(String),
    Number(f64),
    Str(String),
    Punct(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    line: u32,
    column: u32,
}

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

fn lex(source: &str) -> Result<Vec<Token>, JsError> {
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

// AST and parser -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnaryOp {
    Not,
    Neg,
    Pos,
    Typeof,
    Void,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogicalOp {
    And,
    Or,
    Nullish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Or,
    And,
    Nullish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateOp {
    Inc,
    Dec,
}

#[derive(Clone, Debug)]
struct Expr {
    kind: ExprKind,
    line: u32,
    column: u32,
}

#[derive(Clone, Debug)]
enum Prop {
    Static(String),
    Computed(Box<Expr>),
}

#[derive(Clone, Debug)]
enum ArrowBody {
    Expr(Box<Expr>),
    Block(Rc<Vec<Stmt>>),
}

#[derive(Clone, Debug)]
enum ExprKind {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Ident(String),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Function {
        name: Option<String>,
        params: Vec<String>,
        body: Rc<Vec<Stmt>>,
    },
    Arrow {
        params: Vec<String>,
        body: ArrowBody,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Logical {
        op: LogicalOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Conditional {
        test: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    Assign {
        target: Box<Expr>,
        op: AssignOp,
        value: Box<Expr>,
    },
    Update {
        target: Box<Expr>,
        op: UpdateOp,
        prefix: bool,
    },
    Member {
        object: Box<Expr>,
        prop: Prop,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Sequence(Vec<Expr>),
}

#[derive(Clone, Debug)]
struct Stmt {
    kind: StmtKind,
    line: u32,
}

#[derive(Clone, Debug)]
enum StmtKind {
    Empty,
    Expr(Expr),
    Let {
        constant: bool,
        decls: Vec<(String, Option<Expr>)>,
    },
    Function {
        name: String,
        params: Vec<String>,
        body: Rc<Vec<Stmt>>,
    },
    Return(Option<Expr>),
    If {
        test: Expr,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
    },
    While {
        test: Expr,
        body: Box<Stmt>,
    },
    For {
        init: Option<Box<Stmt>>,
        test: Option<Expr>,
        update: Option<Expr>,
        body: Box<Stmt>,
    },
    ForOf {
        name: String,
        constant: bool,
        iter: Expr,
        body: Box<Stmt>,
        keys: bool,
    },
    Block(Vec<Stmt>),
    Break,
    Continue,
    Throw(Expr),
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_n(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    fn next(&mut self) -> Token {
        let token = self.peek().clone();
        if !matches!(token.kind, TokenKind::Eof) {
            self.pos += 1;
        }
        token
    }

    fn error(&self, code: &'static str, message: &'static str) -> JsError {
        let token = self.peek();
        JsError::new(code, message, token.line, token.column)
    }

    fn is_punct(&self, punct: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Punct(value) if *value == punct)
    }

    fn eat_punct(&mut self, punct: &str) -> bool {
        if self.is_punct(punct) {
            self.next();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, punct: &str) -> Result<Token, JsError> {
        if self.is_punct(punct) {
            Ok(self.next())
        } else {
            Err(self.error("syntax_error", "expected punctuation"))
        }
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(value) if value == word)
    }

    fn eat_word(&mut self, word: &str) -> bool {
        if self.is_word(word) {
            self.next();
            true
        } else {
            false
        }
    }

    fn expect_ident(&mut self) -> Result<String, JsError> {
        match self.next() {
            Token {
                kind: TokenKind::Ident(name),
                ..
            } => Ok(name),
            _ => Err(self.error("syntax_error", "expected an identifier")),
        }
    }

    fn optional_semicolon(&mut self) {
        self.eat_punct(";");
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>, JsError> {
        let mut stmts = Vec::new();
        while !matches!(self.peek().kind, TokenKind::Eof) {
            stmts.push(self.parse_statement()?);
        }
        Ok(stmts)
    }

    fn parse_statement(&mut self) -> Result<Stmt, JsError> {
        let token = self.peek().clone();
        let line = token.line;
        if self.eat_punct(";") {
            return Ok(Stmt {
                kind: StmtKind::Empty,
                line,
            });
        }
        if self.is_punct("{") {
            return Ok(Stmt {
                kind: StmtKind::Block(self.parse_block()?),
                line,
            });
        }
        if self.is_word("function") {
            self.next();
            let name = self.expect_ident()?;
            let params = self.parse_params()?;
            let body = Rc::new(self.parse_block()?);
            return Ok(Stmt {
                kind: StmtKind::Function { name, params, body },
                line,
            });
        }
        for word in [
            "async", "await", "import", "export", "class", "switch", "do", "try", "with",
            "debugger",
        ] {
            if self.is_word(word) {
                return Err(self.error(
                    "unsupported_syntax",
                    "this statement or declaration is not supported",
                ));
            }
        }
        if let Some(word) = ["let", "const", "var"]
            .iter()
            .find(|word| self.is_word(word))
            .copied()
        {
            self.next();
            let stmt = self.parse_var_decl(word == "const", line)?;
            self.optional_semicolon();
            return Ok(stmt);
        }
        if self.eat_word("return") {
            if self.is_punct(";")
                || self.is_punct("}")
                || matches!(self.peek().kind, TokenKind::Eof)
            {
                self.optional_semicolon();
                return Ok(Stmt {
                    kind: StmtKind::Return(None),
                    line,
                });
            }
            let expr = self.parse_expression()?;
            self.optional_semicolon();
            return Ok(Stmt {
                kind: StmtKind::Return(Some(expr)),
                line,
            });
        }
        if self.eat_word("if") {
            self.expect_punct("(")?;
            let test = self.parse_expression()?;
            self.expect_punct(")")?;
            let then_branch = Box::new(self.parse_statement()?);
            let else_branch = if self.eat_word("else") {
                Some(Box::new(self.parse_statement()?))
            } else {
                None
            };
            return Ok(Stmt {
                kind: StmtKind::If {
                    test,
                    then_branch,
                    else_branch,
                },
                line,
            });
        }
        if self.eat_word("while") {
            self.expect_punct("(")?;
            let test = self.parse_expression()?;
            self.expect_punct(")")?;
            let body = Box::new(self.parse_statement()?);
            return Ok(Stmt {
                kind: StmtKind::While { test, body },
                line,
            });
        }
        if self.eat_word("for") {
            return self.parse_for(line);
        }
        if self.eat_word("break") {
            self.optional_semicolon();
            return Ok(Stmt {
                kind: StmtKind::Break,
                line,
            });
        }
        if self.eat_word("continue") {
            self.optional_semicolon();
            return Ok(Stmt {
                kind: StmtKind::Continue,
                line,
            });
        }
        if self.eat_word("throw") {
            let expr = self.parse_expression()?;
            self.optional_semicolon();
            return Ok(Stmt {
                kind: StmtKind::Throw(expr),
                line,
            });
        }
        let expr = self.parse_expression()?;
        self.optional_semicolon();
        Ok(Stmt {
            kind: StmtKind::Expr(expr),
            line,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, JsError> {
        self.expect_punct("{")?;
        let mut stmts = Vec::new();
        while !self.is_punct("}") {
            if matches!(self.peek().kind, TokenKind::Eof) {
                return Err(self.error("syntax_error", "unterminated block"));
            }
            stmts.push(self.parse_statement()?);
        }
        self.expect_punct("}")?;
        Ok(stmts)
    }

    fn parse_var_decl(&mut self, constant: bool, line: u32) -> Result<Stmt, JsError> {
        let mut decls = Vec::new();
        loop {
            let name = self.expect_ident()?;
            let init = if self.eat_punct("=") {
                Some(self.parse_assignment()?)
            } else {
                if constant {
                    return Err(
                        self.error("syntax_error", "const declarations need an initializer")
                    );
                }
                None
            };
            decls.push((name, init));
            if !self.eat_punct(",") {
                break;
            }
        }
        Ok(Stmt {
            kind: StmtKind::Let { constant, decls },
            line,
        })
    }

    fn parse_params(&mut self) -> Result<Vec<String>, JsError> {
        self.expect_punct("(")?;
        let mut params = Vec::new();
        while !self.is_punct(")") {
            if self.is_punct("...") {
                return Err(self.error("unsupported_syntax", "rest parameters are not supported"));
            }
            let name = self.expect_ident()?;
            if self.is_punct("=") {
                return Err(
                    self.error("unsupported_syntax", "default parameters are not supported")
                );
            }
            if params.iter().any(|existing| existing == &name) {
                return Err(self.error("syntax_error", "duplicate parameter name"));
            }
            params.push(name);
            if !self.eat_punct(",") {
                break;
            }
        }
        self.expect_punct(")")?;
        Ok(params)
    }

    fn parse_for(&mut self, line: u32) -> Result<Stmt, JsError> {
        self.expect_punct("(")?;
        let declaration = ["let", "const", "var"]
            .iter()
            .find(|word| self.is_word(word))
            .copied();
        if let Some(word) = declaration
            && matches!(self.peek_n(1).kind, TokenKind::Ident(_))
            && matches!(&self.peek_n(2).kind, TokenKind::Ident(value) if value == "of" || value == "in")
        {
            self.next();
            let name = self.expect_ident()?;
            let mode = self.expect_ident()?;
            let iter = self.parse_expression()?;
            self.expect_punct(")")?;
            let body = Box::new(self.parse_statement()?);
            return Ok(Stmt {
                kind: StmtKind::ForOf {
                    name,
                    constant: word == "const",
                    iter,
                    body,
                    keys: mode == "in",
                },
                line,
            });
        }
        let init = if self.is_punct(";") {
            None
        } else if let Some(word) = declaration {
            self.next();
            Some(Box::new(self.parse_var_decl(word == "const", line)?))
        } else {
            let expr = self.parse_expression()?;
            Some(Box::new(Stmt {
                kind: StmtKind::Expr(expr),
                line,
            }))
        };
        self.expect_punct(";")?;
        let test = if self.is_punct(";") {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect_punct(";")?;
        let update = if self.is_punct(")") {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect_punct(")")?;
        let body = Box::new(self.parse_statement()?);
        Ok(Stmt {
            kind: StmtKind::For {
                init,
                test,
                update,
                body,
            },
            line,
        })
    }

    fn parse_expression(&mut self) -> Result<Expr, JsError> {
        let first = self.parse_assignment()?;
        if !self.is_punct(",") {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat_punct(",") {
            items.push(self.parse_assignment()?);
        }
        let line = items[0].line;
        let column = items[0].column;
        Ok(Expr {
            kind: ExprKind::Sequence(items),
            line,
            column,
        })
    }

    fn parse_assignment(&mut self) -> Result<Expr, JsError> {
        let left = self.parse_conditional()?;
        let op = if self.eat_punct("=") {
            Some(AssignOp::Set)
        } else if self.eat_punct("+=") {
            Some(AssignOp::Add)
        } else if self.eat_punct("-=") {
            Some(AssignOp::Sub)
        } else if self.eat_punct("*=") {
            Some(AssignOp::Mul)
        } else if self.eat_punct("/=") {
            Some(AssignOp::Div)
        } else if self.eat_punct("%=") {
            Some(AssignOp::Mod)
        } else if self.eat_punct("||=") {
            Some(AssignOp::Or)
        } else if self.eat_punct("&&=") {
            Some(AssignOp::And)
        } else if self.eat_punct("??=") {
            Some(AssignOp::Nullish)
        } else {
            None
        };
        let Some(op) = op else {
            return Ok(left);
        };
        if !matches!(left.kind, ExprKind::Ident(_) | ExprKind::Member { .. }) {
            return Err(self.error("syntax_error", "invalid assignment target"));
        }
        let right = self.parse_assignment()?;
        let line = left.line;
        let column = left.column;
        Ok(Expr {
            kind: ExprKind::Assign {
                target: Box::new(left),
                op,
                value: Box::new(right),
            },
            line,
            column,
        })
    }

    fn parse_conditional(&mut self) -> Result<Expr, JsError> {
        let test = self.parse_logical_or()?;
        if !self.eat_punct("?") {
            return Ok(test);
        }
        let then_expr = self.parse_assignment()?;
        self.expect_punct(":")?;
        let else_expr = self.parse_assignment()?;
        let line = test.line;
        let column = test.column;
        Ok(Expr {
            kind: ExprKind::Conditional {
                test: Box::new(test),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr),
            },
            line,
            column,
        })
    }

    fn make_binary(&self, left: Expr, op: BinOp, right: Expr) -> Expr {
        let line = left.line;
        let column = left.column;
        Expr {
            kind: ExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
            line,
            column,
        }
    }

    fn parse_logical_or(&mut self) -> Result<Expr, JsError> {
        let mut left = self.parse_logical_and()?;
        loop {
            let op = if self.eat_punct("||") {
                Some(LogicalOp::Or)
            } else if self.eat_punct("??") {
                Some(LogicalOp::Nullish)
            } else {
                None
            };
            let Some(op) = op else { break };
            let right = self.parse_logical_and()?;
            let line = left.line;
            let column = left.column;
            left = Expr {
                kind: ExprKind::Logical {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                line,
                column,
            };
        }
        Ok(left)
    }

    fn parse_logical_and(&mut self) -> Result<Expr, JsError> {
        let mut left = self.parse_equality()?;
        while self.eat_punct("&&") {
            let right = self.parse_equality()?;
            let line = left.line;
            let column = left.column;
            left = Expr {
                kind: ExprKind::Logical {
                    op: LogicalOp::And,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                line,
                column,
            };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, JsError> {
        let mut left = self.parse_relational()?;
        loop {
            let op = if self.eat_punct("===") {
                Some(BinOp::StrictEq)
            } else if self.eat_punct("!==") {
                Some(BinOp::StrictNe)
            } else if self.eat_punct("==") {
                Some(BinOp::Eq)
            } else if self.eat_punct("!=") {
                Some(BinOp::Ne)
            } else {
                None
            };
            let Some(op) = op else { break };
            let right = self.parse_relational()?;
            left = self.make_binary(left, op, right);
        }
        Ok(left)
    }

    fn parse_relational(&mut self) -> Result<Expr, JsError> {
        let mut left = self.parse_additive()?;
        loop {
            let op = if self.eat_punct("<=") {
                Some(BinOp::Le)
            } else if self.eat_punct(">=") {
                Some(BinOp::Ge)
            } else if self.eat_punct("<") {
                Some(BinOp::Lt)
            } else if self.eat_punct(">") {
                Some(BinOp::Gt)
            } else {
                None
            };
            let Some(op) = op else { break };
            let right = self.parse_additive()?;
            left = self.make_binary(left, op, right);
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, JsError> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = if self.eat_punct("+") {
                Some(BinOp::Add)
            } else if self.eat_punct("-") {
                Some(BinOp::Sub)
            } else {
                None
            };
            let Some(op) = op else { break };
            let right = self.parse_multiplicative()?;
            left = self.make_binary(left, op, right);
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, JsError> {
        let mut left = self.parse_exponent()?;
        loop {
            let op = if self.eat_punct("*") {
                Some(BinOp::Mul)
            } else if self.eat_punct("/") {
                Some(BinOp::Div)
            } else if self.eat_punct("%") {
                Some(BinOp::Mod)
            } else {
                None
            };
            let Some(op) = op else { break };
            let right = self.parse_exponent()?;
            left = self.make_binary(left, op, right);
        }
        Ok(left)
    }

    fn parse_exponent(&mut self) -> Result<Expr, JsError> {
        let left = self.parse_unary()?;
        if self.eat_punct("**") {
            let right = self.parse_exponent()?;
            Ok(self.make_binary(left, BinOp::Pow, right))
        } else {
            Ok(left)
        }
    }

    fn parse_unary(&mut self) -> Result<Expr, JsError> {
        let token = self.peek().clone();
        let line = token.line;
        let column = token.column;
        if self.eat_punct("!") {
            let expr = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(expr),
                },
                line,
                column,
            });
        }
        if self.eat_punct("-") {
            let expr = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(expr),
                },
                line,
                column,
            });
        }
        if self.eat_punct("+") {
            let expr = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Pos,
                    expr: Box::new(expr),
                },
                line,
                column,
            });
        }
        if self.eat_word("typeof") {
            let expr = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Typeof,
                    expr: Box::new(expr),
                },
                line,
                column,
            });
        }
        if self.eat_word("void") {
            let expr = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Void,
                    expr: Box::new(expr),
                },
                line,
                column,
            });
        }
        if self.eat_word("delete") {
            return Err(self.error(
                "unsupported_syntax",
                "delete expressions are not supported; use merge delete",
            ));
        }
        if self.is_punct("++") || self.is_punct("--") {
            let inc = self.is_punct("++");
            self.next();
            let target = self.parse_unary()?;
            if !matches!(target.kind, ExprKind::Ident(_) | ExprKind::Member { .. }) {
                return Err(self.error("syntax_error", "invalid update target"));
            }
            return Ok(Expr {
                kind: ExprKind::Update {
                    target: Box::new(target),
                    op: if inc { UpdateOp::Inc } else { UpdateOp::Dec },
                    prefix: true,
                },
                line,
                column,
            });
        }
        for word in ["new", "this", "super", "await", "yield", "import"] {
            if self.is_word(word) {
                return Err(self.error("unsupported_syntax", "this expression is not supported"));
            }
        }
        if self.is_punct("~") {
            return Err(self.error("unsupported_syntax", "bitwise operators are not supported"));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, JsError> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.is_punct("?.") {
                return Err(self.error("unsupported_syntax", "optional chaining is not supported"));
            }
            if self.eat_punct(".") {
                let name = self.expect_ident()?;
                let line = expr.line;
                let column = expr.column;
                expr = Expr {
                    kind: ExprKind::Member {
                        object: Box::new(expr),
                        prop: Prop::Static(name),
                    },
                    line,
                    column,
                };
            } else if self.eat_punct("[") {
                let property = self.parse_expression()?;
                self.expect_punct("]")?;
                let line = expr.line;
                let column = expr.column;
                expr = Expr {
                    kind: ExprKind::Member {
                        object: Box::new(expr),
                        prop: Prop::Computed(Box::new(property)),
                    },
                    line,
                    column,
                };
            } else if self.eat_punct("(") {
                let mut args = Vec::new();
                while !self.is_punct(")") {
                    if self.is_punct("...") {
                        return Err(
                            self.error("unsupported_syntax", "spread arguments are not supported")
                        );
                    }
                    args.push(self.parse_assignment()?);
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_punct(")")?;
                let line = expr.line;
                let column = expr.column;
                expr = Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                    line,
                    column,
                };
            } else {
                break;
            }
        }
        if self.is_punct("++") || self.is_punct("--") {
            let inc = self.is_punct("++");
            let line = expr.line;
            let column = expr.column;
            if !matches!(expr.kind, ExprKind::Ident(_) | ExprKind::Member { .. }) {
                return Err(self.error("syntax_error", "invalid update target"));
            }
            self.next();
            expr = Expr {
                kind: ExprKind::Update {
                    target: Box::new(expr),
                    op: if inc { UpdateOp::Inc } else { UpdateOp::Dec },
                    prefix: false,
                },
                line,
                column,
            };
        }
        Ok(expr)
    }

    fn arrow_params_ahead(&self) -> bool {
        let mut index = self.pos + 1;
        if matches!(
            self.tokens.get(index).map(|t| &t.kind),
            Some(TokenKind::Punct(")"))
        ) {
            return matches!(
                self.tokens.get(index + 1).map(|t| &t.kind),
                Some(TokenKind::Punct("=>"))
            );
        }
        loop {
            match self.tokens.get(index).map(|t| &t.kind) {
                Some(TokenKind::Ident(_)) => index += 1,
                _ => return false,
            }
            match self.tokens.get(index).map(|t| &t.kind) {
                Some(TokenKind::Punct(",")) => {
                    index += 1;
                    if matches!(
                        self.tokens.get(index).map(|t| &t.kind),
                        Some(TokenKind::Punct(")"))
                    ) {
                        break;
                    }
                }
                Some(TokenKind::Punct(")")) => break,
                _ => return false,
            }
        }
        matches!(
            self.tokens.get(index + 1).map(|t| &t.kind),
            Some(TokenKind::Punct("=>"))
        )
    }

    fn parse_arrow_body(&mut self) -> Result<ArrowBody, JsError> {
        if self.is_punct("{") {
            Ok(ArrowBody::Block(Rc::new(self.parse_block()?)))
        } else {
            Ok(ArrowBody::Expr(Box::new(self.parse_assignment()?)))
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, JsError> {
        let token = self.peek().clone();
        let line = token.line;
        let column = token.column;
        match token.kind.clone() {
            TokenKind::Number(value) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Number(value),
                    line,
                    column,
                })
            }
            TokenKind::Str(value) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Str(value),
                    line,
                    column,
                })
            }
            TokenKind::Ident(name) => {
                if name == "true" || name == "false" {
                    self.next();
                    return Ok(Expr {
                        kind: ExprKind::Bool(name == "true"),
                        line,
                        column,
                    });
                }
                if name == "null" {
                    self.next();
                    return Ok(Expr {
                        kind: ExprKind::Null,
                        line,
                        column,
                    });
                }
                if name == "function" {
                    self.next();
                    let name = if matches!(self.peek().kind, TokenKind::Ident(_)) {
                        Some(self.expect_ident()?)
                    } else {
                        None
                    };
                    let params = self.parse_params()?;
                    let body = Rc::new(self.parse_block()?);
                    return Ok(Expr {
                        kind: ExprKind::Function { name, params, body },
                        line,
                        column,
                    });
                }
                if name == "async" {
                    return Err(
                        self.error("unsupported_syntax", "async functions are not supported")
                    );
                }
                for word in [
                    "new", "this", "super", "await", "yield", "import", "class", "typeof", "void",
                ] {
                    if name == word {
                        return Err(
                            self.error("unsupported_syntax", "this expression is not supported")
                        );
                    }
                }
                self.next();
                if self.is_punct("=>") {
                    if matches!(name.as_str(), "true" | "false" | "null") {
                        return Err(self.error("syntax_error", "invalid arrow parameter"));
                    }
                    self.next();
                    let body = self.parse_arrow_body()?;
                    return Ok(Expr {
                        kind: ExprKind::Arrow {
                            params: vec![name],
                            body,
                        },
                        line,
                        column,
                    });
                }
                Ok(Expr {
                    kind: ExprKind::Ident(name),
                    line,
                    column,
                })
            }
            TokenKind::Punct("(") => {
                if self.arrow_params_ahead() {
                    let params = self.parse_params()?;
                    self.expect_punct("=>")?;
                    let body = self.parse_arrow_body()?;
                    return Ok(Expr {
                        kind: ExprKind::Arrow { params, body },
                        line,
                        column,
                    });
                }
                self.next();
                let inner = self.parse_expression()?;
                self.expect_punct(")")?;
                Ok(inner)
            }
            TokenKind::Punct("[") => {
                self.next();
                let mut items = Vec::new();
                while !self.is_punct("]") {
                    if self.is_punct("...") {
                        return Err(
                            self.error("unsupported_syntax", "spread elements are not supported")
                        );
                    }
                    items.push(self.parse_assignment()?);
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_punct("]")?;
                Ok(Expr {
                    kind: ExprKind::Array(items),
                    line,
                    column,
                })
            }
            TokenKind::Punct("{") => {
                self.next();
                let mut entries = Vec::new();
                while !self.is_punct("}") {
                    if self.is_punct("...") {
                        return Err(
                            self.error("unsupported_syntax", "object spread is not supported")
                        );
                    }
                    let key_token = self.next();
                    let key = match &key_token.kind {
                        TokenKind::Ident(name) => name.clone(),
                        TokenKind::Str(text) => text.clone(),
                        TokenKind::Number(number) => js_number_to_string(*number),
                        _ => return Err(self.error("syntax_error", "invalid object key")),
                    };
                    if self.eat_punct(":") {
                        entries.push((key, self.parse_assignment()?));
                    } else if self.is_punct(",") || self.is_punct("}") {
                        if !matches!(key_token.kind, TokenKind::Ident(_)) {
                            return Err(self.error("syntax_error", "invalid shorthand property"));
                        }
                        entries.push((
                            key.clone(),
                            Expr {
                                kind: ExprKind::Ident(key),
                                line: key_token.line,
                                column: key_token.column,
                            },
                        ));
                    } else {
                        return Err(self.error(
                            "unsupported_syntax",
                            "object methods and computed keys are not supported",
                        ));
                    }
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_punct("}")?;
                Ok(Expr {
                    kind: ExprKind::Object(entries),
                    line,
                    column,
                })
            }
            _ => Err(self.error("syntax_error", "unexpected token at start of expression")),
        }
    }
}

fn js_number_to_string(number: f64) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
        format!("{}", number as i64)
    } else {
        number.to_string()
    }
}

// Runtime values and interpreter --------------------------------------------

#[derive(Clone)]
enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Str(Rc<str>),
    Array(Rc<RefCell<Vec<Value>>>),
    Object(Rc<RefCell<BTreeMap<String, Value>>>),
    Function(Rc<JsFunction>),
    Native(NativeKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeKind {
    ObjectKeys,
    ObjectValues,
    ObjectEntries,
    ArrayIsArray,
    ArrayFrom,
    JsonParse,
    JsonStringify,
    MathAbs,
    MathFloor,
    MathCeil,
    MathRound,
    MathTrunc,
    MathMin,
    MathMax,
    MathPow,
    MathSqrt,
    NumberCtor,
    StringCtor,
    BooleanCtor,
    ParseInt,
    ParseFloat,
    IsNaN,
    IsFinite,
}

#[derive(Clone)]
enum FunctionBody {
    Block(Rc<Vec<Stmt>>),
    Expr(Expr),
}

#[derive(Clone)]
struct JsFunction {
    #[allow(dead_code)]
    name: Option<String>,
    params: Vec<String>,
    body: FunctionBody,
    env: Env,
}

#[derive(Clone)]
struct Binding {
    value: Value,
    constant: bool,
}

#[derive(Clone)]
struct Env(Rc<RefCell<EnvData>>);

struct EnvData {
    vars: HashMap<String, Binding>,
    parent: Option<Env>,
}

impl Env {
    fn new(parent: Option<Env>) -> Self {
        Self(Rc::new(RefCell::new(EnvData {
            vars: HashMap::new(),
            parent,
        })))
    }

    fn child(&self) -> Self {
        Self::new(Some(self.clone()))
    }

    fn lookup(&self, name: &str) -> Option<Binding> {
        let mut current = Some(self.clone());
        while let Some(env) = current {
            if let Some(binding) = env.0.borrow().vars.get(name) {
                return Some(binding.clone());
            }
            current = env.0.borrow().parent.clone();
        }
        None
    }

    fn assign(&self, name: &str, value: Value) -> Result<(), &'static str> {
        let mut current = Some(self.clone());
        while let Some(env) = current {
            let mut data = env.0.borrow_mut();
            if let Some(binding) = data.vars.get_mut(name) {
                if binding.constant {
                    return Err("constant_assignment");
                }
                binding.value = value;
                return Ok(());
            }
            current = data.parent.clone();
        }
        Err("reference_error")
    }

    fn declare(&self, name: &str, value: Value, constant: bool) -> Result<(), &'static str> {
        let mut data = self.0.borrow_mut();
        if let Some(existing) = data.vars.get(name)
            && existing.constant
        {
            return Err("constant_assignment");
        }
        data.vars
            .insert(name.to_owned(), Binding { value, constant });
        Ok(())
    }
}

#[derive(Clone)]
enum Flow {
    Normal,
    Return(Value),
    Break,
    Continue,
}

enum Ref {
    Var(String),
    Member { base: Value, key: String },
}

struct Interp {
    globals: Env,
    steps: u64,
    deadline: Instant,
    heap_bytes: usize,
    heap_used: usize,
    line: u32,
    column: u32,
    depth: usize,
}

impl Interp {
    fn new(deadline: Instant, heap_bytes: usize) -> Self {
        let globals = Env::new(None);
        let interp = Self {
            globals,
            steps: 0,
            deadline,
            heap_bytes,
            heap_used: 0,
            line: 1,
            column: 1,
            depth: 0,
        };
        interp.seed_globals(&interp.globals);
        interp
    }

    fn error(&self, code: &'static str, message: &'static str, line: u32, column: u32) -> JsError {
        JsError::new(code, message, line, column)
    }

    fn tick(&mut self, line: u32, column: u32) -> Result<(), JsError> {
        self.line = line;
        self.column = column;
        self.steps = self.steps.saturating_add(1);
        if self.steps > MAX_STEPS {
            return Err(JsError::new(
                "step_limit",
                "the script step budget was exhausted",
                line,
                column,
            ));
        }
        if (self.steps == 1 || self.steps.is_multiple_of(256)) && Instant::now() >= self.deadline {
            return Err(JsError::new(
                "timeout",
                "the script time budget was exhausted",
                line,
                column,
            ));
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize, line: u32, column: u32) -> Result<(), JsError> {
        let next = self.heap_used.saturating_add(bytes);
        if next > self.heap_bytes {
            return Err(JsError::new(
                "memory_limit",
                "the script allocation budget was exhausted",
                line,
                column,
            ));
        }
        self.heap_used = next;
        Ok(())
    }

    fn hoist_functions(&mut self, stmts: &[Stmt], env: &Env) -> Result<(), JsError> {
        for stmt in stmts {
            if let StmtKind::Function { name, params, body } = &stmt.kind {
                let function = Value::Function(Rc::new(JsFunction {
                    name: Some(name.clone()),
                    params: params.clone(),
                    body: FunctionBody::Block(body.clone()),
                    env: env.clone(),
                }));
                if env.declare(name, function, false).is_err() {
                    return Err(self.error(
                        "constant_assignment",
                        "function name conflicts with a constant",
                        stmt.line,
                        1,
                    ));
                }
            }
        }
        Ok(())
    }

    fn run_stmts(&mut self, stmts: &[Stmt], env: &Env) -> Result<Flow, JsError> {
        self.hoist_functions(stmts, env)?;
        for stmt in stmts {
            let flow = self.exec_stmt(stmt, env)?;
            if !matches!(flow, Flow::Normal) {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    fn seed_globals(&self, env: &Env) {
        let _ = env.declare("undefined", Value::Undefined, true);
        let add = |name: &str, value: Value| {
            let _ = env.declare(name, value, true);
        };
        add(
            "Object",
            native_object(&[
                ("keys", NativeKind::ObjectKeys),
                ("values", NativeKind::ObjectValues),
                ("entries", NativeKind::ObjectEntries),
            ]),
        );
        add(
            "Array",
            native_object(&[
                ("isArray", NativeKind::ArrayIsArray),
                ("from", NativeKind::ArrayFrom),
            ]),
        );
        add(
            "JSON",
            native_object(&[
                ("parse", NativeKind::JsonParse),
                ("stringify", NativeKind::JsonStringify),
            ]),
        );
        add(
            "Math",
            native_object(&[
                ("abs", NativeKind::MathAbs),
                ("floor", NativeKind::MathFloor),
                ("ceil", NativeKind::MathCeil),
                ("round", NativeKind::MathRound),
                ("trunc", NativeKind::MathTrunc),
                ("min", NativeKind::MathMin),
                ("max", NativeKind::MathMax),
                ("pow", NativeKind::MathPow),
                ("sqrt", NativeKind::MathSqrt),
            ]),
        );
        add("Number", Value::Native(NativeKind::NumberCtor));
        add("String", Value::Native(NativeKind::StringCtor));
        add("Boolean", Value::Native(NativeKind::BooleanCtor));
        add("parseInt", Value::Native(NativeKind::ParseInt));
        add("parseFloat", Value::Native(NativeKind::ParseFloat));
        add("isNaN", Value::Native(NativeKind::IsNaN));
        add("isFinite", Value::Native(NativeKind::IsFinite));
    }

    fn exec_stmt(&mut self, stmt: &Stmt, env: &Env) -> Result<Flow, JsError> {
        self.tick(stmt.line, 1)?;
        match &stmt.kind {
            StmtKind::Empty | StmtKind::Function { .. } => Ok(Flow::Normal),
            StmtKind::Expr(expr) => {
                self.eval_expr(expr, env)?;
                Ok(Flow::Normal)
            }
            StmtKind::Let { constant, decls } => {
                for (name, init) in decls {
                    let value = if let Some(expr) = init {
                        self.eval_expr(expr, env)?
                    } else {
                        Value::Undefined
                    };
                    if env.declare(name, value, *constant).is_err() {
                        return Err(self.error(
                            "constant_assignment",
                            "a constant cannot be redeclared",
                            stmt.line,
                            1,
                        ));
                    }
                }
                Ok(Flow::Normal)
            }
            StmtKind::Return(expr) => {
                let value = if let Some(expr) = expr {
                    self.eval_expr(expr, env)?
                } else {
                    Value::Undefined
                };
                Ok(Flow::Return(value))
            }
            StmtKind::If {
                test,
                then_branch,
                else_branch,
            } => {
                let value = self.eval_expr(test, env)?;
                if truthy(&value) {
                    self.exec_stmt(then_branch, env)
                } else if let Some(otherwise) = else_branch {
                    self.exec_stmt(otherwise, env)
                } else {
                    Ok(Flow::Normal)
                }
            }
            StmtKind::While { test, body } => {
                loop {
                    self.tick(stmt.line, 1)?;
                    let value = self.eval_expr(test, env)?;
                    if !truthy(&value) {
                        break;
                    }
                    match self.exec_stmt(body, env)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                }
                Ok(Flow::Normal)
            }
            StmtKind::For {
                init,
                test,
                update,
                body,
            } => {
                let loop_env = env.child();
                if let Some(init) = init {
                    match self.exec_stmt(init, &loop_env)? {
                        Flow::Normal => {}
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        Flow::Break | Flow::Continue => {}
                    }
                }
                loop {
                    self.tick(stmt.line, 1)?;
                    if let Some(test) = test {
                        let value = self.eval_expr(test, &loop_env)?;
                        if !truthy(&value) {
                            break;
                        }
                    }
                    match self.exec_stmt(body, &loop_env)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                    if let Some(update) = update {
                        self.eval_expr(update, &loop_env)?;
                    }
                }
                Ok(Flow::Normal)
            }
            StmtKind::ForOf {
                name,
                constant,
                iter,
                body,
                keys,
            } => {
                let iterable = self.eval_expr(iter, env)?;
                let mut items: Vec<Value> = Vec::new();
                match &iterable {
                    Value::Array(array) => {
                        let snapshot = array.borrow().clone();
                        if *keys {
                            for index in 0..snapshot.len() {
                                items.push(Value::Str(Rc::from(index.to_string())));
                            }
                        } else {
                            items = snapshot;
                        }
                    }
                    Value::Str(text) => {
                        if *keys {
                            for index in 0..text.chars().count() {
                                items.push(Value::Str(Rc::from(index.to_string())));
                            }
                        } else {
                            let chars: Vec<char> = text.chars().collect();
                            self.charge(chars.len().saturating_mul(16), stmt.line, 1)?;
                            for ch in chars {
                                items.push(Value::Str(Rc::from(ch.to_string())));
                            }
                        }
                    }
                    Value::Object(object) => {
                        if *keys {
                            for key in object.borrow().keys() {
                                items.push(Value::Str(Rc::from(key.as_str())));
                            }
                        } else {
                            return Err(self.error(
                                "type_error",
                                "this value is not iterable with for-of",
                                stmt.line,
                                1,
                            ));
                        }
                    }
                    Value::Undefined | Value::Null => {
                        return Err(self.error(
                            "type_error",
                            "cannot iterate null or undefined",
                            stmt.line,
                            1,
                        ));
                    }
                    _ => {
                        if *keys {
                            return Ok(Flow::Normal);
                        }
                        return Err(self.error(
                            "type_error",
                            "this value is not iterable",
                            stmt.line,
                            1,
                        ));
                    }
                }
                for item in items {
                    self.tick(stmt.line, 1)?;
                    let iteration_env = env.child();
                    if iteration_env.declare(name, item, *constant).is_err() {
                        return Err(self.error(
                            "constant_assignment",
                            "cannot bind loop variable",
                            stmt.line,
                            1,
                        ));
                    }
                    match self.exec_stmt(body, &iteration_env)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                }
                Ok(Flow::Normal)
            }
            StmtKind::Block(stmts) => {
                let child = env.child();
                self.run_stmts(stmts, &child)
            }
            StmtKind::Break => Ok(Flow::Break),
            StmtKind::Continue => Ok(Flow::Continue),
            StmtKind::Throw(expr) => {
                let _ = self.eval_expr(expr, env)?;
                Err(self.error("thrown", "the script threw a value", stmt.line, 1))
            }
        }
    }
}

fn native_object(entries: &[(&str, NativeKind)]) -> Value {
    let mut map = BTreeMap::new();
    for (name, kind) in entries {
        map.insert((*name).to_owned(), Value::Native(*kind));
    }
    Value::Object(Rc::new(RefCell::new(map)))
}

// Expressions and values ----------------------------------------------------

fn truthy(value: &Value) -> bool {
    match value {
        Value::Undefined | Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => *number != 0.0 && !number.is_nan(),
        Value::Str(text) => !text.is_empty(),
        _ => true,
    }
}

fn value_type_name(value: &Value) -> &'static str {
    match value {
        Value::Undefined => "undefined",
        Value::Null => "object",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::Str(_) => "string",
        Value::Function(_) | Value::Native(_) => "function",
        Value::Array(_) | Value::Object(_) => "object",
    }
}

fn array_index(key: &str) -> Option<usize> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    if !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse().ok()
}

fn is_blocked_property(key: &str) -> bool {
    matches!(key, "__proto__" | "prototype" | "constructor")
}

fn strict_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::Array(a), Value::Array(b)) => Rc::ptr_eq(a, b),
        (Value::Object(a), Value::Object(b)) => Rc::ptr_eq(a, b),
        (Value::Function(a), Value::Function(b)) => Rc::ptr_eq(a, b),
        (Value::Native(a), Value::Native(b)) => a == b,
        _ => false,
    }
}

impl Interp {
    fn eval_prop(&mut self, prop: &Prop, env: &Env) -> Result<String, JsError> {
        match prop {
            Prop::Static(name) => Ok(name.clone()),
            Prop::Computed(expr) => {
                let value = self.eval_expr(expr, env)?;
                Ok(self.to_key(&value))
            }
        }
    }

    fn to_key(&self, value: &Value) -> String {
        self.to_js_string(value)
    }

    fn to_js_string(&self, value: &Value) -> String {
        match value {
            Value::Undefined => "undefined".to_owned(),
            Value::Null => "null".to_owned(),
            Value::Bool(true) => "true".to_owned(),
            Value::Bool(false) => "false".to_owned(),
            Value::Number(number) => js_number_to_string(*number),
            Value::Str(text) => text.to_string(),
            Value::Array(array) => {
                let items = array.borrow();
                items
                    .iter()
                    .map(|item| self.to_js_string(item))
                    .collect::<Vec<_>>()
                    .join(",")
            }
            Value::Object(_) => "[object Object]".to_owned(),
            Value::Function(_) | Value::Native(_) => "function".to_owned(),
        }
    }

    fn coerce_number(&mut self, value: &Value, line: u32, column: u32) -> Result<f64, JsError> {
        let number = match value {
            Value::Null => 0.0,
            Value::Bool(flag) => {
                if *flag {
                    1.0
                } else {
                    0.0
                }
            }
            Value::Number(number) => *number,
            Value::Str(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    0.0
                } else {
                    trimmed.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
            Value::Undefined => f64::NAN,
            _ => {
                return Err(self.error(
                    "type_error",
                    "this value cannot be converted to a number",
                    line,
                    column,
                ));
            }
        };
        if !number.is_finite() {
            return Err(self.error("non_finite", "a number is not finite", line, column));
        }
        Ok(number)
    }

    fn binary_value(
        &mut self,
        op: BinOp,
        left: Value,
        right: Value,
        line: u32,
        column: u32,
    ) -> Result<Value, JsError> {
        if matches!(op, BinOp::Add)
            && (matches!(left, Value::Str(_)) || matches!(right, Value::Str(_)))
        {
            let text = format!("{}{}", self.to_js_string(&left), self.to_js_string(&right));
            self.charge(text.len(), line, column)?;
            return Ok(Value::Str(Rc::from(text)));
        }
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod | BinOp::Pow => {
                let a = self.coerce_number(&left, line, column)?;
                let b = self.coerce_number(&right, line, column)?;
                let value = match op {
                    BinOp::Add => a + b,
                    BinOp::Sub => a - b,
                    BinOp::Mul => a * b,
                    BinOp::Div => {
                        if b == 0.0 {
                            f64::NAN
                        } else {
                            a / b
                        }
                    }
                    BinOp::Mod => {
                        if b == 0.0 {
                            f64::NAN
                        } else {
                            a % b
                        }
                    }
                    BinOp::Pow => a.powf(b),
                    _ => unreachable!(),
                };
                if !value.is_finite() {
                    return Err(self.error("non_finite", "a number is not finite", line, column));
                }
                Ok(Value::Number(value))
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let ordering = if let (Value::Str(a), Value::Str(b)) = (&left, &right) {
                    a.cmp(b)
                } else {
                    let a = self.coerce_number(&left, line, column)?;
                    let b = self.coerce_number(&right, line, column)?;
                    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
                };
                let result = match op {
                    BinOp::Lt => ordering.is_lt(),
                    BinOp::Le => ordering.is_le(),
                    BinOp::Gt => ordering.is_gt(),
                    BinOp::Ge => ordering.is_ge(),
                    _ => unreachable!(),
                };
                Ok(Value::Bool(result))
            }
            BinOp::StrictEq => Ok(Value::Bool(strict_equal(&left, &right))),
            BinOp::StrictNe => Ok(Value::Bool(!strict_equal(&left, &right))),
            BinOp::Eq => Ok(Value::Bool(self.loose_equal(&left, &right, line, column)?)),
            BinOp::Ne => Ok(Value::Bool(!self.loose_equal(&left, &right, line, column)?)),
        }
    }

    fn loose_equal(
        &mut self,
        left: &Value,
        right: &Value,
        line: u32,
        column: u32,
    ) -> Result<bool, JsError> {
        match (left, right) {
            (Value::Null | Value::Undefined, Value::Null | Value::Undefined) => Ok(true),
            (Value::Bool(_), _) | (_, Value::Bool(_)) => {
                let a = self.coerce_number(left, line, column)?;
                let b = self.coerce_number(right, line, column)?;
                Ok(a == b)
            }
            (Value::Number(_), Value::Str(_)) | (Value::Str(_), Value::Number(_)) => {
                let a = self.coerce_number(left, line, column)?;
                let b = self.coerce_number(right, line, column)?;
                Ok(a == b)
            }
            _ => Ok(strict_equal(left, right)),
        }
    }

    fn eval_expr(&mut self, expr: &Expr, env: &Env) -> Result<Value, JsError> {
        self.tick(expr.line, expr.column)?;
        let line = expr.line;
        let column = expr.column;
        match &expr.kind {
            ExprKind::Null => Ok(Value::Null),
            ExprKind::Bool(flag) => Ok(Value::Bool(*flag)),
            ExprKind::Number(number) => Ok(Value::Number(*number)),
            ExprKind::Str(text) => {
                self.charge(text.len(), line, column)?;
                Ok(Value::Str(Rc::from(text.as_str())))
            }
            ExprKind::Ident(name) => {
                env.lookup(name)
                    .map(|binding| binding.value)
                    .ok_or_else(|| {
                        self.error(
                            "reference_error",
                            "an identifier is not defined",
                            line,
                            column,
                        )
                    })
            }
            ExprKind::Array(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval_expr(item, env)?);
                }
                self.charge(values.len().saturating_mul(16), line, column)?;
                Ok(Value::Array(Rc::new(RefCell::new(values))))
            }
            ExprKind::Object(entries) => {
                let mut map = BTreeMap::new();
                for (key, value_expr) in entries {
                    if is_blocked_property(key) {
                        return Err(self.error(
                            "type_error",
                            "this property name is not allowed",
                            line,
                            column,
                        ));
                    }
                    let value = self.eval_expr(value_expr, env)?;
                    self.charge(key.len().saturating_add(24), line, column)?;
                    map.insert(key.clone(), value);
                }
                Ok(Value::Object(Rc::new(RefCell::new(map))))
            }
            ExprKind::Function { name, params, body } => Ok(Value::Function(Rc::new(JsFunction {
                name: name.clone(),
                params: params.clone(),
                body: FunctionBody::Block(body.clone()),
                env: env.clone(),
            }))),
            ExprKind::Arrow { params, body } => {
                let body = match body {
                    ArrowBody::Expr(expr) => FunctionBody::Expr((**expr).clone()),
                    ArrowBody::Block(body) => FunctionBody::Block(body.clone()),
                };
                Ok(Value::Function(Rc::new(JsFunction {
                    name: None,
                    params: params.clone(),
                    body,
                    env: env.clone(),
                })))
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Typeof => {
                    if let ExprKind::Ident(name) = &inner.kind {
                        return Ok(Value::Str(Rc::from(match env.lookup(name) {
                            Some(binding) => value_type_name(&binding.value),
                            None => "undefined",
                        })));
                    }
                    let value = self.eval_expr(inner, env)?;
                    Ok(Value::Str(Rc::from(value_type_name(&value))))
                }
                UnaryOp::Not => Ok(Value::Bool(!truthy(&self.eval_expr(inner, env)?))),
                UnaryOp::Neg | UnaryOp::Pos => {
                    let value = self.eval_expr(inner, env)?;
                    let number = self.coerce_number(&value, line, column)?;
                    Ok(Value::Number(if matches!(op, UnaryOp::Neg) {
                        -number
                    } else {
                        number
                    }))
                }
                UnaryOp::Void => {
                    self.eval_expr(inner, env)?;
                    Ok(Value::Undefined)
                }
            },
            ExprKind::Binary { op, left, right } => {
                let left = self.eval_expr(left, env)?;
                let right = self.eval_expr(right, env)?;
                self.binary_value(*op, left, right, line, column)
            }
            ExprKind::Logical { op, left, right } => {
                let left = self.eval_expr(left, env)?;
                let take_left = match op {
                    LogicalOp::And => !truthy(&left),
                    LogicalOp::Or => truthy(&left),
                    LogicalOp::Nullish => !matches!(left, Value::Null | Value::Undefined),
                };
                if take_left {
                    Ok(left)
                } else {
                    self.eval_expr(right, env)
                }
            }
            ExprKind::Conditional {
                test,
                then_expr,
                else_expr,
            } => {
                let test = self.eval_expr(test, env)?;
                if truthy(&test) {
                    self.eval_expr(then_expr, env)
                } else {
                    self.eval_expr(else_expr, env)
                }
            }
            ExprKind::Assign { target, op, value } => {
                let reference = self.resolve_ref(target, env)?;
                if matches!(op, AssignOp::Set) {
                    let value = self.eval_expr(value, env)?;
                    self.write_ref(&reference, env, value.clone(), line, column)?;
                    return Ok(value);
                }
                let old = self.read_ref(&reference, env, line, column)?;
                if matches!(op, AssignOp::Or) {
                    if truthy(&old) {
                        return Ok(old);
                    }
                    let value = self.eval_expr(value, env)?;
                    self.write_ref(&reference, env, value.clone(), line, column)?;
                    return Ok(value);
                }
                if matches!(op, AssignOp::And) {
                    if !truthy(&old) {
                        return Ok(old);
                    }
                    let value = self.eval_expr(value, env)?;
                    self.write_ref(&reference, env, value.clone(), line, column)?;
                    return Ok(value);
                }
                if matches!(op, AssignOp::Nullish) {
                    if !matches!(old, Value::Null | Value::Undefined) {
                        return Ok(old);
                    }
                    let value = self.eval_expr(value, env)?;
                    self.write_ref(&reference, env, value.clone(), line, column)?;
                    return Ok(value);
                }
                let right = self.eval_expr(value, env)?;
                let binary = match op {
                    AssignOp::Add => BinOp::Add,
                    AssignOp::Sub => BinOp::Sub,
                    AssignOp::Mul => BinOp::Mul,
                    AssignOp::Div => BinOp::Div,
                    AssignOp::Mod => BinOp::Mod,
                    _ => unreachable!(),
                };
                let result = self.binary_value(binary, old, right, line, column)?;
                self.write_ref(&reference, env, result.clone(), line, column)?;
                Ok(result)
            }
            ExprKind::Update { target, op, prefix } => {
                let reference = self.resolve_ref(target, env)?;
                let old = self.read_ref(&reference, env, line, column)?;
                let number = self.coerce_number(&old, line, column)?;
                let next = if matches!(op, UpdateOp::Inc) {
                    number + 1.0
                } else {
                    number - 1.0
                };
                if !next.is_finite() {
                    return Err(self.error("non_finite", "a number is not finite", line, column));
                }
                let next_value = Value::Number(next);
                self.write_ref(&reference, env, next_value.clone(), line, column)?;
                if *prefix { Ok(next_value) } else { Ok(old) }
            }
            ExprKind::Member { object, prop } => {
                let base = self.eval_expr(object, env)?;
                let key = self.eval_prop(prop, env)?;
                self.read_member(&base, &key, line, column)
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Member { object, prop } = &callee.kind {
                    let base = self.eval_expr(object, env)?;
                    let key = self.eval_prop(prop, env)?;
                    let mut arguments = Vec::with_capacity(args.len());
                    for arg in args {
                        arguments.push(self.eval_expr(arg, env)?);
                    }
                    if let Some(result) =
                        self.call_method(&base, &key, arguments.clone(), line, column)?
                    {
                        return Ok(result);
                    }
                    let function = self.read_member(&base, &key, line, column)?;
                    self.call_value(function, arguments, line, column)
                } else {
                    let function = self.eval_expr(callee, env)?;
                    let mut arguments = Vec::with_capacity(args.len());
                    for arg in args {
                        arguments.push(self.eval_expr(arg, env)?);
                    }
                    self.call_value(function, arguments, line, column)
                }
            }
            ExprKind::Sequence(items) => {
                let mut last = Value::Undefined;
                for item in items {
                    last = self.eval_expr(item, env)?;
                }
                Ok(last)
            }
        }
    }

    fn resolve_ref(&mut self, target: &Expr, env: &Env) -> Result<Ref, JsError> {
        match &target.kind {
            ExprKind::Ident(name) => Ok(Ref::Var(name.clone())),
            ExprKind::Member { object, prop } => {
                let base = self.eval_expr(object, env)?;
                let key = self.eval_prop(prop, env)?;
                Ok(Ref::Member { base, key })
            }
            _ => Err(self.error(
                "type_error",
                "invalid assignment target",
                target.line,
                target.column,
            )),
        }
    }

    fn read_ref(
        &mut self,
        reference: &Ref,
        env: &Env,
        line: u32,
        column: u32,
    ) -> Result<Value, JsError> {
        match reference {
            Ref::Var(name) => env
                .lookup(name)
                .map(|binding| binding.value)
                .ok_or_else(|| {
                    self.error(
                        "reference_error",
                        "an identifier is not defined",
                        line,
                        column,
                    )
                }),
            Ref::Member { base, key } => self.read_member(base, key, line, column),
        }
    }

    fn write_ref(
        &mut self,
        reference: &Ref,
        env: &Env,
        value: Value,
        line: u32,
        column: u32,
    ) -> Result<(), JsError> {
        match reference {
            Ref::Var(name) => env.assign(name, value).map_err(|code| match code {
                "constant_assignment" => self.error(
                    "constant_assignment",
                    "a constant cannot be reassigned",
                    line,
                    column,
                ),
                _ => self.error(
                    "reference_error",
                    "an identifier is not defined",
                    line,
                    column,
                ),
            }),
            Ref::Member { base, key } => self.write_member(base, key, value, line, column),
        }
    }

    fn read_member(
        &mut self,
        base: &Value,
        key: &str,
        line: u32,
        column: u32,
    ) -> Result<Value, JsError> {
        if is_blocked_property(key) {
            return Ok(Value::Undefined);
        }
        match base {
            Value::Object(object) => Ok(object
                .borrow()
                .get(key)
                .cloned()
                .unwrap_or(Value::Undefined)),
            Value::Array(array) => {
                if key == "length" {
                    return Ok(Value::Number(array.borrow().len() as f64));
                }
                Ok(array_index(key)
                    .and_then(|index| array.borrow().get(index).cloned())
                    .unwrap_or(Value::Undefined))
            }
            Value::Str(text) => {
                if key == "length" {
                    return Ok(Value::Number(text.chars().count() as f64));
                }
                if let Some(index) = array_index(key)
                    && let Some(ch) = text.chars().nth(index)
                {
                    return Ok(Value::Str(Rc::from(ch.to_string())));
                }
                Ok(Value::Undefined)
            }
            Value::Undefined | Value::Null => Err(self.error(
                "type_error",
                "cannot read a property of null or undefined",
                line,
                column,
            )),
            _ => Ok(Value::Undefined),
        }
    }

    fn write_member(
        &mut self,
        base: &Value,
        key: &str,
        value: Value,
        line: u32,
        column: u32,
    ) -> Result<(), JsError> {
        if is_blocked_property(key) {
            return Err(self.error(
                "type_error",
                "this property name is not allowed",
                line,
                column,
            ));
        }
        match base {
            Value::Object(object) => {
                let is_new = !object.borrow().contains_key(key);
                if is_new {
                    self.charge(key.len().saturating_add(24), line, column)?;
                }
                object.borrow_mut().insert(key.to_owned(), value);
                Ok(())
            }
            Value::Array(array) => {
                if key == "length" {
                    return Err(self.error(
                        "range_error",
                        "array length cannot be assigned",
                        line,
                        column,
                    ));
                }
                let index = array_index(key).ok_or_else(|| {
                    self.error(
                        "type_error",
                        "array properties must be numeric indices",
                        line,
                        column,
                    )
                })?;
                let length = array.borrow().len();
                if index > length {
                    return Err(self.error(
                        "range_error",
                        "array index assignment would create a hole",
                        line,
                        column,
                    ));
                }
                if index == length {
                    self.charge(16, line, column)?;
                    array.borrow_mut().push(value);
                } else {
                    array.borrow_mut()[index] = value;
                }
                Ok(())
            }
            _ => Err(self.error(
                "type_error",
                "this value does not support property assignment",
                line,
                column,
            )),
        }
    }
}

fn arg(args: &[Value], index: usize) -> Value {
    args.get(index).cloned().unwrap_or(Value::Undefined)
}

impl Interp {
    fn slice_bounds(
        &mut self,
        len: usize,
        args: &[Value],
        line: u32,
        column: u32,
    ) -> Result<(usize, usize), JsError> {
        let clamp = |value: f64, len: usize| -> usize {
            if value < 0.0 {
                let shifted = len as f64 + value;
                if shifted < 0.0 { 0 } else { shifted as usize }
            } else if value >= len as f64 {
                len
            } else {
                value as usize
            }
        };
        let start = match arg(args, 0) {
            Value::Undefined => 0,
            value => {
                let n = self.coerce_number(&value, line, column)?.trunc();
                clamp(n, len)
            }
        };
        let end = match arg(args, 1) {
            Value::Undefined => len,
            value => {
                let n = self.coerce_number(&value, line, column)?.trunc();
                clamp(n, len)
            }
        };
        Ok((start.min(end), end))
    }

    fn call_method(
        &mut self,
        base: &Value,
        key: &str,
        args: Vec<Value>,
        line: u32,
        column: u32,
    ) -> Result<Option<Value>, JsError> {
        match base {
            Value::Array(array) => match key {
                "push" => {
                    for value in args {
                        self.charge(16, line, column)?;
                        array.borrow_mut().push(value);
                    }
                    return Ok(Some(Value::Number(array.borrow().len() as f64)));
                }
                "pop" => return Ok(Some(array.borrow_mut().pop().unwrap_or(Value::Undefined))),
                "shift" => {
                    let mut items = array.borrow_mut();
                    if items.is_empty() {
                        return Ok(Some(Value::Undefined));
                    }
                    return Ok(Some(items.remove(0)));
                }
                "unshift" => {
                    let count = args.len();
                    self.charge(count.saturating_mul(16), line, column)?;
                    let mut items = array.borrow_mut();
                    for (offset, value) in args.into_iter().enumerate() {
                        items.insert(offset, value);
                    }
                    return Ok(Some(Value::Number(items.len() as f64)));
                }
                "reverse" => {
                    array.borrow_mut().reverse();
                    return Ok(Some(Value::Array(array.clone())));
                }
                "join" => {
                    let separator = match arg(&args, 0) {
                        Value::Undefined | Value::Null => ",".to_owned(),
                        value => self.to_js_string(&value),
                    };
                    let items = array.borrow().clone();
                    let mut pieces = Vec::with_capacity(items.len());
                    let mut total = 0usize;
                    for item in &items {
                        if matches!(item, Value::Undefined | Value::Null) {
                            pieces.push(String::new());
                            continue;
                        }
                        let piece = self.to_js_string(item);
                        total = total.saturating_add(piece.len());
                        pieces.push(piece);
                    }
                    total = total.saturating_add(
                        separator
                            .len()
                            .saturating_mul(items.len().saturating_sub(1)),
                    );
                    self.charge(total, line, column)?;
                    let joined = pieces.join(&separator);
                    return Ok(Some(Value::Str(Rc::from(joined))));
                }
                "slice" => {
                    let items = array.borrow().clone();
                    let (start, end) = self.slice_bounds(items.len(), &args, line, column)?;
                    let part = items[start..end].to_vec();
                    self.charge(part.len().saturating_mul(16), line, column)?;
                    return Ok(Some(Value::Array(Rc::new(RefCell::new(part)))));
                }
                "indexOf" | "includes" => {
                    let items = array.borrow().clone();
                    let needle = arg(&args, 0);
                    let len = items.len();
                    let mut from = 0usize;
                    if let Some(value) = args.get(1)
                        && !matches!(value, Value::Undefined)
                    {
                        let n = self.coerce_number(value, line, column)?.trunc();
                        from = if n < 0.0 {
                            (len as f64 + n).max(0.0) as usize
                        } else {
                            n.min(len as f64) as usize
                        };
                    }
                    for (index, item) in items.iter().enumerate().skip(from) {
                        if strict_equal(item, &needle) {
                            return Ok(Some(if key == "indexOf" {
                                Value::Number(index as f64)
                            } else {
                                Value::Bool(true)
                            }));
                        }
                    }
                    return Ok(Some(if key == "indexOf" {
                        Value::Number(-1.0)
                    } else {
                        Value::Bool(false)
                    }));
                }
                "concat" => {
                    let mut items = array.borrow().clone();
                    for value in &args {
                        if let Value::Array(other) = value {
                            let other = other.borrow().clone();
                            self.charge(other.len().saturating_mul(16), line, column)?;
                            items.extend(other);
                        } else {
                            self.charge(16, line, column)?;
                            items.push(value.clone());
                        }
                    }
                    return Ok(Some(Value::Array(Rc::new(RefCell::new(items)))));
                }
                "map" | "filter" | "forEach" | "some" | "every" | "find" | "findIndex" => {
                    let callback = arg(&args, 0);
                    if !matches!(callback, Value::Function(_) | Value::Native(_)) {
                        return Err(self.error(
                            "type_error",
                            "this array method requires a callback function",
                            line,
                            column,
                        ));
                    }
                    let items = array.borrow().clone();
                    let mut mapped = Vec::new();
                    for (index, item) in items.iter().enumerate() {
                        let outcome = self.call_value(
                            callback.clone(),
                            vec![item.clone(), Value::Number(index as f64)],
                            line,
                            column,
                        )?;
                        match key {
                            "map" => {
                                self.charge(16, line, column)?;
                                mapped.push(outcome);
                            }
                            "filter" => {
                                if truthy(&outcome) {
                                    self.charge(16, line, column)?;
                                    mapped.push(item.clone());
                                }
                            }
                            "forEach" => {}
                            "some" => {
                                if truthy(&outcome) {
                                    return Ok(Some(Value::Bool(true)));
                                }
                            }
                            "every" => {
                                if !truthy(&outcome) {
                                    return Ok(Some(Value::Bool(false)));
                                }
                            }
                            "find" => {
                                if truthy(&outcome) {
                                    return Ok(Some(item.clone()));
                                }
                            }
                            "findIndex" if truthy(&outcome) => {
                                return Ok(Some(Value::Number(index as f64)));
                            }
                            _ => {}
                        }
                    }
                    return Ok(Some(match key {
                        "map" | "filter" => Value::Array(Rc::new(RefCell::new(mapped))),
                        "some" => Value::Bool(false),
                        "every" => Value::Bool(true),
                        "find" => Value::Undefined,
                        "findIndex" => Value::Number(-1.0),
                        _ => Value::Undefined,
                    }));
                }
                "reduce" => {
                    let callback = arg(&args, 0);
                    if !matches!(callback, Value::Function(_) | Value::Native(_)) {
                        return Err(self.error(
                            "type_error",
                            "reduce requires a callback function",
                            line,
                            column,
                        ));
                    }
                    let items = array.borrow().clone();
                    let (mut accumulator, start) = if args.len() >= 2 {
                        (args[1].clone(), 0)
                    } else if let Some(first) = items.first() {
                        (first.clone(), 1)
                    } else {
                        return Err(self.error(
                            "type_error",
                            "reduce of an empty array requires an initial value",
                            line,
                            column,
                        ));
                    };
                    for (index, item) in items.iter().enumerate().skip(start) {
                        accumulator = self.call_value(
                            callback.clone(),
                            vec![accumulator, item.clone(), Value::Number(index as f64)],
                            line,
                            column,
                        )?;
                    }
                    return Ok(Some(accumulator));
                }
                _ => {}
            },
            Value::Str(text) => {
                let text = text.to_string();
                match key {
                    "trim" => return Ok(Some(Value::Str(Rc::from(text.trim())))),
                    "trimStart" => return Ok(Some(Value::Str(Rc::from(text.trim_start())))),
                    "trimEnd" => return Ok(Some(Value::Str(Rc::from(text.trim_end())))),
                    "toUpperCase" => {
                        let out = text.to_uppercase();
                        self.charge(out.len(), line, column)?;
                        return Ok(Some(Value::Str(Rc::from(out))));
                    }
                    "toLowerCase" => {
                        let out = text.to_lowercase();
                        self.charge(out.len(), line, column)?;
                        return Ok(Some(Value::Str(Rc::from(out))));
                    }
                    "slice" => {
                        let chars: Vec<char> = text.chars().collect();
                        let (start, end) = self.slice_bounds(chars.len(), &args, line, column)?;
                        let out: String = chars[start..end].iter().collect();
                        self.charge(out.len(), line, column)?;
                        return Ok(Some(Value::Str(Rc::from(out))));
                    }
                    "substring" | "substr" => {
                        let chars: Vec<char> = text.chars().collect();
                        let len = chars.len();
                        let mut start = match arg(&args, 0) {
                            Value::Undefined => 0,
                            value => {
                                self.coerce_number(&value, line, column)?
                                    .trunc()
                                    .clamp(0.0, len as f64) as usize
                            }
                        };
                        let mut end = if key == "substring" {
                            match arg(&args, 1) {
                                Value::Undefined => len,
                                value => self
                                    .coerce_number(&value, line, column)?
                                    .trunc()
                                    .clamp(0.0, len as f64)
                                    as usize,
                            }
                        } else {
                            let length = match arg(&args, 1) {
                                Value::Undefined => len.saturating_sub(start),
                                value => self
                                    .coerce_number(&value, line, column)?
                                    .trunc()
                                    .clamp(0.0, len as f64)
                                    as usize,
                            };
                            start.saturating_add(length).min(len)
                        };
                        if key == "substring" && start > end {
                            std::mem::swap(&mut start, &mut end);
                        }
                        let out: String = chars[start..end].iter().collect();
                        self.charge(out.len(), line, column)?;
                        return Ok(Some(Value::Str(Rc::from(out))));
                    }
                    "indexOf" | "includes" | "startsWith" | "endsWith" => {
                        let needle = self.to_js_string(&arg(&args, 0));
                        let position = match arg(&args, 1) {
                            Value::Undefined => None,
                            value => {
                                Some(self.coerce_number(&value, line, column)?.trunc().max(0.0)
                                    as usize)
                            }
                        };
                        if key == "startsWith" {
                            let offset = position.unwrap_or(0);
                            if offset <= text.len() && text.is_char_boundary(offset) {
                                return Ok(Some(Value::Bool(text[offset..].starts_with(&needle))));
                            }
                            return Ok(Some(Value::Bool(false)));
                        }
                        if key == "endsWith" {
                            let end = position.map(|p| p.min(text.len())).unwrap_or(text.len());
                            if text.is_char_boundary(end) {
                                return Ok(Some(Value::Bool(text[..end].ends_with(&needle))));
                            }
                            return Ok(Some(Value::Bool(false)));
                        }
                        let found = position
                            .and_then(|offset| {
                                if offset <= text.len() && text.is_char_boundary(offset) {
                                    text[offset..].find(&needle).map(|i| i + offset)
                                } else {
                                    None
                                }
                            })
                            .or_else(|| {
                                if position.is_none() {
                                    text.find(&needle)
                                } else {
                                    None
                                }
                            });
                        if key == "includes" {
                            return Ok(Some(Value::Bool(found.is_some())));
                        }
                        let char_index = found
                            .map(|byte| text[..byte].chars().count())
                            .map(|i| i as f64)
                            .unwrap_or(-1.0);
                        return Ok(Some(Value::Number(char_index)));
                    }
                    "split" => {
                        let separator = arg(&args, 0);
                        let limit_value = arg(&args, 1);
                        let limit = match limit_value {
                            Value::Undefined => usize::MAX,
                            value => self
                                .coerce_number(&value, line, column)?
                                .trunc()
                                .clamp(0.0, 1_000_000.0)
                                as usize,
                        };
                        if limit == 0 {
                            return Ok(Some(Value::Array(Rc::new(RefCell::new(Vec::new())))));
                        }
                        let mut pieces: Vec<Value> = Vec::new();
                        let mut total = 0usize;
                        match separator {
                            Value::Undefined => {
                                total = text.len();
                                pieces.push(Value::Str(Rc::from(text.as_str())));
                            }
                            _ => {
                                let sep = self.to_js_string(&separator);
                                if sep.is_empty() {
                                    for ch in text.chars().take(limit) {
                                        total = total.saturating_add(ch.len_utf8());
                                        pieces.push(Value::Str(Rc::from(ch.to_string())));
                                    }
                                } else {
                                    for part in text.split(sep.as_str()).take(limit) {
                                        total = total.saturating_add(part.len());
                                        pieces.push(Value::Str(Rc::from(part)));
                                    }
                                }
                            }
                        }
                        self.charge(
                            total.saturating_add(pieces.len().saturating_mul(16)),
                            line,
                            column,
                        )?;
                        return Ok(Some(Value::Array(Rc::new(RefCell::new(pieces)))));
                    }
                    "replace" | "replaceAll" => {
                        let find = self.to_js_string(&arg(&args, 0));
                        let replacement = self.to_js_string(&arg(&args, 1));
                        let out = if key == "replace" || find.is_empty() {
                            if key == "replaceAll" && find.is_empty() {
                                return Err(self.error(
                                    "type_error",
                                    "replaceAll requires a non-empty search string",
                                    line,
                                    column,
                                ));
                            }
                            text.replacen(&find, &replacement, 1)
                        } else {
                            text.replace(&find, &replacement)
                        };
                        self.charge(out.len(), line, column)?;
                        return Ok(Some(Value::Str(Rc::from(out))));
                    }
                    "repeat" => {
                        let count = self.coerce_number(&arg(&args, 0), line, column)?.trunc();
                        if count < 0.0 || count > 1_000_000.0 {
                            return Err(self.error(
                                "range_error",
                                "repeat count is out of range",
                                line,
                                column,
                            ));
                        }
                        let total = text.len().saturating_mul(count as usize);
                        self.charge(total, line, column)?;
                        if total > self.heap_bytes {
                            return Err(self.error(
                                "memory_limit",
                                "the script allocation budget was exhausted",
                                line,
                                column,
                            ));
                        }
                        return Ok(Some(Value::Str(Rc::from(text.repeat(count as usize)))));
                    }
                    "charAt" => {
                        let index = match arg(&args, 0) {
                            Value::Undefined => 0,
                            value => self.coerce_number(&value, line, column)?.trunc() as i64,
                        };
                        if index < 0 {
                            return Ok(Some(Value::Str(Rc::from(""))));
                        }
                        let out = text
                            .chars()
                            .nth(index as usize)
                            .map(|c| c.to_string())
                            .unwrap_or_default();
                        return Ok(Some(Value::Str(Rc::from(out))));
                    }
                    "concat" => {
                        let mut out = text.clone();
                        for value in &args {
                            out.push_str(&self.to_js_string(value));
                        }
                        self.charge(out.len(), line, column)?;
                        return Ok(Some(Value::Str(Rc::from(out))));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(None)
    }
}

impl Interp {
    fn object_entries(
        &self,
        value: &Value,
        line: u32,
        column: u32,
    ) -> Result<Vec<(String, Value)>, JsError> {
        match value {
            Value::Object(object) => Ok(object
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()),
            Value::Array(array) => Ok(array
                .borrow()
                .iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v.clone()))
                .collect()),
            Value::Str(text) => Ok(text
                .chars()
                .enumerate()
                .map(|(i, c)| (i.to_string(), Value::Str(Rc::from(c.to_string()))))
                .collect()),
            Value::Undefined | Value::Null => Err(self.error(
                "type_error",
                "cannot read properties of null or undefined",
                line,
                column,
            )),
            _ => Ok(Vec::new()),
        }
    }

    fn call_js(
        &mut self,
        function: &Rc<JsFunction>,
        args: Vec<Value>,
        line: u32,
        column: u32,
    ) -> Result<Value, JsError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error(
                "recursion_limit",
                "the script call depth limit was reached",
                line,
                column,
            ));
        }
        let scope = function.env.child();
        for (index, name) in function.params.iter().enumerate() {
            let value = args.get(index).cloned().unwrap_or(Value::Undefined);
            if scope.declare(name, value, false).is_err() {
                return Err(self.error(
                    "constant_assignment",
                    "cannot bind a function parameter",
                    line,
                    column,
                ));
            }
        }
        self.depth += 1;
        let result = match &function.body {
            FunctionBody::Block(stmts) => match self.run_stmts(stmts, &scope) {
                Ok(Flow::Return(value)) => Ok(value),
                Ok(_) => Ok(Value::Undefined),
                Err(error) => Err(error),
            },
            FunctionBody::Expr(expr) => self.eval_expr(expr, &scope),
        };
        self.depth -= 1;
        result
    }

    fn call_value(
        &mut self,
        function: Value,
        args: Vec<Value>,
        line: u32,
        column: u32,
    ) -> Result<Value, JsError> {
        match function {
            Value::Function(function) => self.call_js(&function, args, line, column),
            Value::Native(kind) => self.call_native(kind, args, line, column),
            _ => Err(self.error("type_error", "this value is not a function", line, column)),
        }
    }

    fn numeric(&mut self, value: &Value, line: u32, column: u32) -> Result<f64, JsError> {
        let number = self.coerce_number(value, line, column)?;
        if !number.is_finite() {
            return Err(self.error("non_finite", "a number is not finite", line, column));
        }
        Ok(number)
    }

    fn call_native(
        &mut self,
        kind: NativeKind,
        args: Vec<Value>,
        line: u32,
        column: u32,
    ) -> Result<Value, JsError> {
        match kind {
            NativeKind::ObjectKeys | NativeKind::ObjectValues | NativeKind::ObjectEntries => {
                let entries = self.object_entries(&arg(&args, 0), line, column)?;
                self.charge(entries.len().saturating_mul(16), line, column)?;
                let items: Vec<Value> = entries
                    .into_iter()
                    .map(|(key, value)| match kind {
                        NativeKind::ObjectKeys => Value::Str(Rc::from(key)),
                        NativeKind::ObjectValues => value,
                        _ => Value::Array(Rc::new(RefCell::new(vec![
                            Value::Str(Rc::from(key)),
                            value,
                        ]))),
                    })
                    .collect();
                Ok(Value::Array(Rc::new(RefCell::new(items))))
            }
            NativeKind::ArrayIsArray => Ok(Value::Bool(matches!(arg(&args, 0), Value::Array(_)))),
            NativeKind::ArrayFrom => match arg(&args, 0) {
                Value::Array(array) => {
                    let items = array.borrow().clone();
                    self.charge(items.len().saturating_mul(16), line, column)?;
                    Ok(Value::Array(Rc::new(RefCell::new(items))))
                }
                Value::Str(text) => {
                    let chars: Vec<Value> = text
                        .chars()
                        .map(|c| Value::Str(Rc::from(c.to_string())))
                        .collect();
                    self.charge(chars.len().saturating_mul(16), line, column)?;
                    Ok(Value::Array(Rc::new(RefCell::new(chars))))
                }
                _ => Err(self.error(
                    "type_error",
                    "Array.from accepts an array or a string in this subset",
                    line,
                    column,
                )),
            },
            NativeKind::JsonParse => {
                let text = self.to_js_string(&arg(&args, 0));
                let parsed: JsonValue = serde_json::from_str(&text)
                    .map_err(|_| self.error("syntax_error", "invalid JSON input", line, column))?;
                self.json_to_value(&parsed, line, column)
            }
            NativeKind::JsonStringify => {
                if args.len() > 1 && !matches!(args[1], Value::Undefined) {
                    return Err(self.error(
                        "unsupported_syntax",
                        "JSON.stringify replacer and spacing arguments are not supported",
                        line,
                        column,
                    ));
                }
                let value = arg(&args, 0);
                let mut stack = Vec::new();
                let rendered = match self.json_value(&value, &mut stack, line, column)? {
                    Some(json) => serde_json::to_string(&json).map_err(|_| {
                        self.error(
                            "unserializable",
                            "a value cannot be serialized",
                            line,
                            column,
                        )
                    })?,
                    None => return Ok(Value::Undefined),
                };
                self.charge(rendered.len(), line, column)?;
                Ok(Value::Str(Rc::from(rendered)))
            }
            NativeKind::MathAbs
            | NativeKind::MathFloor
            | NativeKind::MathCeil
            | NativeKind::MathRound
            | NativeKind::MathTrunc
            | NativeKind::MathSqrt => {
                let number = self.numeric(&arg(&args, 0), line, column)?;
                let result = match kind {
                    NativeKind::MathAbs => number.abs(),
                    NativeKind::MathFloor => number.floor(),
                    NativeKind::MathCeil => number.ceil(),
                    NativeKind::MathRound => number.round(),
                    NativeKind::MathTrunc => number.trunc(),
                    _ => number.sqrt(),
                };
                if !result.is_finite() {
                    return Err(self.error("non_finite", "a number is not finite", line, column));
                }
                Ok(Value::Number(result))
            }
            NativeKind::MathMin | NativeKind::MathMax => {
                if args.is_empty() {
                    return Err(self.error(
                        "type_error",
                        "Math.min and Math.max require an argument",
                        line,
                        column,
                    ));
                }
                let mut result = self.numeric(&args[0], line, column)?;
                for value in &args[1..] {
                    let number = self.numeric(value, line, column)?;
                    if matches!(kind, NativeKind::MathMin) {
                        result = result.min(number);
                    } else {
                        result = result.max(number);
                    }
                }
                Ok(Value::Number(result))
            }
            NativeKind::MathPow => {
                let base = self.numeric(&arg(&args, 0), line, column)?;
                let exponent = self.numeric(&arg(&args, 1), line, column)?;
                let result = base.powf(exponent);
                if !result.is_finite() {
                    return Err(self.error("non_finite", "a number is not finite", line, column));
                }
                Ok(Value::Number(result))
            }
            NativeKind::NumberCtor => {
                if args.is_empty() {
                    return Ok(Value::Number(0.0));
                }
                Ok(Value::Number(self.numeric(&args[0], line, column)?))
            }
            NativeKind::StringCtor => {
                if args.is_empty() {
                    return Ok(Value::Str(Rc::from("")));
                }
                let rendered = self.to_js_string(&args[0]);
                self.charge(rendered.len(), line, column)?;
                Ok(Value::Str(Rc::from(rendered)))
            }
            NativeKind::BooleanCtor => Ok(Value::Bool(truthy(&arg(&args, 0)))),
            NativeKind::ParseInt => {
                let raw = self.to_js_string(&arg(&args, 0));
                let mut text = raw.trim();
                let mut negative = false;
                if let Some(rest) = text.strip_prefix('-') {
                    negative = true;
                    text = rest;
                } else if let Some(rest) = text.strip_prefix('+') {
                    text = rest;
                }
                let radix_value = arg(&args, 1);
                let mut radix = match radix_value {
                    Value::Undefined => 0,
                    value => self.numeric(&value, line, column)?.trunc() as i64,
                };
                if radix == 0 {
                    radix = 10;
                }
                if !(2..=36).contains(&radix) {
                    return Err(self.error(
                        "range_error",
                        "parseInt radix must be between 2 and 36",
                        line,
                        column,
                    ));
                }
                if radix == 16
                    && let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
                {
                    text = rest;
                }
                let mut value = 0.0f64;
                let mut digits = 0usize;
                for ch in text.chars() {
                    let Some(digit) = ch.to_digit(radix as u32) else {
                        break;
                    };
                    value = value * radix as f64 + digit as f64;
                    if !value.is_finite() {
                        return Err(self.error(
                            "non_finite",
                            "a number is not finite",
                            line,
                            column,
                        ));
                    }
                    digits += 1;
                }
                if digits == 0 {
                    return Err(self.error(
                        "range_error",
                        "parseInt found no digits",
                        line,
                        column,
                    ));
                }
                Ok(Value::Number(if negative { -value } else { value }))
            }
            NativeKind::ParseFloat => {
                let raw = self.to_js_string(&arg(&args, 0));
                let text = raw.trim();
                let bytes = text.as_bytes();
                let mut end = 0usize;
                let mut seen_digit = false;
                if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
                    end += 1;
                }
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                    seen_digit = true;
                }
                if end < bytes.len() && bytes[end] == b'.' {
                    end += 1;
                    while end < bytes.len() && bytes[end].is_ascii_digit() {
                        end += 1;
                        seen_digit = true;
                    }
                }
                if seen_digit && end < bytes.len() && (bytes[end] == b'e' || bytes[end] == b'E') {
                    let mut probe = end + 1;
                    if probe < bytes.len() && (bytes[probe] == b'+' || bytes[probe] == b'-') {
                        probe += 1;
                    }
                    let digit_start = probe;
                    while probe < bytes.len() && bytes[probe].is_ascii_digit() {
                        probe += 1;
                    }
                    if probe > digit_start {
                        end = probe;
                    }
                }
                if !seen_digit {
                    return Err(self.error(
                        "range_error",
                        "parseFloat found no number",
                        line,
                        column,
                    ));
                }
                let parsed: f64 = text[..end].parse().map_err(|_| {
                    self.error("range_error", "parseFloat found no number", line, column)
                })?;
                if !parsed.is_finite() {
                    return Err(self.error("non_finite", "a number is not finite", line, column));
                }
                Ok(Value::Number(parsed))
            }
            NativeKind::IsNaN | NativeKind::IsFinite => {
                let is_nan = match self.coerce_number(&arg(&args, 0), line, column) {
                    Ok(_) => false,
                    Err(error) if error.code == "non_finite" => true,
                    Err(error) => return Err(error),
                };
                Ok(Value::Bool(if matches!(kind, NativeKind::IsNaN) {
                    is_nan
                } else {
                    !is_nan
                }))
            }
        }
    }

    fn json_to_value(
        &mut self,
        value: &JsonValue,
        line: u32,
        column: u32,
    ) -> Result<Value, JsError> {
        match value {
            JsonValue::Null => Ok(Value::Null),
            JsonValue::Bool(flag) => Ok(Value::Bool(*flag)),
            JsonValue::Number(number) => {
                let number = number.as_f64().ok_or_else(|| {
                    self.error("non_finite", "a number is not finite", line, column)
                })?;
                if !number.is_finite() {
                    return Err(self.error("non_finite", "a number is not finite", line, column));
                }
                Ok(Value::Number(number))
            }
            JsonValue::String(text) => {
                self.charge(text.len(), line, column)?;
                Ok(Value::Str(Rc::from(text.as_str())))
            }
            JsonValue::Array(items) => {
                self.charge(items.len().saturating_mul(16), line, column)?;
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.json_to_value(item, line, column)?);
                }
                Ok(Value::Array(Rc::new(RefCell::new(out))))
            }
            JsonValue::Object(map) => {
                let mut out = BTreeMap::new();
                for (key, item) in map {
                    self.charge(key.len().saturating_add(24), line, column)?;
                    let item = self.json_to_value(item, line, column)?;
                    out.insert(key.clone(), item);
                }
                Ok(Value::Object(Rc::new(RefCell::new(out))))
            }
        }
    }

    fn json_value(
        &self,
        value: &Value,
        stack: &mut Vec<usize>,
        line: u32,
        column: u32,
    ) -> Result<Option<JsonValue>, JsError> {
        match value {
            Value::Undefined => Ok(None),
            Value::Null => Ok(Some(JsonValue::Null)),
            Value::Bool(flag) => Ok(Some(JsonValue::Bool(*flag))),
            Value::Number(number) => {
                if !number.is_finite() {
                    return Err(self.error("non_finite", "a number is not finite", line, column));
                }
                // serde_json is built with arbitrary_precision in this app, so
                // from_f64(11.0) keeps a decimal point and compares unequal to
                // the integer 11. Preserve integral JS numbers as integers.
                let rendered = if number.fract() == 0.0
                    && *number >= i64::MIN as f64
                    && *number <= i64::MAX as f64
                {
                    JsonValue::from(*number as i64)
                } else {
                    serde_json::Number::from_f64(*number)
                        .map(JsonValue::Number)
                        .unwrap_or(JsonValue::Null)
                };
                Ok(Some(rendered))
            }
            Value::Str(text) => Ok(Some(JsonValue::String(text.to_string()))),
            Value::Array(array) => {
                if stack.len() >= MAX_OUTPUT_DEPTH {
                    return Err(self.error(
                        "output_limit",
                        "the value is too deeply nested",
                        line,
                        column,
                    ));
                }
                let pointer = Rc::as_ptr(array) as usize;
                if stack.contains(&pointer) {
                    return Err(self.error(
                        "cycle",
                        "a cyclic value cannot be serialized",
                        line,
                        column,
                    ));
                }
                stack.push(pointer);
                let items = array.borrow().clone();
                let mut out = Vec::with_capacity(items.len());
                for item in &items {
                    out.push(
                        self.json_value(item, stack, line, column)?
                            .unwrap_or(JsonValue::Null),
                    );
                }
                stack.pop();
                Ok(Some(JsonValue::Array(out)))
            }
            Value::Object(object) => {
                if stack.len() >= MAX_OUTPUT_DEPTH {
                    return Err(self.error(
                        "output_limit",
                        "the value is too deeply nested",
                        line,
                        column,
                    ));
                }
                let pointer = Rc::as_ptr(object) as usize;
                if stack.contains(&pointer) {
                    return Err(self.error(
                        "cycle",
                        "a cyclic value cannot be serialized",
                        line,
                        column,
                    ));
                }
                stack.push(pointer);
                let mut out = serde_json::Map::new();
                let pairs: Vec<(String, Value)> = object
                    .borrow()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                for (key, item) in &pairs {
                    if let Some(rendered) = self.json_value(item, stack, line, column)? {
                        out.insert(key.clone(), rendered);
                    }
                }
                stack.pop();
                Ok(Some(JsonValue::Object(out)))
            }
            Value::Function(_) | Value::Native(_) => Err(self.error(
                "unserializable",
                "a function cannot be serialized",
                line,
                column,
            )),
        }
    }
}

#[derive(Debug)]
pub(crate) struct ExecOutput {
    pub value: JsonValue,
    pub steps: u64,
    pub heap_used: usize,
}

fn parse_source(source: &str) -> Result<Vec<Stmt>, JsError> {
    let tokens = lex(source)?;
    Parser::new(tokens).parse_program()
}

/// Validates script syntax without executing it. The definition is expected to
/// be { format: 1, source: string }; runtime budgets live in the run payload.
pub(crate) fn validate_definition(definition: &JsonValue, format_version: u32) -> Vec<Issue> {
    let mut issues = Vec::new();
    let Some(object) = definition.as_object() else {
        issues.push(Issue::new(
            issue_code("issue.script.invalid"),
            "/definition",
            "The script definition must be an object.",
        ));
        return issues;
    };
    match object.get("format").and_then(JsonValue::as_u64) {
        Some(version) if version == u64::from(format_version) => {}
        _ => issues.push(Issue::new(
            issue_code("issue.script.format"),
            "/definition/format",
            "The script definition format is missing or unsupported.",
        )),
    }
    let Some(source) = object.get("source").and_then(JsonValue::as_str) else {
        issues.push(Issue::new(
            issue_code("issue.script.source"),
            "/definition/source",
            "The script definition needs a source string.",
        ));
        return issues;
    };
    if source.len() > MAX_SCRIPT_BYTES {
        issues.push(Issue::new(
            issue_code("issue.script.too_large"),
            "/definition/source",
            "The script source exceeds the size limit.",
        ));
    }
    match parse_source(source) {
        Err(error) => {
            issues.push(
                Issue::new(
                    issue_code(&format!("issue.script.{}", error.code)),
                    "/definition/source",
                    error.message,
                )
                .with_line(Some(error.line)),
            );
        }
        Ok(statements) => {
            let has_main = statements.iter().any(|statement| match &statement.kind {
                StmtKind::Function { name, .. } => name == "main",
                StmtKind::Let { decls, .. } => decls.iter().any(|(name, value)| {
                    name == "main" && matches!(value, Some(expr) if matches!(expr.kind, ExprKind::Function { .. } | ExprKind::Arrow { .. }))
                }),
                _ => false,
            });
            if !has_main {
                issues.push(
                    Issue::new(
                        issue_code("issue.script.missing_entry"),
                        "/definition/source",
                        "The script must define main(config).",
                    )
                    .with_line(Some(1)),
                );
            }
        }
    }
    issues
}

/// Runs main(config) in the current process. Callers must run this only in a
/// dedicated worker process with OS limits; the interpreter itself is not a
/// sandbox boundary.
pub(crate) fn execute(
    source: &str,
    config: &JsonValue,
    deadline: Instant,
    heap_bytes: usize,
    output_bytes: usize,
) -> Result<ExecOutput, JsError> {
    let statements = parse_source(source)?;
    let mut interp = Interp::new(deadline, heap_bytes);
    let globals = interp.globals.clone();
    match interp.run_stmts(&statements, &globals)? {
        Flow::Normal => {}
        Flow::Return(_) => {
            return Err(interp.error("invalid_return", "top-level return is not allowed", 1, 1));
        }
        Flow::Break | Flow::Continue => {
            return Err(interp.error(
                "syntax_error",
                "loop control outside a loop is not allowed",
                1,
                1,
            ));
        }
    }
    let entry = match globals.lookup("main") {
        Some(binding) => binding.value,
        None => {
            return Err(interp.error("missing_entry", "the script must define main(config)", 1, 1));
        }
    };
    let Value::Function(function) = entry else {
        return Err(interp.error("missing_entry", "the script must define main(config)", 1, 1));
    };
    if function.params.len() != 1 {
        return Err(interp.error(
            "invalid_signature",
            "main must declare exactly one parameter",
            1,
            1,
        ));
    }
    let input = interp.json_to_value(config, 1, 1)?;
    let result = interp.call_js(&function, vec![input], 1, 1)?;
    if !matches!(result, Value::Object(_)) {
        return Err(interp.error("invalid_return", "main must return a plain object", 1, 1));
    }
    let mut stack = Vec::new();
    let value = interp
        .json_value(&result, &mut stack, 1, 1)?
        .ok_or_else(|| interp.error("invalid_return", "main must return a plain object", 1, 1))?;
    let rendered = serde_json::to_string(&value)
        .map_err(|_| interp.error("unserializable", "the result cannot be serialized", 1, 1))?;
    if rendered.len() > output_bytes {
        return Err(interp.error(
            "output_limit",
            "the serialized result exceeds the output limit",
            1,
            1,
        ));
    }
    Ok(ExecOutput {
        value,
        steps: interp.steps,
        heap_used: interp.heap_used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn run(source: &str, config: JsonValue) -> Result<ExecOutput, JsError> {
        execute(
            source,
            &config,
            Instant::now() + Duration::from_millis(500),
            8 * 1024 * 1024,
            1024 * 1024,
        )
    }

    fn failing(source: &str) -> JsError {
        run(source, serde_json::json!({"proxies": []})).expect_err("script should fail")
    }

    #[test]
    fn success_returns_a_modified_object_and_builtins_work() {
        let source = r#"
            function main(config) {
                const seen = [];
                for (const p of config.proxies) { seen.push(p.name.toUpperCase()); }
                config.proxies = config.proxies.map(function (p) { return { name: p.name + '-ok' }; });
                config.note = seen.join('|');
                config.count = Math.max(1, 2);
                config.parsed = JSON.parse('{"a":[1,2]}').a[1];
                if (seen.length > 10) { throw 'too many'; }
                return config;
            }
        "#;
        let out = run(
            source,
            serde_json::json!({"proxies": [{"name": "a"}, {"name": "b"}]}),
        )
        .unwrap();
        assert_eq!(out.value["proxies"][0]["name"], "a-ok");
        assert_eq!(out.value["note"], "A|B");
        assert_eq!(out.value["count"], 2);
        assert_eq!(out.value["parsed"], 2);
        assert!(out.steps > 0);
        assert!(out.heap_used > 0);
    }

    #[test]
    fn arrow_functions_strings_and_loops_work() {
        let source = r#"
            const add = (a, b) => a + b;
            function main(config) {
                let total = 0;
                for (let i = 0; i < 5; i++) { total += i; }
                const words = ' a,b '.trim().split(',').map(w => w.trim());
                const obj = { x: add(total, 1), words: words };
                if (obj.x !== 11 || obj.words.indexOf('b') !== 1) { throw 'bad'; }
                return obj;
            }
        "#;
        let out = run(source, serde_json::json!({})).unwrap();
        assert_eq!(out.value["x"], 11);
        assert_eq!(out.value["words"], serde_json::json!(["a", "b"]));
    }

    #[test]
    fn runtime_errors_have_stable_codes_and_lines() {
        let error = failing("function main(config) {\n  throw 'boom';\n}");
        assert_eq!(error.code, "thrown");
        assert_eq!(error.line, 2);
        assert_eq!(failing("const x = 1;").code, "missing_entry");
        assert_eq!(
            failing("function main(a, b) { return a; }").code,
            "invalid_signature"
        );
        assert_eq!(
            failing("function main(config) { return 'text'; }").code,
            "invalid_return"
        );
        assert_eq!(
            failing("function main(config) { return config.nope.x; }").code,
            "type_error"
        );
        assert_eq!(
            failing("function main(config) { return 1 / 0; }").code,
            "non_finite"
        );
    }

    #[test]
    fn unsupported_capabilities_are_absent_or_rejected() {
        let out = run("function main(c) { c.r = typeof process + '|' + typeof require + '|' + typeof fetch + '|' + typeof console; return c; }", serde_json::json!({})).unwrap();
        assert_eq!(out.value["r"], "undefined|undefined|undefined|undefined");
        assert_eq!(
            failing("function main(c) { eval('1'); return c; }").code,
            "reference_error"
        );
        assert_eq!(failing("class X {}").code, "unsupported_syntax");
        assert_eq!(
            failing("function main(c) { return `${c}`; }").code,
            "unsupported_syntax"
        );
    }

    #[test]
    fn recursion_is_bounded() {
        let error = failing("function f(n) { return f(n + 1); } function main(c) { return f(0); }");
        assert_eq!(error.code, "recursion_limit");
    }

    #[test]
    fn deadline_interrupts_and_step_limit_is_reported() {
        let source = "function main(c) { while (true) {} return c; }";
        let error = execute(
            source,
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(10),
            1024 * 1024,
            1024,
        )
        .unwrap_err();
        assert!(
            matches!(error.code, "timeout" | "step_limit"),
            "unexpected code {}",
            error.code
        );
    }

    #[test]
    fn output_limit_memory_limit_and_cycles_are_rejected() {
        let source = "function main(c) { return { s: 'x'.repeat(5000) }; }";
        let error = execute(
            source,
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(500),
            1024 * 1024,
            100,
        )
        .unwrap_err();
        assert_eq!(error.code, "output_limit");
        let error = execute(
            source,
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(500),
            1000,
            100_000,
        )
        .unwrap_err();
        assert_eq!(error.code, "memory_limit");
        assert_eq!(
            failing("function main(c) { const x = {a: 1}; x.self = x; return x; }").code,
            "cycle"
        );
        assert_eq!(
            failing("function main(c) { return { f: function () {} }; }").code,
            "unserializable"
        );
    }

    #[test]
    fn definitions_report_real_lines() {
        let ok = serde_json::json!({"format": 1, "source": "function main(c) { return c; }"});
        assert!(validate_definition(&ok, 1).is_empty());
        let bad = serde_json::json!({"format": 1, "source": "function main(c) {\n return ;\n"});
        let issues = validate_definition(&bad, 1);
        assert_eq!(issues.len(), 1);
        assert!(issues[0].line.is_some());
        assert!(issues[0].code.starts_with("enhance.issue.script."));
        assert_eq!(
            validate_definition(&serde_json::json!({"format": 2, "source": ""}), 1).len(),
            2
        );
    }

    #[test]
    fn no_input_object_mutation_escapes_and_undefined_properties_are_dropped() {
        let out = run(
            "function main(c) { c.extra = 1; c.gone = undefined; return c; }",
            serde_json::json!({"proxies": []}),
        )
        .unwrap();
        assert_eq!(out.value, serde_json::json!({"proxies": [], "extra": 1}));
        assert_eq!(
            failing("function main(c) { const a = []; a[3] = 1; return c; }").code,
            "range_error"
        );
    }

    #[test]
    fn script_can_read_and_mutate_the_input_tree() {
        let source = "function main(config) { config.seen = config.value; config.value = config.value + \"-script\"; config.list.push(\"c\"); return config; }";
        let result = execute(
            source,
            &serde_json::json!({"value": "first", "list": ["a"]}),
            Instant::now() + Duration::from_secs(1),
            1024 * 1024,
            1024 * 1024,
        );
        assert!(result.is_ok(), "{:?}", result.err());
    }
}
