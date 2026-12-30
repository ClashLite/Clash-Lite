//! Custom proxy groups and proxy chains (CPUI counterpart of
//! `src/ui/pages/custom.rs`). Lists, create/edit editors with full
//! validation, delete cascades and rename cascades all persist through the
//! same `Message::Subscription(Operation::Custom)` whole-list replace the
//! NSH frontend uses.
//!
//! The CPUI shell owns no per-page editor state slot, so the editor drafts
//! live in thread-local state inside this module (the UI renders on one
//! thread; headless tests get one store per test thread).

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::routing::{Chain, Custom, GROUP_KINDS, Group, MAX_CHAIN_HOPS, RuleSet, valid_field};
use clashlite::service::Message;
use clashlite::subscriptions::Operation;
use cpui::Ui;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

thread_local! {
    static STATE: RefCell<UiState> = RefCell::new(UiState::default());
}

fn with_state<R>(f: impl FnOnce(&mut UiState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

#[derive(Clone, Default)]
struct GroupDraft {
    name: String,
    kind_idx: usize,
    url: String,
    interval: String,
    members: Vec<String>,
    search: String,
    tab: usize,
    editing: Option<usize>,
    original_name: String,
    initial_name: String,
    initial_members: Vec<String>,
}

impl GroupDraft {
    fn open_new(&mut self, member: Option<String>) {
        let mut members = Vec::new();
        if let Some(m) = member.filter(|m| !m.trim().is_empty()) {
            members.push(m);
        }
        *self = Self {
            interval: "300".into(),
            members: members.clone(),
            initial_members: members,
            ..Self::default()
        };
    }
    fn open_edit(&mut self, idx: usize, group: &Group) {
        *self = Self {
            name: group.name.clone(),
            kind_idx: GROUP_KINDS
                .iter()
                .position(|k| *k == group.kind)
                .unwrap_or(0),
            url: group.url.clone(),
            interval: group.interval.max(30).to_string(),
            members: group.members.clone(),
            editing: Some(idx),
            original_name: group.name.clone(),
            initial_name: group.name.clone(),
            initial_members: group.members.clone(),
            search: String::new(),
            tab: 0,
        };
    }
    fn dirty(&self) -> bool {
        self.name != self.initial_name || self.members != self.initial_members
    }
}

#[derive(Clone, Default)]
struct ChainDraft {
    name: String,
    hops: Vec<String>,
    editing: Option<usize>,
    initial_name: String,
    initial_hops: Vec<String>,
}

impl ChainDraft {
    fn open_new(&mut self) {
        *self = Self {
            hops: vec![String::new(), String::new()],
            initial_hops: vec![String::new(), String::new()],
            ..Self::default()
        };
    }
    fn open_edit(&mut self, idx: usize, chain: &Chain) {
        let mut hops = chain.hops.clone();
        while hops.len() < 2 {
            hops.push(String::new());
        }
        *self = Self {
            name: chain.name.clone(),
            hops: hops.clone(),
            editing: Some(idx),
            initial_name: chain.name.clone(),
            initial_hops: hops,
        };
    }
    fn open_duplicate(&mut self, chain: &Chain, existing: &HashSet<String>, suffix: &str) {
        let name = suggest_copy_name(&chain.name, existing, suffix);
        let mut hops = chain.hops.clone();
        while hops.len() < 2 {
            hops.push(String::new());
        }
        *self = Self {
            name,
            hops,
            initial_hops: vec![String::new(), String::new()],
            ..Self::default()
        };
    }
    fn dirty(&self) -> bool {
        self.name != self.initial_name || self.hops != self.initial_hops
    }
}

#[derive(Clone, Default)]
struct UiState {
    tab: usize,
    group: GroupDraft,
    chain: ChainDraft,
    editing_group: bool,
    editing_chain: bool,
    confirm_group_delete: Option<usize>,
    confirm_chain_delete: Option<usize>,
    confirm_discard: bool,
    error: String,
}

// --- Lists (mirror NSH `Lists`) -------------------------------------------

#[derive(Clone, Default)]
struct Lists {
    id: u64,
    rules: Vec<Custom>,
    rule_sets: Vec<RuleSet>,
    groups: Vec<Group>,
    chains: Vec<Chain>,
}

impl Lists {
    fn active(app: &CpuiApp) -> Option<Self> {
        let card = app.status.library.cards.iter().find(|v| v.active)?;
        Some(Self {
            id: card.id,
            rules: card.routes.custom.clone(),
            rule_sets: card.routes.rule_sets.clone(),
            groups: card.routes.groups.clone(),
            chains: card.routes.chains.clone(),
        })
    }
    fn save(&self) {
        clashlite::session::send(Message::Subscription(Operation::Custom {
            id: self.id,
            rules: self.rules.clone(),
            rule_sets: self.rule_sets.clone(),
            groups: self.groups.clone(),
            chains: self.chains.clone(),
        }));
    }
    fn chain_names(&self) -> HashSet<String> {
        self.chains.iter().map(|c| c.name.clone()).collect()
    }
    fn group_refs(&self, name: &str, editing: Option<usize>) -> (usize, usize, usize) {
        let rules = self.rules.iter().filter(|r| r.target == name).count();
        let groups = self
            .groups
            .iter()
            .enumerate()
            .filter(|(i, g)| Some(*i) != editing && g.members.iter().any(|m| m == name))
            .count();
        let chains = self
            .chains
            .iter()
            .filter(|c| c.hops.iter().any(|h| h == name))
            .count();
        (rules, groups, chains)
    }
}

fn is_generated_chain_hop(name: &str, chain_names: &HashSet<String>) -> bool {
    chain_names.iter().any(|ch| {
        name.strip_prefix(ch.as_str())
            .and_then(|rest| rest.strip_prefix(" #"))
            .is_some_and(|idx| !idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit()))
    })
}

// --- Candidates (mirror NSH `build_candidates` / `chain_candidates`) -------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MemberKind {
    Node,
    Group,
    Chain,
    Builtin,
}

#[derive(Clone)]
struct Candidate {
    name: String,
    kind: MemberKind,
}

fn snapshot(app: &CpuiApp) -> clashlite::proxy::Snapshot {
    clashlite::session::groups()
        .map(|s| (*s).clone())
        .unwrap_or_else(|| {
            // Fall back to route targets when no proxy snapshot has arrived.
            let mut snap = clashlite::proxy::Snapshot {
                rules: None,
                providers: None,
                groups: Vec::new(),
                nodes: Default::default(),
                mode: app.status.mode,
            };
            for (name, is_group) in clashlite::session::route_targets().iter() {
                if *is_group {
                    snap.groups.push(clashlite::proxy::Group {
                        name: name.clone(),
                        kind: "Selector".into(),
                        now: String::new(),
                        fixed: false,
                        members: Vec::new(),
                    });
                } else {
                    snap.nodes.insert(
                        name.clone(),
                        clashlite::proxy::Node {
                            kind: "ss".into(),
                            delay: None,
                            udp: false,
                        },
                    );
                }
            }
            snap
        })
}

fn build_candidates(
    snap: &clashlite::proxy::Snapshot,
    lists: &Lists,
    self_names: &[&str],
) -> Vec<Candidate> {
    let chain_names = lists.chain_names();
    let group_set: HashSet<&str> = snap
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
        .collect();
    let self_set: HashSet<&str> = self_names
        .iter()
        .copied()
        .filter(|s| !s.is_empty())
        .collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for name in snap.nodes.keys() {
        if matches!(
            name.as_str(),
            "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
        ) || group_set.contains(name.as_str())
            || chain_names.contains(name)
            || is_generated_chain_hop(name, &chain_names)
            || self_set.contains(name.as_str())
            || !seen.insert(name.clone())
        {
            continue;
        }
        out.push(Candidate {
            name: name.clone(),
            kind: MemberKind::Node,
        });
    }
    for name in snap
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
    {
        if name == "GLOBAL"
            || self_set.contains(name)
            || chain_names.contains(name)
            || !seen.insert(name.to_owned())
        {
            continue;
        }
        out.push(Candidate {
            name: name.to_owned(),
            kind: MemberKind::Group,
        });
    }
    for ch in &lists.chains {
        if self_set.contains(ch.name.as_str()) || !seen.insert(ch.name.clone()) {
            continue;
        }
        out.push(Candidate {
            name: ch.name.clone(),
            kind: MemberKind::Chain,
        });
    }
    for name in ["DIRECT", "REJECT"] {
        if self_set.contains(name) || !seen.insert(name.to_owned()) {
            continue;
        }
        out.push(Candidate {
            name: name.into(),
            kind: MemberKind::Builtin,
        });
    }
    out
}

fn filter_candidates(candidates: &[Candidate], tab: usize, query: &str) -> Vec<Candidate> {
    let q = query.trim().to_lowercase();
    candidates
        .iter()
        .filter(|c| {
            let kind_ok = match tab {
                1 => c.kind == MemberKind::Node,
                2 => c.kind == MemberKind::Group,
                3 => c.kind == MemberKind::Chain,
                4 => c.kind == MemberKind::Builtin,
                _ => true,
            };
            kind_ok && (q.is_empty() || c.name.to_lowercase().contains(&q))
        })
        .cloned()
        .collect()
}

/// Entry candidates for a chain (nodes + groups) and concrete hops
/// (nodes only), mirroring `chain_candidates`.
fn chain_candidates(
    snap: &clashlite::proxy::Snapshot,
    lists: &Lists,
    editing_name: &str,
) -> (Vec<String>, Vec<String>) {
    let chain_names = lists.chain_names();
    let group_names: Vec<String> = snap
        .groups
        .iter()
        .map(|g| g.name.clone())
        .chain(lists.groups.iter().map(|g| g.name.clone()))
        .filter(|n| n != editing_name)
        .collect();
    let group_set: HashSet<&str> = group_names.iter().map(String::as_str).collect();
    let mut concrete = Vec::new();
    for name in snap.nodes.keys() {
        if matches!(
            name.as_str(),
            "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
        ) || group_set.contains(name.as_str())
            || chain_names.contains(name)
            || is_generated_chain_hop(name, &chain_names)
            || name == editing_name
        {
            continue;
        }
        concrete.push(name.clone());
    }
    let mut entry: Vec<String> = Vec::new();
    for n in group_names.iter().chain(concrete.iter()) {
        if !entry.contains(n) {
            entry.push(n.clone());
        }
    }
    (concrete, entry)
}

// --- Validation (mirrors NSH `validate_group_draft` / `validate_chain_draft`)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GroupError {
    NameEmpty,
    NameInvalid,
    NameConflict,
    MembersEmpty,
    SelfReference,
    Cycle,
    UrlInvalid,
    IntervalInvalid,
}

fn group_error_message(e: GroupError) -> &'static str {
    let ct = &clashlite::i18n::t().custom;
    match e {
        GroupError::NameEmpty => ct.group_name_empty,
        GroupError::NameInvalid => ct.group_name_invalid,
        GroupError::NameConflict => ct.group_name_conflict,
        GroupError::MembersEmpty => ct.group_members_empty,
        GroupError::SelfReference | GroupError::Cycle => ct.group_cycle_error,
        GroupError::UrlInvalid => ct.group_url_invalid,
        GroupError::IntervalInvalid => ct.group_interval_invalid,
    }
}

fn would_create_group_cycle(
    new_name: &str,
    old_name: Option<&str>,
    new_members: &[String],
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    editing: Option<usize>,
) -> bool {
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    let rewrite = |n: &str| -> String {
        if old_name == Some(n) {
            new_name.to_owned()
        } else {
            n.to_owned()
        }
    };
    for g in &snap.groups {
        edges
            .entry(g.name.clone())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m)));
    }
    for (i, g) in lists.groups.iter().enumerate() {
        if Some(i) == editing {
            continue;
        }
        edges
            .entry(g.name.clone())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m)));
    }
    for ch in &lists.chains {
        edges
            .entry(ch.name.clone())
            .or_default()
            .extend(ch.hops.iter().map(|h| rewrite(h)));
    }
    edges
        .entry(new_name.to_owned())
        .or_default()
        .extend(new_members.iter().map(|m| rewrite(m)));
    fn dfs(
        node: &str,
        edges: &HashMap<String, Vec<String>>,
        state: &mut HashMap<String, u8>,
    ) -> bool {
        match state.get(node).copied().unwrap_or(0) {
            1 => return true,
            2 => return false,
            _ => {}
        }
        state.insert(node.to_owned(), 1);
        if let Some(nexts) = edges.get(node) {
            for next in nexts.clone() {
                if dfs(&next, edges, state) {
                    return true;
                }
            }
        }
        state.insert(node.to_owned(), 2);
        false
    }
    dfs(new_name, &edges, &mut HashMap::new())
}

#[allow(clippy::too_many_arguments)]
fn validate_group(
    raw_name: &str,
    kind: &str,
    raw_members: &[String],
    raw_url: &str,
    raw_interval: &str,
    lists: &Lists,
    editing: Option<usize>,
    snap: &clashlite::proxy::Snapshot,
) -> Result<Group, GroupError> {
    let name = raw_name.trim();
    if name.is_empty() {
        return Err(GroupError::NameEmpty);
    }
    if !valid_field(name) || matches!(name, "DIRECT" | "REJECT" | "GLOBAL") {
        return Err(GroupError::NameInvalid);
    }
    let old_name = editing
        .and_then(|i| lists.groups.get(i))
        .map(|g| g.name.as_str());
    let conflicts_custom = lists
        .groups
        .iter()
        .enumerate()
        .any(|(i, g)| Some(i) != editing && g.name == name);
    let conflicts_chain = lists.chains.iter().any(|c| c.name == name);
    let conflicts_snapshot = old_name != Some(name)
        && (snap.nodes.contains_key(name)
            || snap
                .groups
                .iter()
                .any(|g| g.name == name && !lists.groups.iter().any(|lg| lg.name == g.name)));
    if conflicts_custom || conflicts_chain || conflicts_snapshot {
        return Err(GroupError::NameConflict);
    }
    let members: Vec<String> = raw_members
        .iter()
        .map(|m| m.trim())
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        .collect();
    if members.is_empty() {
        return Err(GroupError::MembersEmpty);
    }
    if members
        .iter()
        .any(|m| m == name || old_name == Some(m.as_str()))
    {
        return Err(GroupError::SelfReference);
    }
    if would_create_group_cycle(name, old_name, &members, lists, snap, editing) {
        return Err(GroupError::Cycle);
    }
    let url = raw_url.trim();
    let interval = if kind != "select" {
        if !url.is_empty()
            && url::Url::parse(url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
                .is_none()
        {
            return Err(GroupError::UrlInvalid);
        }
        let parsed: u32 = raw_interval
            .trim()
            .parse()
            .map_err(|_| GroupError::IntervalInvalid)?;
        if !(30..=86400).contains(&parsed) {
            return Err(GroupError::IntervalInvalid);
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
            GROUP_KINDS[0].into()
        },
        members,
        url: url.to_owned(),
        interval,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ChainError {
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

impl ChainError {
    fn message(&self) -> String {
        let ct = &clashlite::i18n::t().custom;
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
}

fn would_create_chain_cycle(
    new_name: &str,
    old_name: Option<&str>,
    new_hops: &[String],
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    editing: Option<usize>,
) -> bool {
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    let rewrite = |n: &str| -> String {
        if old_name == Some(n) {
            new_name.to_owned()
        } else {
            n.to_owned()
        }
    };
    for g in &snap.groups {
        edges
            .entry(g.name.clone())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m)));
    }
    for g in &lists.groups {
        edges
            .entry(g.name.clone())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m)));
    }
    for (i, ch) in lists.chains.iter().enumerate() {
        if Some(i) == editing {
            continue;
        }
        edges
            .entry(ch.name.clone())
            .or_default()
            .extend(ch.hops.iter().map(|h| rewrite(h)));
    }
    edges
        .entry(new_name.to_owned())
        .or_default()
        .extend(new_hops.iter().map(|h| h.trim().to_owned()));
    fn dfs(
        node: &str,
        edges: &HashMap<String, Vec<String>>,
        state: &mut HashMap<String, u8>,
    ) -> bool {
        match state.get(node).copied().unwrap_or(0) {
            1 => return true,
            2 => return false,
            _ => {}
        }
        state.insert(node.to_owned(), 1);
        if let Some(nexts) = edges.get(node) {
            for next in nexts.clone() {
                if dfs(&next, edges, state) {
                    return true;
                }
            }
        }
        state.insert(node.to_owned(), 2);
        false
    }
    dfs(new_name, &edges, &mut HashMap::new())
}

fn validate_chain(
    raw_name: &str,
    hops: &[String],
    lists: &Lists,
    editing: Option<usize>,
    snap: &clashlite::proxy::Snapshot,
) -> Result<Chain, ChainError> {
    let name = raw_name.trim();
    if name.is_empty() {
        return Err(ChainError::NameEmpty);
    }
    if !valid_field(name) {
        return Err(ChainError::NameInvalid);
    }
    if matches!(
        name,
        "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
    ) {
        return Err(ChainError::NameConflict);
    }
    let old_name = editing
        .and_then(|i| lists.chains.get(i))
        .map(|c| c.name.as_str());
    let taken_chain = lists
        .chains
        .iter()
        .enumerate()
        .any(|(i, c)| Some(i) != editing && c.name == name);
    let taken_group =
        snap.groups.iter().any(|g| g.name == name) || lists.groups.iter().any(|g| g.name == name);
    let taken_node = snap.nodes.contains_key(name) && Some(name) != old_name;
    if taken_chain || taken_group || taken_node {
        return Err(ChainError::NameConflict);
    }
    if hops.len() < 2 {
        return Err(ChainError::TooFewHops);
    }
    if hops.len() > MAX_CHAIN_HOPS {
        return Err(ChainError::TooManyHops);
    }
    let mut group_set: HashSet<&str> = snap
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
        .collect();
    for (i, ch) in lists.chains.iter().enumerate() {
        if Some(i) != editing {
            group_set.insert(ch.name.as_str());
        }
    }
    let mut seen = HashSet::new();
    for (idx, hop) in hops.iter().enumerate() {
        let h = hop.trim();
        if h.is_empty() {
            return Err(ChainError::EmptyHop(idx));
        }
        if h == name {
            return Err(ChainError::Cycle(idx));
        }
        if matches!(h, "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP") {
            return Err(ChainError::NonConcreteHop(idx));
        }
        if !seen.insert(h.to_owned()) {
            return Err(ChainError::DuplicateHop(idx));
        }
        if idx > 0 && group_set.contains(h) {
            return Err(ChainError::NonConcreteHop(idx));
        }
    }
    if would_create_chain_cycle(name, old_name, hops, lists, snap, editing) {
        return Err(ChainError::Cycle(0));
    }
    Ok(Chain {
        name: name.to_owned(),
        hops: hops.iter().map(|h| h.trim().to_owned()).collect(),
    })
}

fn suggest_copy_name(base: &str, existing: &HashSet<String>, suffix: &str) -> String {
    let trimmed = base.trim();
    let candidate = format!("{trimmed} {suffix}");
    if !existing.contains(&candidate) {
        return candidate;
    }
    for n in 2..=999 {
        let numbered = format!("{trimmed} {suffix} {n}");
        if !existing.contains(&numbered) {
            return numbered;
        }
    }
    candidate
}

fn cascade_rename(lists: &mut Lists, old: &str, new: &str) {
    if old == new {
        return;
    }
    for r in &mut lists.rules {
        if r.target == old {
            r.target.clone_from(&new.to_owned());
        }
    }
    for g in &mut lists.groups {
        for m in &mut g.members {
            if m == old {
                m.clone_from(&new.to_owned());
            }
        }
    }
    for ch in &mut lists.chains {
        for hop in &mut ch.hops {
            if hop == old {
                hop.clone_from(&new.to_owned());
            }
        }
    }
}

// --- Render -----------------------------------------------------------------

#[allow(dead_code)]
pub fn open_new_group(member: Option<String>) {
    with_state(|s| {
        s.tab = 0;
        s.editing_group = true;
        s.editing_chain = false;
        s.confirm_discard = false;
        s.error.clear();
        s.group.open_new(member);
    });
}

#[allow(dead_code)]
pub fn open_new_chain() {
    with_state(|s| {
        s.tab = 1;
        s.editing_chain = true;
        s.editing_group = false;
        s.confirm_discard = false;
        s.error.clear();
        s.chain.open_new();
    });
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let mut st = with_state(|s| s.clone());
    let lists = Lists::active(app).unwrap_or_default();
    let ready = !app.status.library.busy && app.status.library.cards.iter().any(|card| card.active);
    let snap = snapshot(app);

    ui.heading(ct.groups_title.to_owned());
    ui.text(ct.chains_hint.to_owned())
        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
        .text_color(pal.muted);

    let tabs = [ct.groups_title, ct.chains_title];
    c::segmented_bar(ui, pal, ct.groups_title, &mut st.tab, &tabs);

    if st.editing_group {
        render_group_editor(ui, app, pal, &mut st, &lists, &snap, ready);
    } else if st.editing_chain {
        render_chain_editor(ui, app, pal, &mut st, &lists, &snap, ready);
    } else if st.tab == 0 {
        render_group_list(ui, app, pal, &mut st, &lists, ready);
    } else {
        render_chain_list(ui, app, pal, &mut st, &lists, &snap, ready);
    }

    if c::ghost_action(ui, strings.common.close, true) {
        app.drafts.close_dialog();
        with_state(|s| *s = UiState::default());
        return;
    }
    with_state(|s| *s = st);
}

fn render_group_list(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    ready: bool,
) {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    if c::primary_action(ui, ct.new_group, ready) {
        st.group.open_new(None);
        st.editing_group = true;
        st.error.clear();
        st.confirm_discard = false;
    }
    if lists.groups.is_empty() {
        c::card(ui, pal, |ui| {
            ui.heading(ct.group_empty_title.to_owned());
            ui.text(ct.group_empty_desc.to_owned())
                .text_size(crate::ui_shared::tokens::TEXT_BODY)
                .text_color(pal.muted);
        });
        return;
    }
    ui.text(ct.group_count(lists.groups.len()))
        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
        .text_color(pal.muted);
    ui.text(ct.group_list_note.to_owned())
        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
        .text_color(pal.muted);
    c::card(ui, pal, |ui| {
        for (k, g) in lists.groups.iter().enumerate() {
            if k > 0 {
                c::divider(ui, pal);
            }
            if st.confirm_group_delete == Some(k) {
                let (rules, groups, chains) = lists.group_refs(&g.name, Some(k));
                ui.text(ct.group_delete_confirm(&g.name))
                    .text_color(pal.danger);
                if rules + groups + chains > 0 {
                    ui.text(ct.group_delete_refs(rules, groups, chains))
                        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                        .text_color(pal.danger);
                }
                if c::ghost_action(ui, strings.common.cancel, true) {
                    st.confirm_group_delete = None;
                }
                if c::danger_action(ui, strings.common.remove, ready) {
                    delete_group(app, lists, &g.name);
                    st.confirm_group_delete = None;
                }
                continue;
            }
            c::hover_fill_look(
                ui.row()
                    .gap(8.0)
                    .px(8.0)
                    .mx(-8.0)
                    .py(4.0)
                    .rounded(tokens::CONTROL_RADIUS),
                pal,
            )
            .children(|ui| {
                ui.column().gap(2.0).children(|ui| {
                    ui.text(g.name.clone())
                        .text_size(crate::ui_shared::tokens::TEXT_BODY)
                        .text_color(pal.ink);
                    ui.text(format!(
                        "{} · {}",
                        strategy_label(&g.kind),
                        ct.group_members_count(g.members.len())
                    ))
                    .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                    ui.text(g.members.join(strings.common.list_separator))
                        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                });
                if c::action(ui, strings.common.edit, ready) {
                    st.group.open_edit(k, g);
                    st.editing_group = true;
                    st.error.clear();
                    st.confirm_discard = false;
                }
                if c::danger_action(ui, strings.common.remove, ready) {
                    st.confirm_group_delete = Some(k);
                }
            });
        }
    });
}

fn delete_group(app: &mut CpuiApp, lists: &Lists, name: &str) {
    let mut l = (*lists).clone();
    if let Some(pos) = l.groups.iter().position(|g| g.name == name) {
        let removed = l.groups.remove(pos);
        l.rules.retain(|r| r.target != removed.name);
        for other in &mut l.groups {
            other.members.retain(|m| *m != removed.name);
        }
        l.groups.retain(|g| !g.members.is_empty());
        l.chains.retain(|ch| !ch.hops.contains(&removed.name));
        l.save();
        app.notify(ToastLevel::Success, clashlite::i18n::t().common.remove);
    }
}

fn render_chain_list(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    ready: bool,
) {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let _ = snap;
    if c::primary_action(ui, ct.new_chain, ready) {
        st.chain.open_new();
        st.editing_chain = true;
        st.error.clear();
        st.confirm_discard = false;
    }
    if lists.chains.is_empty() {
        c::card(ui, pal, |ui| {
            ui.heading(ct.chain_empty.to_owned());
            ui.text(ct.chain_empty_desc.to_owned())
                .text_size(crate::ui_shared::tokens::TEXT_BODY)
                .text_color(pal.muted);
        });
        return;
    }
    ui.text(ct.chains_hint.to_owned())
        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
        .text_color(pal.muted);
    c::card(ui, pal, |ui| {
        for (k, ch) in lists.chains.iter().enumerate() {
            if k > 0 {
                c::divider(ui, pal);
            }
            if st.confirm_chain_delete == Some(k) {
                ui.text(ct.chain_delete_confirm(&ch.name))
                    .text_color(pal.danger);
                if c::ghost_action(ui, strings.common.cancel, true) {
                    st.confirm_chain_delete = None;
                }
                if c::danger_action(ui, strings.common.remove, ready) {
                    delete_chain(app, lists, &ch.name);
                    st.confirm_chain_delete = None;
                }
                continue;
            }
            c::hover_fill_look(
                ui.row()
                    .gap(8.0)
                    .px(8.0)
                    .mx(-8.0)
                    .py(4.0)
                    .rounded(tokens::CONTROL_RADIUS),
                pal,
            )
            .children(|ui| {
                ui.column().gap(2.0).children(|ui| {
                    ui.text(ch.name.clone())
                        .text_size(crate::ui_shared::tokens::TEXT_BODY)
                        .text_color(pal.ink);
                    ui.text(ct.chain_middle_hops(ch.hops.len()))
                        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                    ui.text(ch.hops.join(" → "))
                        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                });
                if c::action(ui, strings.common.edit, ready) {
                    st.chain.open_edit(k, ch);
                    st.editing_chain = true;
                    st.error.clear();
                    st.confirm_discard = false;
                }
                if c::action(ui, ct.chain_copy_action, ready) {
                    st.chain
                        .open_duplicate(ch, &lists.chain_names(), ct.chain_copy_suffix);
                    st.editing_chain = true;
                    st.error.clear();
                }
                if c::danger_action(ui, strings.common.remove, ready) {
                    st.confirm_chain_delete = Some(k);
                }
            });
        }
    });
}

fn delete_chain(app: &mut CpuiApp, lists: &Lists, name: &str) {
    let mut l = (*lists).clone();
    if let Some(pos) = l.chains.iter().position(|c| c.name == name) {
        let removed = l.chains.remove(pos);
        l.rules.retain(|r| r.target != removed.name);
        for g in &mut l.groups {
            g.members.retain(|m| *m != removed.name);
        }
        l.groups.retain(|g| !g.members.is_empty());
        l.chains.retain(|other| !other.hops.contains(&removed.name));
        l.save();
        app.notify(ToastLevel::Success, clashlite::i18n::t().common.remove);
    }
}

fn strategy_label(kind: &str) -> &'static str {
    let gt = &clashlite::i18n::t().groups;
    match kind {
        "url-test" => gt.kind_url_test,
        "fallback" => gt.kind_fallback,
        "load-balance" => gt.kind_load_balance,
        _ => gt.kind_selector,
    }
}

fn strategy_hint(kind: &str) -> &'static str {
    let ct = &clashlite::i18n::t().custom;
    match kind {
        "url-test" => ct.group_strategy_url_test_hint,
        "fallback" => ct.group_strategy_fallback_hint,
        "load-balance" => ct.group_strategy_lb_hint,
        _ => ct.group_strategy_select_hint,
    }
}

fn render_group_editor(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    ready: bool,
) {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let draft = &mut st.group;
    c::card(ui, pal, |ui| {
        ui.heading(
            if draft.editing.is_some() {
                ct.edit_group
            } else {
                ct.new_group
            }
            .to_owned(),
        );
        ui.text(ct.group_name.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_BODY);
        c::field(ui, pal, &mut draft.name, ct.group_name_placeholder, false);
        if !st.error.is_empty() {
            ui.text(st.error.clone())
                .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                .text_color(pal.danger);
        }
        ui.text(ct.group_strategy_label.to_owned());
        let labels: Vec<&str> = GROUP_KINDS.iter().map(|k| strategy_label(k)).collect();
        c::segmented_bar(
            ui,
            pal,
            ct.group_strategy_label,
            &mut draft.kind_idx,
            &labels,
        );
        let kind = GROUP_KINDS[draft.kind_idx.min(GROUP_KINDS.len() - 1)];
        ui.text(strategy_hint(kind).to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
        if kind != "select" {
            ui.text(ct.group_probe_settings.to_owned());
            ui.text(ct.group_test_url_label.to_owned());
            c::field(ui, pal, &mut draft.url, ct.test_url, false);
            ui.text(ct.group_interval_label.to_owned());
            c::field(ui, pal, &mut draft.interval, "300", false);
        }
        ui.text(ct.members(draft.members.len())).text_color(pal.ink);
        // Selected members in priority order, with reorder/remove controls
        // (static counterpart of NSH drag handles).
        if draft.members.is_empty() {
            ui.text(ct.group_empty_selected.to_owned())
                .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                .text_color(pal.muted);
            ui.text(ct.group_empty_selected_hint.to_owned())
                .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                .text_color(pal.muted);
        } else {
            let members = draft.members.clone();
            for (i, name) in members.iter().enumerate() {
                ui.row().gap(6.0).children(|ui| {
                    ui.text(name.clone());
                    if c::compact(ui, "↑", i > 0) {
                        draft.members.swap(i, i - 1);
                    }
                    if c::compact(ui, "↓", i + 1 < members.len()) {
                        draft.members.swap(i, i + 1);
                    }
                    if c::compact(ui, strings.common.remove, true) {
                        draft.members.retain(|m| m != name);
                    }
                });
            }
        }
        ui.text(ct.group_available.to_owned()).text_color(pal.ink);
        c::search_field(ui, pal, &mut draft.search, ct.group_search_placeholder);
        let tabs = [
            ct.group_tab_all,
            ct.group_tab_node,
            ct.group_tab_group,
            ct.group_tab_chain,
            ct.group_tab_builtin,
        ];
        c::segmented_bar(ui, pal, ct.group_available, &mut draft.tab, &tabs);
        let self_names = [draft.name.trim(), draft.original_name.as_str()];
        let candidates = build_candidates(snap, lists, &self_names);
        let filtered = filter_candidates(&candidates, draft.tab, &draft.search);
        if filtered.is_empty() {
            ui.text(ct.group_no_match.to_owned())
                .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        for cand in &filtered {
            let name = cand.name.clone();
            let mut on = draft.members.contains(&name);
            if c::switch(ui, pal, &name, &mut on, true) {
                if on {
                    if !draft.members.contains(&name) {
                        draft.members.push(name);
                    }
                } else {
                    draft.members.retain(|m| m != &name);
                }
            }
        }
        if c::ghost_action(ui, ct.group_clear_selected, !draft.members.is_empty()) {
            draft.members.clear();
        }
        ui.text(ct.group_local_only.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
    });

    if st.confirm_discard {
        ui.text(ct.group_unsaved_title.to_owned())
            .text_color(pal.danger);
        if c::ghost_action(ui, ct.group_keep_editing, true) {
            st.confirm_discard = false;
        }
        if c::danger_action(ui, ct.group_discard, true) {
            st.confirm_discard = false;
            st.editing_group = false;
        }
        return;
    }
    if c::ghost_action(ui, strings.common.cancel, true) {
        if draft.dirty() {
            st.confirm_discard = true;
        } else {
            st.editing_group = false;
        }
    }
    if c::primary_action(ui, ct.group_save, ready) {
        let kind = GROUP_KINDS[draft.kind_idx.min(GROUP_KINDS.len() - 1)];
        match validate_group(
            &draft.name,
            kind,
            &draft.members,
            &draft.url,
            &draft.interval,
            lists,
            draft.editing,
            snap,
        ) {
            Ok(group) => {
                let mut l = (*lists).clone();
                match draft.editing.filter(|k| *k < l.groups.len()) {
                    Some(k) => {
                        let old = std::mem::replace(&mut l.groups[k], group.clone());
                        cascade_rename(&mut l, &old.name, &group.name);
                    }
                    None => l.groups.push(group),
                }
                l.save();
                app.notify(ToastLevel::Success, strings.common.saved);
                st.error.clear();
                st.editing_group = false;
            }
            Err(e) => {
                st.error = group_error_message(e).to_owned();
                app.notify(ToastLevel::Warn, st.error.clone());
            }
        }
    }
}

fn hop_label(idx: usize, len: usize) -> &'static str {
    let ct = &clashlite::i18n::t().custom;
    if idx == 0 {
        ct.chain_role_entry
    } else if idx + 1 == len {
        ct.chain_role_exit
    } else {
        ct.chain_role_transit
    }
}

fn render_chain_editor(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    ready: bool,
) {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let draft = &mut st.chain;
    let (concrete, entry) = chain_candidates(snap, lists, draft.name.trim());
    c::card(ui, pal, |ui| {
        ui.heading(
            if draft.editing.is_some() {
                ct.edit_chain
            } else {
                ct.new_chain
            }
            .to_owned(),
        );
        ui.text(ct.chain_name.to_owned());
        c::field(ui, pal, &mut draft.name, ct.chain_name_placeholder, false);
        if !st.error.is_empty() {
            ui.text(st.error.clone())
                .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                .text_color(pal.danger);
        }
        ui.text(ct.chain_hops_ratio(draft.hops.len(), MAX_CHAIN_HOPS))
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.text(ct.chain_entry_hint.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
        let len = draft.hops.len();
        for idx in 0..len {
            let role = hop_label(idx, len);
            ui.text(role.to_owned()).text_color(pal.ink);
            let options: Vec<String> = if idx == 0 {
                entry.clone()
            } else {
                concrete.clone()
            };
            let placeholder: String = if idx == 0 {
                ct.chain_add_entry.to_owned()
            } else if idx + 1 == len {
                ct.chain_pick_exit.to_owned()
            } else {
                ct.chain_pick_transit.to_owned()
            };
            let mut opts: Vec<(usize, String)> = vec![(usize::MAX, placeholder)];
            for (i, n) in options.iter().enumerate() {
                opts.push((i, n.clone()));
            }
            let mut selected = usize::MAX;
            if let Some(pos) = options.iter().position(|n| n == &draft.hops[idx]) {
                selected = pos;
            }
            let mut pick = selected;
            if c::dropdown(ui, pal, role, &mut pick, &opts)
                && pick != usize::MAX
                && let Some(chosen) = options.get(pick)
            {
                draft.hops[idx] = chosen.clone();
            }
            if !draft.hops[idx].is_empty() {
                ui.text(draft.hops[idx].clone())
                    .text_size(crate::ui_shared::tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
            ui.row().gap(6.0).children(|ui| {
                if c::compact(ui, ct.chain_move_up, idx > 0) {
                    // Swap only within same concrete class: entry stays entry.
                    if idx > 1 {
                        draft.hops.swap(idx, idx - 1);
                    } else if idx == 1 {
                        draft.hops.swap(0, 1);
                    }
                }
                if c::compact(ui, ct.chain_move_down, idx + 1 < len) {
                    draft.hops.swap(idx, idx + 1);
                }
                // Remove transit hops (never entry/exit skeleton).
                if idx > 0 && idx + 1 < len && c::compact(ui, ct.chain_remove_transit, len > 2) {
                    draft.hops.remove(idx);
                }
            });
        }
        if c::action(ui, ct.chain_add_transit, draft.hops.len() < MAX_CHAIN_HOPS) {
            let at = draft.hops.len().saturating_sub(1).max(1);
            draft.hops.insert(at, String::new());
        }
        ui.text(ct.chain_local_only.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.text(ct.chain_local_only_tip.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
    });

    if st.confirm_discard {
        ui.text(ct.chain_unsaved_title.to_owned())
            .text_color(pal.danger);
        if c::ghost_action(ui, ct.chain_keep_editing, true) {
            st.confirm_discard = false;
        }
        if c::danger_action(ui, ct.chain_discard, true) {
            st.confirm_discard = false;
            st.editing_chain = false;
        }
        return;
    }
    if c::ghost_action(ui, strings.common.cancel, true) {
        if draft.dirty() {
            st.confirm_discard = true;
        } else {
            st.editing_chain = false;
        }
    }
    if c::primary_action(ui, ct.chain_save, ready) {
        match validate_chain(&draft.name, &draft.hops, lists, draft.editing, snap) {
            Ok(chain) => {
                let mut l = (*lists).clone();
                match draft.editing.filter(|k| *k < l.chains.len()) {
                    Some(k) => {
                        let old = std::mem::replace(&mut l.chains[k], chain.clone());
                        cascade_rename(&mut l, &old.name, &chain.name);
                    }
                    None => l.chains.push(chain),
                }
                l.save();
                app.notify(ToastLevel::Success, strings.common.saved);
                st.error.clear();
                st.editing_chain = false;
            }
            Err(e) => {
                st.error = e.message();
                app.notify(ToastLevel::Warn, st.error.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_cpui::CpuiApp;
    use clashlite::proxy::{Node, Snapshot};
    use clashlite::service::Status;
    use clashlite::subscriptions::Card;
    use cpui_test::{Harness, Role};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn lists_with(groups: Vec<Group>, chains: Vec<Chain>) -> Lists {
        Lists {
            id: 1,
            rules: vec![],
            rule_sets: vec![],
            groups,
            chains,
        }
    }

    fn snap(nodes: &[&str], groups: &[&str]) -> Snapshot {
        Snapshot {
            rules: None,
            providers: None,
            groups: groups
                .iter()
                .map(|n| clashlite::proxy::Group {
                    name: (*n).into(),
                    kind: "Selector".into(),
                    now: String::new(),
                    fixed: false,
                    members: vec![],
                })
                .collect(),
            nodes: nodes
                .iter()
                .map(|n| {
                    (
                        (*n).into(),
                        Node {
                            kind: "ss".into(),
                            delay: None,
                            udp: false,
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            mode: Default::default(),
        }
    }

    fn group(name: &str, members: &[&str]) -> Group {
        Group {
            name: name.into(),
            kind: "select".into(),
            members: members.iter().map(|m| (*m).into()).collect(),
            url: String::new(),
            interval: 300,
        }
    }

    #[test]
    fn group_validation_rejects_empty_conflict_self_and_bad_probe() {
        let lists = lists_with(vec![group("Existing", &["n1"])], vec![]);
        let s = snap(&["n1", "n2"], &[]);
        assert_eq!(
            validate_group(
                "  ",
                "select",
                &["n1".to_string()],
                "",
                "300",
                &lists,
                None,
                &s
            ),
            Err(GroupError::NameEmpty)
        );
        assert_eq!(
            validate_group(
                "Existing",
                "select",
                &["n1".to_string()],
                "",
                "300",
                &lists,
                None,
                &s
            ),
            Err(GroupError::NameConflict)
        );
        assert_eq!(
            validate_group("Fresh", "select", &[], "", "300", &lists, None, &s),
            Err(GroupError::MembersEmpty)
        );
        assert_eq!(
            validate_group(
                "Fresh",
                "select",
                &["Fresh".to_string()],
                "",
                "300",
                &lists,
                None,
                &s
            ),
            Err(GroupError::SelfReference)
        );
        assert_eq!(
            validate_group(
                "Fresh",
                "url-test",
                &["n1".to_string()],
                "ftp://x",
                "300",
                &lists,
                None,
                &s
            ),
            Err(GroupError::UrlInvalid)
        );
        assert_eq!(
            validate_group(
                "Fresh",
                "url-test",
                &["n1".to_string()],
                "",
                "10",
                &lists,
                None,
                &s
            ),
            Err(GroupError::IntervalInvalid)
        );
        let ok = validate_group(
            "Fresh",
            "url-test",
            &["n1".to_string()],
            "",
            "300",
            &lists,
            None,
            &s,
        )
        .expect("valid draft");
        assert_eq!(ok.interval, 300);
    }

    #[test]
    fn group_validation_rejects_cycle_through_existing_group() {
        let lists = lists_with(vec![group("A", &["B"])], vec![]);
        let s = snap(&["n1"], &[]);
        // Editing B (not present) as member of A would cycle B -> A -> B.
        assert_eq!(
            validate_group(
                "B",
                "select",
                &["A".to_string()],
                "",
                "300",
                &lists,
                None,
                &s
            ),
            Err(GroupError::Cycle)
        );
    }

    #[test]
    fn chain_validation_enforces_hops_and_concrete_later_hops() {
        let lists = lists_with(vec![group("G1", &["n1"])], vec![]);
        let s = snap(&["n1", "n2"], &["ProfileGroup"]);
        assert_eq!(
            validate_chain("C", &["n1".into()], &lists, None, &s),
            Err(ChainError::TooFewHops)
        );
        assert_eq!(
            validate_chain("C", &["n1".into(), "G1".into()], &lists, None, &s),
            Err(ChainError::NonConcreteHop(1))
        );
        assert_eq!(
            validate_chain("C", &["n1".into(), "n1".into()], &lists, None, &s),
            Err(ChainError::DuplicateHop(1))
        );
        assert_eq!(
            validate_chain("G1", &["n1".into(), "n2".into()], &lists, None, &s),
            Err(ChainError::NameConflict)
        );
        let many: Vec<String> = (0..9).map(|i| format!("n{i}")).collect();
        assert_eq!(
            validate_chain("C", &many, &lists, None, &s),
            Err(ChainError::TooManyHops)
        );
        let ok = validate_chain("C", &["G1".into(), "n2".into()], &lists, None, &s)
            .expect("group entry + concrete exit is valid");
        assert_eq!(ok.hops, vec!["G1".to_string(), "n2".into()]);
    }

    #[test]
    fn copy_name_suggests_numbered_suffix() {
        let existing = HashSet::from(["Chain".to_string(), "Chain 副本".to_string()]);
        assert_eq!(
            suggest_copy_name("Chain", &existing, "副本"),
            "Chain 副本 2"
        );
    }

    fn harness_with_card(groups: Vec<Group>, chains: Vec<Chain>) -> Harness<CpuiApp> {
        with_state(|s| *s = UiState::default());
        let _ = clashlite::session::groups();
        // Seed the session snapshot so candidates include concrete nodes.
        clashlite::session::note_groups(Ok(snap(&["cpui-node-a", "cpui-node-b"], &[])));
        let mut status = Status::default();
        status.library.cards = vec![Card {
            draft: None,
            missing_targets: vec![],
            interval: None,
            via: Default::default(),
            user_agent: None,
            timeout_secs: None,
            id: 7,
            name: "test".into(),
            origin: String::new(),
            local: None,
            remote: false,
            active: true,
            updated: 0,
            nodes: None,
            usage: None,
            routes: clashlite::routing::Routes {
                custom: vec![],
                rule_sets: vec![],
                groups: groups.clone(),
                chains: chains.clone(),
                ..Default::default()
            },
        }];
        let mut app = CpuiApp::for_test_with_status(Arc::new(status));
        app.drafts.open_dialog("custom");
        Harness::new(app)
    }

    #[test]
    fn tab_switches_between_groups_and_chains() {
        let mut h = harness_with_card(vec![group("G-Test", &["cpui-node-a"])], vec![]);
        h.resize(1200, 720);
        h.frame();
        assert!(
            h.find(Role::Button, clashlite::i18n::t().custom.new_group)
                .is_some()
        );
        h.click(Role::RadioButton, clashlite::i18n::t().custom.chains_title);
        assert!(
            h.find(Role::Button, clashlite::i18n::t().custom.new_chain)
                .is_some()
        );
        h.click(Role::RadioButton, clashlite::i18n::t().custom.groups_title);
        assert!(
            h.find(Role::Button, clashlite::i18n::t().custom.new_group)
                .is_some()
        );
    }

    #[test]
    fn new_group_editor_opens_and_validates_empty_name() {
        let mut h = harness_with_card(vec![], vec![]);
        h.resize(1200, 2400);
        h.click(Role::Button, clashlite::i18n::t().custom.new_group);
        assert!(
            h.find(Role::Button, clashlite::i18n::t().custom.group_save)
                .is_some()
        );
        // Saving without name/members surfaces the validation message.
        // The editor extends below the fold of the shell scroll pane.
        h.scroll_at((600.0, 1200.0), 0.0, 400.0);
        h.click(Role::Button, clashlite::i18n::t().custom.group_save);
        assert!(
            h.all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(clashlite::i18n::t().custom.group_name_empty))
                || h.app
                    .toasts
                    .iter()
                    .any(|t| t.message == clashlite::i18n::t().custom.group_name_empty)
        );
    }

    #[test]
    fn new_chain_editor_opens_with_entry_and_exit_pickers() {
        let mut h = harness_with_card(vec![], vec![]);
        h.resize(1200, 720);
        h.click(Role::RadioButton, clashlite::i18n::t().custom.chains_title);
        h.click(Role::Button, clashlite::i18n::t().custom.new_chain);
        assert!(
            h.find(Role::Button, clashlite::i18n::t().custom.chain_save)
                .is_some()
        );
        assert!(
            h.find(Role::Label, clashlite::i18n::t().custom.chain_role_entry)
                .is_some()
        );
        assert!(
            h.find(Role::Label, clashlite::i18n::t().custom.chain_role_exit)
                .is_some()
        );
    }

    #[test]
    fn close_button_closes_custom_dialog() {
        let mut h = harness_with_card(vec![], vec![]);
        h.resize(1200, 720);
        h.frame();
        h.click(Role::Button, clashlite::i18n::t().common.close);
        assert!(!h.app.drafts.dialog_open("custom"));
    }
}
