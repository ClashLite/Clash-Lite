// Statement execution and expression evaluation for the JS subset interpreter.
// Moved verbatim from js.rs (C3d); only visibility widened to pub(super) where
// the parent module (execute/run_stmts callers) or the sibling builtins module
// (coerce_number/to_js_string/call_value/truthy/strict_equal) needs access.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::ast::{
    ArrowBody, AssignOp, BinOp, Expr, ExprKind, LogicalOp, Prop, Stmt, StmtKind, UnaryOp, UpdateOp,
};
use super::{
    Env, Flow, FunctionBody, Interp, JsError, JsFunction, MAX_DEPTH, Ref, Value,
    js_number_to_string,
};

impl Interp {
    pub(super) fn hoist_functions(&mut self, stmts: &[Stmt], env: &Env) -> Result<(), JsError> {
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

    pub(super) fn run_stmts(&mut self, stmts: &[Stmt], env: &Env) -> Result<Flow, JsError> {
        self.hoist_functions(stmts, env)?;
        for stmt in stmts {
            let flow = self.exec_stmt(stmt, env)?;
            if !matches!(flow, Flow::Normal) {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }
}

impl Interp {
    #[optimize(speed)]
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

// Expressions and values ----------------------------------------------------

pub(super) fn truthy(value: &Value) -> bool {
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

pub(super) fn strict_equal(left: &Value, right: &Value) -> bool {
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

    pub(super) fn to_js_string(&self, value: &Value) -> String {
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

    pub(super) fn coerce_number(
        &mut self,
        value: &Value,
        line: u32,
        column: u32,
    ) -> Result<f64, JsError> {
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

    #[optimize(speed)]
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

    #[optimize(speed)]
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
    pub(super) fn call_js(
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

    pub(super) fn call_value(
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
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use serde_json::Value as JsonValue;

    use super::super::{ExecOutput, Interp, JsError, MAX_DEPTH, MAX_STEPS, execute};

    fn run(source: &str) -> Result<ExecOutput, JsError> {
        execute(
            source,
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(500),
            8 * 1024 * 1024,
            1024 * 1024,
        )
    }

    fn run_ok(source: &str) -> JsonValue {
        run(source).expect("script should succeed").value
    }

    fn failing(source: &str) -> JsError {
        run(source).expect_err("script should fail")
    }

    #[test]
    fn functions_are_hoisted_and_closures_capture_mutable_scope() {
        let out = run_ok(
            r#"
            function main(c) {
                c.top = helper();
                c.hoisted = later();
                function later() { return 41 + 1; }
                function make_counter() {
                    let n = 0;
                    return () => { n += 1; return n; };
                }
                const counter = make_counter();
                counter();
                counter();
                c.count = counter();
                let x = 1;
                { let x = 2; c.inner = x; }
                c.x = x;
                function add(v) { return v + 1; }
                c.param = add(10);
                return c;
            }
            function helper() { return 9; }
            "#,
        );
        assert_eq!(out["top"], 9);
        assert_eq!(out["hoisted"], 42);
        assert_eq!(out["count"], 3);
        assert_eq!(out["inner"], 2);
        assert_eq!(out["x"], 1);
        assert_eq!(out["param"], 11);
    }

    #[test]
    fn block_scope_and_const_assignment_are_enforced() {
        assert_eq!(
            failing("function main(c) { const x = 1; x = 2; return c; }").code,
            "constant_assignment"
        );
        assert_eq!(
            failing("function main(c) { { let y = 2; } c.y = y; return c; }").code,
            "reference_error"
        );
    }

    #[test]
    fn control_flow_break_continue_return_and_throw() {
        let out = run_ok(
            r#"
            function find_target() {
                for (let i = 0; ; i++) {
                    if (i >= 4) { return i; }
                }
                return -1;
            }
            function main(c) {
                let total = 0;
                for (let i = 0; i < 10; i++) {
                    if (i === 3) { continue; }
                    if (i === 8) { break; }
                    total += i;
                }
                c.total = total;
                c.found = find_target();
                let j = 0;
                while (true) {
                    j += 1;
                    if (j === 3) { break; }
                }
                c.j = j;
                return c;
            }
            "#,
        );
        assert_eq!(out["total"], 25);
        assert_eq!(out["found"], 4);
        assert_eq!(out["j"], 3);

        let error = failing("function main(c) {\n  throw 'boom';\n}");
        assert_eq!(error.code, "thrown");
        assert_eq!(error.line, 2);
        assert_eq!(
            failing("function boom() { throw 1; } function main(c) { boom(); return c; }").code,
            "thrown"
        );
    }

    #[test]
    fn blocked_properties_cannot_be_written_created_or_read() {
        for name in ["__proto__", "prototype", "constructor"] {
            let literal = format!("function main(c) {{ return {{ {name}: 1 }}; }}");
            assert_eq!(failing(&literal).code, "type_error", "literal {name}");
            let assigned =
                format!("function main(c) {{ const o = {{}}; o.{name} = 1; return c; }}");
            assert_eq!(failing(&assigned).code, "type_error", "assign {name}");
            let computed =
                format!(r#"function main(c) {{ const o = {{}}; o["{name}"] = 1; return c; }}"#);
            assert_eq!(failing(&computed).code, "type_error", "computed {name}");
            let read = format!(
                "function main(c) {{ const o = {{a: 1}}; c.t = typeof o.{name}; return c; }}"
            );
            assert_eq!(run_ok(&read)["t"], "undefined", "read {name}");
        }
    }

    #[test]
    fn strict_and_loose_equality_follow_the_coercion_rules() {
        let out = run_ok(
            r#"
            function main(c) {
                const o = {};
                const p = o;
                c.strict_num_str = (1 === '1');
                c.loose_num_str = (1 == '1');
                c.loose_null_undefined = (null == undefined);
                c.strict_null_undefined = (null === undefined);
                c.loose_zero_false = (0 == false);
                c.strict_zero_false = (0 === false);
                c.loose_empty_false = ('' == false);
                c.strict_same_str = ('a' === 'a');
                c.strict_same_object = (o === p);
                c.strict_other_object = (o === {});
                c.loose_ne = (1 != '2');
                c.strict_ne = (1 !== '1');
                return c;
            }
            "#,
        );
        assert_eq!(
            out,
            serde_json::json!({
                "strict_num_str": false,
                "loose_num_str": true,
                "loose_null_undefined": true,
                "strict_null_undefined": false,
                "loose_zero_false": true,
                "strict_zero_false": false,
                "loose_empty_false": true,
                "strict_same_str": true,
                "strict_same_object": true,
                "strict_other_object": false,
                "loose_ne": true,
                "strict_ne": true,
            })
        );
    }

    #[test]
    fn logical_and_nullish_operators_short_circuit() {
        let out = run_ok(
            r#"
            function main(c) {
                let calls = 0;
                function inc() { calls += 1; return true; }
                c.and_false = false && inc();
                c.or_true = true || inc();
                c.nullish_zero = 0 ?? inc();
                c.nullish_str = 'x' ?? inc();
                c.or_fallback = '' || 'fallback';
                c.and_value = 1 && 2;
                c.nullish_null = null ?? 'fallback';
                c.nullish_undefined = undefined ?? 7;
                let h = 'keep';
                h ||= inc();
                c.assign_or = h;
                let i = null;
                i ??= inc();
                c.assign_nullish = i;
                c.calls = calls;
                return c;
            }
            "#,
        );
        assert_eq!(out["and_false"], false);
        assert_eq!(out["or_true"], true);
        assert_eq!(out["nullish_zero"], 0);
        assert_eq!(out["nullish_str"], "x");
        assert_eq!(out["or_fallback"], "fallback");
        assert_eq!(out["and_value"], 2);
        assert_eq!(out["nullish_null"], "fallback");
        assert_eq!(out["nullish_undefined"], 7);
        assert_eq!(out["assign_or"], "keep");
        assert_eq!(out["assign_nullish"], true);
        // Only ??= evaluated inc(); &&, ||, ?? and ||= above must not have.
        assert_eq!(out["calls"], 1);
    }

    #[test]
    fn step_limit_boundary_is_exact() {
        let mut interp = Interp::new(Instant::now() + Duration::from_secs(60), 1024);
        interp.steps = MAX_STEPS;
        let error = interp.tick(1, 1).expect_err("step budget exhausted");
        assert_eq!(error.code, "step_limit");
        interp.steps = MAX_STEPS - 1;
        interp.tick(1, 1).expect("last in-budget step");
        assert_eq!(interp.steps, MAX_STEPS);

        let out = run_ok(
            "function main(c) { let s = 0; for (let i = 0; i < 100; i++) { s += i; } c.s = s; return c; }",
        );
        assert_eq!(out["s"], 4950);
    }

    #[test]
    fn recursion_depth_boundary_is_exact() {
        // execute() calls main at depth 1, so f(30) is the 31st nested call
        // (depth reaches MAX_DEPTH) and f(31) needs one call more.
        assert_eq!(MAX_DEPTH, 32);
        let at_limit = "function f(n) { if (n <= 0) { return 0; } return f(n - 1); } \
                        function main(c) { c.x = f(30); return c; }";
        assert_eq!(run_ok(at_limit)["x"], 0);
        let over_limit = "function f(n) { if (n <= 0) { return 0; } return f(n - 1); } \
                          function main(c) { c.x = f(31); return c; }";
        assert_eq!(failing(over_limit).code, "recursion_limit");
    }
}
