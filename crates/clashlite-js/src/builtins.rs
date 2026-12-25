use std::cell::RefCell;
use std::rc::Rc;

use serde_json::Value as JsonValue;

use super::{Interp, JsError, NativeKind, Value, strict_equal, truthy};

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

    pub(super) fn call_method(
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

    fn numeric(&mut self, value: &Value, line: u32, column: u32) -> Result<f64, JsError> {
        let number = self.coerce_number(value, line, column)?;
        if !number.is_finite() {
            return Err(self.error("non_finite", "a number is not finite", line, column));
        }
        Ok(number)
    }

    pub(super) fn call_native(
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
}

#[cfg(test)]
mod tests {
    use super::super::{ExecOutput, JsError, execute};
    use serde_json::Value as JsonValue;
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

    fn run_main(body: &str) -> JsonValue {
        let source = format!("function main(c) {{ {} return c; }}", body);
        run(&source, serde_json::json!({}))
            .unwrap_or_else(|e| panic!("script failed: {} at {}:{}", e.code, e.line, e.column))
            .value
    }

    fn failing_body(body: &str) -> JsError {
        let source = format!("function main(c) {{ {} return c; }}", body);
        run(&source, serde_json::json!({})).expect_err("script should fail")
    }

    #[test]
    fn array_methods_mutate_and_return_values() {
        let out = run_main(
            r"
            const a = [3, 1, 2];
            c.pushLen = a.push(4);
            c.popped = a.pop();
            c.shifted = a.shift();
            c.unshiftLen = a.unshift(9, 8);
            c.afterUnshift = a.slice();
            c.reversed = a.reverse().slice();
            c.afterReverse = a.slice();
            c.joined = a.join('-');
            c.joinedDefault = [1, 2].join();
            c.joinedNullSep = [1, 2].join(null);
            c.joinedHoles = [1, null, 2].join('-');
            c.emptyJoin = [].join();
            const empty = [];
            c.emptyPop = empty.pop();
            c.emptyShift = empty.shift();
            ",
        );
        assert_eq!(out["pushLen"], 4);
        assert_eq!(out["popped"], 4);
        assert_eq!(out["shifted"], 3);
        assert_eq!(out["unshiftLen"], 4);
        assert_eq!(out["afterUnshift"], serde_json::json!([9, 8, 1, 2]));
        assert_eq!(out["reversed"], serde_json::json!([2, 1, 8, 9]));
        assert_eq!(out["afterReverse"], serde_json::json!([2, 1, 8, 9]));
        assert_eq!(out["joined"], "2-1-8-9");
        assert_eq!(out["joinedDefault"], "1,2");
        assert_eq!(out["joinedNullSep"], "1,2");
        assert_eq!(out["joinedHoles"], "1--2");
        assert_eq!(out["emptyJoin"], "");
        assert!(out.get("emptyPop").is_none());
        assert!(out.get("emptyShift").is_none());
    }

    #[test]
    fn array_slice_indexof_includes_and_concat_boundaries() {
        let out = run_main(
            r"
            const a = [1, 2, 3, 4];
            c.tail = a.slice(-2);
            c.fractional = a.slice(1.9, 3.9);
            c.beyond = a.slice(10);
            c.reversedRange = a.slice(3, 1);
            c.whole = a.slice(-100);
            c.index = a.indexOf(3);
            c.missing = a.indexOf(9);
            c.fromNegative = [1, 2, 3, 2].indexOf(2, -2);
            c.fromBeyond = a.indexOf(1, 99);
            c.has = a.includes(3);
            c.hasFromNegativeOverflow = a.includes(1, -100);
            c.concat = a.concat([5, 6], 7);
            c.originalUnchanged = a.slice();
            ",
        );
        assert_eq!(out["tail"], serde_json::json!([3, 4]));
        assert_eq!(out["fractional"], serde_json::json!([2, 3]));
        assert_eq!(out["beyond"], serde_json::json!([]));
        assert_eq!(out["reversedRange"], serde_json::json!([]));
        assert_eq!(out["whole"], serde_json::json!([1, 2, 3, 4]));
        assert_eq!(out["index"], 2);
        assert_eq!(out["missing"], -1);
        assert_eq!(out["fromNegative"], 3);
        assert_eq!(out["fromBeyond"], -1);
        assert_eq!(out["has"], true);
        assert_eq!(out["hasFromNegativeOverflow"], true);
        assert_eq!(out["concat"], serde_json::json!([1, 2, 3, 4, 5, 6, 7]));
        assert_eq!(out["originalUnchanged"], serde_json::json!([1, 2, 3, 4]));
    }

    #[test]
    fn array_callback_methods_and_reduce_work() {
        let out = run_main(
            r"
            const a = [1, 2, 3, 4];
            c.doubled = a.map(function (v) { return v * 2; });
            c.withIndex = a.map(function (v, i) { return v + i; });
            c.evens = a.filter(function (v) { return v % 2 === 0; });
            c.anyBig = a.some(function (v) { return v > 3; });
            c.noneBig = a.some(function (v) { return v > 9; });
            c.allPositive = a.every(function (v) { return v > 0; });
            c.notAllSmall = a.every(function (v) { return v < 3; });
            c.found = a.find(function (v) { return v === 3; });
            c.notFound = a.find(function (v) { return v === 9; });
            c.foundIndex = a.findIndex(function (v) { return v === 4; });
            c.notFoundIndex = a.findIndex(function (v) { return v === 9; });
            let seen = '';
            a.forEach(function (v, i) { seen = seen + v + ':' + i + ';'; });
            c.seen = seen;
            c.emptySome = [].some(function (v) { return true; });
            c.emptyEvery = [].every(function (v) { return false; });
            c.reduceInit = a.reduce(function (acc, v) { return acc + v; }, 10);
            c.reduceNoInit = a.reduce(function (acc, v) { return acc + v; });
            c.reduceEmptyInit = [].reduce(function (acc, v) { return acc + v; }, 5);
            ",
        );
        assert_eq!(out["doubled"], serde_json::json!([2, 4, 6, 8]));
        assert_eq!(out["withIndex"], serde_json::json!([1, 3, 5, 7]));
        assert_eq!(out["evens"], serde_json::json!([2, 4]));
        assert_eq!(out["anyBig"], true);
        assert_eq!(out["noneBig"], false);
        assert_eq!(out["allPositive"], true);
        assert_eq!(out["notAllSmall"], false);
        assert_eq!(out["found"], 3);
        assert!(out.get("notFound").is_none());
        assert_eq!(out["foundIndex"], 3);
        assert_eq!(out["notFoundIndex"], -1);
        assert_eq!(out["seen"], "1:0;2:1;3:2;4:3;");
        assert_eq!(out["emptySome"], false);
        assert_eq!(out["emptyEvery"], true);
        assert_eq!(out["reduceInit"], 20);
        assert_eq!(out["reduceNoInit"], 10);
        assert_eq!(out["reduceEmptyInit"], 5);
    }

    #[test]
    fn array_method_errors_are_reported() {
        assert_eq!(
            failing_body("const v = [].reduce(function (a, b) { return a; });").code,
            "type_error"
        );
        assert_eq!(failing_body("const v = [1].map(1);").code, "type_error");
        assert_eq!(
            failing_body("const v = [1].filter('x');").code,
            "type_error"
        );
        assert_eq!(
            failing_body("const v = [1].reduce(1, 0);").code,
            "type_error"
        );
        assert_eq!(failing_body("const v = [1].slice('x');").code, "non_finite");
        let error = execute(
            "function main(c) { const a = []; a.push(1); return c; }",
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(500),
            8,
            1024,
        )
        .unwrap_err();
        assert_eq!(error.code, "memory_limit");
    }

    #[test]
    fn string_methods_cover_common_operations() {
        let out = run_main(
            r"
            c.trimmed = '  hi  '.trim();
            c.trimStart = '  hi  '.trimStart();
            c.trimEnd = '  hi  '.trimEnd();
            c.upper = 'aBc'.toUpperCase();
            c.lower = 'aBc'.toLowerCase();
            c.sliced = 'abcdef'.slice(1, 4);
            c.slicedTail = 'abcdef'.slice(-2);
            c.slicedChars = 'héllo'.slice(1, 3);
            c.substring = 'abcdef'.substring(1, 4);
            c.substringSwap = 'abcdef'.substring(4, 1);
            c.substr = 'abcdef'.substr(2, 2);
            c.substrRest = 'abcdef'.substr(2);
            c.index = 'abcabc'.indexOf('b');
            c.indexFrom = 'abcabc'.indexOf('b', 2);
            c.indexNegativeFrom = 'abcabc'.indexOf('b', -5);
            c.indexMissing = 'abc'.indexOf('z');
            c.includesFrom = 'abcabc'.includes('c', 3);
            c.starts = 'abcdef'.startsWith('ab');
            c.startsAt = 'abcdef'.startsWith('cd', 2);
            c.startsBeyond = 'abc'.startsWith('a', 99);
            c.startsMidChar = 'héllo'.startsWith('l', 2);
            c.ends = 'abcdef'.endsWith('ef');
            c.endsAt = 'abcdef'.endsWith('cd', 4);
            c.splitParts = 'a,b,c'.split(',');
            c.splitEmptySep = 'abc'.split('');
            c.splitNoSep = 'abc'.split();
            c.splitLimit = 'a,b,c'.split(',', 2);
            c.splitZeroLimit = 'a,b,c'.split(',', 0);
            c.replaced = 'aaa'.replace('a', 'b');
            c.replacedAll = 'aaa'.replaceAll('a', 'b');
            c.replacedEmpty = 'ab'.replace('', '-');
            c.repeated = 'ab'.repeat(3);
            c.repeatedZero = 'ab'.repeat(0);
            c.charAtFirst = 'abc'.charAt();
            c.charAtIndex = 'abc'.charAt(1);
            c.charAtBeyond = 'abc'.charAt(99);
            c.charAtNegative = 'abc'.charAt(-1);
            c.concat = 'a'.concat('b', 1, null);
            ",
        );
        assert_eq!(out["trimmed"], "hi");
        assert_eq!(out["trimStart"], "hi  ");
        assert_eq!(out["trimEnd"], "  hi");
        assert_eq!(out["upper"], "ABC");
        assert_eq!(out["lower"], "abc");
        assert_eq!(out["sliced"], "bcd");
        assert_eq!(out["slicedTail"], "ef");
        assert_eq!(out["slicedChars"], "él");
        assert_eq!(out["substring"], "bcd");
        assert_eq!(out["substringSwap"], "bcd");
        assert_eq!(out["substr"], "cd");
        assert_eq!(out["substrRest"], "cdef");
        assert_eq!(out["index"], 1);
        assert_eq!(out["indexFrom"], 4);
        assert_eq!(out["indexNegativeFrom"], 1);
        assert_eq!(out["indexMissing"], -1);
        assert_eq!(out["includesFrom"], true);
        assert_eq!(out["starts"], true);
        assert_eq!(out["startsAt"], true);
        assert_eq!(out["startsBeyond"], false);
        assert_eq!(out["startsMidChar"], false);
        assert_eq!(out["ends"], true);
        assert_eq!(out["endsAt"], true);
        assert_eq!(out["splitParts"], serde_json::json!(["a", "b", "c"]));
        assert_eq!(out["splitEmptySep"], serde_json::json!(["a", "b", "c"]));
        assert_eq!(out["splitNoSep"], serde_json::json!(["abc"]));
        assert_eq!(out["splitLimit"], serde_json::json!(["a", "b"]));
        assert_eq!(out["splitZeroLimit"], serde_json::json!([]));
        assert_eq!(out["replaced"], "baa");
        assert_eq!(out["replacedAll"], "bbb");
        assert_eq!(out["replacedEmpty"], "-ab");
        assert_eq!(out["repeated"], "ababab");
        assert_eq!(out["repeatedZero"], "");
        assert_eq!(out["charAtFirst"], "a");
        assert_eq!(out["charAtIndex"], "b");
        assert_eq!(out["charAtBeyond"], "");
        assert_eq!(out["charAtNegative"], "");
        assert_eq!(out["concat"], "ab1null");
    }

    #[test]
    fn string_method_errors_are_reported() {
        assert_eq!(
            failing_body("const v = 'a'.repeat(-1);").code,
            "range_error"
        );
        assert_eq!(
            failing_body("const v = 'a'.repeat(1000001);").code,
            "range_error"
        );
        assert_eq!(
            failing_body("const v = 'a'.replaceAll('', 'b');").code,
            "type_error"
        );
        assert_eq!(
            failing_body("const v = 'abc'.slice({});").code,
            "type_error"
        );
        let error = execute(
            "function main(c) { c.s = 'x'.repeat(500); return c; }",
            &serde_json::json!({}),
            Instant::now() + Duration::from_millis(500),
            64,
            1024 * 1024,
        )
        .unwrap_err();
        assert_eq!(error.code, "memory_limit");
    }

    #[test]
    fn object_and_array_native_builtins_work() {
        let out = run_main(
            r"
            const obj = { b: 2, a: 1 };
            c.keys = Object.keys(obj);
            c.values = Object.values(obj);
            c.entries = Object.entries(obj);
            c.arrayEntries = Object.entries(['x', 'y']);
            c.stringEntries = Object.entries('ab');
            c.numberEntries = Object.entries(42);
            c.isArrayYes = Array.isArray([]);
            c.isArrayNo = Array.isArray(obj);
            c.isArrayMissing = Array.isArray();
            const original = [1, 2];
            const copied = Array.from(original);
            copied.push(3);
            c.copied = copied.slice();
            c.originalAfterCopyPush = original.slice();
            c.fromString = Array.from('hé');
            ",
        );
        assert_eq!(out["keys"], serde_json::json!(["a", "b"]));
        assert_eq!(out["values"], serde_json::json!([1, 2]));
        assert_eq!(out["entries"], serde_json::json!([["a", 1], ["b", 2]]));
        assert_eq!(
            out["arrayEntries"],
            serde_json::json!([["0", "x"], ["1", "y"]])
        );
        assert_eq!(
            out["stringEntries"],
            serde_json::json!([["0", "a"], ["1", "b"]])
        );
        assert_eq!(out["numberEntries"], serde_json::json!([]));
        assert_eq!(out["isArrayYes"], true);
        assert_eq!(out["isArrayNo"], false);
        assert_eq!(out["isArrayMissing"], false);
        assert_eq!(out["copied"], serde_json::json!([1, 2, 3]));
        assert_eq!(out["originalAfterCopyPush"], serde_json::json!([1, 2]));
        assert_eq!(out["fromString"], serde_json::json!(["h", "é"]));
    }

    #[test]
    fn json_builtins_parse_and_stringify() {
        let out = run_main(
            r#"
            c.parsedObject = JSON.parse('{"a":[1,2]}').a[1];
            c.parsedNumber = JSON.parse('123');
            c.parsedString = JSON.parse('"hi"');
            c.parsedCoerced = JSON.parse(123);
            c.renderedObject = JSON.stringify({ a: 1, b: [2, 3] });
            c.renderedArray = JSON.stringify([1, null, 'x']);
            c.renderedUndefinedInArray = JSON.stringify([1, undefined, null]);
            c.renderedString = JSON.stringify('hi');
            c.renderedNumber = JSON.stringify(12);
            c.renderedUndefined = JSON.stringify(undefined);
            "#,
        );
        assert_eq!(out["parsedObject"], 2);
        assert_eq!(out["parsedNumber"], 123);
        assert_eq!(out["parsedString"], "hi");
        assert_eq!(out["parsedCoerced"], 123);
        assert_eq!(out["renderedObject"], r#"{"a":1,"b":[2,3]}"#);
        assert_eq!(out["renderedArray"], r#"[1,null,"x"]"#);
        assert_eq!(out["renderedUndefinedInArray"], "[1,null,null]");
        assert_eq!(out["renderedString"], r#""hi""#);
        assert_eq!(out["renderedNumber"], "12");
        assert!(out.get("renderedUndefined").is_none());
    }

    #[test]
    fn json_builtin_errors_are_reported() {
        assert_eq!(
            failing_body("const v = JSON.parse('{');").code,
            "syntax_error"
        );
        assert_eq!(
            failing_body("const v = JSON.parse('not json');").code,
            "syntax_error"
        );
        assert_eq!(
            failing_body("const v = JSON.stringify({}, null);").code,
            "unsupported_syntax"
        );
        assert_eq!(
            failing_body("const v = JSON.stringify({}, ' ');").code,
            "unsupported_syntax"
        );
        assert_eq!(
            failing_body("const v = JSON.stringify({ f: function () {} });").code,
            "unserializable"
        );
        assert_eq!(
            failing_body("const x = {}; x.self = x; const v = JSON.stringify(x);").code,
            "cycle"
        );
    }

    #[test]
    fn math_builtins_work() {
        let out = run_main(
            r"
            c.abs = Math.abs(-3);
            c.floor = Math.floor(1.9);
            c.ceil = Math.ceil(1.1);
            c.round = Math.round(2.5);
            c.trunc = Math.trunc(-1.9);
            c.sqrt = Math.sqrt(16);
            c.pow = Math.pow(2, 10);
            c.powFraction = Math.pow(9, 0.5);
            c.min = Math.min(3, 1, 2);
            c.max = Math.max(3, 1, 2);
            c.minOne = Math.min(5);
            c.maxNegative = Math.max(-1, -5);
            ",
        );
        assert_eq!(out["abs"], 3);
        assert_eq!(out["floor"], 1);
        assert_eq!(out["ceil"], 2);
        assert_eq!(out["round"], 3);
        assert_eq!(out["trunc"], -1);
        assert_eq!(out["sqrt"], 4);
        assert_eq!(out["pow"], 1024);
        assert_eq!(out["powFraction"], 3);
        assert_eq!(out["min"], 1);
        assert_eq!(out["max"], 3);
        assert_eq!(out["minOne"], 5);
        assert_eq!(out["maxNegative"], -1);
    }

    #[test]
    fn math_builtin_errors_are_reported() {
        assert_eq!(failing_body("const v = Math.min();").code, "type_error");
        assert_eq!(failing_body("const v = Math.max();").code, "type_error");
        assert_eq!(failing_body("const v = Math.sqrt(-1);").code, "non_finite");
        assert_eq!(
            failing_body("const v = Math.pow(10, 10000);").code,
            "non_finite"
        );
        assert_eq!(failing_body("const v = Math.abs('x');").code, "non_finite");
        assert_eq!(failing_body("const v = Math.abs({});").code, "type_error");
        assert_eq!(failing_body("const v = Math.abs();").code, "non_finite");
    }

    #[test]
    fn number_string_boolean_and_parse_builtins_work() {
        let out = run_main(
            r"
            c.numberEmpty = Number();
            c.numberString = Number('12.5');
            c.numberBool = Number(true);
            c.numberNull = Number(null);
            c.stringEmpty = String();
            c.stringNumber = String(12);
            c.stringNull = String(null);
            c.stringArray = String([1, 2]);
            c.booleanEmpty = Boolean();
            c.booleanZero = Boolean(0);
            c.booleanStringWord = Boolean('false');
            c.booleanArray = Boolean([]);
            c.parseIntPlain = parseInt('12px');
            c.parseIntNegative = parseInt('  -42px');
            c.parseIntHex = parseInt('0x10', 16);
            c.parseIntRadix = parseInt('10', 2);
            c.parseFloatPlain = parseFloat('1.5e2 trailing');
            c.parseFloatFraction = parseFloat('.5');
            c.parseFloatNegative = parseFloat('-0.25');
            c.isNaNText = isNaN('x');
            c.isNaNNumber = isNaN(1);
            c.isNaNMissing = isNaN();
            c.isFiniteNumber = isFinite(1);
            c.isFiniteText = isFinite('x');
            c.isFiniteNull = isFinite(null);
            c.isFiniteMissing = isFinite();
            ",
        );
        assert_eq!(out["numberEmpty"], 0);
        assert_eq!(out["numberString"], 12.5);
        assert_eq!(out["numberBool"], 1);
        assert_eq!(out["numberNull"], 0);
        assert_eq!(out["stringEmpty"], "");
        assert_eq!(out["stringNumber"], "12");
        assert_eq!(out["stringNull"], "null");
        assert_eq!(out["stringArray"], "1,2");
        assert_eq!(out["booleanEmpty"], false);
        assert_eq!(out["booleanZero"], false);
        assert_eq!(out["booleanStringWord"], true);
        assert_eq!(out["booleanArray"], true);
        assert_eq!(out["parseIntPlain"], 12);
        assert_eq!(out["parseIntNegative"], -42);
        assert_eq!(out["parseIntHex"], 16);
        assert_eq!(out["parseIntRadix"], 2);
        assert_eq!(out["parseFloatPlain"], 150);
        assert_eq!(out["parseFloatFraction"], 0.5);
        assert_eq!(out["parseFloatNegative"], -0.25);
        assert_eq!(out["isNaNText"], true);
        assert_eq!(out["isNaNNumber"], false);
        assert_eq!(out["isNaNMissing"], true);
        assert_eq!(out["isFiniteNumber"], true);
        assert_eq!(out["isFiniteText"], false);
        assert_eq!(out["isFiniteNull"], true);
        assert_eq!(out["isFiniteMissing"], false);
    }

    #[test]
    fn number_and_parse_builtin_errors_are_reported() {
        assert_eq!(failing_body("const v = Number('x');").code, "non_finite");
        assert_eq!(failing_body("const v = Number({});").code, "type_error");
        assert_eq!(failing_body("const v = parseInt('');").code, "range_error");
        assert_eq!(failing_body("const v = parseInt('x');").code, "range_error");
        assert_eq!(
            failing_body("const v = parseInt('10', 1);").code,
            "range_error"
        );
        assert_eq!(
            failing_body("const v = parseInt('10', 37);").code,
            "range_error"
        );
        assert_eq!(
            failing_body("const v = parseFloat('x');").code,
            "range_error"
        );
        assert_eq!(
            failing_body("const v = parseFloat('.e1');").code,
            "range_error"
        );
    }

    #[test]
    fn unsupported_and_missing_builtins_are_rejected() {
        let out = run_main("c.consoleType = typeof console;");
        assert_eq!(out["consoleType"], "undefined");
        assert_eq!(failing_body("console.log('x');").code, "reference_error");
        assert_eq!(failing_body("const v = Math.nope(1);").code, "type_error");
        assert_eq!(failing_body("const v = [1].nope();").code, "type_error");
        assert_eq!(failing_body("const v = 'a'.nope();").code, "type_error");
        assert_eq!(
            failing_body("const v = missingBuiltin();").code,
            "reference_error"
        );
        assert_eq!(
            failing_body("const v = Object.keys(null);").code,
            "type_error"
        );
        assert_eq!(
            failing_body("const v = Object.entries(undefined);").code,
            "type_error"
        );
        assert_eq!(failing_body("const v = Array.from(42);").code, "type_error");
        assert_eq!(
            failing_body("const v = Array.from(null);").code,
            "type_error"
        );
    }

    #[test]
    fn builtin_error_keeps_code_and_line() {
        let error = run(
            "function main(c) {\n  const v = Math.min();\n  return c;\n}",
            serde_json::json!({}),
        )
        .expect_err("script should fail");
        assert_eq!(error.code, "type_error");
        assert_eq!(error.line, 2);
    }
}
