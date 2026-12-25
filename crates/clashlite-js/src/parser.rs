use std::rc::Rc;

use super::JsError;
use super::ast::{
    ArrowBody, AssignOp, BinOp, Expr, ExprKind, LogicalOp, Prop, Stmt, StmtKind, UnaryOp, UpdateOp,
};
use super::js_number_to_string;
use super::lexer::{Token, TokenKind, lex};

// Parser ----------------------------------------------------------------------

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
        let test = self.parse_binary(1)?;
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

    fn parse_binary(&mut self, min_prec: u8) -> Result<Expr, JsError> {
        enum Op {
            Log(LogicalOp),
            Bin(BinOp),
        }
        let mut left = self.parse_unary()?;
        while let TokenKind::Punct(p) = self.peek().kind {
            let Some((prec, right_assoc, op)) = (match p {
                "||" => Some((1, false, Op::Log(LogicalOp::Or))),
                "??" => Some((1, false, Op::Log(LogicalOp::Nullish))),
                "&&" => Some((2, false, Op::Log(LogicalOp::And))),
                "===" => Some((3, false, Op::Bin(BinOp::StrictEq))),
                "!==" => Some((3, false, Op::Bin(BinOp::StrictNe))),
                "==" => Some((3, false, Op::Bin(BinOp::Eq))),
                "!=" => Some((3, false, Op::Bin(BinOp::Ne))),
                "<=" => Some((4, false, Op::Bin(BinOp::Le))),
                ">=" => Some((4, false, Op::Bin(BinOp::Ge))),
                "<" => Some((4, false, Op::Bin(BinOp::Lt))),
                ">" => Some((4, false, Op::Bin(BinOp::Gt))),
                "+" => Some((5, false, Op::Bin(BinOp::Add))),
                "-" => Some((5, false, Op::Bin(BinOp::Sub))),
                "*" => Some((6, false, Op::Bin(BinOp::Mul))),
                "/" => Some((6, false, Op::Bin(BinOp::Div))),
                "%" => Some((6, false, Op::Bin(BinOp::Mod))),
                "**" => Some((7, true, Op::Bin(BinOp::Pow))),
                _ => None,
            }) else {
                break;
            };
            if prec < min_prec {
                break;
            }
            self.pos += 1;
            let right = self.parse_binary(if right_assoc { prec } else { prec + 1 })?;
            left = match op {
                Op::Bin(op) => self.make_binary(left, op, right),
                Op::Log(op) => {
                    let (line, column) = (left.line, left.column);
                    Expr {
                        kind: ExprKind::Logical {
                            op,
                            left: Box::new(left),
                            right: Box::new(right),
                        },
                        line,
                        column,
                    }
                }
            };
        }
        Ok(left)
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

pub(super) fn parse_source(source: &str) -> Result<Vec<Stmt>, JsError> {
    let tokens = lex(source)?;
    Parser::new(tokens).parse_program()
}

#[cfg(test)]
mod tests {
    use super::{
        ArrowBody, AssignOp, BinOp, Expr, ExprKind, LogicalOp, Prop, Stmt, StmtKind, parse_source,
    };

    fn parse_ok(source: &str) -> Vec<Stmt> {
        parse_source(source).unwrap_or_else(|error| {
            panic!(
                "source should parse: {source:?} ({} at {}:{})",
                error.message, error.line, error.column
            )
        })
    }

    fn first_expr(source: &str) -> Expr {
        let stmts = parse_ok(source);
        match &stmts[0].kind {
            StmtKind::Expr(expr) => expr.clone(),
            other => panic!("expected an expression statement, got {other:?}"),
        }
    }

    fn assert_error(source: &str, code: &str, message: &str, line: u32, column: u32) {
        let error = parse_source(source).expect_err("source should not parse");
        assert_eq!(
            (error.code, error.message, error.line, error.column),
            (code, message, line, column),
            "source: {source:?}"
        );
    }

    fn assert_number(expr: &Expr, expected: f64) {
        assert!(
            matches!(&expr.kind, ExprKind::Number(value) if *value == expected),
            "expected number {expected}, got {expr:?}"
        );
    }

    fn assert_ident(expr: &Expr, expected: &str) {
        assert!(
            matches!(&expr.kind, ExprKind::Ident(name) if name == expected),
            "expected identifier {expected}, got {expr:?}"
        );
    }

    #[test]
    fn parses_function_declaration() {
        let stmts = parse_ok("function main(config) { return config; }");
        assert_eq!(stmts.len(), 1);
        assert_eq!(stmts[0].line, 1);
        let StmtKind::Function { name, params, body } = &stmts[0].kind else {
            panic!("expected a function declaration, got {:?}", stmts[0].kind);
        };
        assert_eq!(name, "main");
        assert_eq!(params, &["config"]);
        assert_eq!(body.len(), 1);
        assert!(
            matches!(&body[0].kind, StmtKind::Return(Some(expr)) if matches!(&expr.kind, ExprKind::Ident(name) if name == "config"))
        );
    }

    #[test]
    fn parses_arrow_functions() {
        let stmts = parse_ok("let add = (a, b) => a + b;\nlet id = x => x;");
        assert_eq!(stmts.len(), 2);
        let inits: Vec<Expr> = stmts
            .iter()
            .map(|stmt| match &stmt.kind {
                StmtKind::Let { decls, .. } => decls[0].1.clone().expect("initializer"),
                other => panic!("expected a variable declaration, got {other:?}"),
            })
            .collect();
        let ExprKind::Arrow { params, body } = &inits[0].kind else {
            panic!("expected an arrow function, got {:?}", inits[0].kind);
        };
        assert_eq!(params, &["a", "b"]);
        let ArrowBody::Expr(body) = body else {
            panic!("expected an expression arrow body, got {body:?}");
        };
        assert!(
            matches!(&body.kind, ExprKind::Binary { op: BinOp::Add, .. }),
            "expected an addition body, got {body:?}"
        );
        let ExprKind::Arrow { params, body } = &inits[1].kind else {
            panic!("expected an arrow function, got {:?}", inits[1].kind);
        };
        assert_eq!(params, &["x"]);
        assert!(matches!(body, ArrowBody::Expr(_)));
    }

    #[test]
    fn parses_for_variants() {
        let stmts = parse_ok(
            "for (let i = 0; i < 3; i++) {}\n\
             for (const item of items) total += item;\n\
             for (let key in obj) total += 1;",
        );
        assert_eq!(stmts.len(), 3);
        let StmtKind::For {
            init,
            test,
            update,
            body,
        } = &stmts[0].kind
        else {
            panic!("expected a classic for statement, got {:?}", stmts[0].kind);
        };
        let init = init.as_ref().expect("for initializer");
        assert!(
            matches!(&init.kind, StmtKind::Let { constant: false, decls } if decls.len() == 1 && decls[0].0 == "i" && matches!(&decls[0].1, Some(expr) if matches!(&expr.kind, ExprKind::Number(value) if *value == 0.0)))
        );
        assert!(test.is_some());
        assert!(update.is_some());
        assert!(matches!(&body.kind, StmtKind::Block(stmts) if stmts.is_empty()));

        let StmtKind::ForOf {
            name,
            constant,
            keys,
            ..
        } = &stmts[1].kind
        else {
            panic!("expected a for-of statement, got {:?}", stmts[1].kind);
        };
        assert_eq!((name.as_str(), *constant, *keys), ("item", true, false));

        let StmtKind::ForOf {
            name,
            constant,
            keys,
            ..
        } = &stmts[2].kind
        else {
            panic!("expected a for-in statement, got {:?}", stmts[2].kind);
        };
        assert_eq!((name.as_str(), *constant, *keys), ("key", false, true));
    }

    #[test]
    fn respects_operator_precedence() {
        let expr = first_expr("1 + 2 * 3;");
        let ExprKind::Binary { op, left, right } = &expr.kind else {
            panic!("expected a binary expression, got {:?}", expr.kind);
        };
        assert_eq!(*op, BinOp::Add);
        assert_number(left, 1.0);
        let ExprKind::Binary { op, left, right } = &right.kind else {
            panic!("expected a nested binary expression, got {:?}", right.kind);
        };
        assert_eq!(*op, BinOp::Mul);
        assert_number(left, 2.0);
        assert_number(right, 3.0);

        // `**` is right-associative: 2 ** (3 ** 2), not (2 ** 3) ** 2.
        let expr = first_expr("2 ** 3 ** 2;");
        let ExprKind::Binary { op, left, right } = &expr.kind else {
            panic!("expected a binary expression, got {:?}", expr.kind);
        };
        assert_eq!(*op, BinOp::Pow);
        assert_number(left, 2.0);
        assert!(
            matches!(&right.kind, ExprKind::Binary { op: BinOp::Pow, .. }),
            "expected the right operand of ** to be a power expression, got {right:?}"
        );

        // `&&` binds tighter than `||`: a || (b && c).
        let expr = first_expr("a || b && c;");
        let ExprKind::Logical { op, left, right } = &expr.kind else {
            panic!("expected a logical expression, got {:?}", expr.kind);
        };
        assert_eq!(*op, LogicalOp::Or);
        assert_ident(left, "a");
        assert!(
            matches!(
                &right.kind,
                ExprKind::Logical {
                    op: LogicalOp::And,
                    ..
                }
            ),
            "expected the right operand of || to be a conjunction, got {right:?}"
        );
    }

    #[test]
    fn parses_conditional_assignment_member_and_call() {
        let expr = first_expr("config.x = flag ? transform(1) : obj[\"key\"];");
        let ExprKind::Assign { target, op, value } = &expr.kind else {
            panic!("expected an assignment expression, got {:?}", expr.kind);
        };
        assert_eq!(*op, AssignOp::Set);
        let ExprKind::Member { object, prop } = &target.kind else {
            panic!("expected a member target, got {:?}", target.kind);
        };
        assert_ident(object, "config");
        assert!(
            matches!(prop, Prop::Static(name) if name == "x"),
            "expected a static property, got {prop:?}"
        );

        let ExprKind::Conditional {
            test,
            then_expr,
            else_expr,
        } = &value.kind
        else {
            panic!("expected a conditional expression, got {:?}", value.kind);
        };
        assert_ident(test, "flag");
        let ExprKind::Call { callee, args } = &then_expr.kind else {
            panic!("expected a call expression, got {:?}", then_expr.kind);
        };
        assert_ident(callee, "transform");
        assert_eq!(args.len(), 1);
        assert_number(&args[0], 1.0);
        let ExprKind::Member { object, prop } = &else_expr.kind else {
            panic!(
                "expected a computed member expression, got {:?}",
                else_expr.kind
            );
        };
        assert_ident(object, "obj");
        assert!(
            matches!(prop, Prop::Computed(expr) if matches!(&expr.kind, ExprKind::Str(text) if text == "key")),
            "expected a computed string property, got {prop:?}"
        );
    }

    #[test]
    fn rejects_unsupported_statements_at_their_position() {
        for (source, line, column) in [
            ("class Foo {}", 1, 1),
            ("function f() {\n  try {} }", 2, 3),
            ("  switch (x) {}", 1, 3),
        ] {
            assert_error(
                source,
                "unsupported_syntax",
                "this statement or declaration is not supported",
                line,
                column,
            );
        }
    }

    #[test]
    fn rejects_spread_rest_and_optional_chaining_at_their_position() {
        for (source, message, line, column) in [
            ("f(...xs);", "spread arguments are not supported", 1, 3),
            ("[...xs];", "spread elements are not supported", 1, 2),
            ("let o = {...xs};", "object spread is not supported", 1, 10),
            (
                "function f(...xs) {}",
                "rest parameters are not supported",
                1,
                12,
            ),
            ("a?.b;", "optional chaining is not supported", 1, 2),
            ("obj?.method();", "optional chaining is not supported", 1, 4),
        ] {
            assert_error(source, "unsupported_syntax", message, line, column);
        }
    }

    #[test]
    fn rejects_destructuring_at_the_token_after_the_opener() {
        for (source, column) in [
            ("let {a} = obj;", 6),
            ("let [a] = xs;", 6),
            ("const {a} = obj;", 8),
        ] {
            assert_error(source, "syntax_error", "expected an identifier", 1, column);
        }
    }

    #[test]
    fn rejects_missing_semicolons_and_unclosed_delimiters() {
        for (source, message, line, column) in [
            (
                "for (let i = 0 i < 3; i++) {}",
                "expected punctuation",
                1,
                16,
            ),
            ("let x = (1 + 2;", "expected punctuation", 1, 15),
            ("let a = [1, 2;", "expected punctuation", 1, 14),
            ("function f() { let x = 1;", "unterminated block", 1, 26),
            ("function f() {\n  let x = 1;", "unterminated block", 2, 13),
        ] {
            assert_error(source, "syntax_error", message, line, column);
        }
    }

    #[test]
    fn rejects_const_without_an_initializer() {
        assert_error(
            "const x;",
            "syntax_error",
            "const declarations need an initializer",
            1,
            8,
        );
    }
}
