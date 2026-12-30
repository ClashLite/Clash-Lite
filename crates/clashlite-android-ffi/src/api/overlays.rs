//! Android only sends one edit. The desktop service owns the rest of the profile,
//! including the original YAML, provider credentials and rollback transaction.
use super::{Result, card, projected_page, send};
use clashlite::{
    proxy::Snapshot,
    routing::{self, MatchSource, Routes, editor},
    service::{Message, Phase, Status},
    session,
};
use serde::Deserialize;
use serde_json::{Value, json};

mod edit;
#[cfg(test)]
mod tests;

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Section {
    Group,
    Chain,
    Rule,
    Set,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Scope {
    Members,
    Entry,
    Hop,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    List {
        section: Section,
        offset: usize,
        search: String,
    },
    Read {
        version: u64,
        section: Section,
        index: usize,
    },
    Candidates {
        version: u64,
        scope: Scope,
        exclude: String,
        search: String,
        offset: usize,
    },
    Match {
        input: String,
    },
    Export {
        version: u64,
        offset: usize,
    },
    Apply {
        version: u64,
        change: edit::Change,
    },
}

pub(super) fn set_in_use(rules: &[routing::Custom], name: &str) -> bool {
    rules
        .iter()
        .any(|r| r.kind == "RULE-SET" && r.value == name)
}

fn missing_groups(status: &Status) -> &'static str {
    match status.phase {
        Phase::Running | Phase::Starting => "busy",
        _ => "offline",
    }
}

pub(super) fn handle(status: &Status, id: &str, version: u64, command: Command) -> Result<Value> {
    let profile = card(status, id)?;
    if !profile.active {
        return Err("profile");
    }
    let routes = &profile.routes;
    let check = |v: u64| check_version(status, version, v);
    match command {
        Command::List {
            section,
            offset,
            search,
        } => {
            let mut result = list(routes, section, offset, &search);
            result["version"] = version.into();
            result["kinds"] = match section {
                Section::Group => json!(routing::GROUP_KINDS),
                Section::Rule => json!(routing::KINDS),
                Section::Set => json!(routing::BEHAVIORS),
                Section::Chain => json!([]),
            };
            if section == Section::Set {
                result["formats"] = json!(routing::FORMATS);
            }
            if section == Section::Group {
                result["test_url"] = json!(routing::TEST_URL);
            }
            result["max_hops"] = routing::MAX_CHAIN_HOPS.into();
            Ok(result)
        }
        Command::Read {
            version,
            section,
            index,
        } => {
            check(version)?;
            read(routes, section, index)
        }
        Command::Candidates {
            version,
            scope,
            exclude,
            search,
            offset,
        } => {
            check(version)?;
            let snapshot = session::groups().ok_or_else(|| missing_groups(status))?;
            Ok(candidates(
                routes, &snapshot, scope, &exclude, &search, offset,
            ))
        }
        Command::Match { input } => super::policies::read(version, |view| {
            Ok(matched(routes, &view.rules.items, &input))
        }),
        Command::Export { version, offset } => {
            check(version)?;
            Ok(projected_page(routes.custom.iter(), offset, |r| {
                json!(routing::export_custom_rules(std::slice::from_ref(r)))
            }))
        }
        Command::Apply { version, change } => {
            check(version)?;
            let snapshot = session::groups();
            let op = match edit::prepare(profile, change, snapshot.as_deref()) {
                Ok(op) => op,
                Err(edit::Issue::Code("offline")) => return Err(missing_groups(status)),
                Err(edit::Issue::Code(c)) => return Err(c),
                Err(edit::Issue::Line(n)) => return Ok(json!({"line":n})),
                Err(edit::Issue::Message(message)) => return Ok(json!({"issue":message})),
            };
            let mut response = send(Message::MobileCatalog(version, op));
            response["version"] = version.into();
            Ok(response)
        }
    }
}

fn check_version(status: &Status, actual: u64, expected: u64) -> Result<()> {
    if status.library.busy {
        Err("busy")
    } else if actual != expected {
        Err("stale")
    } else {
        Ok(())
    }
}

fn list(routes: &Routes, section: Section, offset: usize, search: &str) -> Value {
    let q = search.trim().to_lowercase();
    let contains = |value: &str| q.is_empty() || value.to_lowercase().contains(&q);
    let (mut page, total) = match section {
        Section::Group => (
            projected_page(
                routes
                    .groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| contains(&g.name) || contains(&g.kind)),
                offset,
                |(i, g)| json!({"index":i,"name":g.name,"kind":g.kind,"size":g.members.len()}),
            ),
            routes.groups.len(),
        ),
        Section::Chain => (
            projected_page(
                routes
                    .chains
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| contains(&c.name) || c.hops.iter().any(|h| contains(h))),
                offset,
                |(i, c)| {
                    // 展示列表只取入口和出口。完整路径仍在打开编辑器后按需读取。
                    json!({"index":i,"name":c.name,"size":c.hops.len(),
                        "entry":c.hops.first(), "exit":c.hops.last()})
                },
            ),
            routes.chains.len(),
        ),
        Section::Rule => (
            projected_page(
                routes.custom.iter().enumerate().filter(|(_, r)| {
                    contains(&r.value) || contains(&r.kind) || contains(&r.target)
                }),
                offset,
                |(i, r)| json!({"index":i,"name":r.value,"kind":r.kind,"target":r.target}),
            ),
            routes.custom.len(),
        ),
        Section::Set => (
            projected_page(
                routes.rule_sets.iter().enumerate().filter(|(_, s)| {
                    contains(&s.name) || contains(&s.behavior) || contains(&s.format)
                }),
                offset,
                |(i, s)| json!({"index":i,"name":s.name,"kind":s.behavior,"format":s.format}),
            ),
            routes.rule_sets.len(),
        ),
    };
    page["total"] = total.into();
    page
}

fn read(routes: &Routes, section: Section, index: usize) -> Result<Value> {
    let value = match section {
        Section::Group => json!(routes.groups.get(index).ok_or("stale")?),
        Section::Chain => json!(routes.chains.get(index).ok_or("stale")?),
        Section::Rule => json!(routes.custom.get(index).ok_or("stale")?),
        Section::Set => json!(routes.rule_sets.get(index).ok_or("stale")?),
    };
    let mut result = json!({"value":value});
    if matches!(section, Section::Group | Section::Chain) {
        let name = result["value"]["name"].as_str().ok_or("stale")?;
        let removal = editor::Removal::plan(name, &routes.custom, &routes.groups, &routes.chains);
        let refs = removal.references;
        result["impact"] = json!({"rules":refs.rules,"groups":refs.groups,"chains":refs.chains,
            "blocked":removal.blocked_by(routes)});
    }
    Ok(result)
}

fn candidates(
    routes: &Routes,
    snapshot: &Snapshot,
    scope: Scope,
    exclude: &str,
    search: &str,
    offset: usize,
) -> Value {
    let (nodes, mut entries) =
        editor::chain_candidates(snapshot, &routes.groups, &routes.chains, exclude);
    if scope == Scope::Hop {
        entries.clear();
    }
    if scope == Scope::Members {
        entries.extend(["DIRECT".to_owned(), "REJECT".to_owned()]);
    }
    let q = search.trim().to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let choices = entries.iter().chain(nodes.iter()).filter(|n| {
        n.as_str() != exclude
            && (q.is_empty() || n.to_lowercase().contains(&q))
            && seen.insert(n.as_str())
    });
    super::page(choices, offset)
}

fn matched(routes: &Routes, rules: &[routing::Rule], input: &str) -> Value {
    let Some(hit) = routing::match_rule(input, routes, rules) else {
        return json!({"hit":false});
    };
    let source = match hit.source {
        MatchSource::Site => "site",
        MatchSource::Custom => "custom",
        MatchSource::Profile => "profile",
    };
    json!({"hit":true,"source":source,"line":hit.line,"target":hit.target,"dynamic":hit.saw_dynamic})
}
