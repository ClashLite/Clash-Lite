//! Bounded YAML front-end for compatibility screening, backed by `serde_yaml`.
//!
//! Enforces byte, document, depth, node-count and string-length limits, resolves
//! YAML merge keys (`<<`), converts into a `serde_json::Value` tree, and maps
//! parser/schema errors into structured diagnostics with real error locations.

use serde::Deserialize;
use serde_json::{Map, Value};
use serde_yaml::Value as YamlValue;
use std::collections::HashMap;

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_DOCUMENTS: usize = 1;
pub const MAX_DEPTH: usize = 64;
pub const MAX_NODES: usize = 200_000;
pub const MAX_ALIAS_EXPANSIONS: usize = 10_000;
pub const MAX_STRING_LEN: usize = 65_536;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bytes: usize,
    pub max_documents: usize,
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_alias_expansions: usize,
    pub max_string_len: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: MAX_BYTES,
            max_documents: MAX_DOCUMENTS,
            max_depth: MAX_DEPTH,
            max_nodes: MAX_NODES,
            max_alias_expansions: MAX_ALIAS_EXPANSIONS,
            max_string_len: MAX_STRING_LEN,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagLevel {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct ParseDiag {
    pub code: &'static str,
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub level: DiagLevel,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedDoc {
    pub value: Option<Value>,
    pub diagnostics: Vec<ParseDiag>,
    pub positions: HashMap<String, Position>,
    pub nodes: usize,
    pub alias_expansions: usize,
    pub documents: usize,
}

impl ParsedDoc {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.level == DiagLevel::Error)
    }
}

fn child_key(path: &str, key: &str) -> String {
    let simple = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !key.chars().next().is_some_and(|c| c.is_ascii_digit());
    if simple {
        if path.is_empty() {
            key.to_string()
        } else {
            format!("{path}.{key}")
        }
    } else if path.is_empty() {
        format!("[{key}]")
    } else {
        format!(
            "{path}[\"{}\"]",
            key.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

pub fn child_index(path: &str, index: usize) -> String {
    format!("{path}[{index}]")
}

fn push_err(
    diags: &mut Vec<ParseDiag>,
    code: &'static str,
    path: impl Into<String>,
    line: usize,
    column: usize,
    message: impl Into<String>,
) {
    diags.push(ParseDiag {
        code,
        path: path.into(),
        line: line.max(1),
        column: column.max(1),
        level: DiagLevel::Error,
        message: message.into(),
    });
}

fn classify_serde_error(src: &str, err: &serde_yaml::Error) -> &'static str {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("duplicate") {
        "yaml_duplicate_key"
    } else if lower.contains("unknown anchor") || lower.contains("unknown alias") {
        "yaml_unknown_alias"
    } else if lower.contains("tab")
        || err
            .location()
            .and_then(|l| src.lines().nth(l.line().saturating_sub(1)))
            .is_some_and(|line| {
                line.bytes()
                    .take_while(|b| *b == b' ' || *b == b'\t')
                    .any(|b| b == b'\t')
            })
    {
        "yaml_tab_indent"
    } else if lower.contains("recursion") {
        "yaml_limit_depth"
    } else {
        "yaml_parse_error"
    }
}

struct Converter<'a> {
    limits: Limits,
    diags: &'a mut Vec<ParseDiag>,
    nodes: usize,
}

impl<'a> Converter<'a> {
    fn convert(&mut self, value: YamlValue, path: &str, depth: usize) -> Option<Value> {
        if depth > self.limits.max_depth {
            push_err(
                self.diags,
                "yaml_limit_depth",
                path,
                1,
                1,
                "YAML nesting depth exceeds limit",
            );
            return None;
        }
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            push_err(
                self.diags,
                "yaml_limit_nodes",
                path,
                1,
                1,
                "YAML node count exceeds limit",
            );
            return None;
        }
        match value {
            YamlValue::Null => {
                if !path.is_empty() {
                    self.diags.push(ParseDiag {
                        code: "yaml_null_value",
                        path: path.to_string(),
                        line: 1,
                        column: 1,
                        level: DiagLevel::Warning,
                        message: "null value in YAML".into(),
                    });
                }
                Some(Value::Null)
            }
            YamlValue::Bool(b) => Some(Value::Bool(b)),
            YamlValue::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Some(Value::from(i))
                } else if let Some(u) = n.as_u64() {
                    Some(Value::from(u))
                } else if let Some(f) = n.as_f64() {
                    if let Some(num) = serde_json::Number::from_f64(f) {
                        Some(Value::Number(num))
                    } else {
                        push_err(
                            self.diags,
                            "yaml_non_finite",
                            path,
                            1,
                            1,
                            "non-finite floating point number is not allowed",
                        );
                        None
                    }
                } else {
                    push_err(
                        self.diags,
                        "yaml_non_finite",
                        path,
                        1,
                        1,
                        "non-finite number is not allowed",
                    );
                    None
                }
            }
            YamlValue::String(s) => {
                if s.len() > self.limits.max_string_len {
                    push_err(
                        self.diags,
                        "yaml_limit_string",
                        path,
                        1,
                        1,
                        "YAML string exceeds maximum length",
                    );
                    return None;
                }
                Some(Value::String(s))
            }
            YamlValue::Sequence(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (idx, item) in items.into_iter().enumerate() {
                    let item_path = child_index(path, idx);
                    let converted = self.convert(item, &item_path, depth + 1)?;
                    out.push(converted);
                }
                Some(Value::Array(out))
            }
            YamlValue::Mapping(map) => {
                let mut out = Map::with_capacity(map.len());
                for (k, v) in map {
                    let Some(key) = k.as_str() else {
                        push_err(
                            self.diags,
                            "yaml_non_string_key",
                            path,
                            1,
                            1,
                            "YAML mapping keys must be strings",
                        );
                        return None;
                    };
                    if key.len() > self.limits.max_string_len {
                        push_err(
                            self.diags,
                            "yaml_limit_string",
                            path,
                            1,
                            1,
                            "YAML key exceeds maximum length",
                        );
                        return None;
                    }
                    let key_path = child_key(path, key);
                    let converted = self.convert(v, &key_path, depth + 1)?;
                    out.insert(key.to_string(), converted);
                }
                Some(Value::Object(out))
            }
            YamlValue::Tagged(tagged) => {
                let tag = tagged.tag.to_string();
                match tag.as_str() {
                    "!str" | "!!str" => {
                        let s = match tagged.value {
                            YamlValue::String(s) => s,
                            YamlValue::Number(n) => n.to_string(),
                            YamlValue::Bool(b) => b.to_string(),
                            YamlValue::Null => String::new(),
                            other => {
                                push_err(
                                    self.diags,
                                    "yaml_tag_unsupported",
                                    path,
                                    1,
                                    1,
                                    format!("unsupported tag target for {tag}: {other:?}"),
                                );
                                return None;
                            }
                        };
                        if s.len() > self.limits.max_string_len {
                            push_err(
                                self.diags,
                                "yaml_limit_string",
                                path,
                                1,
                                1,
                                "YAML string exceeds maximum length",
                            );
                            return None;
                        }
                        Some(Value::String(s))
                    }
                    _ => {
                        push_err(
                            self.diags,
                            "yaml_tag_unsupported",
                            path,
                            1,
                            1,
                            format!("unsupported YAML tag: {tag}"),
                        );
                        None
                    }
                }
            }
        }
    }
}

pub fn parse_with(src: &str, limits: Limits) -> ParsedDoc {
    let mut doc = ParsedDoc::default();
    if src.len() > limits.max_bytes {
        push_err(
            &mut doc.diagnostics,
            "yaml_limit_bytes",
            "",
            1,
            1,
            "YAML source exceeds byte limit",
        );
        return doc;
    }

    let mut first_val: Option<YamlValue> = None;
    for document in serde_yaml::Deserializer::from_str(src) {
        doc.documents += 1;
        if doc.documents > limits.max_documents {
            push_err(
                &mut doc.diagnostics,
                "yaml_multi_document",
                "",
                1,
                1,
                "multiple YAML documents are not supported",
            );
            return doc;
        }
        match YamlValue::deserialize(document) {
            Ok(mut val) => {
                if let Err(err) = val.apply_merge() {
                    let loc = err.location();
                    push_err(
                        &mut doc.diagnostics,
                        "yaml_parse_error",
                        "",
                        loc.as_ref().map_or(1, |l| l.line()),
                        loc.as_ref().map_or(1, |l| l.column()),
                        err.to_string(),
                    );
                    return doc;
                }
                first_val = Some(val);
            }
            Err(err) => {
                let loc = err.location();
                push_err(
                    &mut doc.diagnostics,
                    classify_serde_error(src, &err),
                    "",
                    loc.as_ref().map_or(1, |l| l.line()),
                    loc.as_ref().map_or(1, |l| l.column()),
                    err.to_string(),
                );
                return doc;
            }
        }
    }

    let Some(yaml_val) = first_val else {
        doc.value = Some(Value::Null);
        return doc;
    };

    let mut conv = Converter {
        limits,
        diags: &mut doc.diagnostics,
        nodes: 0,
    };
    let converted = conv.convert(yaml_val, "", 0);
    doc.nodes = conv.nodes;
    if !doc.has_errors() {
        doc.value = converted;
    }
    doc
}
