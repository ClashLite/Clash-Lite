//! A capability-free JavaScript subset interpreter for enhancement scripts.
//!
//! The approved dependency set contains no embeddable JavaScript engine, so
//! this module accepts a documented subset of ECMAScript: functions and
//! arrows, let/const/var, if/while/for/for-of/for-in, arrays, objects, calls,
//! member access, arithmetic/comparison/logical operators and throw.
//! It has no host objects. Regex, classes, modules, async/await, generators,
//! eval, template literals, optional chaining, spread, destructuring and
//! try/catch are rejected explicitly. Callers run the interpreter in a fresh
//! child process with anonymous pipes and OS limits.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Instant;

use serde_json::Value as JsonValue;

/// Maximum accepted script source length, in bytes.
pub const MAX_SCRIPT_BYTES: usize = 256 * 1024;

/// A diagnostic produced by definition validation, independent of any host
/// application. `code` is the stable key suffix (for example
/// `issue.script.invalid`); hosts may prefix it before presenting it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsIssue {
    pub code: String,
    pub path: String,
    pub message: String,
    /// A real script line when the error came from the parser, never a
    /// fabricated config line number.
    pub line: Option<u32>,
}

impl JsIssue {
    fn new(code: impl Into<String>, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            path: path.into(),
            message: message.into(),
            line: None,
        }
    }

    fn with_line(mut self, line: Option<u32>) -> Self {
        self.line = line;
        self
    }
}

const MAX_STEPS: u64 = 5_000_000;
// Rust frames in a debug build are large; keep the interpreter's recursive
// calls well below the native test-thread stack so the limit is observable.
const MAX_DEPTH: usize = 32;
const MAX_OUTPUT_DEPTH: usize = 128;

#[derive(Clone, Debug)]
pub struct JsError {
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
mod eval;
mod lexer;
mod parser;

use ast::{Expr, ExprKind, Stmt, StmtKind};
use eval::{strict_equal, truthy};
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
}

fn native_object(entries: &[(&str, NativeKind)]) -> Value {
    let mut map = BTreeMap::new();
    for (name, kind) in entries {
        map.insert((*name).to_owned(), Value::Native(*kind));
    }
    Value::Object(Rc::new(RefCell::new(map)))
}

impl Interp {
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
                // Preserve integral JS numbers as integers so they compare
                // equal to the integer 11 rather than the float 11.0.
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
pub struct ExecOutput {
    pub value: JsonValue,
    pub steps: u64,
    pub heap_used: usize,
}

/// Validates script syntax without executing it. The definition is expected to
/// be { format: 1, source: string }; runtime budgets live in the run payload.
pub fn validate_definition(definition: &JsonValue, format_version: u32) -> Vec<JsIssue> {
    let mut issues = Vec::new();
    let Some(object) = definition.as_object() else {
        issues.push(JsIssue::new(
            "issue.script.invalid",
            "/definition",
            "The script definition must be an object.",
        ));
        return issues;
    };
    match object.get("format").and_then(JsonValue::as_u64) {
        Some(version) if version == u64::from(format_version) => {}
        _ => issues.push(JsIssue::new(
            "issue.script.format",
            "/definition/format",
            "The script definition format is missing or unsupported.",
        )),
    }
    let Some(source) = object.get("source").and_then(JsonValue::as_str) else {
        issues.push(JsIssue::new(
            "issue.script.source",
            "/definition/source",
            "The script definition needs a source string.",
        ));
        return issues;
    };
    if source.len() > MAX_SCRIPT_BYTES {
        issues.push(JsIssue::new(
            "issue.script.too_large",
            "/definition/source",
            "The script source exceeds the size limit.",
        ));
    }
    match parse_source(source) {
        Err(error) => {
            issues.push(
                JsIssue::new(
                    format!("issue.script.{}", error.code),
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
                    JsIssue::new(
                        "issue.script.missing_entry",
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
pub fn execute(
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
        assert!(issues[0].code.starts_with("issue.script."));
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
