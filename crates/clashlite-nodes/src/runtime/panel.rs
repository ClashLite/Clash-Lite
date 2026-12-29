//! Bounded editor views for native frontends. A normal refresh must not
//! serialize every custom profile, the composed documents or server secrets.
use super::*;

const PAGE: usize = 20;

pub enum Pane<'a> {
    Profiles,
    Nodes,
    Groups,
    Members(&'a str),
    Rules,
    Node(&'a str),
    Group(&'a str),
}

fn page<T>(items: impl Iterator<Item = T>, offset: usize, project: impl Fn(T) -> Value) -> Value {
    let mut rows = Vec::new();
    let mut count = 0;
    let mut bytes = 0;
    for item in items {
        count += 1;
        if count <= offset || rows.len() >= PAGE || bytes > 40 * 1024 {
            continue;
        }
        let row = project(item);
        bytes += row.to_string().len();
        rows.push(row);
    }
    json!({"rows":rows,"count":count})
}

impl Runtime {
    /// The panel runs in an isolated process. Release pending editor-only
    /// payloads and stop outstanding probes when its owner goes away.
    pub fn close_panel(&mut self) {
        self.previews.clear();
        for batch in &self.batches {
            if batch.status == "running" {
                batch.cancel.store(true, Ordering::Release);
            }
        }
    }

    pub fn panel_identity(&self) -> (u64, Option<&str>) {
        (
            self.state.global_revision,
            self.state.active_profile.as_deref(),
        )
    }

    pub fn panel(
        &mut self,
        pane: Pane<'_>,
        offset: usize,
        query: &str,
    ) -> Result<Value, &'static str> {
        if self.load_error.is_some() || !self.initialized {
            return Err("storage");
        }
        self.drain_batches();
        let (revision, current) = self.panel_identity();
        let profile = current.and_then(|id| self.state.profiles.get(id));
        let query = query.trim().to_lowercase();
        let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
        let mut result = match pane {
            Pane::Profiles => {
                let mut labels = page(
                    self.state.profiles.values().filter(|p| matches(&p.name)),
                    offset,
                    |p| json!({"id":p.profile_id,"name":p.name,"nodes":p.nodes.len(),"groups":p.groups.len()}),
                );
                labels["protocols"] = json!(localnode::NODE_KINDS);
                labels["group_kinds"] = json!(GROUP_KINDS);
                labels["strategies"] = json!(STRATEGIES);
                labels["rules"] = json!(localnode::RULE_KINDS);
                labels["delay_max"] = json!(MAX_DELAY_NODES);
                labels
            }
            selected => {
                let p = profile.ok_or("profile")?;
                match selected {
                    Pane::Nodes => page(
                        p.node_order
                            .iter()
                            .filter_map(|id| p.nodes.get(id))
                            .filter(|n| matches(&n.name) || matches(&n.kind) || matches(&n.region)),
                        offset,
                        |n| {
                            let delay = p.delay_results.get(&n.node_id).filter(|d| {
                                d.profile_id == p.profile_id
                                    && d.source_revision == p.source_revision
                                    && d.module_revision == p.module_revision
                            });
                            json!({"id":n.node_id,"name":n.name,"kind":n.kind,"region":n.region,"origin":n.origin,
                            "active":n.active(),"disabled":n.disabled,"deleted":n.deleted,"present":n.present,
                            "modified":p.local.edits.contains_key(&n.node_id),
                            "delay":delay.and_then(|d|d.delay_ms),"probe":delay.map(|d|&d.status)})
                        },
                    ),
                    Pane::Groups => {
                        let managed = p
                            .group_order
                            .iter()
                            .filter_map(|key| p.groups.get(key))
                            .map(|group| (group.name.as_str(), group.kind.as_str(), true));
                        let others = group::unmanaged_groups(p);
                        let previous = others.iter().map(|(name, _)| (name.as_str(), "", false));
                        page(
                            managed.chain(previous).filter(|(name, _, _)| matches(name)),
                            offset,
                            |(name, kind, editable)| {
                                json!({"name":name,"kind":kind,"editable":editable,
                                "selected":p.selections.get(name).map(|s|&s.member_name)})
                            },
                        )
                    }
                    Pane::Members(name) => {
                        let definition = p.groups.get(name).ok_or("invalid")?;
                        let group = group::evaluate_group(definition, p);
                        let mut members = page(
                            group.members.iter().filter(|m| matches(&m.name)),
                            offset,
                            |m| json!({"id":m.member_id,"name":m.name,"kind":m.kind}),
                        );
                        members["selected"] = json!(p.selections.get(name).map(|s| &s.member_id));
                        members["excluded"] = group.excluded.len().into();
                        members
                    }
                    Pane::Rules => page(
                        p.local_rules.iter().enumerate().filter(|(_, r)| {
                            matches(&r.kind)
                                || matches(&r.value)
                                || localnode::rule_target_name(p, &r.target)
                                    .is_some_and(|s| matches(&s))
                        }),
                        offset,
                        |(index, r)| {
                            json!({"index":index,"kind":r.kind,"value":r.value,
                          "target":localnode::rule_target_name(p,&r.target).unwrap_or_else(||r.target.clone())})
                        },
                    ),
                    Pane::Node(id) => {
                        let node = p.nodes.get(id).ok_or("stale")?;
                        let mut fields = Map::new();
                        let mut set = Vec::new();
                        for spec in localnode::fields_for(&node.kind).unwrap_or_default() {
                            let Some(value) = node.object.get(spec.key) else {
                                continue;
                            };
                            if spec.secret || spec.input == "password" || spec.key == "username" {
                                set.push(spec.key);
                            } else if value.is_boolean() || value.is_string() || value.is_number() {
                                fields.insert(spec.key.to_owned(), value.clone());
                            }
                        }
                        json!({"id":id,"name":node.name,"kind":node.kind,"fields":fields,"set":set})
                    }
                    Pane::Group(name) => {
                        let mut group = p.groups.get(name).ok_or("stale")?.clone();
                        for source in group.sources.iter_mut().chain(group.excludes.iter_mut()) {
                            if let super::super::model::MemberSource::Hand { members } = source {
                                for member in members {
                                    if let Some(name) = localnode::rule_target_name(p, member) {
                                        *member = name;
                                    }
                                }
                            }
                        }
                        json!({"group":group})
                    }
                    Pane::Profiles => unreachable!(),
                }
            }
        };
        result["revision"] = revision.into();
        result["profile"] = json!(current);
        if let Some(p) = profile {
            result["name"] = p.name.clone().into();
            result["node_count"] = p.nodes.len().into();
            result["group_count"] = p.groups.len().into();
            result["rule_count"] = p.local_rules.len().into();
            result["publishable"] =
                (!p.providers.is_empty() || p.nodes.values().any(|n| n.active())).into();
            result["undo"] = json!(
                self.last_delete_undo
                    .as_ref()
                    .filter(|d| d.profile_id == p.profile_id)
                    .map(|d| &d.label)
            );
            if let Some(batch) = self.batches.iter().rev().find(|b| {
                b.profile_id == p.profile_id
                    && b.source_revision == p.source_revision
                    && b.module_revision == p.module_revision
            }) {
                result["batch"] = json!({"id":batch.batch_id,"status":batch.status,"total":batch.total,"done":batch.done});
            }
        }
        Ok(result)
    }

    pub fn panel_rules(&self) -> Option<Vec<LocalRule>> {
        Some(
            self.state
                .profiles
                .get(self.state.active_profile.as_ref()?)?
                .local_rules
                .clone(),
        )
    }
}
