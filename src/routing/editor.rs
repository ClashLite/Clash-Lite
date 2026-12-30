//! Shared editing rules for the desktop and Android group and chain editors.
//! The service still applies the complete overlay and checks it with Concord before saving.
use super::{Chain, Custom, GROUP_KINDS, Group, MAX_CHAIN_HOPS, valid_field};
use crate::i18n::t;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
pub struct Definitions<'a> {
    pub groups: &'a [Group],
    pub chains: &'a [Chain],
}

/// Rewrite only editable overlays. App, site, smart and original rule targets
/// live outside Operation::Custom and must be changed explicitly by their owner.
pub fn rename_references(
    rules: &mut [Custom],
    groups: &mut [Group],
    chains: &mut [Chain],
    old: &str,
    new: &str,
) {
    if old == new {
        return;
    }
    for target in rules
        .iter_mut()
        .map(|r| &mut r.target)
        .chain(groups.iter_mut().flat_map(|g| &mut g.members))
        .chain(chains.iter_mut().flat_map(|c| &mut c.hops))
    {
        if target == old {
            new.clone_into(target);
        }
    }
}

mod removal;
pub use removal::{References, Removal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupField {
    Name,
    Members,
    Url,
    Interval,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupValidationError {
    NameEmpty,
    NameInvalid,
    NameConflict,
    MembersEmpty,
    InvalidMember,
    SelfReference,
    Cycle,
    UrlInvalid,
    IntervalInvalid,
}

impl GroupValidationError {
    pub fn field(&self) -> GroupField {
        match self {
            Self::NameEmpty | Self::NameInvalid | Self::NameConflict => GroupField::Name,
            Self::MembersEmpty | Self::InvalidMember | Self::SelfReference | Self::Cycle => {
                GroupField::Members
            }
            Self::UrlInvalid => GroupField::Url,
            Self::IntervalInvalid => GroupField::Interval,
        }
    }

    pub fn message(&self) -> &'static str {
        let ct = &t().custom;
        match self {
            Self::NameEmpty => ct.group_name_empty,
            Self::NameInvalid => ct.group_name_invalid,
            Self::NameConflict => ct.group_name_conflict,
            Self::MembersEmpty => ct.group_members_empty,
            Self::InvalidMember => ct.group_member_invalid,
            Self::SelfReference | Self::Cycle => ct.group_cycle_error,
            Self::UrlInvalid => ct.group_url_invalid,
            Self::IntervalInvalid => ct.group_interval_invalid,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn validate_group_draft(
    raw_name: &str,
    kind: &str,
    raw_members: &[String],
    raw_url: &str,
    raw_interval: &str,
    lists: &Definitions<'_>,
    editing: Option<usize>,
    snapshot: &crate::proxy::Snapshot,
) -> Result<Group, GroupValidationError> {
    let name = raw_name.trim();
    if name.is_empty() {
        return Err(GroupValidationError::NameEmpty);
    }
    if !valid_field(name)
        || matches!(
            name,
            "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
        )
    {
        return Err(GroupValidationError::NameInvalid);
    }
    let old_name = editing
        .and_then(|idx| lists.groups.get(idx))
        .map(|g| g.name.as_str());
    let conflicts_custom = lists
        .groups
        .iter()
        .enumerate()
        .any(|(idx, g)| Some(idx) != editing && g.name == name);
    let conflicts_chain = lists.chains.iter().any(|ch| ch.name == name);
    let conflicts_snapshot = old_name != Some(name)
        && (snapshot.nodes.contains_key(name)
            || snapshot
                .groups
                .iter()
                .any(|g| g.name == name && !lists.groups.iter().any(|lg| lg.name == g.name)));
    if conflicts_custom || conflicts_chain || conflicts_snapshot {
        return Err(GroupValidationError::NameConflict);
    }

    let members: Vec<String> = raw_members
        .iter()
        .map(|m| m.trim())
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        .collect();
    if members.is_empty() {
        return Err(GroupValidationError::MembersEmpty);
    }
    if members.iter().any(|m| {
        snapshot
            .nodes
            .get(m)
            .is_some_and(crate::proxy::Node::is_internal_policy)
    }) {
        return Err(GroupValidationError::InvalidMember);
    }
    if members
        .iter()
        .any(|m| m == name || old_name == Some(m.as_str()))
    {
        return Err(GroupValidationError::SelfReference);
    }
    if creates_cycle(name, old_name, &members, lists, snapshot, editing, None) {
        return Err(GroupValidationError::Cycle);
    }

    let url = raw_url.trim();
    let interval = if kind != "select" {
        if !url.is_empty()
            && url::Url::parse(url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
                .is_none()
        {
            return Err(GroupValidationError::UrlInvalid);
        }
        let parsed: u32 = raw_interval
            .trim()
            .parse()
            .map_err(|_| GroupValidationError::IntervalInvalid)?;
        if !(30..=86400).contains(&parsed) {
            return Err(GroupValidationError::IntervalInvalid);
        }
        parsed
    } else {
        raw_interval.trim().parse().unwrap_or(300).clamp(30, 86400)
    };

    Ok(Group {
        name: name.to_owned(),
        kind: if GROUP_KINDS.contains(&kind) {
            kind.to_owned()
        } else {
            GROUP_KINDS[0].to_owned()
        },
        members,
        url: url.to_owned(),
        interval,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainValidationError {
    NameEmpty,
    NameInvalid,
    NameConflict,
    TooFewHops,
    TooManyHops,
    EmptyHop(usize),
    DuplicateHop(usize),
    NonConcreteHop(usize),
    Cycle(usize),
}

impl ChainValidationError {
    pub fn message(&self) -> String {
        let ct = &t().custom;
        match self {
            Self::NameEmpty => ct.chain_name_empty.to_owned(),
            Self::NameInvalid => ct.chain_name_invalid.to_owned(),
            Self::NameConflict => ct.chain_name_conflict.to_owned(),
            Self::TooFewHops => ct.chain_need_two.to_owned(),
            Self::TooManyHops => ct.chain_max_hops(MAX_CHAIN_HOPS),
            Self::EmptyHop(_) => ct.chain_hop_empty.to_owned(),
            Self::DuplicateHop(_) => ct.chain_hop_duplicate.to_owned(),
            Self::NonConcreteHop(_) => ct.chain_hop_not_concrete.to_owned(),
            Self::Cycle(_) => ct.chain_hop_cycle.to_owned(),
        }
    }

    pub fn hop_index(&self) -> Option<usize> {
        match *self {
            Self::EmptyHop(i)
            | Self::DuplicateHop(i)
            | Self::NonConcreteHop(i)
            | Self::Cycle(i) => Some(i),
            _ => None,
        }
    }

    pub fn is_name_error(&self) -> bool {
        matches!(
            self,
            Self::NameEmpty | Self::NameInvalid | Self::NameConflict
        )
    }
}

/// Validates a draft chain against all repository routing rules, including
/// reserved names, conflicts with nodes/groups/other chains, concrete-only
/// hops after entry, duplicates, and cross-group/chain cycle detection.
pub fn validate_chain_draft(
    raw_name: &str,
    hops: &[String],
    lists: &Definitions<'_>,
    editing_idx: Option<usize>,
    snapshot: &crate::proxy::Snapshot,
) -> Result<Chain, ChainValidationError> {
    let name = raw_name.trim();
    if name.is_empty() {
        return Err(ChainValidationError::NameEmpty);
    }
    if !valid_field(name) {
        return Err(ChainValidationError::NameInvalid);
    }
    if matches!(
        name,
        "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
    ) {
        return Err(ChainValidationError::NameConflict);
    }
    let old_name = editing_idx
        .and_then(|k| lists.chains.get(k))
        .map(|ch| ch.name.as_str());
    let name_taken_by_chain = lists
        .chains
        .iter()
        .enumerate()
        .any(|(idx, ch)| Some(idx) != editing_idx && ch.name == name);
    let name_taken_by_group = snapshot.groups.iter().any(|g| g.name == name)
        || lists.groups.iter().any(|g| g.name == name);
    let name_taken_by_node = snapshot.nodes.contains_key(name) && Some(name) != old_name;
    if name_taken_by_chain || name_taken_by_group || name_taken_by_node {
        return Err(ChainValidationError::NameConflict);
    }

    if hops.len() < 2 {
        return Err(ChainValidationError::TooFewHops);
    }
    if hops.len() > MAX_CHAIN_HOPS {
        return Err(ChainValidationError::TooManyHops);
    }

    let mut group_set: HashSet<&str> = snapshot
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
        .collect();
    // Chains cannot be used as later hops either.
    let other_chain_set: HashSet<&str> = lists
        .chains
        .iter()
        .enumerate()
        .filter(|(idx, _)| Some(*idx) != editing_idx)
        .map(|(_, ch)| ch.name.as_str())
        .collect();
    group_set.extend(other_chain_set.iter().copied());

    let mut seen = HashSet::with_capacity(hops.len());
    for (idx, hop) in hops.iter().enumerate() {
        let h = hop.trim();
        if h.is_empty() {
            return Err(ChainValidationError::EmptyHop(idx));
        }
        if h == name {
            return Err(ChainValidationError::Cycle(idx));
        }
        if matches!(h, "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP")
            || snapshot
                .nodes
                .get(h)
                .is_some_and(crate::proxy::Node::is_internal_policy)
        {
            return Err(ChainValidationError::NonConcreteHop(idx));
        }
        if !seen.insert(h) {
            return Err(ChainValidationError::DuplicateHop(idx));
        }
        if idx > 0 && group_set.contains(h) {
            return Err(ChainValidationError::NonConcreteHop(idx));
        }
    }

    if creates_cycle(name, old_name, hops, lists, snapshot, None, editing_idx) {
        return Err(ChainValidationError::Cycle(0));
    }

    Ok(Chain {
        name: name.to_owned(),
        hops: hops.iter().map(|h| h.trim().to_owned()).collect(),
    })
}

/// Evaluate the pending definition in place of the edited one, including group-to-chain references.
fn creates_cycle<'a>(
    new_name: &'a str,
    old_name: Option<&'a str>,
    new_members: &'a [String],
    lists: &Definitions<'a>,
    snapshot: &'a crate::proxy::Snapshot,
    editing_group: Option<usize>,
    editing_chain: Option<usize>,
) -> bool {
    let mut edges: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    let rewrite = |n: &'a str| -> &'a str { if old_name == Some(n) { new_name } else { n } };
    for g in &snapshot.groups {
        if lists.groups.iter().any(|lg| lg.name == g.name) {
            continue;
        }
        edges
            .entry(g.name.as_str())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m.as_str())));
    }
    for (idx, g) in lists.groups.iter().enumerate() {
        if Some(idx) == editing_group {
            continue;
        }
        edges
            .entry(g.name.as_str())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m.as_str())));
    }
    for (idx, ch) in lists.chains.iter().enumerate() {
        if Some(idx) == editing_chain {
            continue;
        }
        edges
            .entry(ch.name.as_str())
            .or_default()
            .extend(ch.hops.iter().map(|h| rewrite(h.as_str())));
    }
    edges
        .entry(new_name)
        .or_default()
        .extend(new_members.iter().map(|m| m.trim()));

    let mut state: HashMap<&str, u8> = HashMap::new();
    let mut stack = vec![(new_name, false)];
    while let Some((name, exiting)) = stack.pop() {
        if exiting {
            state.insert(name, 2);
            continue;
        }
        match state.get(name) {
            Some(1) => return true,
            Some(2) => continue,
            _ => {}
        }
        state.insert(name, 1);
        stack.push((name, true));
        if let Some(next) = edges.get(name) {
            stack.extend(next.iter().map(|&member| (member, false)));
        }
    }
    false
}

/// Dialable servers followed by legal entry groups. A chain can be an entry,
/// but none of its generated hops can be used as a new independent server.
pub fn chain_candidates(
    snapshot: &crate::proxy::Snapshot,
    custom_groups: &[Group],
    chains: &[Chain],
    editing_name: &str,
) -> (Vec<String>, Vec<String>) {
    let mut group_set: std::collections::HashSet<String> =
        snapshot.groups.iter().map(|g| g.name.clone()).collect();
    for g in custom_groups {
        group_set.insert(g.name.clone());
    }
    let chain_set: std::collections::HashSet<&str> =
        chains.iter().map(|ch| ch.name.as_str()).collect();
    let is_generated_hop = |name: &str| {
        chain_set.contains(name)
            || chains
                .iter()
                .any(|ch| name.starts_with(&format!("{} #", ch.name)))
    };
    let mut concrete = Vec::new();
    for (name, node) in &snapshot.nodes {
        if node.is_internal_policy()
            || matches!(
                name.as_str(),
                "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
            )
            || group_set.contains(name)
            || is_generated_hop(name)
        {
            continue;
        }
        concrete.push(name.clone());
    }
    let mut groups: Vec<String> = snapshot
        .groups
        .iter()
        .map(|g| g.name.clone())
        .filter(|name| name != "GLOBAL")
        .collect();
    for g in custom_groups {
        if !groups.contains(&g.name) {
            groups.push(g.name.clone());
        }
    }
    for ch in chains {
        if ch.name != editing_name && !groups.contains(&ch.name) {
            groups.push(ch.name.clone());
        }
    }
    (concrete, groups)
}

#[cfg(test)]
mod tests;
