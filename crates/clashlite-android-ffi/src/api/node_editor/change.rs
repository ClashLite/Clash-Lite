//! Translate explicit edits to the same plans used by the desktop editor.
//! Existing documents and credentials stay in the service process.
use super::Result;
use clashlite::features::nodes::{self, LocalRule, localnode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::api) enum Change {
    Node {
        id: Option<String>,
        name: String,
        protocol: String,
        fields: BTreeMap<String, Value>,
    },
    Duplicate {
        id: String,
    },
    Transition {
        id: String,
        state: String,
    },
    Delete {
        id: String,
        replacement: Option<String>,
    },
    Group {
        original: Option<String>,
        group: Value,
    },
    GroupDuplicate {
        name: String,
    },
    GroupDelete {
        name: String,
    },
    Rule {
        index: Option<usize>,
        rule: LocalRule,
    },
    RuleDelete {
        index: usize,
    },
    RuleMove {
        index: usize,
        up: bool,
    },
    Bulk {
        filter: String,
        query: Option<String>,
        ids: Option<Vec<String>>,
        operation: String,
        value: Option<String>,
        find: Option<String>,
        replacement: Option<String>,
    },
}

impl Change {
    pub(super) fn plan(self, profile: &str, revision: u64) -> Result<Value> {
        let (intent, mut payload) = match self {
            Self::Node {
                id,
                name,
                protocol,
                fields,
            } => {
                let editing = id.is_some();
                let mut node = json!({"name":name.trim()});
                let specs = localnode::fields_for(&protocol).ok_or("invalid")?;
                for (key, value) in fields {
                    let spec = specs.iter().find(|s| s.key == key).ok_or("invalid")?;
                    if (spec.secret || spec.input == "password" || spec.key == "username")
                        && (value.is_null()
                            || value
                                .as_str()
                                .is_some_and(|s| s.is_empty() || s == localnode::MASK))
                    {
                        if editing {
                            continue;
                        }
                        return Err("invalid");
                    }
                    if !(value.is_string()
                        || value.is_boolean()
                        || value.is_number()
                        || editing && value.is_null())
                    {
                        return Err("invalid");
                    }
                    node[key] = value;
                }
                if let Some(id) = id {
                    let current = nodes::panel(nodes::Pane::Node(&id), 0, "")?;
                    if current["kind"] != protocol {
                        node["type"] = protocol.into();
                    }
                    ("local_edit", json!({"node_id":id,"patch":node}))
                } else {
                    node["type"] = protocol.into();
                    ("local_add", json!({"node":node}))
                }
            }
            Self::Duplicate { id } => ("local_duplicate", json!({"node_id":id})),
            Self::Transition { id, state }
                if matches!(state.as_str(), "restore" | "enable" | "disable" | "reset") =>
            {
                ("local_transition", json!({"node_id":id,"transition":state}))
            }
            Self::Delete { id, replacement } => {
                let mut payload = json!({"node_id":id});
                if let Some(other) = replacement {
                    payload["replacement_node_id"] = other.into();
                }
                ("node_delete", payload)
            }
            Self::Group { original, group } if group.is_object() => {
                let mut payload = json!({"group":group});
                if let Some(old) = original {
                    payload["old_name"] = old.into();
                }
                ("group_save", payload)
            }
            Self::GroupDuplicate { name } => ("group_duplicate", json!({"name":name})),
            Self::GroupDelete { name } => ("group_delete", json!({"name":name})),
            Self::Rule { .. } | Self::RuleDelete { .. } | Self::RuleMove { .. } => {
                let mut rules = nodes::rules(revision, profile)?;
                self.update_rule(&mut rules)?;
                ("rules_save", json!({"rules":rules}))
            }
            Self::Bulk {
                filter,
                query,
                ids,
                operation,
                value,
                find,
                replacement,
            } => {
                let filter = match filter.as_str() {
                    "all" => json!({"kind":"all"}),
                    "keyword" | "provider" | "region" | "regex" => json!({"kind":filter,
                        "value":query.filter(|q|!q.trim().is_empty()).ok_or("invalid")?}),
                    "node_ids" => {
                        json!({"kind":filter,"value":ids.filter(|v|!v.is_empty()).ok_or("invalid")?})
                    }
                    _ => return Err("invalid"),
                };
                let op = match operation.as_str() {
                    "prefix" | "suffix" => {
                        json!({"kind":operation,"value":value.ok_or("invalid")?})
                    }
                    "rename_literal" => json!({"kind":operation,"find":find.ok_or("invalid")?,
                        "replace":value.unwrap_or_default()}),
                    "disable" | "enable" | "restore" | "delete" => json!({"kind":operation}),
                    _ => return Err("invalid"),
                };
                let mut payload = json!({"filter":filter,"op":op});
                if let Some(id) = replacement {
                    payload["replacement_node_id"] = id.into();
                }
                ("bulk_apply", payload)
            }
            _ => return Err("invalid"),
        };
        payload["profile_id"] = profile.into();
        Ok(json!({"intent":intent,"payload":payload}))
    }

    fn update_rule(self, rules: &mut Vec<LocalRule>) -> Result<()> {
        match self {
            Self::Rule { index: None, rule } => rules.push(rule),
            Self::Rule {
                index: Some(i),
                rule,
            } => *rules.get_mut(i).ok_or("stale")? = rule,
            Self::RuleDelete { index } if index < rules.len() => {
                rules.remove(index);
            }
            Self::RuleMove { index, up } if index < rules.len() => {
                let next = if up {
                    index.checked_sub(1)
                } else {
                    Some(index + 1)
                };
                let next = next.filter(|i| *i < rules.len()).ok_or("invalid")?;
                rules.swap(index, next);
            }
            _ => return Err("stale"),
        }
        Ok(())
    }
}
