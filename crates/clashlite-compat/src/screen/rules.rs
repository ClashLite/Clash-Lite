//! 代理、代理提供者、代理分组与规则的兼容校验。
//!
//! 本模块只做结构与引用校验：名称与端口、允许的键、
//! 分组与规则的目标引用、规则表达式的语法与子规则。
//! 诊断码、路径和警告/错误级别与拆分前保持一致。

use super::{
    BUILTIN_TARGETS, Options, PROXY_TYPES, RULE_TYPES, Screen, err, need_confirm, trace, type_name,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.chars().any(|c| c.is_control() || c.is_whitespace())
        && !s.contains(['/', '\\', ':', '*', '?', '"', '\'', '<', '>', '|'])
}

pub(super) fn port_value(v: &Value) -> Option<u16> {
    v.as_u64()
        .filter(|p| (1..=65535).contains(p))
        .map(|p| p as u16)
}

pub(super) fn validate_proxies(screen: &mut Screen) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let Some(v) = screen.tree.get("proxies").cloned() else {
        return names;
    };
    let Some(arr) = v.as_array() else {
        err(
            screen,
            "compat_type",
            "proxies",
            "proxies must be an array of proxy mappings",
        );
        return names;
    };
    for (i, item) in arr.iter().enumerate() {
        let path = format!("proxies[{i}]");
        let Some(p) = item.as_object() else {
            err(
                screen,
                "compat_type",
                &path,
                format!("proxy entry must be a mapping, got {}", type_name(item)),
            );
            continue;
        };
        let name = p.get("name").and_then(Value::as_str).unwrap_or("");
        let npath = format!("{path}.name");
        if !valid_name(name) {
            err(
                screen,
                "compat_proxy_name",
                &npath,
                "proxy name must be a short non-empty string without path or control characters",
            );
        } else if BUILTIN_TARGETS.contains(&name)
            || ["GLOBAL", "PASS", "DIRECT", "REJECT"].contains(&name)
        {
            err(
                screen,
                "compat_name_conflict",
                &npath,
                "proxy name collides with a built-in target",
            );
        } else if !names.insert(name.to_string()) {
            err(
                screen,
                "compat_name_conflict",
                &npath,
                "duplicate proxy name",
            );
        }
        match p.get("type").and_then(Value::as_str) {
            Some(t) if PROXY_TYPES.contains(&t) => {}
            Some(_) => err(
                screen,
                "compat_proxy_type",
                &format!("{path}.type"),
                "unsupported proxy type",
            ),
            None => err(
                screen,
                "compat_missing_field",
                &format!("{path}.type"),
                "proxy entry requires a string type",
            ),
        }
        if let Some(server) = p.get("server") {
            match server.as_str() {
                Some(s)
                    if !s.is_empty()
                        && s.len() <= 512
                        && !s.chars().any(|c| c.is_control() || c.is_whitespace()) => {}
                _ => err(
                    screen,
                    "compat_type",
                    &format!("{path}.server"),
                    "proxy server must be a non-empty host string without whitespace",
                ),
            }
        }
        if let Some(port) = p.get("port")
            && port_value(port).is_none()
        {
            err(
                screen,
                "compat_port_range",
                &format!("{path}.port"),
                "proxy port must be an integer in 1..=65535",
            );
        }
        for k in ["udp", "tfo", "skip-cert-verify", "tls"] {
            if p.get(k).is_some_and(|v| !v.is_boolean()) {
                err(
                    screen,
                    "compat_type",
                    &format!("{path}.{k}"),
                    "expected boolean",
                );
            }
        }
        for k in [
            "sni",
            "password",
            "uuid",
            "cipher",
            "username",
            "dialer-proxy",
            "servername",
            "obfs",
            "obfs-password",
        ] {
            if p.get(k).is_some_and(|v| !v.is_string()) {
                err(
                    screen,
                    "compat_type",
                    &format!("{path}.{k}"),
                    "expected string",
                );
            }
        }
    }
    if !screen.tree.get("proxies").is_some_and(Value::is_array) {
        err(
            screen,
            "compat_type",
            "proxies",
            "proxies must be an array of proxy mappings",
        );
    }
    screen.traces.push(trace(
        "proxies",
        "keep",
        "preserve",
        "kept",
        "proxy_entries_validated",
        "pending_kernel_probe",
    ));
    names
}

fn provider_allowed_keys(category: &str) -> &'static [&'static str] {
    if category == "rule-providers" {
        &[
            "type",
            "behavior",
            "format",
            "url",
            "path",
            "interval",
            "proxy",
            "size-limit",
            "payload",
            "header",
            "filter",
            "exclude-filter",
            "filter-rules",
            "exclude-filter-rules",
        ]
    } else {
        &[
            "type",
            "url",
            "path",
            "interval",
            "proxy",
            "health-check",
            "override",
            "filter",
            "exclude-filter",
            "exclude-type",
            "payload",
            "header",
            "size-limit",
        ]
    }
}

pub(super) fn validate_providers(
    screen: &mut Screen,
    category: &str,
    proxy_names: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let Some(v) = screen.tree.get(category).cloned() else {
        return names;
    };
    let Some(obj) = v.as_object() else {
        err(
            screen,
            "compat_type",
            category,
            "provider collection must be a mapping",
        );
        return names;
    };
    if obj.is_empty() {
        screen.traces.push(trace(
            category,
            "keep",
            "convert",
            "kept",
            "provider_collection_empty",
            "pending_kernel_probe",
        ));
        return names;
    }
    let allowed = provider_allowed_keys(category);
    let mut converted: Vec<(String, Value, Vec<String>)> = Vec::new();
    for (index, (name, entry)) in obj.iter().enumerate() {
        let base = format!("{category}.{name}");
        if !valid_name(name) || name.contains("..") || name.chars().all(|c| c == '.') {
            err(
                screen,
                "compat_provider_name",
                &base,
                "provider name must be a short non-empty string without path separators or dot segments",
            );
            continue;
        }
        if BUILTIN_TARGETS.contains(&name.as_str()) {
            err(
                screen,
                "compat_name_conflict",
                &base,
                "provider name collides with a built-in target",
            );
        }
        if !names.insert(name.clone()) {
            err(
                screen,
                "compat_name_conflict",
                &base,
                "duplicate provider name",
            );
        }
        let Some(m) = entry.as_object() else {
            err(
                screen,
                "compat_type",
                &base,
                format!("provider entry must be a mapping, got {}", type_name(entry)),
            );
            continue;
        };
        let mut out = m.clone();
        let mut notes: Vec<String> = Vec::new();
        for k in m.keys() {
            if !allowed.contains(&k.as_str()) {
                err(
                    screen,
                    "compat_unknown_subkey",
                    &format!("{base}.{k}"),
                    format!("unknown {category} option {k:?} is blocked"),
                );
            }
        }
        let kind = m.get("type").and_then(Value::as_str);
        let behavior_ok = category != "rule-providers"
            || match m.get("behavior") {
                None => true,
                Some(Value::String(b)) => {
                    ["classical", "domain", "ipcidr", "mrs"].contains(&b.as_str())
                }
                Some(_) => false,
            };
        if !behavior_ok {
            err(
                screen,
                "compat_value",
                &format!("{base}.behavior"),
                "rule provider behavior must be classical, domain, ipcidr or mrs",
            );
        }
        if let Some(fmt) = m.get("format")
            && !fmt
                .as_str()
                .is_some_and(|s| ["yaml", "text", "mrs"].contains(&s))
        {
            err(
                screen,
                "compat_value",
                &format!("{base}.format"),
                "provider format must be yaml, text or mrs",
            );
        }
        if let Some(iv) = m.get("interval")
            && iv.as_u64().is_none_or(|n| n == 0)
        {
            err(
                screen,
                "compat_type",
                &format!("{base}.interval"),
                "interval must be a positive integer",
            );
        }
        if let Some(p) = m.get("proxy") {
            match p.as_str() {
                Some(s)
                    if proxy_names.contains(s)
                        || BUILTIN_TARGETS.contains(&s)
                        || s == "DIRECT"
                        || s == "REJECT" => {}
                Some(_) => err(
                    screen,
                    "compat_unknown_ref",
                    &format!("{base}.proxy"),
                    "provider proxy must reference a declared proxy or DIRECT/REJECT",
                ),
                None => err(
                    screen,
                    "compat_type",
                    &format!("{base}.proxy"),
                    "provider proxy must be a string",
                ),
            }
        }
        if let Some(h) = m.get("header") {
            if !h.is_object() {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.header"),
                    "provider header must be a mapping of strings",
                );
            } else if let Some(hm) = h.as_object() {
                for (hk, hv) in hm {
                    if !hv.is_string() {
                        err(
                            screen,
                            "compat_type",
                            &format!("{base}.header.{hk}"),
                            "header values must be strings",
                        );
                    }
                }
            }
        }
        match kind {
            Some("http") => {
                let url_ok = m
                    .get("url")
                    .and_then(Value::as_str)
                    .and_then(|s| url::Url::parse(s).ok())
                    .is_some_and(|u| {
                        matches!(u.scheme(), "http" | "https")
                            && u.has_host()
                            && u.username().is_empty()
                            && u.password().is_none()
                    });
                if !url_ok {
                    err(
                        screen,
                        "compat_provider_url",
                        &format!("{base}.url"),
                        "http provider requires an http(s) URL with a host and without embedded credentials",
                    );
                }
                let _ = out.remove("path");
                out.insert(
                    "path".into(),
                    Value::String(format!("./providers/{category}-{index}.yaml")),
                );
                if m.contains_key("path") {
                    notes.push(format!("{base}.path"));
                    screen.traces.push(trace(
                        &format!("{base}.path"),
                        "convert",
                        "convert",
                        "rewritten",
                        "controlled_provider_path",
                        "pending_kernel_probe",
                    ));
                }
                let _ = out.remove("payload");
            }
            Some("inline") => {
                let _ = out.remove("url");
                let _ = out.remove("path");
                let _ = out.remove("header");
                if m.contains_key("url") || m.contains_key("path") || m.contains_key("header") {
                    notes.push(format!("{base}.url"));
                    screen.traces.push(trace(
                        &base,
                        "convert",
                        "convert",
                        "converted",
                        "inline_provider_stripped_remote_fields",
                        "pending_kernel_probe",
                    ));
                }
                let payload_ok = match m.get("payload") {
                    Some(Value::Array(items)) => items.iter().all(|it| {
                        if category == "proxy-providers" {
                            it.as_object().is_some_and(|o| {
                                o.get("name")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| !s.is_empty())
                                    && o.get("type")
                                        .and_then(Value::as_str)
                                        .is_some_and(|t| PROXY_TYPES.contains(&t))
                            })
                        } else {
                            it.is_string()
                        }
                    }),
                    _ => false,
                };
                if !payload_ok {
                    err(
                        screen,
                        "compat_provider_payload",
                        &format!("{base}.payload"),
                        "inline provider requires a payload array of the matching shape (rules as strings, proxies as named mappings)",
                    );
                }
            }
            Some("file") => {
                err(
                    screen,
                    "compat_provider_file_blocked",
                    &base,
                    "file providers read local paths and are blocked; migrate the content into an inline provider",
                );
            }
            Some(other) => {
                err(
                    screen,
                    "compat_provider_type",
                    &format!("{base}.type"),
                    format!("provider type {other:?} is not supported; use http or inline"),
                );
            }
            None => {
                err(
                    screen,
                    "compat_missing_field",
                    &format!("{base}.type"),
                    "provider entry requires a string type",
                );
            }
        }
        let _ = notes;
        converted.push((name.clone(), Value::Object(out), notes));
    }
    if screen.tree.get(category).is_some_and(Value::is_object)
        && let Some(map) = screen.tree.get_mut(category).and_then(Value::as_object_mut)
    {
        for (name, value, _) in converted {
            map.insert(name, value);
        }
    }
    screen.traces.push(trace(
        category,
        "keep",
        "convert",
        "converted",
        "provider_paths_and_inline_fields_sanitized",
        "pending_kernel_probe",
    ));
    names
}

fn group_allowed_keys() -> &'static [&'static str] {
    &[
        "name",
        "type",
        "proxies",
        "use",
        "url",
        "interval",
        "timeout",
        "tolerance",
        "lazy",
        "strategy",
        "disable-udp",
        "expected-status",
        "hidden",
        "icon",
        "filter",
        "exclude-filter",
        "exclude-type",
        "include-all",
        "include-all-proxies",
        "include-all-providers",
        "max-failed-times",
        "benchmark-url",
        "benchmark-timeout",
        "fallback",
        "retry",
        "test-url",
        "test-interval",
        "health-check",
        "interface-name",
        "routing-mark",
    ]
}

pub(super) fn validate_groups(
    screen: &mut Screen,
    proxies: &BTreeSet<String>,
    proxy_providers: &BTreeSet<String>,
    platform: &str,
    opts: &Options,
) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let Some(v) = screen.tree.get("proxy-groups").cloned() else {
        return names;
    };
    let Some(arr) = v.as_array() else {
        err(
            screen,
            "compat_type",
            "proxy-groups",
            "proxy-groups must be an array of group mappings",
        );
        return names;
    };
    let mut members: Vec<(usize, Vec<(String, String)>)> = Vec::new();
    let mut adjacency: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (i, item) in arr.iter().enumerate() {
        let base = format!("proxy-groups[{i}]");
        let Some(m) = item.as_object() else {
            err(
                screen,
                "compat_type",
                &base,
                format!("group entry must be a mapping, got {}", type_name(item)),
            );
            continue;
        };
        let name = m.get("name").and_then(Value::as_str).unwrap_or("");
        if !valid_name(name) {
            err(
                screen,
                "compat_group_name",
                &format!("{base}.name"),
                "group name must be a short non-empty string without path or control characters",
            );
        } else if BUILTIN_TARGETS.contains(&name) || proxies.contains(name) {
            err(
                screen,
                "compat_name_conflict",
                &format!("{base}.name"),
                "group name collides with a proxy or built-in target",
            );
        } else if !names.insert(name.to_string()) {
            err(
                screen,
                "compat_name_conflict",
                &format!("{base}.name"),
                "duplicate proxy group name",
            );
        }
        let allowed = group_allowed_keys();
        for k in m.keys() {
            if !allowed.contains(&k.as_str()) {
                err(
                    screen,
                    "compat_unknown_subkey",
                    &format!("{base}.{k}"),
                    format!("unknown proxy-group option {k:?} can affect routing; blocked"),
                );
            }
        }
        let type_ok = matches!(
            m.get("type").and_then(Value::as_str),
            Some("select" | "url-test" | "fallback" | "load-balance" | "relay" | "smart")
        );
        if !type_ok {
            err(
                screen,
                "compat_group_type",
                &format!("{base}.type"),
                "proxy group type must be select, url-test, fallback, load-balance, relay or smart",
            );
        }
        for k in [
            "lazy",
            "disable-udp",
            "hidden",
            "include-all",
            "include-all-proxies",
            "include-all-providers",
        ] {
            if let Some(x) = m.get(k)
                && !x.is_boolean()
            {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.{k}"),
                    "expected boolean",
                );
            }
        }
        for k in [
            "url",
            "icon",
            "strategy",
            "expected-status",
            "filter",
            "exclude-filter",
            "exclude-type",
            "benchmark-url",
            "test-url",
            "interface-name",
        ] {
            if let Some(x) = m.get(k)
                && !x.is_string()
            {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.{k}"),
                    "expected string",
                );
            }
        }
        for k in [
            "timeout",
            "max-failed-times",
            "benchmark-timeout",
            "retry",
            "routing-mark",
        ] {
            if let Some(x) = m.get(k)
                && !x.is_u64()
            {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.{k}"),
                    "expected non-negative integer",
                );
            }
        }
        for k in ["interval", "test-interval"] {
            if let Some(x) = m.get(k)
                && x.as_u64().is_none_or(|n| n == 0)
            {
                err(
                    screen,
                    "compat_value",
                    &format!("{base}.{k}"),
                    "expected positive integer seconds",
                );
            }
        }
        if let Some(x) = m.get("interface-name").and_then(Value::as_str)
            && x != "auto"
            && !x.is_empty()
            && !opts.is_acknowledged(&format!("{base}.interface-name"))
        {
            need_confirm(
                screen,
                &format!("{base}.interface-name"),
                "interface_binding_requires_confirmation",
                "group interface-name binds egress and requires explicit confirmation",
            );
        }
        if m.contains_key("routing-mark") && !matches!(platform, "linux" | "macos") {
            if opts.is_acknowledged(&format!("{base}.routing-mark"))
                || opts.is_acknowledged("routing-mark")
            {
                if let Some(Value::Array(items)) = screen.tree.get_mut("proxy-groups")
                    && let Some(g) = items.get_mut(i).and_then(Value::as_object_mut)
                {
                    g.remove("routing-mark");
                }
                screen.applied_fields.push(format!("{base}.routing-mark"));
                screen.traces.push(trace(
                    &format!("{base}.routing-mark"),
                    "needs_confirmation",
                    "convert",
                    "dropped",
                    "unsupported_platform_mark_acknowledged_drop",
                    "pending_kernel_probe",
                ));
            } else {
                need_confirm(
                    screen,
                    &format!("{base}.routing-mark"),
                    "routing_mark_unsupported_platform",
                    "group routing-mark is unsupported on this platform; confirm to drop it",
                );
            }
        }
        let mut refs: Vec<(String, String)> = Vec::new();
        if let Some(p) = m.get("proxies") {
            match p.as_array() {
                None => err(
                    screen,
                    "compat_type",
                    &format!("{base}.proxies"),
                    "group proxies must be an array of target names",
                ),
                Some(list) => {
                    for (j, r) in list.iter().enumerate() {
                        let rp = format!("{base}.proxies[{j}]");
                        match r.as_str() {
                            Some(s) if !s.is_empty() => refs.push((s.to_string(), rp)),
                            _ => err(
                                screen,
                                "compat_type",
                                &rp,
                                "group member must be a non-empty target name string",
                            ),
                        }
                    }
                }
            }
        }
        if let Some(u) = m.get("use") {
            match u.as_array() {
                None => err(
                    screen,
                    "compat_type",
                    &format!("{base}.use"),
                    "group use must be an array of provider names",
                ),
                Some(list) => {
                    for (j, r) in list.iter().enumerate() {
                        let rp = format!("{base}.use[{j}]");
                        match r.as_str() {
                            Some(s) if proxy_providers.contains(s) => {}
                            Some(_) => err(
                                screen,
                                "compat_unknown_ref",
                                &rp,
                                "group use references an undeclared proxy provider",
                            ),
                            None => err(
                                screen,
                                "compat_type",
                                &rp,
                                "group use entry must be a provider name string",
                            ),
                        }
                    }
                }
            }
        }
        let include_any = [
            "include-all",
            "include-all-proxies",
            "include-all-providers",
        ]
        .iter()
        .any(|k| m.get(*k) == Some(&Value::Bool(true)));
        let has_use = m
            .get("use")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        let has_proxies = m
            .get("proxies")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        if !has_use && !has_proxies && !include_any {
            err(
                screen,
                "compat_group_empty",
                &base,
                "proxy group must list members, use a provider or include proxies",
            );
        }
        if !name.is_empty() && valid_name(name) {
            adjacency.insert(
                name.to_string(),
                refs.iter()
                    .filter(|(r, _)| !BUILTIN_TARGETS.contains(&r.as_str()) && !proxies.contains(r))
                    .map(|(r, p)| (r.clone(), p.clone()))
                    .collect(),
            );
        }
        members.push((i, refs));
        screen.traces.push(trace(
            &base,
            "keep",
            "preserve",
            "validated",
            "group_structure_validated",
            "pending_kernel_probe",
        ));
    }
    for (i, refs) in members {
        let group_name = screen
            .tree
            .get("proxy-groups")
            .and_then(Value::as_array)
            .and_then(|a| a.get(i))
            .and_then(|g| g.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        for (r, path) in refs {
            if proxies.contains(&r) || names.contains(&r) || BUILTIN_TARGETS.contains(&r.as_str()) {
                continue;
            }
            if proxy_providers.contains(&r) {
                err(
                    screen,
                    "compat_unknown_ref",
                    &path,
                    "proxy provider members must be included through the group 'use' list, not 'proxies'",
                );
            } else {
                err(
                    screen,
                    "compat_unknown_ref",
                    &path,
                    format!("group member {r:?} is not a declared proxy, group or built-in target"),
                );
            }
        }
        let _ = group_name;
    }
    let mut indegree: BTreeMap<String, usize> =
        adjacency.keys().map(|k| (k.clone(), 0usize)).collect();
    for edges in adjacency.values() {
        for (to, _) in edges {
            if let Some(n) = indegree.get_mut(to) {
                *n += 1;
            }
        }
    }
    let mut queue: Vec<String> = indegree
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(k, _)| k.clone())
        .collect();
    let mut head = 0usize;
    while head < queue.len() {
        let node = queue[head].clone();
        head += 1;
        if let Some(edges) = adjacency.get(&node) {
            for (to, _) in edges {
                if let Some(n) = indegree.get_mut(to)
                    && *n > 0
                {
                    *n -= 1;
                    if *n == 0 {
                        queue.push(to.clone());
                    }
                }
            }
        }
    }
    let cyc: BTreeSet<String> = indegree
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(k, _)| k.clone())
        .collect();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for node in &cyc {
        if let Some((_, path)) = adjacency
            .get(node)
            .and_then(|edges| edges.iter().find(|(to, _)| cyc.contains(to)))
            && reported.insert(path.clone())
        {
            err(
                screen,
                "compat_group_cycle",
                path,
                format!("proxy group cycle detected through {node:?}"),
            );
        }
    }
    screen.traces.push(trace(
        "proxy-groups",
        "keep",
        "preserve",
        "validated",
        "group_references_and_cycles_checked",
        "pending_kernel_probe",
    ));
    names
}

fn split_rule_top(s: &str) -> Result<Vec<String>, String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth: i32 = 0;
    for ch in s.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err("unbalanced closing parenthesis in rule".into());
                }
                cur.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            c if c.is_control() => return Err("control character in rule".into()),
            c => cur.push(c),
        }
    }
    if depth != 0 {
        return Err("unbalanced parentheses in rule".into());
    }
    parts.push(cur.trim().to_string());
    Ok(parts)
}

fn rule_target_ok(target: &str, targets: &BTreeSet<String>) -> bool {
    !target.is_empty() && (targets.contains(target) || BUILTIN_TARGETS.contains(&target))
}

fn validate_rule_expr(
    raw: &str,
    allow_match: bool,
    allow_subrules: bool,
    targets: &BTreeSet<String>,
    rule_providers: &BTreeSet<String>,
    sub_rules: &BTreeSet<String>,
) -> Result<bool, (&'static str, String)> {
    if raw.trim().is_empty() {
        return Err(("compat_rule_syntax", "rule must not be empty".into()));
    }
    if raw.len() > 65536 {
        return Err((
            "compat_rule_syntax",
            "rule exceeds maximum supported length".into(),
        ));
    }
    let parts = split_rule_top(raw).map_err(|e| ("compat_rule_syntax", e))?;
    if parts.len() < 2 || parts[0].is_empty() {
        return Err((
            "compat_rule_syntax",
            "rule requires TYPE,PAYLOAD,POLICY".into(),
        ));
    }
    let kind = parts[0].to_ascii_uppercase();
    if !RULE_TYPES.contains(&kind.as_str()) {
        return Err((
            "compat_rule_type",
            format!("unsupported rule type {:?}", parts[0]),
        ));
    }
    let is_match = kind == "MATCH" || kind == "FINAL";
    if is_match {
        if !allow_match {
            return Err((
                "compat_rule_match_not_allowed",
                "MATCH/FINAL is only allowed as the last top-level rule".into(),
            ));
        }
        if parts.len() != 2 {
            return Err((
                "compat_rule_syntax",
                "MATCH/FINAL takes exactly one policy".into(),
            ));
        }
        if !rule_target_ok(&parts[1], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[1]
                ),
            ));
        }
        return Ok(true);
    }
    if matches!(kind.as_str(), "AND" | "OR" | "NOT") {
        if parts.len() != 3 {
            return Err((
                "compat_rule_syntax",
                "logical rule requires TYPE,((SUB-RULES)),POLICY".into(),
            ));
        }
        let payload = &parts[1];
        if !payload.starts_with('(') || !payload.ends_with(')') || payload.len() < 3 {
            return Err((
                "compat_rule_syntax",
                "logical rule payload must be a parenthesized rule expression list".into(),
            ));
        }
        if !rule_target_ok(&parts[2], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[2]
                ),
            ));
        }
        return Ok(false);
    }
    if kind == "RULE-SET" {
        if parts.len() < 3 {
            return Err((
                "compat_rule_syntax",
                "RULE-SET requires RULE-SET,PROVIDER,POLICY".into(),
            ));
        }
        if parts[1].is_empty() || !rule_providers.contains(&parts[1]) {
            return Err((
                "compat_unknown_ref",
                "RULE-SET references an undeclared rule provider".into(),
            ));
        }
        if !rule_target_ok(&parts[2], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[2]
                ),
            ));
        }
        return Ok(false);
    }
    if kind == "SUB-RULES" {
        if !allow_subrules {
            return Err((
                "compat_subrule_nesting",
                "SUB-RULES cannot be referenced from inside sub-rules".into(),
            ));
        }
        if parts.len() < 3 {
            return Err((
                "compat_rule_syntax",
                "SUB-RULES requires SUB-RULES,NAME,POLICY".into(),
            ));
        }
        if parts[1].is_empty() || !sub_rules.contains(&parts[1]) {
            return Err((
                "compat_unknown_ref",
                "SUB-RULES references an undeclared sub-rule set".into(),
            ));
        }
        if !rule_target_ok(&parts[2], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[2]
                ),
            ));
        }
        return Ok(false);
    }
    if parts.len() < 3 {
        return Err((
            "compat_rule_syntax",
            "rule requires TYPE,PAYLOAD,POLICY".into(),
        ));
    }
    if parts[1].is_empty() {
        return Err((
            "compat_rule_syntax",
            "rule payload must not be empty".into(),
        ));
    }
    if parts[2].is_empty() {
        return Err((
            "compat_rule_syntax",
            "rule is missing its policy field".into(),
        ));
    }
    if !rule_target_ok(&parts[2], targets) {
        return Err((
            "compat_unknown_ref",
            format!(
                "rule target {:?} is not a declared proxy, group or built-in",
                parts[2]
            ),
        ));
    }
    for opt in &parts[3..] {
        let o = opt.to_ascii_lowercase();
        if !matches!(o.as_str(), "no-resolve" | "src" | "dst") {
            return Err((
                "compat_rule_option",
                "unsupported rule option; only no-resolve, src and dst are recognized".into(),
            ));
        }
    }
    Ok(false)
}

pub(super) fn validate_sub_rules(
    screen: &mut Screen,
    targets: &BTreeSet<String>,
    rule_providers: &BTreeSet<String>,
    names: &BTreeSet<String>,
) {
    let Some(v) = screen.tree.get("sub-rules").cloned() else {
        return;
    };
    let Some(obj) = v.as_object() else {
        err(
            screen,
            "compat_type",
            "sub-rules",
            "sub-rules must be a mapping of name to rule string arrays",
        );
        return;
    };
    for (name, list) in obj {
        let base = format!("sub-rules.{name}");
        let Some(arr) = list.as_array() else {
            err(
                screen,
                "compat_type",
                &base,
                "sub-rule set must be an array of rule strings",
            );
            continue;
        };
        if arr.is_empty() {
            err(
                screen,
                "compat_subrule_empty",
                &base,
                "sub-rule set must contain at least one rule",
            );
        }
        for (j, item) in arr.iter().enumerate() {
            let path = format!("{base}[{j}]");
            let Some(raw) = item.as_str() else {
                err(
                    screen,
                    "compat_type",
                    &path,
                    "sub-rule entry must be a string",
                );
                continue;
            };
            if let Err((code, msg)) =
                validate_rule_expr(raw, false, false, targets, rule_providers, names)
            {
                err(screen, code, &path, msg);
            }
        }
    }
    screen.traces.push(trace(
        "sub-rules",
        "keep",
        "preserve",
        "validated",
        "sub_rules_validated",
        "pending_kernel_probe",
    ));
}

pub(super) fn validate_rules(
    screen: &mut Screen,
    targets: &BTreeSet<String>,
    rule_providers: &BTreeSet<String>,
    sub_rules: &BTreeSet<String>,
) {
    let Some(v) = screen.tree.get("rules").cloned() else {
        return;
    };
    let Some(arr) = v.as_array() else {
        err(
            screen,
            "compat_type",
            "rules",
            "rules must be an array of rule strings",
        );
        return;
    };
    if arr.is_empty() {
        err(
            screen,
            "compat_rules_empty",
            "rules",
            "rules must not be empty",
        );
        return;
    }
    let mut seen_match = false;
    let mut last_match = false;
    for (i, item) in arr.iter().enumerate() {
        let path = format!("rules[{i}]");
        let Some(raw) = item.as_str() else {
            err(screen, "compat_type", &path, "rule entry must be a string");
            last_match = false;
            continue;
        };
        if seen_match {
            err(
                screen,
                "compat_rule_after_match",
                &path,
                "no rule may appear after MATCH/FINAL",
            );
        }
        match validate_rule_expr(raw, true, true, targets, rule_providers, sub_rules) {
            Ok(is_match) => {
                if is_match {
                    seen_match = true;
                    last_match = true;
                    if i + 1 != arr.len() {
                        err(
                            screen,
                            "compat_match_not_last",
                            &path,
                            "MATCH/FINAL must be the last rule",
                        );
                    }
                } else {
                    last_match = false;
                }
            }
            Err((code, msg)) => {
                err(screen, code, &path, msg);
                last_match = false;
            }
        }
    }
    if !seen_match && arr.iter().all(Value::is_string) {
        err(
            screen,
            "compat_match_missing",
            &format!("rules[{}]", arr.len().saturating_sub(1)),
            "rules array must end with a MATCH/FINAL rule",
        );
    }
    let _ = last_match;
    screen.traces.push(trace(
        "rules",
        "keep",
        "preserve",
        "validated",
        "rule_types_payloads_targets_checked",
        "pending_kernel_probe",
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn has(screen: &Screen, code: &str, path: &str) -> bool {
        screen
            .diagnostics
            .iter()
            .any(|d| d.code == code && d.path == path)
    }

    fn names(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn acked(paths: &[&str]) -> Options {
        Options {
            acknowledged: paths.iter().map(|p| p.to_string()).collect(),
            ..Options::default()
        }
    }

    #[test]
    fn valid_name_boundaries() {
        for (input, expected) in [
            ("node-1", true),
            ("a", true),
            ("", false),
            ("has space", false),
            ("has\ttab", false),
            ("bad/name", false),
            ("bad\\name", false),
            ("bad:name", false),
            ("bad*name", false),
            ("bad?name", false),
            ("bad\"name", false),
            ("bad'name", false),
            ("bad<name>", false),
            ("bad|name", false),
        ] {
            assert_eq!(valid_name(input), expected, "valid_name({input:?})");
        }
        assert!(valid_name(&"a".repeat(128)));
        assert!(!valid_name(&"a".repeat(129)));
    }

    #[test]
    fn port_value_boundaries() {
        for (input, expected) in [
            (json!(1), Some(1)),
            (json!(7897), Some(7897)),
            (json!(65535), Some(65535)),
            (json!(0), None),
            (json!(65536), None),
            (json!(-1), None),
            (json!("7897"), None),
            (json!(null), None),
            (json!(true), None),
        ] {
            assert_eq!(port_value(&input), expected, "port_value({input})");
        }
    }

    #[test]
    fn proxies_reject_corrupt_entries() {
        let mut screen = Screen::new(json!({"proxies": "oops"}));
        let got = validate_proxies(&mut screen);
        assert!(got.is_empty());
        assert!(has(&screen, "compat_type", "proxies"));

        let mut screen = Screen::new(json!({"proxies": [42]}));
        validate_proxies(&mut screen);
        assert!(has(&screen, "compat_type", "proxies[0]"));

        let cases: Vec<(Value, &str, &str)> = vec![
            (
                json!({"proxies": [{"name": "bad/name", "type": "ss"}]}),
                "compat_proxy_name",
                "proxies[0].name",
            ),
            (
                json!({"proxies": [{"name": "", "type": "ss"}]}),
                "compat_proxy_name",
                "proxies[0].name",
            ),
            (
                json!({"proxies": [{"type": "ss"}]}),
                "compat_proxy_name",
                "proxies[0].name",
            ),
            (
                json!({"proxies": [{"name": "n1"}]}),
                "compat_missing_field",
                "proxies[0].type",
            ),
            (
                json!({"proxies": [{"name": "n1", "type": "bogus"}]}),
                "compat_proxy_type",
                "proxies[0].type",
            ),
            (
                json!({"proxies": [{"name": "n1", "type": "ss", "port": 0}]}),
                "compat_port_range",
                "proxies[0].port",
            ),
            (
                json!({"proxies": [{"name": "n1", "type": "ss", "port": 70000}]}),
                "compat_port_range",
                "proxies[0].port",
            ),
            (
                json!({"proxies": [{"name": "n1", "type": "ss", "port": "443"}]}),
                "compat_port_range",
                "proxies[0].port",
            ),
            (
                json!({"proxies": [{"name": "n1", "type": "ss", "server": "a b"}]}),
                "compat_type",
                "proxies[0].server",
            ),
            (
                json!({"proxies": [{"name": "n1", "type": "ss", "udp": "yes"}]}),
                "compat_type",
                "proxies[0].udp",
            ),
            (
                json!({"proxies": [{"name": "n1", "type": "ss", "sni": 42}]}),
                "compat_type",
                "proxies[0].sni",
            ),
        ];
        for (tree, code, path) in cases {
            let mut screen = Screen::new(tree);
            validate_proxies(&mut screen);
            assert!(has(&screen, code, path), "{code} {path}: {screen:?}");
        }
    }

    #[test]
    fn proxies_name_conflicts_and_valid_entry() {
        for builtin in ["DIRECT", "REJECT", "GLOBAL", "PASS", "REJECT-DROP"] {
            let mut screen = Screen::new(json!({"proxies": [{"name": builtin, "type": "ss"}]}));
            validate_proxies(&mut screen);
            assert!(
                has(&screen, "compat_name_conflict", "proxies[0].name"),
                "{builtin}: {screen:?}"
            );
        }

        let mut screen = Screen::new(json!({"proxies": [
            {"name": "n1", "type": "ss", "server": "a.example", "port": 443},
            {"name": "n1", "type": "ss"}
        ]}));
        let got = validate_proxies(&mut screen);
        assert_eq!(got, names(&["n1"]));
        assert!(has(&screen, "compat_name_conflict", "proxies[1].name"));

        let mut screen = Screen::new(json!({"proxies": [
            {"name": "n1", "type": "ss", "server": "a.example", "port": 65535, "udp": true}
        ]}));
        let got = validate_proxies(&mut screen);
        assert_eq!(got, names(&["n1"]));
        assert!(!screen.blocked, "{screen:?}");
    }

    #[test]
    fn provider_allowed_keys_by_category() {
        let rule_keys = provider_allowed_keys("rule-providers");
        for key in ["behavior", "format", "payload", "size-limit"] {
            assert!(rule_keys.contains(&key), "rule-providers: {key}");
        }
        let proxy_keys = provider_allowed_keys("proxy-providers");
        for key in ["health-check", "override", "exclude-type"] {
            assert!(proxy_keys.contains(&key), "proxy-providers: {key}");
        }
        assert!(!proxy_keys.contains(&"behavior"));
        // Unknown categories fall back to the proxy-provider key list.
        assert!(provider_allowed_keys("other").contains(&"health-check"));
        assert!(group_allowed_keys().contains(&"include-all-providers"));
        assert!(!group_allowed_keys().contains(&"bogus"));
    }

    #[test]
    fn providers_reject_bad_names_keys_and_refs() {
        let empty = names(&["n1"]);

        let mut screen = Screen::new(json!({"rule-providers": "oops"}));
        validate_providers(&mut screen, "rule-providers", &empty);
        assert!(has(&screen, "compat_type", "rule-providers"));

        for bad_name in ["..", "...", "bad/name"] {
            let mut screen = Screen::new(json!({
                "rule-providers": {bad_name: {"type": "inline", "behavior": "domain", "payload": []}}
            }));
            validate_providers(&mut screen, "rule-providers", &empty);
            assert!(
                has(
                    &screen,
                    "compat_provider_name",
                    &format!("rule-providers.{bad_name}")
                ),
                "{bad_name}: {screen:?}"
            );
        }

        let cases: Vec<(Value, &str, &str)> = vec![
            (
                json!({"rule-providers": {"DIRECT": {"type": "inline", "payload": []}}}),
                "compat_name_conflict",
                "rule-providers.DIRECT",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "inline", "payload": [], "bogus": 1}}}),
                "compat_unknown_subkey",
                "rule-providers.p1.bogus",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "inline", "behavior": "bogus", "payload": []}}}),
                "compat_value",
                "rule-providers.p1.behavior",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "inline", "interval": 0, "payload": []}}}),
                "compat_type",
                "rule-providers.p1.interval",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "inline", "format": "bogus", "payload": []}}}),
                "compat_value",
                "rule-providers.p1.format",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "inline", "proxy": "ghost", "payload": []}}}),
                "compat_unknown_ref",
                "rule-providers.p1.proxy",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "inline", "proxy": 42, "payload": []}}}),
                "compat_type",
                "rule-providers.p1.proxy",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "inline", "header": {"X": 1}, "payload": []}}}),
                "compat_type",
                "rule-providers.p1.header.X",
            ),
            (
                json!({"rule-providers": {"p1": "oops"}}),
                "compat_type",
                "rule-providers.p1",
            ),
            (
                json!({"rule-providers": {"p1": {"payload": []}}}),
                "compat_missing_field",
                "rule-providers.p1.type",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "bogus"}}}),
                "compat_provider_type",
                "rule-providers.p1.type",
            ),
            (
                json!({"rule-providers": {"p1": {"type": "file"}}}),
                "compat_provider_file_blocked",
                "rule-providers.p1",
            ),
        ];
        for (tree, code, path) in cases {
            let mut screen = Screen::new(tree);
            validate_providers(&mut screen, "rule-providers", &empty);
            assert!(has(&screen, code, path), "{code} {path}: {screen:?}");
        }
    }

    #[test]
    fn providers_http_url_and_inline_payload_rules() {
        let empty = BTreeSet::new();
        for url in [
            "ftp://example.com/p.yaml",
            "https://user:pass@example.com/p.yaml",
            "not-a-url",
            "",
        ] {
            let mut screen = Screen::new(json!({
                "rule-providers": {"p1": {"type": "http", "url": url}}
            }));
            validate_providers(&mut screen, "rule-providers", &empty);
            assert!(
                has(&screen, "compat_provider_url", "rule-providers.p1.url"),
                "{url}: {screen:?}"
            );
        }

        let mut screen = Screen::new(json!({
            "rule-providers": {"p1": {"type": "http", "url": "https://example.com/p.yaml",
                                      "path": "/tmp/evil.yaml"}}
        }));
        let got = validate_providers(&mut screen, "rule-providers", &empty);
        assert_eq!(got, names(&["p1"]));
        assert!(!screen.blocked, "{screen:?}");
        assert_eq!(
            screen.tree["rule-providers"]["p1"]["path"],
            json!("./providers/rule-providers-0.yaml")
        );

        let mut screen = Screen::new(json!({
            "rule-providers": {"p1": {"type": "inline", "payload": [42]}}
        }));
        validate_providers(&mut screen, "rule-providers", &empty);
        assert!(has(
            &screen,
            "compat_provider_payload",
            "rule-providers.p1.payload"
        ));

        let mut screen = Screen::new(json!({
            "proxy-providers": {"p1": {"type": "inline", "payload": [{"name": "n1"}]}}
        }));
        validate_providers(&mut screen, "proxy-providers", &empty);
        assert!(has(
            &screen,
            "compat_provider_payload",
            "proxy-providers.p1.payload"
        ));

        let mut screen = Screen::new(json!({
            "proxy-providers": {"p1": {"type": "inline",
                "payload": [{"name": "n1", "type": "ss"}]}}
        }));
        validate_providers(&mut screen, "proxy-providers", &empty);
        assert!(!screen.blocked, "{screen:?}");
    }

    #[test]
    fn groups_reject_corrupt_entries() {
        let no_proxies = BTreeSet::new();
        let no_providers = BTreeSet::new();

        let mut screen = Screen::new(json!({"proxy-groups": "oops"}));
        validate_groups(
            &mut screen,
            &no_proxies,
            &no_providers,
            "linux",
            &Options::default(),
        );
        assert!(has(&screen, "compat_type", "proxy-groups"));

        let mut screen = Screen::new(json!({"proxy-groups": [42]}));
        validate_groups(
            &mut screen,
            &no_proxies,
            &no_providers,
            "linux",
            &Options::default(),
        );
        assert!(has(&screen, "compat_type", "proxy-groups[0]"));

        let cases: Vec<(Value, &str, &str)> = vec![
            (
                json!({"proxy-groups": [{"name": "bad/name", "type": "select", "proxies": ["DIRECT"]}]}),
                "compat_group_name",
                "proxy-groups[0].name",
            ),
            (
                json!({"proxy-groups": [{"name": "DIRECT", "type": "select", "proxies": ["DIRECT"]}]}),
                "compat_name_conflict",
                "proxy-groups[0].name",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": ["DIRECT"], "bogus": 1}]}),
                "compat_unknown_subkey",
                "proxy-groups[0].bogus",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "bogus", "proxies": ["DIRECT"]}]}),
                "compat_group_type",
                "proxy-groups[0].type",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": ["DIRECT"], "lazy": "yes"}]}),
                "compat_type",
                "proxy-groups[0].lazy",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": ["DIRECT"], "timeout": -1}]}),
                "compat_type",
                "proxy-groups[0].timeout",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": ["DIRECT"], "interval": 0}]}),
                "compat_value",
                "proxy-groups[0].interval",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select"}]}),
                "compat_group_empty",
                "proxy-groups[0]",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": "DIRECT"}]}),
                "compat_type",
                "proxy-groups[0].proxies",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": [42]}]}),
                "compat_type",
                "proxy-groups[0].proxies[0]",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": [""]}]}),
                "compat_type",
                "proxy-groups[0].proxies[0]",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "proxies": ["ghost"]}]}),
                "compat_unknown_ref",
                "proxy-groups[0].proxies[0]",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "use": ["ghost"]}]}),
                "compat_unknown_ref",
                "proxy-groups[0].use[0]",
            ),
            (
                json!({"proxy-groups": [{"name": "g1", "type": "select", "use": [42]}]}),
                "compat_type",
                "proxy-groups[0].use[0]",
            ),
        ];
        for (tree, code, path) in cases {
            let mut screen = Screen::new(tree);
            validate_groups(
                &mut screen,
                &no_proxies,
                &no_providers,
                "linux",
                &Options::default(),
            );
            assert!(has(&screen, code, path), "{code} {path}: {screen:?}");
        }
    }

    #[test]
    fn groups_collisions_cycles_and_provider_members() {
        let proxies = names(&["n1"]);
        let providers = names(&["pp1"]);

        // Group name colliding with a proxy name.
        let mut screen = Screen::new(json!({"proxy-groups": [
            {"name": "n1", "type": "select", "proxies": ["DIRECT"]}
        ]}));
        validate_groups(
            &mut screen,
            &proxies,
            &providers,
            "linux",
            &Options::default(),
        );
        assert!(has(&screen, "compat_name_conflict", "proxy-groups[0].name"));

        // Duplicate group name.
        let mut screen = Screen::new(json!({"proxy-groups": [
            {"name": "g1", "type": "select", "proxies": ["DIRECT"]},
            {"name": "g1", "type": "select", "proxies": ["DIRECT"]}
        ]}));
        validate_groups(
            &mut screen,
            &proxies,
            &providers,
            "linux",
            &Options::default(),
        );
        assert!(has(&screen, "compat_name_conflict", "proxy-groups[1].name"));

        // A proxy provider is not a valid direct member; it belongs in `use`.
        let mut screen = Screen::new(json!({"proxy-groups": [
            {"name": "g1", "type": "select", "proxies": ["pp1"]}
        ]}));
        validate_groups(
            &mut screen,
            &proxies,
            &providers,
            "linux",
            &Options::default(),
        );
        assert!(has(
            &screen,
            "compat_unknown_ref",
            "proxy-groups[0].proxies[0]"
        ));

        // Mutual group references form a cycle.
        let mut screen = Screen::new(json!({"proxy-groups": [
            {"name": "a", "type": "select", "proxies": ["b"]},
            {"name": "b", "type": "select", "proxies": ["a"]}
        ]}));
        validate_groups(
            &mut screen,
            &BTreeSet::new(),
            &BTreeSet::new(),
            "linux",
            &Options::default(),
        );
        assert!(
            screen
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_group_cycle"),
            "{screen:?}"
        );

        // A valid group referencing a proxy and a provider through `use`.
        let mut screen = Screen::new(json!({"proxy-groups": [
            {"name": "g1", "type": "select", "proxies": ["n1"], "use": ["pp1"]}
        ]}));
        let got = validate_groups(
            &mut screen,
            &proxies,
            &providers,
            "linux",
            &Options::default(),
        );
        assert_eq!(got, names(&["g1"]));
        assert!(!screen.blocked, "{screen:?}");
    }

    #[test]
    fn group_interface_and_routing_mark_policy() {
        let empty = BTreeSet::new();
        let base = || {
            json!({"proxy-groups": [{"name": "g1", "type": "select",
                "proxies": ["DIRECT"], "interface-name": "eth0"}]})
        };

        let mut screen = Screen::new(base());
        validate_groups(&mut screen, &empty, &empty, "linux", &Options::default());
        assert!(
            screen
                .needs_confirmation
                .iter()
                .any(|p| p == "proxy-groups[0].interface-name")
        );

        let mut screen = Screen::new(base());
        validate_groups(
            &mut screen,
            &empty,
            &empty,
            "linux",
            &acked(&["proxy-groups[0].interface-name"]),
        );
        assert!(screen.needs_confirmation.is_empty(), "{screen:?}");

        let marked = || {
            json!({"proxy-groups": [{"name": "g1", "type": "select",
                "proxies": ["DIRECT"], "routing-mark": 1}]})
        };
        let mut screen = Screen::new(marked());
        validate_groups(&mut screen, &empty, &empty, "windows", &Options::default());
        assert!(
            screen
                .needs_confirmation
                .iter()
                .any(|p| p == "proxy-groups[0].routing-mark")
        );

        let mut screen = Screen::new(marked());
        validate_groups(
            &mut screen,
            &empty,
            &empty,
            "windows",
            &acked(&["proxy-groups[0].routing-mark"]),
        );
        assert!(screen.needs_confirmation.is_empty(), "{screen:?}");
        assert!(screen.tree["proxy-groups"][0].get("routing-mark").is_none());

        let mut screen = Screen::new(marked());
        validate_groups(&mut screen, &empty, &empty, "linux", &Options::default());
        assert!(screen.needs_confirmation.is_empty(), "{screen:?}");
        assert_eq!(screen.tree["proxy-groups"][0]["routing-mark"], json!(1));
    }

    #[test]
    fn split_rule_top_boundaries() {
        assert_eq!(
            split_rule_top("AND,((DOMAIN,a),(DOMAIN,b)),DIRECT").unwrap(),
            vec!["AND", "((DOMAIN,a),(DOMAIN,b))", "DIRECT"]
        );
        assert_eq!(split_rule_top("").unwrap(), vec![""]);
        assert_eq!(split_rule_top("a,,b").unwrap(), vec!["a", "", "b"]);
        assert_eq!(split_rule_top("  a , b ").unwrap(), vec!["a", "b"]);
        assert!(split_rule_top("DOMAIN,(a,DIRECT").is_err());
        assert!(split_rule_top("DOMAIN,a),DIRECT").is_err());
        assert!(split_rule_top("DOMAIN,a\u{1},DIRECT").is_err());
    }

    #[test]
    fn validate_rule_expr_cases() {
        let targets = names(&["node1", "group1"]);
        let providers = names(&["rp1"]);
        let subs = names(&["sub1"]);
        let check = |raw: &str, allow_match: bool, allow_subrules: bool| {
            validate_rule_expr(
                raw,
                allow_match,
                allow_subrules,
                &targets,
                &providers,
                &subs,
            )
        };

        assert_eq!(
            check("", true, true),
            Err(("compat_rule_syntax", "rule must not be empty".into()))
        );
        assert_eq!(
            check("DOMAIN", true, true).unwrap_err().0,
            "compat_rule_syntax"
        );
        assert_eq!(
            check("BOGUS,x,DIRECT", true, true).unwrap_err().0,
            "compat_rule_type"
        );
        assert_eq!(check("DOMAIN,example.com,node1", true, true), Ok(false));
        assert_eq!(check("domain,example.com,DIRECT", true, true), Ok(false));
        assert_eq!(check("DOMAIN,example.com,REJECT", true, true), Ok(false));
        assert_eq!(
            check("DOMAIN,example.com,ghost", true, true).unwrap_err().0,
            "compat_unknown_ref"
        );
        assert_eq!(
            check("DOMAIN,,DIRECT", true, true).unwrap_err().0,
            "compat_rule_syntax"
        );
        assert_eq!(
            check("DOMAIN,example.com,", true, true).unwrap_err().0,
            "compat_rule_syntax"
        );
        assert_eq!(
            check("DOMAIN,example.com,DIRECT,bogus-opt", true, true)
                .unwrap_err()
                .0,
            "compat_rule_option"
        );
        assert_eq!(
            check("DOMAIN,example.com,DIRECT,no-resolve", true, true),
            Ok(false)
        );
        assert_eq!(
            check("DOMAIN,example.com,DIRECT,SRC", true, true),
            Ok(false)
        );
        assert_eq!(
            check("DOMAIN,(a,DIRECT", true, true).unwrap_err().0,
            "compat_rule_syntax"
        );

        assert_eq!(check("MATCH,DIRECT", true, true), Ok(true));
        assert_eq!(check("FINAL,group1", true, true), Ok(true));
        assert_eq!(
            check("MATCH,DIRECT", false, true).unwrap_err().0,
            "compat_rule_match_not_allowed"
        );
        assert_eq!(
            check("MATCH,DIRECT,extra", true, true).unwrap_err().0,
            "compat_rule_syntax"
        );
        assert_eq!(
            check("MATCH,ghost", true, true).unwrap_err().0,
            "compat_unknown_ref"
        );

        assert_eq!(check("AND,((DOMAIN,a)),DIRECT", true, true), Ok(false));
        assert_eq!(
            check("AND,DOMAIN,DIRECT", true, true).unwrap_err().0,
            "compat_rule_syntax"
        );
        assert_eq!(
            check("AND,((DOMAIN,a)),ghost", true, true).unwrap_err().0,
            "compat_unknown_ref"
        );

        assert_eq!(check("RULE-SET,rp1,DIRECT", true, true), Ok(false));
        assert_eq!(
            check("RULE-SET,ghost,DIRECT", true, true).unwrap_err().0,
            "compat_unknown_ref"
        );
        assert_eq!(
            check("RULE-SET,rp1", true, true).unwrap_err().0,
            "compat_rule_syntax"
        );

        assert_eq!(check("SUB-RULES,sub1,DIRECT", true, true), Ok(false));
        assert_eq!(
            check("SUB-RULES,sub1,DIRECT", true, false).unwrap_err().0,
            "compat_subrule_nesting"
        );
        assert_eq!(
            check("SUB-RULES,ghost,DIRECT", true, true).unwrap_err().0,
            "compat_unknown_ref"
        );

        let long = format!("DOMAIN,{},DIRECT", "a".repeat(65536));
        assert_eq!(
            check(&long, true, true).unwrap_err().0,
            "compat_rule_syntax"
        );
    }

    #[test]
    fn validate_rules_flow() {
        let targets = names(&["node1"]);
        let empty = BTreeSet::new();

        let mut screen = Screen::new(json!({"rules": "oops"}));
        validate_rules(&mut screen, &targets, &empty, &empty);
        assert!(has(&screen, "compat_type", "rules"));

        let mut screen = Screen::new(json!({"rules": []}));
        validate_rules(&mut screen, &targets, &empty, &empty);
        assert!(has(&screen, "compat_rules_empty", "rules"));

        let mut screen = Screen::new(json!({"rules": [42]}));
        validate_rules(&mut screen, &targets, &empty, &empty);
        assert!(has(&screen, "compat_type", "rules[0]"));

        let mut screen = Screen::new(json!({"rules": ["DOMAIN,a.com,DIRECT"]}));
        validate_rules(&mut screen, &targets, &empty, &empty);
        assert!(has(&screen, "compat_match_missing", "rules[0]"));

        let mut screen = Screen::new(json!({
            "rules": ["MATCH,DIRECT", "DOMAIN,a.com,DIRECT"]
        }));
        validate_rules(&mut screen, &targets, &empty, &empty);
        assert!(has(&screen, "compat_match_not_last", "rules[0]"));
        assert!(has(&screen, "compat_rule_after_match", "rules[1]"));

        let mut screen = Screen::new(json!({
            "rules": ["DOMAIN,a.com,node1", "MATCH,DIRECT"]
        }));
        validate_rules(&mut screen, &targets, &empty, &empty);
        assert!(!screen.blocked, "{screen:?}");
    }

    #[test]
    fn validate_sub_rules_flow() {
        let targets = names(&["node1"]);
        let empty = BTreeSet::new();
        let sub_names = names(&["sub1"]);

        let mut screen = Screen::new(json!({"sub-rules": "oops"}));
        validate_sub_rules(&mut screen, &targets, &empty, &sub_names);
        assert!(has(&screen, "compat_type", "sub-rules"));

        let mut screen = Screen::new(json!({"sub-rules": {"sub1": "oops"}}));
        validate_sub_rules(&mut screen, &targets, &empty, &sub_names);
        assert!(has(&screen, "compat_type", "sub-rules.sub1"));

        let mut screen = Screen::new(json!({"sub-rules": {"sub1": []}}));
        validate_sub_rules(&mut screen, &targets, &empty, &sub_names);
        assert!(has(&screen, "compat_subrule_empty", "sub-rules.sub1"));

        let mut screen = Screen::new(json!({"sub-rules": {"sub1": [42]}}));
        validate_sub_rules(&mut screen, &targets, &empty, &sub_names);
        assert!(has(&screen, "compat_type", "sub-rules.sub1[0]"));

        let mut screen = Screen::new(json!({"sub-rules": {"sub1": ["MATCH,DIRECT"]}}));
        validate_sub_rules(&mut screen, &targets, &empty, &sub_names);
        assert!(has(
            &screen,
            "compat_rule_match_not_allowed",
            "sub-rules.sub1[0]"
        ));

        let mut screen = Screen::new(json!({"sub-rules": {"sub1": ["SUB-RULES,sub1,DIRECT"]}}));
        validate_sub_rules(&mut screen, &targets, &empty, &sub_names);
        assert!(has(&screen, "compat_subrule_nesting", "sub-rules.sub1[0]"));

        let mut screen = Screen::new(json!({
            "sub-rules": {"sub1": ["DOMAIN,a.com,node1", "DOMAIN,b.com,DIRECT"]}
        }));
        validate_sub_rules(&mut screen, &targets, &empty, &sub_names);
        assert!(!screen.blocked, "{screen:?}");
    }
}
