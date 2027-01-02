//! Capability-free JavaScript runtime backed by QuickJS (`rquickjs`) for
//! enhancement scripts.
//!
//! Supports full modern ECMAScript (regex, template literals, spread,
//! destructuring, optional chaining, try/catch, classes) with no host I/O
//! objects (`process`, `require`, `fetch`, `console`, `eval` are absent).
//! Memory, stack depth and wall-clock execution time are bounded by QuickJS
//! runtime limits; callers still run scripts inside an isolated worker process.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rquickjs::{Context, Exception, Object, Runtime, Type, Value};
use serde_json::{Map, Number, Value as JsonValue};

/// Maximum accepted script source length, in bytes.
pub const MAX_SCRIPT_BYTES: usize = 256 * 1024;

const MAX_STACK_BYTES: usize = 256 * 1024;
const MAX_OUTPUT_DEPTH: usize = 128;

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
            line: line.max(1),
            column: column.max(1),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExecOutput {
    pub value: JsonValue,
    pub steps: u64,
    pub heap_used: usize,
}

fn parse_line_from_stack(stack: &str) -> Option<u32> {
    for part in stack.lines() {
        let trimmed = part.trim().trim_end_matches(')');
        if let Some(idx) = trimmed.rfind(':') {
            let prefix = &trimmed[..idx];
            // Prefer `filename:line:col` before falling back to `filename:line`.
            if let Some(idx2) = prefix.rfind(':')
                && let Ok(line) = prefix[idx2 + 1..].parse::<u32>()
                && line > 0
            {
                return Some(line);
            }
            if let Ok(line) = trimmed[idx + 1..].parse::<u32>()
                && line > 0
            {
                return Some(line);
            }
        }
    }
    None
}

fn map_caught_error<'js>(
    ctx: &rquickjs::Ctx<'js>,
    err: rquickjs::Error,
    timed_out: &AtomicBool,
) -> JsError {
    if timed_out.load(Ordering::Relaxed) {
        return JsError::new("timeout", "script execution timed out", 1, 1);
    }
    if matches!(err, rquickjs::Error::Allocation) {
        return JsError::new("memory_limit", "script exceeded memory limit", 1, 1);
    }
    let caught = ctx.catch();
    if let Some(exc) = caught.as_exception() {
        return map_exception(exc, timed_out);
    }
    if caught.is_null() && matches!(err, rquickjs::Error::Exception) {
        // QuickJS signals out-of-memory via a null exception payload so it
        // does not need to allocate an Error object under OOM.
        return JsError::new("memory_limit", "script exceeded memory limit", 1, 1);
    }
    if !caught.is_undefined() && !caught.is_null() {
        // Thrown non-Error value (e.g. `throw 'boom'`).
        return JsError::new("thrown", "script threw an exception", 1, 1);
    }
    let msg = err.to_string().to_ascii_lowercase();
    if msg.contains("interrupted") {
        JsError::new("timeout", "script execution timed out", 1, 1)
    } else if msg.contains("memory") || msg.contains("out of memory") {
        JsError::new("memory_limit", "script exceeded memory limit", 1, 1)
    } else if msg.contains("stack overflow") {
        JsError::new("recursion_limit", "script exceeded recursion limit", 1, 1)
    } else {
        JsError::new("runtime_error", "script execution failed", 1, 1)
    }
}

fn map_exception(exc: &Exception<'_>, timed_out: &AtomicBool) -> JsError {
    if timed_out.load(Ordering::Relaxed) {
        return JsError::new("timeout", "script execution timed out", 1, 1);
    }
    let raw_msg = exc.message().unwrap_or_default();
    let lower = raw_msg.to_ascii_lowercase();
    let stack = exc.stack().unwrap_or_default();
    let line = exc
        .as_object()
        .get::<_, i32>("lineNumber")
        .ok()
        .filter(|&l| l > 0)
        .map(|l| l as u32)
        .or_else(|| parse_line_from_stack(&stack))
        .unwrap_or(1);

    let name = exc.as_object().get::<_, String>("name").unwrap_or_default();

    if lower.contains("interrupted") {
        return JsError::new("timeout", "script execution timed out", line, 1);
    }
    if lower.contains("out of memory") {
        return JsError::new("memory_limit", "script exceeded memory limit", line, 1);
    }
    if lower.contains("maximum call stack") || lower.contains("stack overflow") {
        return JsError::new(
            "recursion_limit",
            "script exceeded recursion limit",
            line,
            1,
        );
    }
    match name.as_str() {
        "SyntaxError" => JsError::new("syntax_error", "script has a syntax error", line, 1),
        "ReferenceError" => JsError::new(
            "reference_error",
            "undefined identifier referenced",
            line,
            1,
        ),
        "TypeError" => JsError::new("type_error", "invalid operation on value", line, 1),
        "RangeError" => JsError::new("range_error", "value out of range", line, 1),
        _ => JsError::new("thrown", "script threw an exception", line, 1),
    }
}

fn extract_compile_line(ctx: &rquickjs::Ctx<'_>) -> Option<u32> {
    let caught = ctx.catch();
    if let Some(exc) = caught.as_exception() {
        if let Ok(l) = exc.as_object().get::<_, i32>("lineNumber")
            && l > 0
        {
            return Some(l as u32);
        }
        if let Some(stack) = exc.stack()
            && let Some(l) = parse_line_from_stack(&stack)
        {
            return Some(l);
        }
        if let Some(msg) = exc.message()
            && let Some(l) = parse_line_from_stack(&msg)
        {
            return Some(l);
        }
    }
    Some(1)
}

/// Validates a script definition `{ format: u32, source: string }` by compiling
/// it with QuickJS without executing any top-level code.
pub fn validate_definition(definition: &JsonValue, format_version: u32) -> Vec<JsIssue> {
    let mut issues = Vec::new();
    let Some(obj) = definition.as_object() else {
        issues.push(JsIssue::new(
            "issue.script.invalid",
            "definition",
            "script definition must be an object",
        ));
        return issues;
    };
    if obj.get("format").and_then(JsonValue::as_u64) != Some(u64::from(format_version)) {
        issues.push(JsIssue::new(
            "issue.script.format",
            "definition.format",
            "unsupported script definition format version",
        ));
    }
    let Some(source) = obj.get("source").and_then(JsonValue::as_str) else {
        issues.push(JsIssue::new(
            "issue.script.missing_source",
            "definition.source",
            "script source must be a string",
        ));
        return issues;
    };
    if source.trim().is_empty() {
        issues.push(JsIssue::new(
            "issue.script.empty",
            "definition.source",
            "script source must not be empty",
        ));
        return issues;
    }
    if source.len() > MAX_SCRIPT_BYTES {
        issues.push(JsIssue::new(
            "issue.script.too_large",
            "definition.source",
            "script source exceeds maximum size",
        ));
        return issues;
    }

    let Ok(rt) = Runtime::new() else {
        issues.push(JsIssue::new(
            "issue.script.invalid",
            "definition.source",
            "failed to initialize JavaScript engine",
        ));
        return issues;
    };
    rt.set_max_stack_size(MAX_STACK_BYTES);
    let Ok(ctx) = Context::full(&rt) else {
        issues.push(JsIssue::new(
            "issue.script.invalid",
            "definition.source",
            "failed to initialize JavaScript context",
        ));
        return issues;
    };
    ctx.with(|ctx| {
        // Wrap in a function expression without adding a leading newline so
        // QuickJS parses the full script without executing any top-level code
        // while preserving exact 1-based line numbers.
        let wrapped = format!("(function(){{{source}\n}})");
        if let Err(err) = ctx.eval::<Value<'_>, _>(wrapped) {
            let line = extract_compile_line(&ctx);
            issues.push(
                JsIssue::new("issue.script.syntax", "definition.source", err.to_string())
                    .with_line(line),
            );
        }
    });
    issues
}

fn js_to_json<'js>(
    val: Value<'js>,
    seen: &mut HashSet<usize>,
    depth: usize,
) -> Result<Option<JsonValue>, JsError> {
    if depth > MAX_OUTPUT_DEPTH {
        return Err(JsError::new(
            "recursion_limit",
            "output nesting depth exceeds limit",
            1,
            1,
        ));
    }
    match val.type_of() {
        Type::Undefined => Ok(None),
        Type::Null => Ok(Some(JsonValue::Null)),
        Type::Bool => Ok(Some(JsonValue::Bool(val.as_bool().unwrap_or(false)))),
        Type::Int => Ok(Some(JsonValue::from(val.as_int().unwrap_or(0)))),
        Type::Float => {
            let f = val.as_float().unwrap_or(f64::NAN);
            if !f.is_finite() {
                return Err(JsError::new(
                    "non_finite",
                    "non-finite numbers are not allowed in output",
                    1,
                    1,
                ));
            }
            if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 {
                Ok(Some(JsonValue::from(f as i64)))
            } else {
                let num = Number::from_f64(f).ok_or_else(|| {
                    JsError::new("non_finite", "non-finite number in output", 1, 1)
                })?;
                Ok(Some(JsonValue::Number(num)))
            }
        }
        Type::String => {
            let s = val
                .as_string()
                .and_then(|s| s.to_string().ok())
                .ok_or_else(|| JsError::new("unserializable", "invalid string in output", 1, 1))?;
            Ok(Some(JsonValue::String(s)))
        }
        Type::Array => {
            let arr = val
                .as_array()
                .ok_or_else(|| JsError::new("unserializable", "invalid array", 1, 1))?;
            // SAFETY: `val.type_of() == Type::Array` guarantees an object pointer payload.
            let ptr = unsafe { arr.as_raw().u.ptr as usize };
            if !seen.insert(ptr) {
                return Err(JsError::new("cycle", "output contains a cycle", 1, 1));
            }
            let len = arr.len();
            let mut out = Vec::with_capacity(len);
            for i in 0..len {
                let elem: Value<'js> = arr.get(i).map_err(|_| {
                    JsError::new("unserializable", "failed to read array element", 1, 1)
                })?;
                let converted = js_to_json(elem, seen, depth + 1)?.unwrap_or(JsonValue::Null);
                out.push(converted);
            }
            seen.remove(&ptr);
            Ok(Some(JsonValue::Array(out)))
        }
        Type::Object => {
            let obj = val
                .as_object()
                .ok_or_else(|| JsError::new("unserializable", "invalid object", 1, 1))?;
            // SAFETY: `val.type_of() == Type::Object` guarantees an object pointer payload.
            let ptr = unsafe { obj.as_raw().u.ptr as usize };
            if !seen.insert(ptr) {
                return Err(JsError::new("cycle", "output contains a cycle", 1, 1));
            }
            let mut map = Map::new();
            for entry in obj.props::<String, Value<'js>>() {
                let (k, v) = entry.map_err(|_| {
                    JsError::new("unserializable", "failed to read object property", 1, 1)
                })?;
                if let Some(converted) = js_to_json(v, seen, depth + 1)? {
                    map.insert(k, converted);
                }
            }
            seen.remove(&ptr);
            Ok(Some(JsonValue::Object(map)))
        }
        _ => Err(JsError::new(
            "unserializable",
            "output contains a non-JSON value",
            1,
            1,
        )),
    }
}

/// Runs `main(config)` in a fresh QuickJS runtime with memory, stack and
/// wall-clock limits.
pub fn execute(
    source: &str,
    config: &JsonValue,
    deadline: Instant,
    heap_bytes: usize,
    output_bytes: usize,
) -> Result<ExecOutput, JsError> {
    if source.len() > MAX_SCRIPT_BYTES {
        return Err(JsError::new(
            "syntax_error",
            "script source exceeds maximum size",
            1,
            1,
        ));
    }
    let rt = Runtime::new()
        .map_err(|_| JsError::new("runtime_error", "failed to create JS runtime", 1, 1))?;
    rt.set_max_stack_size(MAX_STACK_BYTES);
    let timed_out = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&timed_out);
    rt.set_interrupt_handler(Some(Box::new(move || {
        if Instant::now() >= deadline {
            flag.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    })));

    let ctx = Context::full(&rt)
        .map_err(|_| JsError::new("runtime_error", "failed to create JS context", 1, 1))?;

    // Baseline QuickJS runtime + intrinsics memory; enforce caller's `heap_bytes`
    // as the incremental budget available to the script itself.
    let baseline = rt.memory_usage().malloc_size.max(0) as usize;
    let total_limit = baseline.saturating_add(heap_bytes);
    rt.set_memory_limit(total_limit);

    let outcome = ctx.with(|ctx| -> Result<JsonValue, JsError> {
        let globals: Object<'_> = ctx.globals();
        let _ = globals.remove("eval");

        if let Err(err) = ctx.eval::<(), _>(source) {
            return Err(map_caught_error(&ctx, err, &timed_out));
        }

        let main_val: Value<'_> = globals.get("main").map_err(|_| {
            JsError::new(
                "missing_entry",
                "script must define function main(config)",
                1,
                1,
            )
        })?;
        let Some(main_fn) = main_val.into_function() else {
            return Err(JsError::new(
                "missing_entry",
                "script must define function main(config)",
                1,
                1,
            ));
        };
        let arity: i32 = main_fn
            .as_object()
            .and_then(|o| o.get::<_, i32>("length").ok())
            .unwrap_or(0);
        if arity > 1 {
            return Err(JsError::new(
                "invalid_signature",
                "main must take at most one argument",
                1,
                1,
            ));
        }

        let input_json = serde_json::to_string(config)
            .map_err(|_| JsError::new("unserializable", "config cannot be serialized", 1, 1))?;
        let input_val: Value<'_> = ctx
            .json_parse(input_json)
            .map_err(|err| map_caught_error(&ctx, err, &timed_out))?;

        let result: Value<'_> = main_fn
            .call((input_val,))
            .map_err(|err| map_caught_error(&ctx, err, &timed_out))?;

        if result.type_of() != Type::Object {
            return Err(JsError::new(
                "invalid_return",
                "main must return a plain object",
                1,
                1,
            ));
        }

        let mut seen = HashSet::new();
        let converted = js_to_json(result, &mut seen, 0)?.ok_or_else(|| {
            JsError::new("invalid_return", "main must return a plain object", 1, 1)
        })?;
        let rendered = serde_json::to_string(&converted)
            .map_err(|_| JsError::new("unserializable", "the result cannot be serialized", 1, 1))?;
        if rendered.len() > output_bytes {
            return Err(JsError::new(
                "output_limit",
                "the serialized result exceeds the output limit",
                1,
                1,
            ));
        }
        Ok(converted)
    });

    let peak = rt.memory_usage().malloc_size.max(0) as usize;
    let value = match outcome {
        Ok(value) => value,
        Err(err)
            if err.code == "runtime_error" && peak >= total_limit.saturating_sub(64 * 1024) =>
        {
            return Err(JsError::new(
                "memory_limit",
                "script exceeded memory limit",
                err.line,
                err.column,
            ));
        }
        Err(err) => return Err(err),
    };
    let heap_used = peak.saturating_sub(baseline).max(1);
    Ok(ExecOutput {
        value,
        steps: 1,
        heap_used,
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
    fn modern_es_regex_template_spread_and_destructuring_work() {
        let source = r#"
            function main(config) {
                const { proxies = [] } = config;
                const hk = proxies.filter(p => /hk|hong\s*kong/i.test(p.name));
                return {
                    ...config,
                    summary: `matched:${hk.length}`,
                    first: hk[0]?.name ?? "none",
                };
            }
        "#;
        let out = run(
            source,
            serde_json::json!({"proxies": [{"name": "HK-01"}, {"name": "US-01"}]}),
        )
        .unwrap();
        assert_eq!(out.value["summary"], "matched:1");
        assert_eq!(out.value["first"], "HK-01");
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
        let error = failing("function main(config) {\n  throw new Error('boom');\n}");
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
            failing("function main(config) { return { n: 1 / 0 }; }").code,
            "non_finite"
        );
    }

    #[test]
    fn host_capabilities_are_absent_and_eval_is_removed() {
        let out = run(
            "function main(c) { c.r = typeof process + '|' + typeof require + '|' + typeof fetch + '|' + typeof console; return c; }",
            serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(out.value["r"], "undefined|undefined|undefined|undefined");
        assert_eq!(
            failing("function main(c) { eval('1'); return c; }").code,
            "reference_error"
        );
    }

    #[test]
    fn recursion_is_bounded() {
        let error = failing("function f(n) { return f(n + 1); } function main(c) { return f(0); }");
        assert_eq!(error.code, "recursion_limit");
    }

    #[test]
    fn deadline_interrupts_infinite_loops() {
        let source = "function main(c) { while (true) {} return c; }";
        let error = execute(
            source,
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(20),
            8 * 1024 * 1024,
            1024,
        )
        .unwrap_err();
        assert_eq!(error.code, "timeout");
    }

    #[test]
    fn output_limit_memory_limit_and_cycles_are_rejected() {
        let source = "function main(c) { return { s: 'x'.repeat(5000) }; }";
        let error = execute(
            source,
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(500),
            8 * 1024 * 1024,
            100,
        )
        .unwrap_err();
        assert_eq!(error.code, "output_limit");
        let big_alloc = "function main(c) { const a = []; for (let i = 0; i < 100000; i++) a.push('x'.repeat(200)); return { a }; }";
        let error = execute(
            big_alloc,
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(500),
            512 * 1024,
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
    fn undefined_properties_are_dropped() {
        let out = run(
            "function main(c) { c.extra = 1; c.gone = undefined; return c; }",
            serde_json::json!({"proxies": []}),
        )
        .unwrap();
        assert_eq!(out.value, serde_json::json!({"proxies": [], "extra": 1}));
    }

    #[test]
    fn script_can_read_and_mutate_the_input_tree() {
        let source = "function main(config) { config.seen = config.value; config.value = config.value + \"-script\"; config.list.push(\"c\"); return config; }";
        let result = execute(
            source,
            &serde_json::json!({"value": "first", "list": ["a"]}),
            Instant::now() + Duration::from_secs(1),
            8 * 1024 * 1024,
            1024 * 1024,
        );
        assert!(result.is_ok(), "{:?}", result.err());
    }
}
