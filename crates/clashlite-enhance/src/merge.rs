//! Declarative merge operations. Paths are arrays of typed segments: strings
//! address object keys and non-negative integers address array indices.
use serde_json::{Map, Value, json};

use super::model::{Issue, MAX_TREE_BYTES, canonical_json, issue_code, pointer};

const MAX_OPS: usize = 256;

/// Returns `true` when `object` uses the legacy structured `{format, ops}` merge schema.
fn is_structured_ops(object: &Map<String, Value>) -> bool {
    object.contains_key("format") || object.contains_key("ops")
}

/// Maps Clash Verge Rev / Clash Party direct YAML override keys (`prepend-rules`,
/// `+rules`, `append-rules`, etc.) into `(op_name, target_key)`.
fn direct_list_directive(key: &str) -> Option<(&'static str, &'static str)> {
    match key {
        "prepend-rules" | "+rules" => Some(("prepend", "rules")),
        "append-rules" => Some(("append", "rules")),
        "prepend-proxies" | "+proxies" => Some(("prepend", "proxies")),
        "append-proxies" => Some(("append", "proxies")),
        "prepend-proxy-groups" | "+proxy-groups" => Some(("prepend", "proxy-groups")),
        "append-proxy-groups" => Some(("append", "proxy-groups")),
        _ => None,
    }
}

/// Translates a direct YAML override object into canonical merge ops.
fn compile_direct_yaml(object: &Map<String, Value>) -> Result<Vec<Value>, Vec<Issue>> {
    let mut issues = Vec::new();
    let mut ops = Vec::new();
    let mut patch = Map::new();
    for (key, val) in object {
        if let Some((op_name, target)) = direct_list_directive(key) {
            if !val.is_array() {
                issues.push(Issue::new(
                    issue_code("issue.merge.array_required"),
                    format!("/definition/{key}"),
                    format!("`{key}` must be a list."),
                ));
            } else {
                ops.push(json!({"op": op_name, "path": [target], "value": val}));
            }
        } else {
            patch.insert(key.clone(), val.clone());
        }
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    if !patch.is_empty() {
        ops.insert(
            0,
            json!({"op": "merge", "path": [], "value": Value::Object(patch)}),
        );
    }
    Ok(ops)
}

#[derive(Clone, Debug)]
enum Segment {
    Key(String),
    Index(usize),
}

#[derive(Clone, Debug)]
struct Op {
    name: String,
    path: Vec<Segment>,
    path_values: Vec<Value>,
    value: Option<Value>,
}

fn parse_path(path: &Value) -> Result<Vec<Segment>, ()> {
    let Some(array) = path.as_array() else {
        return Err(());
    };
    let mut out = Vec::with_capacity(array.len());
    for item in array {
        match item {
            Value::String(text) => out.push(Segment::Key(text.clone())),
            Value::Number(number) => {
                let index = number.as_u64().ok_or(())?;
                out.push(Segment::Index(usize::try_from(index).map_err(|_| ())?));
            }
            _ => return Err(()),
        }
    }
    Ok(out)
}

fn parse_op(value: &Value) -> Result<Op, ()> {
    let object = value.as_object().ok_or(())?;
    let name = object
        .get("op")
        .and_then(Value::as_str)
        .ok_or(())?
        .to_owned();
    if !matches!(
        name.as_str(),
        "merge" | "replace" | "delete" | "prepend" | "append"
    ) {
        return Err(());
    }
    let path_value = object.get("path").ok_or(())?;
    let path = parse_path(path_value)?;
    let path_values = path_value.as_array().cloned().ok_or(())?;
    let value = object.get("value").cloned();
    if name == "delete" {
        if path.is_empty() {
            return Err(());
        }
    } else {
        let Some(argument) = value.as_ref() else {
            return Err(());
        };
        if matches!(name.as_str(), "prepend" | "append") && !argument.is_array() {
            return Err(());
        }
        if path.is_empty() && name == "replace" && !argument.is_object() {
            return Err(());
        }
    }
    Ok(Op {
        name,
        path,
        path_values,
        value,
    })
}

/// Validates the shape of a local merge definition. Path existence and types
/// are checked against the candidate at run time.
pub(crate) fn validate_definition(definition: &Value, format_version: u32) -> Vec<Issue> {
    let mut issues = Vec::new();
    let Some(object) = definition.as_object() else {
        issues.push(Issue::new(
            issue_code("issue.merge.invalid"),
            "/definition",
            "The merge definition must be an object.",
        ));
        return issues;
    };
    if !is_structured_ops(object) {
        if object.is_empty() {
            issues.push(Issue::new(
                issue_code("issue.merge.invalid"),
                "/definition",
                "The YAML override cannot be empty.",
            ));
            return issues;
        }
        if let Err(err) = compile_direct_yaml(object) {
            issues.extend(err);
        }
        return issues;
    }
    match object.get("format").and_then(Value::as_u64) {
        Some(version) if version == u64::from(format_version) => {}
        _ => issues.push(Issue::new(
            issue_code("issue.merge.format"),
            "/definition/format",
            "The merge definition format is missing or unsupported.",
        )),
    }
    let Some(ops) = object.get("ops").and_then(Value::as_array) else {
        issues.push(Issue::new(
            issue_code("issue.merge.ops_missing"),
            "/definition/ops",
            "The merge definition needs an ops array.",
        ));
        return issues;
    };
    if ops.len() > MAX_OPS {
        issues.push(Issue::new(
            issue_code("issue.merge.too_many_ops"),
            "/definition/ops",
            "The merge definition has too many operations.",
        ));
        return issues;
    }
    for (index, op) in ops.iter().enumerate() {
        let prefix = format!("/definition/ops/{index}");
        let Some(fields) = op.as_object() else {
            issues.push(Issue::new(
                issue_code("issue.merge.op_invalid"),
                &prefix,
                "Each merge operation must be an object.",
            ));
            continue;
        };
        let name = fields.get("op").and_then(Value::as_str);
        match name {
            Some(name @ ("merge" | "replace" | "delete" | "prepend" | "append")) => {
                if !fields.contains_key("path") {
                    issues.push(Issue::new(
                        issue_code("issue.merge.path_missing"),
                        format!("{prefix}/path"),
                        "The operation needs a path array.",
                    ));
                } else if parse_path(&fields["path"]).is_err() {
                    issues.push(Issue::new(
                        issue_code("issue.merge.path_invalid"),
                        format!("{prefix}/path"),
                        "Paths contain only string keys and non-negative integer indices.",
                    ));
                } else if name == "delete" && fields["path"].as_array().is_some_and(Vec::is_empty) {
                    issues.push(Issue::new(
                        issue_code("issue.merge.root_delete"),
                        format!("{prefix}/path"),
                        "The root object cannot be deleted.",
                    ));
                }
                if name != "delete" && !fields.contains_key("value") {
                    issues.push(Issue::new(
                        issue_code("issue.merge.value_missing"),
                        format!("{prefix}/value"),
                        "The operation needs a value.",
                    ));
                }
                if matches!(name, "prepend" | "append")
                    && !fields.get("value").is_some_and(Value::is_array)
                {
                    issues.push(Issue::new(
                        issue_code("issue.merge.array_required"),
                        format!("{prefix}/value"),
                        "Prepend and append need an array value.",
                    ));
                }
                if name == "replace"
                    && fields
                        .get("path")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty)
                    && !fields.get("value").is_some_and(Value::is_object)
                {
                    issues.push(Issue::new(
                        issue_code("issue.merge.root_object"),
                        format!("{prefix}/value"),
                        "The root replacement must be an object.",
                    ));
                }
            }
            Some(other) => issues.push(Issue::new(
                issue_code("issue.merge.op_unknown"),
                format!("{prefix}/op"),
                format!("Unsupported merge operation: {other}"),
            )),
            None => issues.push(Issue::new(
                issue_code("issue.merge.op_invalid"),
                format!("{prefix}/op"),
                "The operation name is required.",
            )),
        }
    }
    issues
}

fn missing(issue_path: &[Value], leaf: &str) -> Issue {
    let mut path = issue_path.to_vec();
    if !leaf.is_empty() {
        path.push(Value::String(leaf.to_owned()));
    }
    Issue::new(
        issue_code("merge.missing_path"),
        pointer(&path),
        "The merge path does not exist in this candidate.",
    )
}

fn type_conflict(path: &[Value]) -> Issue {
    Issue::new(
        issue_code("merge.type_conflict"),
        pointer(path),
        "The merge operation has a type conflict at this path.",
    )
}

fn index_out_of_range(path: &[Value]) -> Issue {
    Issue::new(
        issue_code("merge.index_out_of_range"),
        pointer(path),
        "The array index is out of range.",
    )
}

fn too_large(path: &[Value]) -> Issue {
    Issue::new(
        issue_code("merge.too_large"),
        pointer(path),
        "The candidate tree would exceed the size limit.",
    )
}

fn locate<'a>(root: &'a Value, segments: &[Segment], prefix: &[Value]) -> Result<&'a Value, Issue> {
    let mut current = root;
    let mut values = prefix.to_vec();
    for segment in segments {
        match (current, segment) {
            (Value::Object(map), Segment::Key(key)) => {
                values.push(Value::String(key.clone()));
                current = map
                    .get(key)
                    .ok_or_else(|| missing(&values[..values.len() - 1], key))?;
            }
            (Value::Array(array), Segment::Index(index)) => {
                values.push(Value::Number((*index).into()));
                current = array
                    .get(*index)
                    .ok_or_else(|| index_out_of_range(&values))?;
            }
            _ => {
                values.push(Value::Null);
                return Err(type_conflict(&values[..values.len() - 1]));
            }
        }
    }
    Ok(current)
}

fn locate_mut<'a>(
    root: &'a mut Value,
    segments: &[Segment],
    values: &[Value],
) -> Result<&'a mut Value, Issue> {
    let mut current = root;
    for (index, segment) in segments.iter().enumerate() {
        let prefix = &values[..index];
        match (current, segment) {
            (Value::Object(map), Segment::Key(key)) => {
                if !map.contains_key(key) {
                    return Err(missing(prefix, key));
                }
                current = map.get_mut(key).expect("checked key");
            }
            (Value::Array(array), Segment::Index(position)) => {
                let mut shown = prefix.to_vec();
                shown.push(Value::Number((*position).into()));
                if *position >= array.len() {
                    return Err(index_out_of_range(&shown));
                }
                current = &mut array[*position];
            }
            (Value::Array(_), Segment::Key(_)) => {
                return Err(type_conflict(prefix));
            }
            (Value::Object(_), Segment::Index(_)) => {
                return Err(type_conflict(prefix));
            }
            _ => return Err(type_conflict(prefix)),
        }
    }
    Ok(current)
}

fn merge_value(target: &mut Value, incoming: &Value, path: &[Value]) -> Result<(), Issue> {
    match incoming {
        Value::Object(new_map) => {
            let Some(map) = target.as_object_mut() else {
                return Err(type_conflict(path));
            };
            for (key, value) in new_map {
                let mut child = path.to_vec();
                child.push(Value::String(key.clone()));
                if let Some(existing) = map.get_mut(key) {
                    merge_existing(existing, value, &child)?;
                } else {
                    map.insert(key.clone(), value.clone());
                }
            }
        }
        Value::Array(array) => {
            if !target.is_array() {
                return Err(type_conflict(path));
            }
            *target = Value::Array(array.clone());
        }
        _ => {
            if target.is_object() || target.is_array() {
                return Err(type_conflict(path));
            }
            *target = incoming.clone();
        }
    }
    Ok(())
}

fn merge_existing(target: &mut Value, incoming: &Value, path: &[Value]) -> Result<(), Issue> {
    match (&*target, incoming) {
        (Value::Object(_), Value::Object(_)) => merge_value(target, incoming, path),
        (Value::Array(_), Value::Array(array)) => {
            *target = Value::Array(array.clone());
            Ok(())
        }
        (Value::Object(_), _) | (Value::Array(_), _) => Err(type_conflict(path)),
        (_, Value::Object(_)) | (_, Value::Array(_)) => Err(type_conflict(path)),
        _ => {
            *target = incoming.clone();
            Ok(())
        }
    }
}

fn apply_op(tree: &mut Value, op: &Op) -> Result<(), Issue> {
    let path = &op.path_values;
    match op.name.as_str() {
        "merge" => {
            let value = op.value.as_ref().expect("validated value");
            if op.path.is_empty() {
                return merge_value(tree, value, &[]);
            }
            let target = locate_mut(tree, &op.path, path)?;
            merge_value(target, value, path)
        }
        "replace" => {
            let value = op.value.as_ref().expect("validated value");
            if op.path.is_empty() {
                *tree = value.clone();
                return Ok(());
            }
            let target = locate_mut(tree, &op.path, path)?;
            *target = value.clone();
            Ok(())
        }
        "delete" => {
            let (last, prefix) = op.path.split_last().expect("non-empty path");
            let prefix_values = &path[..path.len() - 1];
            if prefix.is_empty() {
                match (tree, last) {
                    (Value::Object(map), Segment::Key(key)) => {
                        if map.remove(key).is_none() {
                            return Err(missing(&[], key));
                        }
                    }
                    (Value::Array(array), Segment::Index(index)) => {
                        let shown = [Value::Number((*index).into())];
                        if *index >= array.len() {
                            return Err(index_out_of_range(&shown));
                        }
                        array.remove(*index);
                    }
                    (Value::Array(_), Segment::Key(_)) | (Value::Object(_), Segment::Index(_)) => {
                        return Err(type_conflict(&[]));
                    }
                    _ => return Err(type_conflict(&[])),
                }
                return Ok(());
            }
            let parent = locate_mut(tree, prefix, path)?;
            match (parent, last) {
                (Value::Object(map), Segment::Key(key)) => {
                    if map.remove(key).is_none() {
                        return Err(missing(prefix_values, key));
                    }
                }
                (Value::Array(array), Segment::Index(index)) => {
                    let mut shown = prefix_values.to_vec();
                    shown.push(Value::Number((*index).into()));
                    if *index >= array.len() {
                        return Err(index_out_of_range(&shown));
                    }
                    array.remove(*index);
                }
                _ => return Err(type_conflict(prefix_values)),
            }
            Ok(())
        }
        "prepend" | "append" => {
            let incoming = op
                .value
                .as_ref()
                .and_then(Value::as_array)
                .expect("validated array");
            let target = if op.path.is_empty() {
                tree
            } else {
                locate_mut(tree, &op.path, path)?
            };
            let Some(array) = target.as_array_mut() else {
                return Err(type_conflict(path));
            };
            if array.len().saturating_add(incoming.len()) > MAX_TREE_BYTES {
                return Err(too_large(path));
            }
            if op.name == "prepend" {
                let mut combined = Vec::with_capacity(array.len() + incoming.len());
                combined.extend(incoming.iter().cloned());
                combined.append(array);
                *array = combined;
            } else {
                array.extend(incoming.iter().cloned());
            }
            Ok(())
        }
        _ => unreachable!("validated operation"),
    }
}

/// Applies a validated definition to a cloned tree. The first failing step
/// returns one stable diagnostic; the caller discards the partially built tree.
pub(crate) fn apply(tree: &Value, definition: &Value) -> Result<Value, Issue> {
    let direct_ops;
    let ops: &[Value] = if let Some(object) = definition.as_object()
        && !is_structured_ops(object)
    {
        direct_ops = compile_direct_yaml(object).map_err(|mut err| {
            err.pop().unwrap_or_else(|| {
                Issue::new(
                    issue_code("issue.merge.invalid"),
                    "/definition",
                    "Invalid YAML override.",
                )
            })
        })?;
        &direct_ops
    } else {
        definition
            .get("ops")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .ok_or_else(|| {
                Issue::new(
                    issue_code("issue.merge.invalid"),
                    "/definition/ops",
                    "The merge definition has no ops array.",
                )
            })?
    };
    let is_direct = definition
        .as_object()
        .is_some_and(|obj| !is_structured_ops(obj));
    let mut out = tree.clone();
    for (index, raw) in ops.iter().enumerate() {
        let op = parse_op(raw).map_err(|_| {
            Issue::new(
                issue_code("issue.merge.op_invalid"),
                format!("/definition/ops/{index}"),
                "A merge operation is malformed.",
            )
        })?;
        if is_direct
            && matches!(op.name.as_str(), "prepend" | "append")
            && let [Segment::Key(key)] = op.path.as_slice()
            && let Some(root) = out.as_object_mut()
            && !root.contains_key(key)
        {
            root.insert(key.clone(), Value::Array(Vec::new()));
        }
        let target: &[Value] = if op.path.is_empty() {
            &[]
        } else {
            op.path_values.as_slice()
        };
        apply_op(&mut out, &op).map_err(|mut issue| {
            if issue.path == "/" {
                issue.path = pointer(target);
            }
            issue
        })?;
        if op.name != "delete" {
            let check_target = if op.path.is_empty() {
                &out
            } else {
                locate(&out, &op.path, &op.path_values)?
            };
            if canonical_json(check_target).len() > MAX_TREE_BYTES {
                return Err(too_large(target));
            }
        } else if canonical_json(&out).len() > MAX_TREE_BYTES {
            return Err(too_large(&[]));
        }
    }
    Ok(out)
}
