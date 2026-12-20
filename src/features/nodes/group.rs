//! Group definitions: source parsing and validation, capability table,
//! membership evaluation (include -> dedupe -> exclude), empty reasons and
//! cycle detection across managed and source-provided groups.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::diag::{blocking, error, warning};
use super::model::*;
use super::regexlite::Regex;
use super::regions::is_known_region_code;

#[derive(Clone, Debug, Serialize)]
pub struct Capability {
    pub field: &'static str,
    pub applicable: bool,
    pub default: Option<String>,
}

pub fn capabilities(kind: &str) -> Vec<Capability> {
    let testable = matches!(kind, "url-test" | "fallback" | "load-balance");
    vec![
        Capability {
            field: "url",
            applicable: testable,
            default: testable.then(|| DEFAULT_TEST_URL.to_owned()),
        },
        Capability {
            field: "interval",
            applicable: testable,
            default: testable.then(|| DEFAULT_INTERVAL.to_string()),
        },
        Capability {
            field: "tolerance",
            applicable: kind == "url-test",
            default: (kind == "url-test").then(|| DEFAULT_TOLERANCE.to_string()),
        },
        Capability {
            field: "strategy",
            applicable: kind == "load-balance",
            default: (kind == "load-balance").then(|| DEFAULT_STRATEGY.to_owned()),
        },
    ]
}

/// Fields accepted by a group definition; kept in sync with the capability table.
pub const GROUP_FIELDS: [&str; 8] = [
    "name",
    "type",
    "sources",
    "excludes",
    "url",
    "interval",
    "tolerance",
    "strategy",
];

#[derive(Clone, Debug, Serialize)]
pub struct GroupMember {
    pub member_id: String,
    pub name: String,
    pub kind: String,
    pub region: String,
    pub provider: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExcludedMember {
    pub member_id: String,
    pub name: String,
    pub kind: String,
    /// `disabled`, `missing`, `deleted`, or `excluded`.
    pub reason: String,
    pub source_kind: String,
    pub source_index: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceStat {
    pub index: usize,
    pub kind: String,
    pub matched: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct GroupEval {
    pub members: Vec<GroupMember>,
    pub excluded: Vec<ExcludedMember>,
    pub source_stats: Vec<SourceStat>,
    pub empty_reason: Option<String>,
    pub invalid: Vec<crate::features::common::Diagnostic>,
    #[serde(skip)]
    pub diagnostics_extra: Vec<crate::features::common::Diagnostic>,
}

#[derive(Clone, Debug)]
pub struct GroupCheck {
    pub def: GroupDef,
    pub diagnostics: Vec<crate::features::common::Diagnostic>,
}

/// Split a canonical member ref into (kind, key).
pub fn split_ref(reference: &str) -> Option<(&'static str, &str)> {
    if let Some(rest) = reference.strip_prefix("n:") {
        (!rest.is_empty()).then_some(("node", rest))
    } else if let Some(rest) = reference.strip_prefix("g:") {
        (!rest.is_empty()).then_some(("group", rest))
    } else if let Some(rest) = reference.strip_prefix("b:") {
        (!rest.is_empty()).then_some(("builtin", rest))
    } else {
        None
    }
}

/// Names of groups present only in the uploaded source tree (not managed here).
pub fn unmanaged_groups(profile: &Profile) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    let Some(groups) = profile
        .source_tree
        .get("proxy-groups")
        .and_then(Value::as_array)
    else {
        return out;
    };
    for group in groups {
        let Some(name) = group.get("name").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if name.is_empty() || profile.groups.contains_key(name) {
            continue;
        }
        if out.iter().any(|(existing, _)| existing == name) {
            continue;
        }
        let members = group
            .get("proxies")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        out.push((name.to_owned(), members));
    }
    out
}

fn group_exists(profile: &Profile, name: &str, own: Option<&str>) -> bool {
    profile.groups.contains_key(name)
        || own.is_some_and(|own| own == name)
        || name == "GLOBAL"
        || unmanaged_groups(profile).iter().any(|(n, _)| n == name)
}

fn all_group_member_lists(
    profile: &Profile,
    candidate: Option<&GroupDef>,
) -> BTreeMap<String, Vec<String>> {
    let mut lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, members) in unmanaged_groups(profile) {
        lists.insert(name, members);
    }
    let mut order: Vec<String> = profile.group_order.clone();
    for name in profile.groups.keys() {
        if !order.contains(name) {
            order.push(name.clone());
        }
    }
    for name in order {
        if let Some(def) = profile.groups.get(&name) {
            let members = def
                .sources
                .iter()
                .filter_map(|source| match source {
                    MemberSource::Hand { members } => Some(
                        members
                            .iter()
                            .filter_map(|m| m.strip_prefix("g:").map(str::to_owned))
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                })
                .flatten()
                .collect();
            lists.insert(name, members);
        }
    }
    if let Some(def) = candidate {
        let members = def
            .sources
            .iter()
            .filter_map(|source| match source {
                MemberSource::Hand { members } => Some(
                    members
                        .iter()
                        .filter_map(|m| m.strip_prefix("g:").map(str::to_owned))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .collect();
        lists.insert(def.name.clone(), members);
    }
    lists
}

fn edges_for(profile: &Profile, candidate: Option<&GroupDef>) -> BTreeMap<String, Vec<String>> {
    let raw = all_group_member_lists(profile, candidate);
    let names: BTreeSet<&String> = raw.keys().collect();
    raw.iter()
        .map(|(name, members)| {
            let mut edges = Vec::new();
            for member in members {
                if names.contains(member) && !edges.contains(member) {
                    edges.push(member.clone());
                }
            }
            (name.clone(), edges)
        })
        .collect()
}

/// Return the first cycle as a full path ending at the repeated group name.
pub fn find_cycle(edges: &BTreeMap<String, Vec<String>>) -> Option<Vec<String>> {
    fn visit<'a>(
        node: &'a str,
        edges: &'a BTreeMap<String, Vec<String>>,
        state: &mut BTreeMap<&'a str, u8>,
        stack: &mut Vec<&'a str>,
    ) -> Option<Vec<String>> {
        state.insert(node, 1);
        stack.push(node);
        if let Some(neighbors) = edges.get(node) {
            for neighbor in neighbors {
                if !edges.contains_key(neighbor) {
                    continue;
                }
                match state.get(neighbor.as_str()).copied().unwrap_or(0) {
                    0 => {
                        if let Some(cycle) = visit(neighbor.as_str(), edges, state, stack) {
                            return Some(cycle);
                        }
                    }
                    1 => {
                        let at = stack
                            .iter()
                            .position(|n| *n == neighbor.as_str())
                            .unwrap_or(0);
                        let mut cycle: Vec<String> =
                            stack[at..].iter().map(|s| (*s).to_owned()).collect();
                        cycle.push(neighbor.clone());
                        return Some(cycle);
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        state.insert(node, 2);
        None
    }
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    for node in edges.keys() {
        if state.get(node.as_str()).copied().unwrap_or(0) == 0 {
            let mut stack = Vec::new();
            if let Some(cycle) = visit(node.as_str(), edges, &mut state, &mut stack) {
                return Some(cycle);
            }
        }
    }
    None
}

pub fn cycle_for_profile(profile: &Profile, candidate: Option<&GroupDef>) -> Option<Vec<String>> {
    find_cycle(&edges_for(profile, candidate))
}

fn known_provider(profile: &Profile, name: &str) -> bool {
    profile.providers.contains_key(name)
        || profile
            .source_tree
            .get("proxy-providers")
            .and_then(Value::as_object)
            .is_some_and(|map| map.contains_key(name))
}

fn validate_name(name: &str) -> Option<crate::features::common::Diagnostic> {
    let path = "name";
    if name.is_empty() {
        return Some(error(
            "invalid_group_name",
            path,
            "err.group_name_empty",
            &[],
        ));
    }
    if name.chars().count() > MAX_GROUP_NAME_CHARS {
        return Some(error(
            "invalid_group_name",
            path,
            "err.group_name_too_long",
            &[("max", MAX_GROUP_NAME_CHARS.to_string())],
        ));
    }
    if name.trim() != name || name.chars().any(|c| c.is_control() || c == ',') {
        return Some(error(
            "invalid_group_name",
            path,
            "err.group_name_chars",
            &[],
        ));
    }
    if RESERVED_GROUP_NAMES
        .iter()
        .any(|r| r.eq_ignore_ascii_case(name))
    {
        return Some(error(
            "reserved_group_name",
            path,
            "err.group_name_reserved",
            &[("name", name.to_owned())],
        ));
    }
    None
}

fn parse_source(
    item: &Value,
    path: &str,
    diags: &mut Vec<crate::features::common::Diagnostic>,
) -> Option<MemberSource> {
    let Some(obj) = item.as_object() else {
        diags.push(error("invalid_source", path, "err.source_object", &[]));
        return None;
    };
    let Some(kind) = obj.get("kind").and_then(Value::as_str) else {
        diags.push(error(
            "invalid_source",
            path,
            "err.source_kind_missing",
            &[],
        ));
        return None;
    };
    let allowed: &[&str] = match kind {
        "hand" => &["kind", "members"],
        "region" => &["kind", "region"],
        "keyword" => &["kind", "keyword"],
        "regex" => &["kind", "pattern"],
        "providers" => &["kind", "names"],
        _ => {
            diags.push(error(
                "invalid_source",
                format!("{path}.kind"),
                "err.source_kind_unknown",
                &[],
            ));
            return None;
        }
    };
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            diags.push(error(
                "invalid_field",
                format!("{path}.{key}"),
                "err.field_unknown",
                &[("field", key.clone())],
            ));
        }
    }
    let string_list =
        |key: &str, diags: &mut Vec<crate::features::common::Diagnostic>| -> Vec<String> {
            match obj.get(key) {
                Some(Value::Array(items)) => {
                    let mut out = Vec::new();
                    for (i, item) in items.iter().enumerate() {
                        match item.as_str() {
                            Some(text) => out.push(text.to_owned()),
                            None => diags.push(error(
                                "invalid_type",
                                format!("{path}.{key}[{i}]"),
                                "err.expected_string",
                                &[],
                            )),
                        }
                    }
                    out
                }
                Some(_) => {
                    diags.push(error(
                        "invalid_type",
                        format!("{path}.{key}"),
                        "err.expected_string_list",
                        &[],
                    ));
                    Vec::new()
                }
                None => {
                    diags.push(error(
                        "invalid_source",
                        format!("{path}.{key}"),
                        "err.source_field_missing",
                        &[("field", key.to_owned())],
                    ));
                    Vec::new()
                }
            }
        };
    let string_field =
        |key: &str, diags: &mut Vec<crate::features::common::Diagnostic>| -> String {
            match obj.get(key) {
                Some(Value::String(text)) => text.clone(),
                Some(_) => {
                    diags.push(error(
                        "invalid_type",
                        format!("{path}.{key}"),
                        "err.expected_string",
                        &[],
                    ));
                    String::new()
                }
                None => {
                    diags.push(error(
                        "invalid_source",
                        format!("{path}.{key}"),
                        "err.source_field_missing",
                        &[("field", key.to_owned())],
                    ));
                    String::new()
                }
            }
        };
    Some(match kind {
        "hand" => MemberSource::Hand {
            members: string_list("members", diags),
        },
        "region" => MemberSource::Region {
            region: string_field("region", diags),
        },
        "keyword" => MemberSource::Keyword {
            keyword: string_field("keyword", diags),
        },
        "regex" => MemberSource::Regex {
            pattern: string_field("pattern", diags),
        },
        "providers" => MemberSource::Providers {
            names: string_list("names", diags),
        },
        _ => unreachable!(),
    })
}

fn validate_source_params(
    source: &MemberSource,
    path: &str,
    profile: &Profile,
    diags: &mut Vec<crate::features::common::Diagnostic>,
) {
    match source {
        MemberSource::Hand { members } => {
            if members.len() > MAX_MEMBERS_PER_SOURCE {
                diags.push(error(
                    "invalid_source",
                    path,
                    "err.source_too_large",
                    &[("max", MAX_MEMBERS_PER_SOURCE.to_string())],
                ));
            }
        }
        MemberSource::Region { region } => {
            let code = region.trim();
            if code.is_empty() {
                diags.push(error(
                    "empty_region",
                    format!("{path}.region"),
                    "err.region_empty",
                    &[],
                ));
            } else if !is_known_region_code(code) {
                diags.push(error(
                    "invalid_region",
                    format!("{path}.region"),
                    "err.region_unknown",
                    &[("code", code.to_owned())],
                ));
            }
        }
        MemberSource::Keyword { keyword } => {
            let value = keyword.trim();
            if value.is_empty() {
                diags.push(error(
                    "empty_keyword",
                    format!("{path}.keyword"),
                    "err.keyword_empty",
                    &[],
                ));
            } else if value.chars().count() > MAX_FILTER_CHARS {
                diags.push(error(
                    "invalid_keyword",
                    format!("{path}.keyword"),
                    "err.keyword_too_long",
                    &[("max", MAX_FILTER_CHARS.to_string())],
                ));
            } else if value.chars().any(char::is_control) {
                diags.push(error(
                    "invalid_keyword",
                    format!("{path}.keyword"),
                    "err.keyword_control",
                    &[],
                ));
            }
        }
        MemberSource::Regex { pattern } => {
            if let Err(err) = Regex::compile(pattern) {
                diags.push(error(
                    err.code,
                    format!("{path}.pattern"),
                    &format!("err.{}", err.code),
                    &[
                        ("pos", err.position.to_string()),
                        ("max", MAX_PATTERN.length.to_string()),
                    ],
                ));
            }
        }
        MemberSource::Providers { names } => {
            if names.is_empty() {
                diags.push(error(
                    "empty_providers",
                    format!("{path}.names"),
                    "err.providers_empty",
                    &[],
                ));
            }
            let mut seen = BTreeSet::new();
            for (i, name) in names.iter().enumerate() {
                let name = name.trim();
                if name.is_empty() {
                    diags.push(error(
                        "invalid_provider_name",
                        format!("{path}.names[{i}]"),
                        "err.provider_name_empty",
                        &[],
                    ));
                } else if !seen.insert(name) {
                    // Duplicate names are harmless, evaluation dedupes.
                } else if !known_provider(profile, name) {
                    // A provider listed later by its subscription is allowed: the
                    // group stays visible but empty until that provider loads.
                    diags.push(warning(
                        "unknown_provider",
                        format!("{path}.names[{i}]"),
                        "err.provider_unknown",
                        &[("name", name.to_owned())],
                    ));
                }
            }
        }
    }
}

const MAX_PATTERN: PatternLimit = PatternLimit {
    length: super::regexlite::MAX_PATTERN_CHARS,
};
struct PatternLimit {
    length: usize,
}

/// Parse fields and type-check values. Semantic validation and resolution are
/// performed by `check_group`.
fn parse_group(raw: &Value) -> (GroupDef, Vec<crate::features::common::Diagnostic>) {
    use crate::features::common::Diagnostic;
    let mut diags: Vec<Diagnostic> = Vec::new();
    let mut def = GroupDef {
        name: String::new(),
        kind: String::new(),
        sources: Vec::new(),
        excludes: Vec::new(),
        url: None,
        interval: None,
        tolerance: None,
        strategy: None,
    };
    let Some(obj) = raw.as_object() else {
        diags.push(error("invalid_group", "group", "err.group_object", &[]));
        return (def, diags);
    };
    for key in obj.keys() {
        if !GROUP_FIELDS.contains(&key.as_str()) {
            diags.push(error(
                "invalid_field",
                format!("group.{key}"),
                "err.field_unknown",
                &[("field", key.clone())],
            ));
        }
    }
    for (key, value) in obj {
        if !GROUP_FIELDS.contains(&key.as_str()) {
            continue;
        }
        match key.as_str() {
            "name" => match value.as_str() {
                Some(text) => def.name = text.to_owned(),
                None => {
                    diags.push(error(
                        "invalid_type",
                        "group.name",
                        "err.expected_string",
                        &[],
                    ));
                }
            },
            "type" => match value.as_str() {
                Some(text) => def.kind = text.trim().to_owned(),
                None => diags.push(error(
                    "invalid_type",
                    "group.type",
                    "err.expected_string",
                    &[],
                )),
            },
            "sources" | "excludes" => {
                let field = key.as_str();
                let Some(items) = value.as_array() else {
                    diags.push(error(
                        "invalid_type",
                        format!("group.{field}"),
                        "err.expected_list",
                        &[],
                    ));
                    continue;
                };
                if items.len() > MAX_GROUP_SOURCES {
                    diags.push(error(
                        "too_many_sources",
                        format!("group.{field}"),
                        "err.group_too_many_sources",
                        &[("max", MAX_GROUP_SOURCES.to_string())],
                    ));
                }
                for (i, item) in items.iter().enumerate().take(MAX_GROUP_SOURCES) {
                    let path = format!("group.{field}[{i}]");
                    if let Some(source) = parse_source(item, &path, &mut diags) {
                        if field == "excludes" && matches!(source, MemberSource::Hand { .. }) {
                            diags.push(error(
                                "unsupported_exclude_source",
                                &path,
                                "err.exclude_hand_unsupported",
                                &[],
                            ));
                            continue;
                        }
                        if field == "sources" {
                            def.sources.push(source);
                        } else {
                            def.excludes.push(source);
                        }
                    }
                }
            }
            "url" => match value {
                Value::String(text) => def.url = Some(text.clone()),
                _ => diags.push(error(
                    "invalid_type",
                    "group.url",
                    "err.expected_string",
                    &[],
                )),
            },
            "interval" => match value.as_u64() {
                Some(number) => def.interval = Some(number),
                None => diags.push(error(
                    "invalid_type",
                    "group.interval",
                    "err.expected_uint",
                    &[],
                )),
            },
            "tolerance" => match value.as_u64() {
                Some(number) => def.tolerance = Some(number),
                None => diags.push(error(
                    "invalid_type",
                    "group.tolerance",
                    "err.expected_uint",
                    &[],
                )),
            },
            "strategy" => match value {
                Value::String(text) => def.strategy = Some(text.clone()),
                _ => diags.push(error(
                    "invalid_type",
                    "group.strategy",
                    "err.expected_string",
                    &[],
                )),
            },
            _ => {}
        }
    }
    (def, diags)
}

fn resolve_hand_members(
    def: &mut GroupDef,
    profile: &Profile,
    diags: &mut Vec<crate::features::common::Diagnostic>,
) {
    let own_name = def.name.clone();
    for (si, source) in def.sources.iter_mut().enumerate() {
        let MemberSource::Hand { members } = source else {
            continue;
        };
        for (mi, raw) in members.iter_mut().enumerate() {
            let path = format!("group.sources[{si}].members[{mi}]");
            let raw_trim = raw.trim().to_owned();
            if raw_trim.is_empty() {
                diags.push(error("missing_reference", &path, "err.member_empty", &[]));
                continue;
            }
            if let Some((kind, key)) = split_ref(&raw_trim) {
                let valid = match kind {
                    "builtin" => BUILTIN_MEMBERS.contains(&key),
                    "group" => group_exists(profile, key, Some(&own_name)),
                    "node" => profile.nodes.contains_key(key),
                    _ => false,
                };
                if valid {
                    *raw = raw_trim;
                } else {
                    diags.push(error(
                        "missing_reference",
                        &path,
                        "err.member_missing",
                        &[("name", key.to_owned())],
                    ));
                }
                continue;
            }
            if BUILTIN_MEMBERS.contains(&raw_trim.as_str()) {
                *raw = format!("b:{raw_trim}");
                continue;
            }
            if group_exists(profile, &raw_trim, Some(&own_name)) {
                *raw = format!("g:{raw_trim}");
                continue;
            }
            let matches: Vec<&NodeRecord> = profile
                .nodes
                .values()
                .filter(|n| n.name == raw_trim)
                .collect();
            let active: Vec<&NodeRecord> = matches.iter().copied().filter(|n| n.active()).collect();
            let chosen = if active.len() == 1 {
                Some(active[0])
            } else if active.is_empty() && matches.len() == 1 {
                Some(matches[0])
            } else {
                None
            };
            match chosen {
                Some(record) => *raw = format!("n:{}", record.node_id),
                None if matches.len() > 1 => {
                    diags.push(error(
                        "ambiguous_member",
                        &path,
                        "err.member_ambiguous",
                        &[("name", raw_trim)],
                    ));
                }
                None => {
                    diags.push(error(
                        "missing_reference",
                        &path,
                        "err.member_missing",
                        &[("name", raw_trim)],
                    ));
                }
            }
        }
        let _ = &own_name;
    }
}

fn validate_group_fields(def: &GroupDef, diags: &mut Vec<crate::features::common::Diagnostic>) {
    if let Some(diag) = validate_name(&def.name) {
        diags.push(diag);
    }
    if !GROUP_KINDS.contains(&def.kind.as_str()) {
        diags.push(error(
            "invalid_group_type",
            "group.type",
            "err.group_type",
            &[],
        ));
        return;
    }
    let path = |field: &str| format!("group.{field}");
    // URL
    if let Some(url) = &def.url {
        if def.kind == "select" {
            diags.push(error(
                "field_not_supported",
                path("url"),
                "err.field_not_supported",
                &[("field", "url".to_owned()), ("kind", def.kind.clone())],
            ));
        } else if url.chars().count() > 2048 {
            diags.push(error("invalid_url", path("url"), "err.url_too_long", &[]));
        } else {
            match url::Url::parse(url) {
                Ok(parsed)
                    if matches!(parsed.scheme(), "http" | "https")
                        && parsed.host_str().is_some() => {}
                _ => diags.push(error("invalid_url", path("url"), "err.url_invalid", &[])),
            }
        }
    }
    // Interval
    if let Some(interval) = def.interval {
        if def.kind == "select" {
            diags.push(error(
                "field_not_supported",
                path("interval"),
                "err.field_not_supported",
                &[("field", "interval".to_owned()), ("kind", def.kind.clone())],
            ));
        } else if !(MIN_INTERVAL..=MAX_INTERVAL).contains(&interval) {
            diags.push(error(
                "invalid_interval",
                path("interval"),
                "err.interval_range",
                &[
                    ("min", MIN_INTERVAL.to_string()),
                    ("max", MAX_INTERVAL.to_string()),
                ],
            ));
        }
    }
    // Tolerance
    if let Some(tolerance) = def.tolerance {
        if def.kind != "url-test" {
            diags.push(error(
                "field_not_supported",
                path("tolerance"),
                "err.field_not_supported",
                &[
                    ("field", "tolerance".to_owned()),
                    ("kind", def.kind.clone()),
                ],
            ));
        } else if tolerance == 0 || tolerance > MAX_TOLERANCE {
            diags.push(error(
                "invalid_tolerance",
                path("tolerance"),
                "err.tolerance_range",
                &[("max", MAX_TOLERANCE.to_string())],
            ));
        }
    }
    // Strategy
    if let Some(strategy) = &def.strategy {
        if def.kind != "load-balance" {
            diags.push(error(
                "field_not_supported",
                path("strategy"),
                "err.field_not_supported",
                &[("field", "strategy".to_owned()), ("kind", def.kind.clone())],
            ));
        } else if !STRATEGIES.contains(&strategy.as_str()) {
            diags.push(error(
                "invalid_strategy",
                path("strategy"),
                "err.strategy_invalid",
                &[],
            ));
        }
    }
}

fn normalize_capability_fields(def: &mut GroupDef) {
    match def.kind.as_str() {
        "select" => {
            def.url = None;
            def.interval = None;
            def.tolerance = None;
            def.strategy = None;
        }
        "url-test" => {
            def.url = Some(
                def.url
                    .take()
                    .unwrap_or_else(|| DEFAULT_TEST_URL.to_owned()),
            );
            def.interval = Some(def.interval.unwrap_or(DEFAULT_INTERVAL));
            def.tolerance = Some(def.tolerance.unwrap_or(DEFAULT_TOLERANCE));
            def.strategy = None;
        }
        "fallback" => {
            def.url = Some(
                def.url
                    .take()
                    .unwrap_or_else(|| DEFAULT_TEST_URL.to_owned()),
            );
            def.interval = Some(def.interval.unwrap_or(DEFAULT_INTERVAL));
            def.tolerance = None;
            def.strategy = None;
        }
        "load-balance" => {
            def.url = Some(
                def.url
                    .take()
                    .unwrap_or_else(|| DEFAULT_TEST_URL.to_owned()),
            );
            def.interval = Some(def.interval.unwrap_or(DEFAULT_INTERVAL));
            def.tolerance = None;
            def.strategy = Some(
                def.strategy
                    .take()
                    .unwrap_or_else(|| DEFAULT_STRATEGY.to_owned()),
            );
        }
        _ => {}
    }
}

/// Parse, validate and resolve a group. Always returns the best-effort parsed
/// definition and evaluation so previews can show every problem at once.
pub fn check_group(raw: &Value, profile: &Profile) -> GroupCheck {
    let (mut def, mut diags) = parse_group(raw);
    validate_group_fields(&def, &mut diags);
    // Source parameter checks use the raw sources as parsed.
    for (i, source) in def.sources.iter().enumerate() {
        let path = format!("group.sources[{i}]");
        validate_source_params(source, &path, profile, &mut diags);
    }
    for (i, source) in def.excludes.iter().enumerate() {
        let path = format!("group.excludes[{i}]");
        validate_source_params(source, &path, profile, &mut diags);
    }
    // Reject group names that collide with any subscription/local proxy name.
    if !def.name.is_empty() {
        for record in profile.nodes.values() {
            if record.name == def.name && !record.deleted {
                diags.push(error(
                    "name_conflict",
                    "group.name",
                    "err.group_name_conflict",
                    &[("name", def.name.clone())],
                ));
                break;
            }
        }
    }
    resolve_hand_members(&mut def, profile, &mut diags);
    if !def.kind.is_empty() && GROUP_KINDS.contains(&def.kind.as_str()) {
        normalize_capability_fields(&mut def);
    }
    let cycle = cycle_for_profile(profile, Some(&def));
    if let Some(path) = &cycle {
        diags.push(blocking(
            "group_cycle",
            "group.sources",
            "err.group_cycle",
            &[("path", path.join(" -> "))],
        ));
    }
    let eval = evaluate_group(&def, profile);
    diags.extend(eval.invalid.iter().cloned());
    let mut seen = BTreeSet::new();
    diags.retain(|d| seen.insert((d.code.clone(), d.path.clone())));
    GroupCheck {
        def,
        diagnostics: diags,
    }
}

fn push_excluded(
    excluded: &mut Vec<ExcludedMember>,
    member_id: &str,
    name: &str,
    kind: &str,
    reason: &str,
    source_kind: &str,
    source_index: usize,
) {
    if excluded.iter().any(|e| e.member_id == member_id) {
        return;
    }
    excluded.push(ExcludedMember {
        member_id: member_id.to_owned(),
        name: name.to_owned(),
        kind: kind.to_owned(),
        reason: reason.to_owned(),
        source_kind: source_kind.to_owned(),
        source_index,
    });
}

fn matches_exclude(source: &MemberSource, record: &NodeRecord, compiled: Option<&Regex>) -> bool {
    match source {
        MemberSource::Region { region } => record.region == region.trim(),
        MemberSource::Keyword { keyword } => {
            let keyword = keyword.trim().to_lowercase();
            !keyword.is_empty() && record.name.to_lowercase().contains(&keyword)
        }
        MemberSource::Regex { .. } => compiled.is_some_and(|re| re.is_match(&record.name)),
        MemberSource::Providers { names } => record
            .provider
            .as_deref()
            .is_some_and(|provider| names.iter().any(|n| n.trim() == provider)),
        MemberSource::Hand { .. } => false,
    }
}

/// Evaluate membership in source order. Includes are deduplicated first, then
/// every exclude matcher is applied (explicit exclusion wins, even for nodes
/// added by a hand source). Diagnostics are returned for missing references,
/// unavailable members or empty results.
pub fn evaluate_group(def: &GroupDef, profile: &Profile) -> GroupEval {
    let mut eval = GroupEval::default();
    let mut included: Vec<GroupMember> = Vec::new();
    let mut included_records: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut zero_active_provider: Option<(String, ProviderStatus)> = None;
    let mut had_hand_entries = false;

    let active_nodes = || {
        profile
            .node_order
            .iter()
            .filter_map(|id| profile.nodes.get(id))
            .filter(|record| record.active())
    };

    for (index, source) in def.sources.iter().enumerate() {
        let mut matched = 0usize;
        match source {
            MemberSource::Hand { members } => {
                had_hand_entries = had_hand_entries || !members.is_empty();
                for raw in members {
                    let Some((kind, key)) = split_ref(raw.trim()) else {
                        eval.invalid.push(error(
                            "missing_reference",
                            format!("group.sources[{index}].members"),
                            "err.member_missing",
                            &[("name", raw.clone())],
                        ));
                        continue;
                    };
                    match kind {
                        "builtin" => {
                            if BUILTIN_MEMBERS.contains(&key) {
                                let member_id = format!("b:{key}");
                                matched += 1;
                                if seen.insert(member_id.clone()) {
                                    included.push(GroupMember {
                                        member_id,
                                        name: key.to_owned(),
                                        kind: "builtin".into(),
                                        region: String::new(),
                                        provider: None,
                                    });
                                }
                            } else {
                                eval.invalid.push(error(
                                    "missing_reference",
                                    format!("group.sources[{index}].members"),
                                    "err.member_missing",
                                    &[("name", key.to_owned())],
                                ));
                            }
                        }
                        "group" => {
                            if group_exists(profile, key, Some(&def.name))
                                || profile.groups.contains_key(key)
                            {
                                let member_id = format!("g:{key}");
                                matched += 1;
                                if seen.insert(member_id.clone()) {
                                    included.push(GroupMember {
                                        member_id,
                                        name: key.to_owned(),
                                        kind: "group".into(),
                                        region: String::new(),
                                        provider: None,
                                    });
                                }
                            } else {
                                eval.invalid.push(error(
                                    "missing_reference",
                                    format!("group.sources[{index}].members"),
                                    "err.member_missing",
                                    &[("name", key.to_owned())],
                                ));
                            }
                        }
                        "node" => match profile.nodes.get(key) {
                            Some(record) if record.active() => {
                                let member_id = format!("n:{}", record.node_id);
                                matched += 1;
                                if seen.insert(member_id.clone()) {
                                    included_records.insert(member_id.clone(), included.len());
                                    included.push(node_member(record));
                                }
                            }
                            Some(record) if record.disabled => {
                                push_excluded(
                                    &mut eval.excluded,
                                    &format!("n:{}", record.node_id),
                                    &record.name,
                                    "node",
                                    "disabled",
                                    "hand",
                                    index,
                                );
                            }
                            Some(record) if record.deleted => {
                                push_excluded(
                                    &mut eval.excluded,
                                    &format!("n:{}", record.node_id),
                                    &record.name,
                                    "node",
                                    "deleted",
                                    "hand",
                                    index,
                                );
                            }
                            Some(record) => {
                                push_excluded(
                                    &mut eval.excluded,
                                    &format!("n:{}", record.node_id),
                                    &record.name,
                                    "node",
                                    "missing",
                                    "hand",
                                    index,
                                );
                                eval.invalid.push(error(
                                    "missing_member",
                                    format!("group.sources[{index}].members"),
                                    "err.member_missing_absent",
                                    &[("name", record.name.clone())],
                                ));
                            }
                            None => {
                                eval.invalid.push(error(
                                    "missing_member",
                                    format!("group.sources[{index}].members"),
                                    "err.member_missing",
                                    &[("name", key.to_owned())],
                                ));
                            }
                        },
                        _ => {}
                    }
                }
            }
            MemberSource::Region { region } => {
                let code = region.trim();
                for record in active_nodes() {
                    if record.region == code {
                        matched += 1;
                        let member_id = format!("n:{}", record.node_id);
                        if seen.insert(member_id.clone()) {
                            included_records.insert(member_id.clone(), included.len());
                            included.push(node_member(record));
                        }
                    }
                }
            }
            MemberSource::Keyword { keyword } => {
                let keyword = keyword.trim().to_lowercase();
                if !keyword.is_empty() {
                    for record in active_nodes() {
                        if record.name.to_lowercase().contains(&keyword) {
                            matched += 1;
                            let member_id = format!("n:{}", record.node_id);
                            if seen.insert(member_id.clone()) {
                                included_records.insert(member_id.clone(), included.len());
                                included.push(node_member(record));
                            }
                        }
                    }
                }
            }
            MemberSource::Regex { pattern } => match Regex::compile(pattern) {
                Ok(regex) => {
                    for record in active_nodes() {
                        if regex.is_match(&record.name) {
                            matched += 1;
                            let member_id = format!("n:{}", record.node_id);
                            if seen.insert(member_id.clone()) {
                                included_records.insert(member_id.clone(), included.len());
                                included.push(node_member(record));
                            }
                        }
                    }
                }
                Err(err) => {
                    eval.invalid.push(error(
                        err.code,
                        format!("group.sources[{index}].pattern"),
                        &format!("err.{}", err.code),
                        &[
                            ("pos", err.position.to_string()),
                            ("max", MAX_PATTERN.length.to_string()),
                        ],
                    ));
                }
            },
            MemberSource::Providers { names } => {
                let mut wanted = BTreeSet::new();
                for name in names {
                    let name = name.trim();
                    if name.is_empty() {
                        continue;
                    }
                    wanted.insert(name.to_owned());
                    let status = profile
                        .providers
                        .get(name)
                        .map(|p| p.status)
                        .unwrap_or(ProviderStatus::Pending);
                    if status != ProviderStatus::Loaded && status != ProviderStatus::Empty {
                        zero_active_provider.get_or_insert((name.to_owned(), status));
                    }
                }
                let mut provider_matched = 0usize;
                for record in active_nodes() {
                    if record
                        .provider
                        .as_deref()
                        .is_some_and(|p| wanted.contains(p))
                    {
                        provider_matched += 1;
                        matched += 1;
                        let member_id = format!("n:{}", record.node_id);
                        if seen.insert(member_id.clone()) {
                            included_records.insert(member_id.clone(), included.len());
                            included.push(node_member(record));
                        }
                    }
                }
                if provider_matched == 0 {
                    zero_active_provider = zero_active_provider.or(None);
                }
            }
        }
        eval.source_stats.push(SourceStat {
            index,
            kind: source.kind().to_owned(),
            matched,
        });
    }

    // Apply explicit exclusion over the already-deduplicated includes.
    let mut exclude_sets: Vec<(usize, &MemberSource, Option<Regex>)> = Vec::new();
    for (index, exclude) in def.excludes.iter().enumerate() {
        let compiled = match exclude {
            MemberSource::Regex { pattern } => match Regex::compile(pattern) {
                Ok(regex) => Some(regex),
                Err(err) => {
                    eval.invalid.push(error(
                        err.code,
                        format!("group.excludes[{index}].pattern"),
                        &format!("err.{}", err.code),
                        &[
                            ("pos", err.position.to_string()),
                            ("max", MAX_PATTERN.length.to_string()),
                        ],
                    ));
                    continue;
                }
            },
            _ => None,
        };
        exclude_sets.push((index, exclude, compiled));
    }
    let mut final_members = Vec::new();
    let mut excluded_ids = BTreeSet::new();
    for member in included {
        let Some((kind, key)) = split_ref(&member.member_id) else {
            continue;
        };
        if kind != "node" {
            final_members.push(member);
            continue;
        }
        let Some(record) = profile.nodes.get(key) else {
            continue;
        };
        let mut hit: Option<usize> = None;
        for (index, exclude, compiled) in &exclude_sets {
            if matches_exclude(exclude, record, compiled.as_ref()) {
                hit = Some(*index);
                break;
            }
        }
        if let Some(index) = hit {
            excluded_ids.insert(member.member_id.clone());
            let source = &def.excludes[index];
            push_excluded(
                &mut eval.excluded,
                &member.member_id,
                &member.name,
                "node",
                "excluded",
                source.kind(),
                index,
            );
        } else {
            final_members.push(member);
        }
    }
    let _ = included_records;
    eval.members = final_members;

    if eval.members.is_empty() {
        let reason: &str = if included_is_empty(&eval.excluded, &def.sources) {
            if let Some((provider, status)) = &zero_active_provider {
                let active_count = profile
                    .nodes
                    .values()
                    .filter(|r| r.active() && r.provider.as_deref() == Some(provider.as_str()))
                    .count();
                if active_count == 0 {
                    match status {
                        ProviderStatus::Pending => "provider_not_loaded",
                        ProviderStatus::Failed => "provider_failed",
                        ProviderStatus::Empty => "provider_empty",
                        ProviderStatus::Loaded => "no_matching_members",
                    }
                } else {
                    "no_matching_members"
                }
            } else if def.sources.is_empty() {
                "no_sources"
            } else if had_hand_entries && eval.excluded.iter().any(|e| e.source_kind == "hand") {
                "members_unavailable"
            } else {
                "no_matching_members"
            }
        } else {
            "all_excluded"
        };
        eval.empty_reason = Some(reason.to_owned());
        let (code, key) = match reason {
            "provider_not_loaded" => (
                "group_empty_provider_not_loaded",
                "err.group_empty.provider_not_loaded",
            ),
            "provider_failed" => (
                "group_empty_provider_failed",
                "err.group_empty.provider_failed",
            ),
            "provider_empty" => (
                "group_empty_provider_empty",
                "err.group_empty.provider_empty",
            ),
            "all_excluded" => ("group_empty", "err.group_empty.all_excluded"),
            "members_unavailable" => ("group_empty", "err.group_empty.members_unavailable"),
            "no_sources" => ("group_empty", "err.group_empty.no_sources"),
            _ => ("group_empty", "err.group_empty.no_matching_members"),
        };
        if reason == "provider_not_loaded" {
            // Pending providers are a transient, reviewable state rather than
            // a validation error: the group definition itself is valid.
            eval.invalid.push(warning(code, "group.members", key, &[]));
        } else {
            eval.invalid.push(error(code, "group.members", key, &[]));
        }
    }
    included_ids_unused(&excluded_ids);
    eval.invalid
        .sort_unstable_by_key(|a| (a.code.clone(), a.path.clone()));
    eval.invalid
        .dedup_by(|a, b| a.code == b.code && a.path == b.path);
    eval
}

fn included_ids_unused(_set: &BTreeSet<String>) {}

/// `included` was empty iff every live included member got excluded and there
/// are no remaining final members while no member is recorded as excluded by
/// an exclude matcher. Distinguish exclusion-driven emptiness from
/// no-match/unavailable emptiness via the source stats and explicit excludes.
fn included_is_empty(excluded: &[ExcludedMember], sources: &[MemberSource]) -> bool {
    let source_excluded = excluded.iter().any(|e| e.reason == "excluded");
    if source_excluded {
        return sources.is_empty();
    }
    // No explicit exclusion hit: tracks whether anything matched is derived by
    // callers through the source stats; this helper receives only the absence
    // of exclusion hits, so treat as empty-include unless excluded entries came
    // from hand sources (also empty-include).
    true
}

fn node_member(record: &NodeRecord) -> GroupMember {
    GroupMember {
        member_id: format!("n:{}", record.node_id),
        name: record.name.clone(),
        kind: "node".into(),
        region: record.region.clone(),
        provider: record.provider.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_detection_reports_full_path() {
        let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
        edges.insert("A".into(), vec!["B".into()]);
        edges.insert("B".into(), vec!["C".into()]);
        edges.insert("C".into(), vec!["A".into()]);
        let cycle = find_cycle(&edges).unwrap();
        assert_eq!(cycle, vec!["A", "B", "C", "A"]);
        edges.insert("C".into(), vec!["D".into()]);
        edges.insert("D".into(), vec![]);
        assert!(find_cycle(&edges).is_none());
    }

    #[test]
    fn self_cycle_reports_repeated_name() {
        let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
        edges.insert("A".into(), vec!["A".into()]);
        assert_eq!(find_cycle(&edges).unwrap(), vec!["A", "A"]);
    }

    #[test]
    fn capability_table_matches_group_kind() {
        let select = capabilities("select");
        assert!(select.iter().all(|c| !c.applicable));
        let url_test = capabilities("url-test");
        assert!(
            url_test
                .iter()
                .find(|c| c.field == "tolerance")
                .unwrap()
                .applicable
        );
        assert!(
            !url_test
                .iter()
                .find(|c| c.field == "strategy")
                .unwrap()
                .applicable
        );
        let lb = capabilities("load-balance");
        assert!(
            lb.iter()
                .find(|c| c.field == "strategy")
                .unwrap()
                .applicable
        );
        assert!(
            !lb.iter()
                .find(|c| c.field == "tolerance")
                .unwrap()
                .applicable
        );
    }
}
