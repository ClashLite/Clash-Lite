//! Generates typed interface strings from `locales/<tag>.json`.
//!
//! Every locale must have exactly the keys of the base locale, and each
//! string the same `{placeholder}` names. Strings without placeholders become
//! `&'static str` fields; strings with them become methods taking one
//! argument per placeholder, in order of first appearance in the base locale.

use serde_json::{Map, Value};
use std::{collections::BTreeMap, fmt::Write, path::Path};

const BASE: &str = "zh-CN";
const FALLBACK: &str = "en";
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

enum Node {
    Text(String),
    Group(BTreeMap<String, Node>),
}

pub fn generate(dir: &Path, out: &Path) {
    println!("cargo:rerun-if-changed=build/i18n.rs");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut locales = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("locales directory") {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let tag = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let value: Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let Value::Object(map) = value else {
            panic!("{}: the top level must be an object", path.display());
        };
        locales.insert(tag.clone(), group(&tag, "", map));
    }
    let base = locales.get(BASE).expect("base locale zh-CN.json");
    assert!(locales.contains_key(FALLBACK), "fallback locale en.json");
    let mut placeholders = BTreeMap::new();
    collect(base, "", &mut |key, text| {
        placeholders.insert(key.to_owned(), parse(BASE, key, text));
    });
    let mut problems = Vec::new();
    for (tag, root) in &locales {
        let mut seen = BTreeMap::new();
        collect(root, "", &mut |key, text| {
            seen.insert(key.to_owned(), parse(tag, key, text));
        });
        for (key, names) in &placeholders {
            match seen.remove(key) {
                None => problems.push(format!("{tag}: missing {key}")),
                Some(other) if sorted(&other) != sorted(names) => problems.push(format!(
                    "{tag}: {key} uses {{{}}} but {BASE} uses {{{}}}",
                    other.join("}, {"),
                    names.join("}, {")
                )),
                Some(_) => {}
            }
        }
        problems.extend(seen.into_keys().map(|key| format!("{tag}: unknown {key}")));
    }
    assert!(
        problems.is_empty(),
        "locale files disagree:\n{}",
        problems.join("\n")
    );

    let mut code = String::new();
    types(base, "Strings", "", &placeholders, &mut code);
    writeln!(code, "pub static LOCALES: &[(&str, &Strings)] = &[").unwrap();
    for tag in locales.keys() {
        writeln!(code, "    ({tag:?}, &{}),", constant(tag)).unwrap();
    }
    writeln!(
        code,
        "];\n#[cfg(test)]\npub const BASE: &str = {BASE:?};\npub const FALLBACK: &str = {FALLBACK:?};"
    )
    .unwrap();
    for (tag, root) in &locales {
        write!(code, "static {}: Strings = ", constant(tag)).unwrap();
        values(root, "Strings", &mut code);
        code.push_str(";\n");
    }
    generate_features(&dir.join("features"), &mut code);
    std::fs::write(out, code).unwrap();
}

fn flatten_feature_json(prefix: &str, value: &Value, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_feature_json(&next, v, out);
            }
        }
        Value::String(s) => {
            out.insert(prefix.to_owned(), s.clone());
        }
        other => {
            out.insert(prefix.to_owned(), other.to_string());
        }
    }
}

fn generate_features(dir: &Path, code: &mut String) {
    println!("cargo:rerun-if-changed={}", dir.display());
    writeln!(
        code,
        "\n#[derive(Clone, Copy)]\npub(crate) struct FeatureTable {{\n    pub(crate) blob: &'static str,\n    pub(crate) offsets: &'static [u32],\n}}\npub(crate) mod feature_locales {{\n    use super::FeatureTable;"
    )
    .unwrap();
    let mut modules = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                modules.push(path);
            }
        }
    }
    modules.sort();
    for mod_dir in modules {
        let name = mod_dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_uppercase();
        let en_path = mod_dir.join("en.json");
        let zh_path = mod_dir.join("zh-CN.json");
        println!("cargo:rerun-if-changed={}", en_path.display());
        println!("cargo:rerun-if-changed={}", zh_path.display());
        let en_val: Value =
            serde_json::from_str(&std::fs::read_to_string(&en_path).unwrap()).unwrap();
        let zh_val: Value =
            serde_json::from_str(&std::fs::read_to_string(&zh_path).unwrap()).unwrap();
        let mut en_flat = BTreeMap::new();
        let mut zh_flat = BTreeMap::new();
        flatten_feature_json("", &en_val, &mut en_flat);
        flatten_feature_json("", &zh_val, &mut zh_flat);
        assert_eq!(
            en_flat.len(),
            zh_flat.len(),
            "feature locale {name}: key count mismatch"
        );
        let mut blob = String::new();
        let mut offsets = Vec::with_capacity(en_flat.len());
        for (k, en_s) in &en_flat {
            let zh_s = zh_flat
                .get(k)
                .unwrap_or_else(|| panic!("feature locale {name}: missing zh-CN key {k}"));
            assert!(
                !k.contains('\x1f') && !en_s.contains('\x1f') && !zh_s.contains('\x1f'),
                "feature locale {name}: unit separator byte in {k}"
            );
            offsets.push(u32::try_from(blob.len()).expect("feature locale blob fits u32"));
            blob.push_str(k);
            blob.push('\x1f');
            blob.push_str(en_s);
            blob.push('\x1f');
            blob.push_str(zh_s);
            blob.push('\x1f');
        }
        if matches!(name.as_str(), "COMPAT" | "ONBOARDING" | "PROFILES") {
            writeln!(
                code,
                "    #[cfg(any(test, feature = \"experimental-workbenches\"))]"
            )
            .unwrap();
        }
        writeln!(
            code,
            "    pub(crate) const {name}: FeatureTable = FeatureTable {{\n        blob: {blob:?},\n        offsets: &{offsets:?},\n    }};"
        )
        .unwrap();
    }
    writeln!(code, "}}").unwrap();
}

fn group(tag: &str, prefix: &str, map: Map<String, Value>) -> Node {
    let mut nodes = BTreeMap::new();
    for (name, value) in map {
        let key = join(prefix, &name);
        assert!(
            name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                && !KEYWORDS.contains(&name.as_str()),
            "{tag}: {key} must be a snake_case name that is not a Rust keyword"
        );
        let node = match value {
            Value::String(s) => Node::Text(s),
            Value::Object(m) => group(tag, &key, m),
            _ => panic!("{tag}: {key} must be a string or an object"),
        };
        nodes.insert(name, node);
    }
    Node::Group(nodes)
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}.{name}")
    }
}

fn collect(node: &Node, prefix: &str, each: &mut dyn FnMut(&str, &str)) {
    match node {
        Node::Text(text) => each(prefix, text),
        Node::Group(nodes) => {
            for (name, child) in nodes {
                collect(child, &join(prefix, name), each);
            }
        }
    }
}

/// Placeholder names in order of first use. `{{` and `}}` are literal braces.
fn parse(tag: &str, key: &str, text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            '{' => {
                let name: String = chars.by_ref().take_while(|&c| c != '}').collect();
                assert!(
                    !name.is_empty()
                        && name.starts_with(|c: char| c.is_ascii_lowercase())
                        && name
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                        && !KEYWORDS.contains(&name.as_str()),
                    "{tag}: {key} has an invalid placeholder {{{name}}}"
                );
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            '}' => panic!("{tag}: {key} has an unmatched }}"),
            _ => {}
        }
    }
    names
}

fn sorted(names: &[String]) -> Vec<&String> {
    let mut v: Vec<_> = names.iter().collect();
    v.sort();
    v
}

fn constant(tag: &str) -> String {
    tag.to_ascii_uppercase().replace('-', "_")
}

fn type_name(prefix: &str) -> String {
    format!("S_{}", prefix.replace('.', "_"))
}

fn types(
    node: &Node,
    name: &str,
    prefix: &str,
    placeholders: &BTreeMap<String, Vec<String>>,
    code: &mut String,
) {
    let Node::Group(nodes) = node else { return };
    // Some strings belong to one platform only.
    writeln!(
        code,
        "#[allow(non_camel_case_types, dead_code)]\npub struct {name} {{"
    )
    .unwrap();
    let mut methods = String::new();
    for (field, child) in nodes {
        let key = join(prefix, field);
        match child {
            Node::Group(_) => writeln!(code, "    pub {field}: {},", type_name(&key)).unwrap(),
            Node::Text(_) => {
                let args = &placeholders[&key];
                if args.is_empty() {
                    writeln!(code, "    pub {field}: &'static str,").unwrap();
                } else {
                    writeln!(code, "    {field}: &'static str,").unwrap();
                    let params: Vec<_> = args
                        .iter()
                        .map(|a| format!("{a}: impl std::fmt::Display"))
                        .collect();
                    let pairs: Vec<_> = args.iter().map(|a| format!("({a:?}, &{a})")).collect();
                    writeln!(
                        methods,
                        "    pub fn {field}(&self, {}) -> String {{\n        render(self.{field}, &[{}])\n    }}",
                        params.join(", "),
                        pairs.join(", ")
                    )
                    .unwrap();
                }
            }
        }
    }
    code.push_str("}\n");
    if !methods.is_empty() {
        writeln!(code, "impl {name} {{\n{methods}}}").unwrap();
    }
    for (field, child) in nodes {
        if let Node::Group(_) = child {
            let key = join(prefix, field);
            types(child, &type_name(&key), &key, placeholders, code);
        }
    }
}

fn values(node: &Node, name: &str, code: &mut String) {
    let Node::Group(nodes) = node else { return };
    write!(code, "{name} {{").unwrap();
    for (field, child) in nodes {
        match child {
            Node::Text(text) => write!(code, "{field}: {text:?},").unwrap(),
            Node::Group(_) => {
                write!(code, "{field}: ").unwrap();
                let key = type_name_from(name, field);
                values(child, &key, code);
                code.push(',');
            }
        }
    }
    code.push('}');
}

fn type_name_from(parent: &str, field: &str) -> String {
    if parent == "Strings" {
        format!("S_{field}")
    } else {
        format!("{parent}_{field}")
    }
}
