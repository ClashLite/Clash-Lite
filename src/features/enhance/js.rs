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

mod ast;
mod builtins;
mod lexer;
mod parser;

use ast::{
    ArrowBody, AssignOp, BinOp, Expr, ExprKind, LogicalOp, Prop, Stmt, StmtKind, UnaryOp, UpdateOp,
};
use parser::parse_source;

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

impl Interp {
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
