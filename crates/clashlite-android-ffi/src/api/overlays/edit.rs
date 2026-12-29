use super::Section;
use clashlite::{
    proxy::Snapshot,
    routing::{
        self, BatchRulesError, Chain, Custom, Group, RuleSet,
        editor::{self, Definitions},
    },
    subscriptions::{Card, Operation},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::api) enum Change {
    Group {
        index: Option<usize>,
        value: Group,
    },
    Chain {
        index: Option<usize>,
        value: Chain,
    },
    Rule {
        index: Option<usize>,
        value: Custom,
    },
    Set {
        index: Option<usize>,
        value: RuleSet,
    },
    Move {
        section: Section,
        index: usize,
        to: usize,
    },
    Delete {
        section: Section,
        index: usize,
    },
    Append {
        input: String,
    },
}

#[derive(Debug, PartialEq)]
pub(super) enum Issue {
    Code(&'static str),
    Line(usize),
    Message(String),
}
type Result<T> = std::result::Result<T, Issue>;
const STALE: Issue = Issue::Code("stale");
const INVALID: Issue = Issue::Code("invalid");
const USED: Issue = Issue::Code("overlay_used");

fn replace<T>(rows: &mut Vec<T>, index: Option<usize>, value: T) -> Result<Option<T>> {
    if let Some(i) = index {
        Ok(Some(std::mem::replace(
            rows.get_mut(i).ok_or(STALE)?,
            value,
        )))
    } else {
        rows.push(value);
        Ok(None)
    }
}
fn move_to<T>(rows: &mut Vec<T>, from: usize, to: usize) -> Result<()> {
    if from >= rows.len() || to >= rows.len() {
        return Err(STALE);
    }
    let item = rows.remove(from);
    rows.insert(to, item);
    Ok(())
}
fn remove<T>(rows: &mut Vec<T>, index: usize) -> Result<T> {
    if index >= rows.len() {
        return Err(STALE);
    }
    Ok(rows.remove(index))
}

pub(super) fn prepare(
    profile: &Card,
    change: Change,
    snapshot: Option<&Snapshot>,
) -> Result<Operation> {
    if !profile.active {
        return Err(STALE);
    }
    let routes = &profile.routes;
    let mut rules = routes.custom.clone();
    let mut rule_sets = routes.rule_sets.clone();
    let mut groups = routes.groups.clone();
    let mut chains = routes.chains.clone();
    let lists = Definitions {
        groups: &routes.groups,
        chains: &routes.chains,
    };
    let protected = |name: &str| routes.has_external_reference(name);
    match change {
        Change::Group { index, value } => {
            if !routing::GROUP_KINDS.contains(&value.kind.as_str()) {
                return Err(INVALID);
            }
            let group = editor::validate_group_draft(
                &value.name,
                &value.kind,
                &value.members,
                &value.url,
                &value.interval.to_string(),
                &lists,
                index,
                snapshot.ok_or(Issue::Code("offline"))?,
            )
            .map_err(|err| Issue::Message(err.message().to_owned()))?;
            let name = group.name.clone();
            if let Some(old) = replace(&mut groups, index, group)? {
                if old.name != name && protected(&old.name) {
                    return Err(USED);
                }
                editor::rename_references(&mut rules, &mut groups, &mut chains, &old.name, &name);
            }
        }
        Change::Chain { index, value } => {
            let chain = editor::validate_chain_draft(
                &value.name,
                &value.hops,
                &lists,
                index,
                snapshot.ok_or(Issue::Code("offline"))?,
            )
            .map_err(|err| Issue::Message(err.message()))?;
            let name = chain.name.clone();
            if let Some(old) = replace(&mut chains, index, chain)? {
                if old.name != name && protected(&old.name) {
                    return Err(USED);
                }
                editor::rename_references(&mut rules, &mut groups, &mut chains, &old.name, &name);
            }
        }
        Change::Rule { index, mut value } => {
            value.value = value.value.trim().to_owned();
            if !routing::KINDS.contains(&value.kind.as_str())
                || !routing::valid_field(&value.value)
                || !routing::valid_field(&value.target)
            {
                return Err(INVALID);
            }
            replace(&mut rules, index, value)?;
        }
        Change::Set { index, mut value } => {
            value.name = value.name.trim().to_owned();
            value.url = value.url.trim().to_owned();
            if !value.valid_definition()
                || rule_sets
                    .iter()
                    .enumerate()
                    .any(|(i, s)| Some(i) != index && s.name == value.name)
            {
                return Err(Issue::Code("overlay_set"));
            }
            let name = value.name.clone();
            if let Some(old) = replace(&mut rule_sets, index, value)? {
                for rule in &mut rules {
                    if rule.kind == "RULE-SET" && rule.value == old.name {
                        rule.value.clone_from(&name);
                    }
                }
            }
        }
        Change::Append { input } => {
            let batch = routing::parse_custom_rules_batch(&input).map_err(|e| match e {
                BatchRulesError::Line(n) => Issue::Line(n),
                BatchRulesError::Empty => INVALID,
            })?;
            rules.extend(batch);
        }
        Change::Move { section, index, to } => match section {
            Section::Rule => move_to(&mut rules, index, to)?,
            Section::Set => move_to(&mut rule_sets, index, to)?,
            Section::Group => move_to(&mut groups, index, to)?,
            Section::Chain => move_to(&mut chains, index, to)?,
        },
        Change::Delete { section, index } => match section {
            Section::Rule => {
                remove(&mut rules, index)?;
            }
            Section::Set => {
                let set = remove(&mut rule_sets, index)?;
                if rules
                    .iter()
                    .any(|r| r.kind == "RULE-SET" && r.value == set.name)
                {
                    return Err(USED);
                }
            }
            Section::Group | Section::Chain => {
                let name = if section == Section::Group {
                    &groups.get(index).ok_or(STALE)?.name
                } else {
                    &chains.get(index).ok_or(STALE)?.name
                };
                let removal = editor::Removal::plan(name, &rules, &groups, &chains);
                if removal.blocked_by(routes) {
                    return Err(USED);
                }
                removal.apply(&mut rules, &mut groups, &mut chains);
            }
        },
    }
    Ok(Operation::Custom {
        id: profile.id,
        rules,
        rule_sets,
        groups,
        chains,
    })
}
