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
use crate::ui_cpui::pages::home::{flag_emoji, latency_color, node_region_code, without_flag};
use crate::ui_cpui::theme::{Palette, weight_bold, weight_medium, weight_semibold};
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::i18n::t as strings_t;
use clashlite::routing::{Chain, Custom, GROUP_KINDS, Group, MAX_CHAIN_HOPS, RuleSet, valid_field};
use clashlite::service::{Message, Phase};
use clashlite::subscriptions::Operation;
use cpui::{Color, Sizing, Style, Ui};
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
    initial_kind_idx: usize,
    initial_members: Vec<String>,
    initial_url: String,
    initial_interval: String,
    probe_open: bool,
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
            initial_interval: "300".into(),
            ..Self::default()
        };
    }
    fn open_edit(&mut self, idx: usize, group: &Group) {
        let kind_idx = GROUP_KINDS
            .iter()
            .position(|k| *k == group.kind)
            .unwrap_or(0);
        let interval = group.interval.max(30).to_string();
        *self = Self {
            name: group.name.clone(),
            kind_idx,
            url: group.url.clone(),
            interval: interval.clone(),
            members: group.members.clone(),
            editing: Some(idx),
            original_name: group.name.clone(),
            initial_name: group.name.clone(),
            initial_kind_idx: kind_idx,
            initial_members: group.members.clone(),
            initial_url: group.url.clone(),
            initial_interval: interval,
            search: String::new(),
            tab: 0,
            probe_open: false,
        };
    }
    fn dirty(&self) -> bool {
        self.name != self.initial_name
            || self.kind_idx != self.initial_kind_idx
            || self.members != self.initial_members
            || self.url != self.initial_url
            || self.interval != self.initial_interval
    }
}

#[derive(Clone, Default)]
struct ChainDraft {
    name: String,
    hops: Vec<String>,
    editing: Option<usize>,
    initial_name: String,
    initial_hops: Vec<String>,
    open_picker: Option<usize>,
    picker_query: String,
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
            ..Self::default()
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ErrorLoc {
    Name,
    Members,
    Url,
    Interval,
    Hop(usize),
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
    error_loc: Option<ErrorLoc>,
    chain_menu: Option<usize>,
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
    display_name: String,
    kind: MemberKind,
    region_code: String,
    region_label: String,
}

/// Short region label for the member pool (NSH `region_short_label`):
/// the localized country name from the shared flag metadata.
fn region_label_short(code: &str) -> String {
    if code.is_empty() {
        return String::new();
    }
    static META: std::sync::LazyLock<HashMap<String, (String, String)>> =
        std::sync::LazyLock::new(|| {
            let mut map = HashMap::new();
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(include_str!(
                "../../../assets/flags/meta.json"
            )) && let Some(obj) = v.as_object()
            {
                for (k, val) in obj {
                    let get =
                        |f: &str| val.get(f).and_then(|x| x.as_str()).unwrap_or("").to_owned();
                    map.insert(k.clone(), (get("zh"), get("en")));
                }
            }
            map
        });
    let meta = &*META;
    let is_zh = strings_t().language.name.contains("中文"); // l10n: data
    if let Some((zh, en)) = meta.get(code) {
        if is_zh && !zh.is_empty() {
            return zh.clone();
        }
        if !en.is_empty() {
            return en.clone();
        }
    }
    code.to_owned()
}

fn snapshot(app: &CpuiApp) -> clashlite::proxy::Snapshot {
    clashlite::session::groups()
        .map(|s| (*s).clone())
        .unwrap_or_else(|| {
            // Fall back to route targets when no proxy snapshot has arrived.
            let mut snap = clashlite::proxy::Snapshot {
                rules: None,
                providers: None,
                provider_error: None,
                provider_update: false,
                groups: Vec::new(),
                nodes: Default::default(),
                fixed_targets: Default::default(),
                local_groups: Default::default(),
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
    let ct = &strings_t().custom;
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (name, meta) in &snap.nodes {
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
        let region_code = node_region_code(name, Some(meta.kind.as_str())).unwrap_or_default();
        out.push(Candidate {
            display_name: without_flag(name).to_owned(),
            region_label: region_label_short(&region_code),
            region_code,
            name: name.clone(),
            kind: MemberKind::Node,
        });
    }
    out.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });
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
            display_name: name.to_owned(),
            region_label: ct.group_kind_group.to_owned(),
            region_code: String::new(),
            name: name.to_owned(),
            kind: MemberKind::Group,
        });
    }
    for ch in &lists.chains {
        if self_set.contains(ch.name.as_str()) || !seen.insert(ch.name.clone()) {
            continue;
        }
        out.push(Candidate {
            display_name: ch.name.clone(),
            region_label: ct.group_kind_chain.to_owned(),
            region_code: String::new(),
            name: ch.name.clone(),
            kind: MemberKind::Chain,
        });
    }
    for (name, label) in [
        ("DIRECT", ct.group_kind_direct),
        ("REJECT", ct.group_kind_reject),
    ] {
        if self_set.contains(name) || !seen.insert(name.to_owned()) {
            continue;
        }
        out.push(Candidate {
            display_name: name.to_owned(),
            region_label: label.to_owned(),
            region_code: String::new(),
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
            kind_ok
                && (q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || c.display_name.to_lowercase().contains(&q)
                    || c.region_code.to_lowercase().contains(&q)
                    || c.region_label.to_lowercase().contains(&q))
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

const ICON_PLUS: &str = include_str!("../../../assets/ui/plus.svg");
const ICON_EARTH: &str = include_str!("../../../assets/ui/earth.svg");
const ICON_LAYERS: &str = include_str!("../../../assets/ui/layers.svg");
const ICON_LINK: &str = include_str!("../../../assets/ui/link.svg");
const ICON_SEARCH: &str = include_str!("../../../assets/ui/search.svg");
const ICON_CHECK: &str = include_str!("../../../assets/ui/check.svg");
const ICON_GRIP: &str = include_str!("../../../assets/ui/grip-vertical.svg");
const ICON_MINUS: &str = include_str!("../../../assets/ui/minus.svg");
const ICON_LOCK: &str = include_str!("../../../assets/ui/lock.svg");
const ICON_INFO: &str = include_str!("../../../assets/ui/info-circle-filled.svg");
const ICON_CLOSE: &str = include_str!("../../../assets/ui/window-close.svg");
const ICON_CHEVRON_DOWN: &str = include_str!("../../../assets/ui/chevron-down.svg");
const ICON_MAP_PIN: &str = include_str!("../../../assets/ui/map-pin.svg");
const ICON_MORE: &str = include_str!("../../../assets/ui/more-horizontal.svg");
const ICON_REJECT: &str = include_str!("../../../assets/ui/octagon-x-filled.svg");

fn rule_color(pal: &Palette) -> Color {
    pal.muted.alpha(36.0 / 255.0)
}

fn danger_soft(pal: &Palette) -> Color {
    Color::hex(tokens::DANGER_SOFT.pick(pal.dark))
}

fn paint_text(ui: &mut Ui<'_>, text: &str, size: f32, weight: cpui::FontWeight, color: Color) {
    ui.text(text.to_owned())
        .text_size(size)
        .font_weight(weight)
        .text_color(color);
}

fn icon(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    key: &str,
    svg: &str,
    size: f32,
    color: Color,
    alt: &str,
) {
    let raster = ((size * 2.0) as u32).max(1);
    match app.assets.bitmap(key, svg, raster, Some(color)) {
        Some(b) => {
            ui.image(&b).size(size, size).alt(alt.to_owned());
        }
        None => {
            ui.text(alt.to_owned()).text_size(size).text_color(color);
        }
    }
}

fn classify_member(
    name: &str,
    snap: &clashlite::proxy::Snapshot,
    lists: &Lists,
) -> (MemberKind, String) {
    if matches!(name, "DIRECT" | "REJECT") {
        (MemberKind::Builtin, String::new())
    } else if lists.chains.iter().any(|c| c.name == name) {
        (MemberKind::Chain, String::new())
    } else if snap.groups.iter().any(|g| g.name == name)
        || lists.groups.iter().any(|g| g.name == name)
    {
        (MemberKind::Group, String::new())
    } else {
        let kind = snap.nodes.get(name).map(|n| n.kind.as_str());
        (
            MemberKind::Node,
            node_region_code(name, kind).unwrap_or_default(),
        )
    }
}

/// NSH `member_icon`: flag badge (19x14 box, emoji in CPUI) or a  (h+1)px
/// muted glyph for group/chain/builtin/region-less nodes.
#[allow(clippy::too_many_arguments)]
fn member_icon(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    name: &str,
    kind: MemberKind,
    region_code: &str,
    w: f32,
    h: f32,
) {
    ui.container(Style::row().w(w).h(h).items_center().justify_center())
        .children(|ui| match kind {
            MemberKind::Node if !region_code.is_empty() => {
                ui.text(flag_emoji(region_code)).text_size(13.0);
            }
            MemberKind::Node => icon(ui, app, "earth", ICON_EARTH, h + 1.0, pal.muted, name),
            MemberKind::Group => icon(ui, app, "layers", ICON_LAYERS, h + 1.0, pal.muted, name),
            MemberKind::Chain => icon(ui, app, "link", ICON_LINK, h + 1.0, pal.muted, name),
            MemberKind::Builtin => {
                if name == "REJECT" {
                    icon(ui, app, "reject", ICON_REJECT, h + 1.0, pal.danger, name);
                } else {
                    icon(ui, app, "earth", ICON_EARTH, h + 1.0, pal.muted, name);
                }
            }
        });
}

/// NSH `close_btn`: transparent 28x28, 15px close glyph, hover fill.
fn close_x(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) -> bool {
    let label = strings_t().common.close;
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .w(28.0)
                .h(28.0)
                .rounded(tokens::CONTROL_RADIUS)
                .items_center()
                .justify_center(),
        ),
        pal,
    )
    .children(|ui| {
        icon(ui, app, "window-close", ICON_CLOSE, 15.0, pal.muted, label);
        clicked = c::overlay_click(ui, label, true);
    });
    clicked
}

/// 28px chip button (NSH group/chain row actions): `px_2`, chip radius,
/// TEXT_SMALL Medium, hover fill.
fn chip_btn(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    label: &str,
    enabled: bool,
    fg: Color,
    hover_bg: Color,
) -> bool {
    let mut style = Style::row()
        .h(28.0)
        .px(8.0)
        .rounded(tokens::CHIP_RADIUS)
        .items_center()
        .justify_center();
    if !enabled {
        style = style.opacity(tokens::DISABLED_OPACITY);
    }
    let container = ui.container(style);
    let container = if enabled {
        c::hover_look(container, hover_bg, Some(tokens::PRESSED_OPACITY))
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        paint_text(ui, label, tokens::TEXT_SMALL, weight_medium(), fg);
        clicked = c::overlay_click(ui, label, enabled);
    });
    clicked
}

/// Fixed-height solid footer button (NSH editor footers): 34px in group
/// editor, 32px (`BTN_H`) in chain editor / delete confirms.
#[allow(clippy::too_many_arguments)]
fn solid_btn(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    label: &str,
    enabled: bool,
    h: f32,
    pxv: f32,
    bg: Color,
    fg: Color,
    size: f32,
    weight: cpui::FontWeight,
    hover_bg: Color,
) -> bool {
    let mut style = Style::row()
        .h(h)
        .px(pxv)
        .rounded(tokens::CONTROL_RADIUS)
        .bg(bg)
        .items_center()
        .justify_center();
    if !enabled {
        style = style.opacity(0.45);
    }
    let container = ui.container(style);
    let container = if enabled {
        c::hover_look(container, hover_bg, Some(tokens::PRESSED_OPACITY))
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        paint_text(ui, label, size, weight, fg);
        clicked = c::overlay_click(ui, label, enabled);
    });
    clicked
}

/// NSH `action()`: 32px, `px_3`, control fill, 1px edge border, ink
/// TEXT_SMALL Medium (confirm-row Cancel / keep-editing).
fn bordered_btn(ui: &mut Ui<'_>, pal: &Palette, label: &str, enabled: bool) -> bool {
    let mut style = Style::row()
        .h(tokens::BTN_H)
        .px(12.0)
        .rounded(tokens::CONTROL_RADIUS)
        .bg(pal.control)
        .border(1.0, pal.edge)
        .items_center()
        .justify_center();
    if !enabled {
        style = style.opacity(tokens::DISABLED_OPACITY);
    }
    let container = ui.container(style);
    let container = if enabled {
        c::hover_fill_look(container, pal)
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        paint_text(ui, label, tokens::TEXT_SMALL, weight_medium(), pal.ink);
        clicked = c::overlay_click(ui, label, enabled);
    });
    clicked
}

/// Header row shared by the NSH list/empty/editor views: 17px SemiBold
/// title (+ baseline count) with the 28px close button at the trailing edge.
fn header_row(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    title: &str,
    count: Option<String>,
) -> bool {
    let mut closed = false;
    ui.row()
        .w(Sizing::FILL)
        .items_center()
        .justify_between()
        .gap(12.0)
        .children(|ui| {
            ui.row().gap(8.0).items_baseline().children(|ui| {
                paint_text(ui, title, 17.0, weight_semibold(), pal.ink);
                if let Some(n) = &count {
                    ui.text(n.clone())
                        .text_size(tokens::TEXT_SMALL)
                        .tabular_nums(true)
                        .text_color(pal.muted);
                }
            });
            closed = close_x(ui, app, pal);
        });
    closed
}

fn centered_panel(ui: &mut Ui<'_>, width: f32, content: impl FnOnce(&mut Ui<'_>)) {
    ui.row().w(Sizing::FILL).justify_center().children(|ui| {
        ui.container(Style::column().w(width).gap(12.0))
            .children(content);
    });
}

/// Dialog width matching NSH: 584 (groups list/empty), 794 (groups editor)
/// and 576 (chains).
pub(crate) fn dialog_width() -> f32 {
    with_state(|st| {
        if st.editing_group {
            794.0
        } else if st.editing_chain || st.tab == 1 {
            576.0
        } else {
            584.0
        }
    })
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let mut st = with_state(|s| s.clone());
    let lists = Lists::active(app).unwrap_or_default();
    let ready = !app.status.library.busy && app.status.library.cards.iter().any(|card| card.active);
    let snap = snapshot(app);
    let target_w = dialog_width();
    let panel_inner = (ui.window_size().0 - 48.0).clamp(240.0, target_w) - 40.0;

    // Editors are full views (own header + footer, no tab switcher and no
    // bottom Close, matching the NSH editor modals).
    let closed = if st.editing_group {
        render_group_editor(ui, app, pal, &mut st, &lists, &snap, ready, panel_inner)
    } else if st.editing_chain {
        render_chain_editor(ui, app, pal, &mut st, &lists, &snap, ready, panel_inner)
    } else {
        // NSH ships groups and chains as separate modals; the CPUI dialog
        // merges them behind this switcher (28px compact stops).
        let tabs: [(&str, Option<(&str, &str)>); 2] =
            [(ct.groups_title, None), (ct.chains_title, None)];
        let changed = c::segmented_bar_icons(
            ui,
            pal,
            &mut app.assets,
            ct.groups_title,
            &mut st.tab,
            &tabs,
            c::SEGMENTED_BAR_H_COMPACT,
        );
        if changed {
            st.confirm_group_delete = None;
            st.confirm_chain_delete = None;
            st.chain_menu = None;
            st.error.clear();
        }
        if st.tab == 0 {
            render_group_list(ui, app, pal, &mut st, &lists, &snap, ready, panel_inner)
        } else {
            render_chain_list(ui, app, pal, &mut st, &lists, &snap, ready, panel_inner)
        }
    };

    if closed {
        app.drafts.close_dialog();
        with_state(|s| *s = UiState::default());
        return;
    }
    with_state(|s| *s = st);
}

#[allow(clippy::too_many_arguments)]
fn render_group_list(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    ready: bool,
    panel_inner: f32,
) -> bool {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let width = 584.0f32.min(panel_inner);
    let mut closed = false;
    centered_panel(ui, width, |ui| {
        closed = header_row(ui, app, pal, ct.groups_title, None);
        if lists.groups.is_empty() {
            // NSH `groups/empty.rs`: art (160x78, animated there; CPUI
            // draws no canvas art), 17px SemiBold title, TEXT_SMALL
            // description capped at 360, 34px primary create button.
            let mut create = false;
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .items_center()
                    .justify_center()
                    .pt(12.0)
                    .pb(20.0)
                    .px(24.0)
                    .gap(12.0),
            )
            .children(|ui| {
                ui.column()
                    .w(Sizing::FILL)
                    .items_center()
                    .gap(6.0)
                    .children(|ui| {
                        paint_text(ui, ct.group_empty_title, 17.0, weight_semibold(), pal.ink);
                        ui.text(ct.group_empty_desc.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                    });
                let mut style = Style::row()
                    .h(34.0)
                    .px(16.0)
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.primary_fill)
                    .items_center()
                    .justify_center()
                    .gap(6.0);
                if !ready {
                    style = style.opacity(tokens::DISABLED_OPACITY);
                }
                let container = ui.container(style);
                let container = if ready {
                    c::hover_look(container, pal.accent_hover, Some(tokens::PRESSED_OPACITY))
                } else {
                    container
                };
                container.children(|ui| {
                    icon(
                        ui,
                        app,
                        "plus",
                        ICON_PLUS,
                        14.0,
                        pal.on_primary,
                        ct.new_group,
                    );
                    paint_text(ui, ct.new_group, 13.0, weight_semibold(), pal.on_primary);
                    create = c::overlay_click(ui, ct.new_group, ready);
                });
            });
            closed = closed
                || create && {
                    st.group.open_new(None);
                    st.editing_group = true;
                    st.error.clear();
                    st.error_loc = None;
                    st.confirm_discard = false;
                    false
                };
            return;
        }
        // NSH `groups/list.rs` second row: count caption left, 28px
        // accent "new" chip right.
        let mut create = false;
        ui.row()
            .w(Sizing::FILL)
            .items_center()
            .justify_between()
            .gap(12.0)
            .children(|ui| {
                paint_text(
                    ui,
                    &ct.group_count(lists.groups.len()),
                    tokens::TEXT_CAPTION,
                    cpui::FontWeight::NORMAL,
                    pal.muted,
                );
                let mut style = Style::row()
                    .h(28.0)
                    .px(8.0)
                    .gap(5.0)
                    .rounded(tokens::CHIP_RADIUS)
                    .items_center()
                    .justify_center();
                if !ready {
                    style = style.opacity(tokens::DISABLED_OPACITY);
                }
                let container = ui.container(style);
                let container = if ready {
                    c::hover_fill_look(container, pal)
                } else {
                    container
                };
                container.children(|ui| {
                    icon(ui, app, "plus", ICON_PLUS, 13.0, pal.accent, ct.new_group);
                    paint_text(
                        ui,
                        ct.new_group,
                        tokens::TEXT_SMALL,
                        weight_medium(),
                        pal.accent,
                    );
                    create = c::overlay_click(ui, ct.new_group, ready);
                });
            });
        if create {
            st.group.open_new(None);
            st.editing_group = true;
            st.error.clear();
            st.error_loc = None;
            st.confirm_discard = false;
        }
        ui.column().w(Sizing::FILL).gap(0.0).children(|ui| {
            for (k, g) in lists.groups.iter().enumerate() {
                if k > 0 {
                    ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
                        .children(|_| {});
                }
                if st.confirm_group_delete == Some(k) {
                    let (rules, groups_n, chains_n) = lists.group_refs(&g.name, Some(k));
                    // NSH delete-confirm strip: danger-soft fill, message
                    // TEXT_SMALL Medium ink + refs TEXT_CAPTION danger,
                    // Cancel (NSH `action`) + 32px danger Remove.
                    let mut cancel = false;
                    let mut del = false;
                    ui.container(
                        Style::row()
                            .w(Sizing::FILL)
                            .py(12.0)
                            .px(12.0)
                            .my(4.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .bg(danger_soft(pal))
                            .items_center()
                            .justify_between()
                            .gap(12.0),
                    )
                    .children(|ui| {
                        ui.column().gap(2.0).children(|ui| {
                            paint_text(
                                ui,
                                &ct.group_delete_confirm(&g.name),
                                tokens::TEXT_SMALL,
                                weight_medium(),
                                pal.ink,
                            );
                            if rules + groups_n + chains_n > 0 {
                                ui.text(ct.group_delete_refs(rules, groups_n, chains_n))
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.danger);
                            }
                        });
                        ui.row().gap(8.0).items_center().children(|ui| {
                            cancel = bordered_btn(ui, pal, strings.common.cancel, true);
                            del = solid_btn(
                                ui,
                                pal,
                                strings.common.remove,
                                ready,
                                tokens::BTN_H,
                                12.0,
                                pal.danger_fill,
                                pal.on_primary,
                                tokens::TEXT_SMALL,
                                weight_medium(),
                                pal.danger_hover,
                            );
                        });
                    });
                    if cancel {
                        st.confirm_group_delete = None;
                    }
                    if del {
                        delete_group(app, lists, &g.name);
                        st.confirm_group_delete = None;
                    }
                    continue;
                }
                // NSH group row: min-height 68, px8 py12, layers glyph,
                // name 14 SemiBold (the whole body opens the editor),
                // summary + up-to-3 member preview icons / "+N".
                let mut open = false;
                let mut edit = false;
                let mut del = false;
                c::hover_fill_look(
                    ui.row()
                        .w(Sizing::FILL)
                        .min_h(68.0)
                        .px(8.0)
                        .py(12.0)
                        .rounded(tokens::CONTROL_RADIUS)
                        .items_center()
                        .gap(12.0),
                    pal,
                )
                .children(|ui| {
                    icon(ui, app, "layers", ICON_LAYERS, 18.0, pal.muted, &g.name);
                    ui.row().gap(12.0).items_center().children(|ui| {
                        ui.column().gap(5.0).children(|ui| {
                            paint_text(ui, &g.name, 14.0, weight_semibold(), pal.ink);
                            ui.row().gap(10.0).items_center().children(|ui| {
                                paint_text(
                                    ui,
                                    &format!(
                                        "{} · {}",
                                        strategy_label(&g.kind),
                                        ct.group_members_count(g.members.len())
                                    ),
                                    tokens::TEXT_CAPTION,
                                    cpui::FontWeight::NORMAL,
                                    pal.muted,
                                );
                                ui.row().gap(5.0).items_center().children(|ui| {
                                    for m in g.members.iter().take(3) {
                                        let (kind, code) = classify_member(m, snap, lists);
                                        member_icon(ui, app, pal, m, kind, &code, 17.0, 12.0);
                                    }
                                    if g.members.len() > 3 {
                                        paint_text(
                                            ui,
                                            &ct.group_more_members(g.members.len() - 3),
                                            tokens::TEXT_CAPTION,
                                            cpui::FontWeight::NORMAL,
                                            pal.muted,
                                        );
                                    }
                                });
                            });
                        });
                        open = c::overlay_click(ui, &g.name, ready);
                    });
                    ui.row().gap(4.0).items_center().children(|ui| {
                        edit = chip_btn(
                            ui,
                            pal,
                            strings.common.edit,
                            ready,
                            pal.accent,
                            pal.hover_fill,
                        );
                        del = chip_btn(
                            ui,
                            pal,
                            strings.common.remove,
                            ready,
                            pal.muted,
                            danger_soft(pal),
                        );
                    });
                });
                if open || edit {
                    st.group.open_edit(k, g);
                    st.editing_group = true;
                    st.error.clear();
                    st.error_loc = None;
                    st.confirm_discard = false;
                }
                if del {
                    st.confirm_group_delete = Some(k);
                }
            }
        });
        ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
            .children(|_| {});
        ui.text(ct.group_list_note.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
    });
    closed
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

fn hop_badge_icon(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    name: &str,
    snap: &clashlite::proxy::Snapshot,
    lists: &Lists,
) {
    let is_group =
        snap.groups.iter().any(|g| g.name == name) || lists.groups.iter().any(|g| g.name == name);
    if is_group {
        ui.container(Style::row().w(16.0).h(16.0).items_center().justify_center())
            .children(|ui| {
                icon(ui, app, "layers", ICON_LAYERS, 14.0, pal.muted, name);
            });
    } else {
        let kind = snap.nodes.get(name).map(|n| n.kind.as_str());
        let code = node_region_code(name, kind).unwrap_or_default();
        ui.container(Style::row().w(16.0).h(16.0).items_center().justify_center())
            .children(|ui| {
                if code.is_empty() {
                    icon(ui, app, "earth", ICON_EARTH, 15.0, pal.muted, name);
                } else {
                    ui.text(flag_emoji(&code)).text_size(12.0);
                }
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_chain_list(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    ready: bool,
    panel_inner: f32,
) -> bool {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let width = 576.0f32.min(panel_inner);
    let running = app.status.phase == Phase::Running;
    let mut closed = false;
    centered_panel(ui, width, |ui| {
        // NSH `chains/list.rs` header: title + count left, 28px accent
        // "new" chip + close right. (Empty view: same header, then art.)
        let mut create = false;
        ui.row()
            .w(Sizing::FILL)
            .items_center()
            .justify_between()
            .gap(12.0)
            .children(|ui| {
                ui.row().gap(8.0).items_baseline().children(|ui| {
                    paint_text(ui, ct.chains_title, 17.0, weight_semibold(), pal.ink);
                    ui.text(lists.chains.len().to_string())
                        .text_size(tokens::TEXT_SMALL)
                        .tabular_nums(true)
                        .text_color(pal.muted);
                });
                ui.row().gap(8.0).items_center().children(|ui| {
                    // NSH empty header carries no create chip (the
                    // empty-view button is the only "new chain" action).
                    if !lists.chains.is_empty() {
                        let mut style = Style::row()
                            .h(28.0)
                            .px(10.0)
                            .gap(5.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .items_center()
                            .justify_center();
                        if !ready {
                            style = style.opacity(tokens::DISABLED_OPACITY);
                        }
                        let container = ui.container(style);
                        let container = if ready {
                            c::hover_fill_look(container, pal)
                        } else {
                            container
                        };
                        container.children(|ui| {
                            icon(
                                ui,
                                app,
                                "plus",
                                ICON_PLUS,
                                13.0,
                                pal.accent,
                                ct.chain_new_short,
                            );
                            paint_text(
                                ui,
                                ct.chain_new_short,
                                tokens::TEXT_SMALL,
                                weight_medium(),
                                pal.accent,
                            );
                            create = c::overlay_click(ui, ct.chain_new_short, ready);
                        });
                    }
                    closed = close_x(ui, app, pal);
                });
            });
        if create {
            st.chain.open_new();
            st.editing_chain = true;
            st.error.clear();
            st.error_loc = None;
            st.confirm_discard = false;
            return;
        }
        if lists.chains.is_empty() {
            // NSH `chains/empty.rs`: route art (300x76, animated there),
            // TEXT_SMALL description capped at 340, 32px primary button.
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .items_center()
                    .justify_center()
                    .pt(8.0)
                    .pb(8.0)
                    .gap(16.0),
            )
            .children(|ui| {
                ui.text(ct.chain_empty_desc.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                let mut style = Style::row()
                    .h(tokens::BTN_H)
                    .px(18.0)
                    .gap(6.0)
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.primary_fill)
                    .items_center()
                    .justify_center();
                if !ready {
                    style = style.opacity(tokens::DISABLED_OPACITY);
                }
                let container = ui.container(style);
                let container = if ready {
                    c::hover_look(container, pal.accent_hover, Some(tokens::PRESSED_OPACITY))
                } else {
                    container
                };
                let mut clicked = false;
                container.children(|ui| {
                    icon(
                        ui,
                        app,
                        "plus",
                        ICON_PLUS,
                        14.0,
                        pal.on_primary,
                        ct.chain_new_short,
                    );
                    paint_text(
                        ui,
                        ct.chain_new_short,
                        tokens::TEXT_SMALL,
                        weight_medium(),
                        pal.on_primary,
                    );
                    clicked = c::overlay_click(ui, ct.chain_new_short, ready);
                });
                if clicked {
                    st.chain.open_new();
                    st.editing_chain = true;
                    st.error.clear();
                    st.error_loc = None;
                    st.confirm_discard = false;
                }
            });
            return;
        }
        let group_set: HashSet<&str> = snap
            .groups
            .iter()
            .map(|g| g.name.as_str())
            .chain(lists.groups.iter().map(|g| g.name.as_str()))
            .collect();
        let existing_names: HashSet<String> = lists
            .chains
            .iter()
            .map(|ch| ch.name.clone())
            .chain(lists.groups.iter().map(|g| g.name.clone()))
            .chain(snap.groups.iter().map(|g| g.name.clone()))
            .chain(snap.nodes.keys().cloned())
            .collect();
        ui.column().w(Sizing::FILL).gap(0.0).children(|ui| {
            for (k, ch) in lists.chains.iter().enumerate() {
                if k > 0 {
                    ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
                        .children(|_| {});
                }
                if st.confirm_chain_delete == Some(k) {
                    let (rules, groups_n, chains_n) = chain_refs_pub(lists, &ch.name, Some(k));
                    let mut cancel = false;
                    let mut del = false;
                    ui.container(
                        Style::row()
                            .w(Sizing::FILL)
                            .py(12.0)
                            .px(8.0)
                            .my(4.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .bg(danger_soft(pal))
                            .items_center()
                            .justify_between()
                            .gap(12.0),
                    )
                    .children(|ui| {
                        ui.column().gap(2.0).children(|ui| {
                            paint_text(
                                ui,
                                &ct.chain_delete_confirm(&ch.name),
                                tokens::TEXT_SMALL,
                                weight_medium(),
                                pal.ink,
                            );
                            if rules + groups_n + chains_n > 0 {
                                ui.text(ct.chain_delete_refs(rules, groups_n, chains_n))
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.danger);
                            }
                        });
                        ui.row().gap(8.0).items_center().children(|ui| {
                            cancel = bordered_btn(ui, pal, strings.common.cancel, true);
                            del = solid_btn(
                                ui,
                                pal,
                                strings.common.remove,
                                ready,
                                tokens::BTN_H,
                                12.0,
                                pal.danger_fill,
                                pal.on_primary,
                                tokens::TEXT_SMALL,
                                weight_medium(),
                                pal.danger_hover,
                            );
                        });
                    });
                    if cancel {
                        st.confirm_chain_delete = None;
                    }
                    if del {
                        delete_chain(app, lists, &ch.name);
                        st.confirm_chain_delete = None;
                    }
                    continue;
                }
                // Status bits (NSH list title row): missing hop (danger),
                // failed hop (warn), measured latency, trailing no-UDP.
                let chain_meta = snap.nodes.get(&ch.name);
                let chain_ms = chain_meta.and_then(|v| v.delay);
                let mut missing: Vec<&String> = Vec::new();
                let mut failed: Vec<(usize, &String)> = Vec::new();
                let mut no_udp = chain_meta.is_some_and(|v| !v.udp);
                for (idx, hop) in ch.hops.iter().enumerate() {
                    let known = snap.nodes.contains_key(hop)
                        || group_set.contains(hop.as_str())
                        || lists.chains[..k].iter().any(|p| p.name == *hop);
                    if !snap.nodes.is_empty() && !known {
                        missing.push(hop);
                    }
                    if let Some(meta) = snap.nodes.get(hop) {
                        if !group_set.contains(hop.as_str()) && !meta.udp && meta.kind != "—" {
                            no_udp = true;
                        }
                        if running && meta.delay == Some(0) {
                            failed.push((idx + 1, hop));
                        }
                    }
                }
                let can_test = running
                    && !app.status.testing()
                    && chain_meta.is_some()
                    && app.status.delay_node.as_deref() != Some(ch.name.as_str());
                let testing_this = app.status.delay_node.as_deref() == Some(ch.name.as_str());

                let mut open = false;
                let mut menu = false;
                c::hover_fill_look(
                    ui.row()
                        .w(Sizing::FILL)
                        .mx(-8.0)
                        .px(4.0)
                        .my(2.0)
                        .rounded(tokens::CONTROL_RADIUS)
                        .items_center()
                        .gap(8.0),
                    pal,
                )
                .children(|ui| {
                    ui.column().gap(5.0).py(12.0).px(8.0).children(|ui| {
                        ui.row()
                            .w(Sizing::FILL)
                            .items_center()
                            .justify_between()
                            .gap(8.0)
                            .children(|ui| {
                                paint_text(ui, &ch.name, 14.0, weight_medium(), pal.ink);
                                ui.row().gap(8.0).items_center().children(|ui| {
                                    if !missing.is_empty() {
                                        paint_text(
                                            ui,
                                            ct.chain_missing_short,
                                            tokens::TEXT_CAPTION,
                                            cpui::FontWeight::NORMAL,
                                            pal.danger,
                                        );
                                    } else if !failed.is_empty() {
                                        paint_text(
                                            ui,
                                            ct.chain_timeout_short,
                                            tokens::TEXT_CAPTION,
                                            cpui::FontWeight::NORMAL,
                                            pal.warn,
                                        );
                                    } else if running && let Some(ms) = chain_ms {
                                        if ms > 0 {
                                            ui.text(format!("{ms} ms"))
                                                .text_size(tokens::TEXT_CAPTION)
                                                .tabular_nums(true)
                                                .text_color(latency_color(pal, ms));
                                        } else {
                                            paint_text(
                                                ui,
                                                ct.chain_timeout_short,
                                                tokens::TEXT_CAPTION,
                                                cpui::FontWeight::NORMAL,
                                                pal.warn,
                                            );
                                        }
                                    }
                                    if no_udp {
                                        paint_text(
                                            ui,
                                            ct.chain_udp_off_short,
                                            tokens::TEXT_CAPTION,
                                            cpui::FontWeight::NORMAL,
                                            pal.muted,
                                        );
                                    }
                                });
                            });
                        // Path line: full for 2..=4 hops, compact
                        // entry -> ... N hops -> exit for 5..=8.
                        ui.row().gap(6.0).items_center().children(|ui| {
                            let arrow = |ui: &mut Ui<'_>| {
                                ui.text("→".to_owned())
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.muted.alpha(160.0 / 255.0));
                            };
                            if (5..=8).contains(&ch.hops.len()) {
                                let first = &ch.hops[0];
                                let last = &ch.hops[ch.hops.len() - 1];
                                hop_badge_icon(ui, app, pal, first, snap, lists);
                                paint_text(
                                    ui,
                                    first,
                                    tokens::TEXT_SMALL,
                                    cpui::FontWeight::NORMAL,
                                    pal.muted,
                                );
                                arrow(ui);
                                paint_text(
                                    ui,
                                    &format!("··· {}", ct.chain_middle_hops(ch.hops.len() - 2)),
                                    tokens::TEXT_CAPTION,
                                    cpui::FontWeight::NORMAL,
                                    pal.muted,
                                );
                                arrow(ui);
                                hop_badge_icon(ui, app, pal, last, snap, lists);
                                paint_text(
                                    ui,
                                    last,
                                    tokens::TEXT_SMALL,
                                    cpui::FontWeight::NORMAL,
                                    pal.muted,
                                );
                            } else {
                                for (idx, hop) in ch.hops.iter().enumerate() {
                                    if idx > 0 {
                                        arrow(ui);
                                    }
                                    hop_badge_icon(ui, app, pal, hop, snap, lists);
                                    paint_text(
                                        ui,
                                        hop,
                                        tokens::TEXT_SMALL,
                                        cpui::FontWeight::NORMAL,
                                        pal.muted,
                                    );
                                }
                            }
                        });
                        open = c::overlay_click(ui, &ch.name, ready);
                    });
                    // 28x28 "more" trigger (NSH menu button).
                    let style = Style::row()
                        .w(28.0)
                        .h(28.0)
                        .rounded(tokens::CONTROL_RADIUS)
                        .items_center()
                        .justify_center();
                    c::hover_fill_look(ui.container(style), pal).children(|ui| {
                        icon(
                            ui,
                            app,
                            "more-horizontal",
                            ICON_MORE,
                            16.0,
                            pal.muted,
                            ct.chain_more_actions,
                        );
                        menu = c::overlay_click(ui, ct.chain_more_actions, true);
                    });
                });
                if menu {
                    st.chain_menu = if st.chain_menu == Some(k) {
                        None
                    } else {
                        Some(k)
                    };
                }
                if open {
                    st.chain.open_edit(k, ch);
                    st.editing_chain = true;
                    st.error.clear();
                    st.error_loc = None;
                    st.confirm_discard = false;
                }
                // Inline menu panel (NSH 152px popup, end-aligned):
                // edit / test delay / copy / separator / delete.
                if st.chain_menu == Some(k) {
                    let mut act_edit = false;
                    let mut act_test = false;
                    let mut act_copy = false;
                    let mut act_del = false;
                    ui.row().w(Sizing::FILL).justify_end().children(|ui| {
                        ui.container(
                            Style::column()
                                .w(152.0)
                                .p(4.0)
                                .gap(2.0)
                                .rounded(tokens::CONTROL_RADIUS)
                                .bg(pal.surface)
                                .border(1.0, pal.edge),
                        )
                        .children(|ui| {
                            let item = |ui: &mut Ui<'_>, label: &str, enabled: bool| -> bool {
                                chip_btn(ui, pal, label, enabled, pal.ink, pal.hover_fill)
                            };
                            act_edit = item(ui, ct.chain_edit_action, ready);
                            act_test = item(
                                ui,
                                if testing_this {
                                    strings.home.testing_delay
                                } else {
                                    ct.chain_test_delay
                                },
                                can_test,
                            );
                            act_copy = item(ui, ct.chain_copy_action, ready);
                            ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
                                .children(|_| {});
                            act_del = item(ui, ct.chain_delete_action, ready);
                        });
                    });
                    st.chain_menu = None;
                    if act_edit {
                        st.chain.open_edit(k, ch);
                        st.editing_chain = true;
                        st.error.clear();
                        st.error_loc = None;
                        st.confirm_discard = false;
                    } else if act_test {
                        clashlite::session::send(Message::Proxy(
                            clashlite::proxy::Request::NodeDelay(ch.name.clone()),
                        ));
                    } else if act_copy {
                        st.chain
                            .open_duplicate(ch, &existing_names, ct.chain_copy_suffix);
                        st.editing_chain = true;
                        st.error.clear();
                        st.error_loc = None;
                        st.confirm_discard = false;
                    } else if act_del {
                        st.confirm_chain_delete = Some(k);
                    }
                }
            }
        });
    });
    closed
}

fn chain_refs_pub(lists: &Lists, name: &str, editing: Option<usize>) -> (usize, usize, usize) {
    let rules = lists.rules.iter().filter(|r| r.target == name).count();
    let groups = lists
        .groups
        .iter()
        .enumerate()
        .filter(|(i, g)| Some(*i) != editing && g.members.iter().any(|m| m == name))
        .count();
    let chains = lists
        .chains
        .iter()
        .enumerate()
        .filter(|(i, c)| Some(*i) != editing && c.hops.iter().any(|h| h == name))
        .count();
    (rules, groups, chains)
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

#[allow(clippy::too_many_arguments)]
fn render_group_editor(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    ready: bool,
    panel_inner: f32,
) -> bool {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let width = 794.0f32.min(panel_inner);
    let draft = &mut st.group;
    let kind = GROUP_KINDS[draft.kind_idx.min(GROUP_KINDS.len() - 1)];
    let can_save = ready && !draft.name.trim().is_empty() && !draft.members.is_empty();
    let closed = false;
    centered_panel(ui, width, |ui| {
        // Header: 18px SemiBold title, close = Cancel (leave_editor).
        let mut cancel = false;
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .pt(20.0)
            .pb(16.0)
            .items_center()
            .justify_between()
            .gap(12.0)
            .children(|ui| {
                paint_text(
                    ui,
                    if draft.editing.is_some() {
                        ct.edit_group
                    } else {
                        ct.new_group
                    },
                    18.0,
                    weight_semibold(),
                    pal.ink,
                );
                cancel = close_x(ui, app, pal);
            });
        if cancel {
            if draft.dirty() && !st.confirm_discard {
                st.confirm_discard = true;
            } else {
                st.editing_group = false;
                st.confirm_discard = false;
            }
            return;
        }
        // Name (flex) + strategy (208px) fields, 37px controls.
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .items_start()
            .gap(16.0)
            .children(|ui| {
                ui.column().gap(6.0).children(|ui| {
                    paint_text(
                        ui,
                        ct.group_name,
                        tokens::TEXT_SMALL,
                        weight_medium(),
                        pal.ink,
                    );
                    ui.text_input(&mut draft.name)
                        .placeholder(ct.group_name_placeholder.to_owned())
                        .h(37.0);
                    if st.error_loc == Some(ErrorLoc::Name) && !st.error.is_empty() {
                        ui.text(st.error.clone())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.warn);
                    }
                });
                ui.column().w(208.0).gap(6.0).children(|ui| {
                    paint_text(
                        ui,
                        ct.group_strategy_label,
                        tokens::TEXT_SMALL,
                        weight_medium(),
                        pal.ink,
                    );
                    let labels: Vec<String> = GROUP_KINDS
                        .iter()
                        .map(|k| strategy_label(k).to_owned())
                        .collect();
                    let opts: Vec<(usize, String)> = labels.iter().cloned().enumerate().collect();
                    let mut pick = draft.kind_idx;
                    if c::dropdown_w(ui, pal, ct.group_strategy_label, &mut pick, &opts, 208.0)
                        && pick < GROUP_KINDS.len()
                    {
                        draft.kind_idx = pick;
                        if GROUP_KINDS[pick] == "select" {
                            draft.probe_open = false;
                        }
                    }
                });
            });
        if !draft.name.trim().is_empty() {
            st.error_loc = if st.error_loc == Some(ErrorLoc::Name) {
                None
            } else {
                st.error_loc
            };
            if st.error_loc.is_none() {
                st.error.clear();
            }
        }
        // Hint bar: info glyph + strategy hint; collapsible probe toggle
        // (non-select strategies only) flips label + chevron affordance.
        let probe_now = kind != "select" && draft.probe_open;
        let mut toggle_probe = false;
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .pt(12.0)
            .pb(12.0)
            .items_center()
            .justify_between()
            .gap(8.0)
            .children(|ui| {
                ui.row().gap(6.0).items_center().children(|ui| {
                    icon(
                        ui,
                        app,
                        "info",
                        ICON_INFO,
                        14.0,
                        pal.accent,
                        ct.group_strategy_label,
                    );
                    ui.text(strategy_hint(kind).to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.muted);
                });
                if kind != "select" {
                    let label = if draft.probe_open {
                        ct.group_probe_collapse
                    } else {
                        ct.group_probe_settings
                    };
                    let style = Style::row()
                        .px(4.0)
                        .py(2.0)
                        .gap(4.0)
                        .rounded(tokens::CHIP_RADIUS)
                        .items_center()
                        .justify_center();
                    let container = c::hover_fill_look(ui.container(style), pal);
                    container.children(|ui| {
                        paint_text(ui, label, tokens::TEXT_CAPTION, weight_medium(), pal.accent);
                        icon(
                            ui,
                            app,
                            "chevron-down",
                            ICON_CHEVRON_DOWN,
                            12.0,
                            pal.accent,
                            label,
                        );
                        toggle_probe = c::overlay_click(ui, label, true);
                    });
                }
            });
        if toggle_probe {
            draft.probe_open = !draft.probe_open;
        }
        if probe_now {
            ui.row()
                .w(Sizing::FILL)
                .px(24.0)
                .pb(12.0)
                .items_start()
                .gap(16.0)
                .children(|ui| {
                    ui.column().gap(6.0).children(|ui| {
                        paint_text(
                            ui,
                            ct.group_test_url_label,
                            tokens::TEXT_CAPTION,
                            weight_medium(),
                            pal.muted,
                        );
                        ui.text_input(&mut draft.url)
                            .placeholder(strings_t().custom.test_url.to_owned())
                            .h(34.0);
                    });
                    ui.column().w(140.0).gap(6.0).children(|ui| {
                        paint_text(
                            ui,
                            ct.group_interval_label,
                            tokens::TEXT_CAPTION,
                            weight_medium(),
                            pal.muted,
                        );
                        ui.text_input(&mut draft.interval)
                            .placeholder("300".to_owned())
                            .h(34.0);
                    });
                });
        }
        // Inline error for non-name fields sits above the footer.
        if !st.error.is_empty() && st.error_loc != Some(ErrorLoc::Name) {
            ui.row()
                .px(24.0)
                .pt(8.0)
                .gap(6.0)
                .items_center()
                .children(|ui| {
                    icon(
                        ui,
                        app,
                        "info",
                        ICON_INFO,
                        13.0,
                        pal.warn,
                        &st.error.clone(),
                    );
                    ui.text(st.error.clone())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.warn);
                });
        }
        // Panes: 384px (300px with the probe drawer open), hairline
        // top/bottom, 56/44 split, right pane on surface_alt.
        ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
            .children(|_| {});
        let pane_h = if probe_now { 300.0 } else { 384.0 };
        let candidates = build_candidates(
            snap,
            lists,
            &[draft.name.trim(), draft.original_name.as_str()],
        );
        ui.row()
            .w(Sizing::FILL)
            .h(pane_h)
            .items_stretch()
            .children(|ui| {
                // Available pane (56/128 of the editor width).
                ui.container(
                    Style::column()
                        .w((width * 56.0 / 100.0).max(280.0))
                        .pt(16.0)
                        .pb(8.0)
                        .pl(24.0)
                        .pr(18.0)
                        .gap(10.0),
                )
                .children(|ui| {
                    let filtered = filter_candidates(&candidates, draft.tab, &draft.search);
                    let all_on = !filtered.is_empty()
                        && filtered.iter().all(|c| draft.members.contains(&c.name));
                    let select_label = if all_on {
                        ct.group_deselect_all.to_owned()
                    } else {
                        ct.group_select_all(filtered.len())
                    };
                    let mut toggle_all = false;
                    ui.row()
                        .w(Sizing::FILL)
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .children(|ui| {
                            paint_text(ui, ct.group_available, 14.0, weight_bold(), pal.ink);
                            let enabled = ready && !filtered.is_empty();
                            let mut style = Style::row()
                                .px(4.0)
                                .py(2.0)
                                .rounded(tokens::CHIP_RADIUS)
                                .items_center()
                                .justify_center();
                            if filtered.is_empty() {
                                style = style.opacity(0.42);
                            }
                            let container = ui.container(style);
                            let container = if enabled {
                                c::hover_fill_look(container, pal)
                            } else {
                                container
                            };
                            container.children(|ui| {
                                paint_text(
                                    ui,
                                    &select_label,
                                    tokens::TEXT_CAPTION,
                                    weight_medium(),
                                    pal.accent,
                                );
                                toggle_all = c::overlay_click(ui, &select_label, enabled);
                            });
                        });
                    if toggle_all {
                        if all_on {
                            let names: Vec<String> =
                                filtered.iter().map(|c| c.name.clone()).collect();
                            draft.members.retain(|m| !names.contains(m));
                        } else {
                            for c in &filtered {
                                if !draft.members.contains(&c.name) {
                                    draft.members.push(c.name.clone());
                                }
                            }
                        }
                        if st.error_loc == Some(ErrorLoc::Members) {
                            st.error.clear();
                            st.error_loc = None;
                        }
                    }
                    // Search box: 34px bordered control with search glyph
                    // and a 20px clear button while the query is non-empty.
                    let mut clear_q = false;
                    ui.container(
                        Style::row()
                            .w(Sizing::FILL)
                            .h(34.0)
                            .px(12.0)
                            .rounded(9.0)
                            .border(1.0, pal.edge)
                            .bg(pal.control)
                            .items_center()
                            .gap(7.0),
                    )
                    .children(|ui| {
                        icon(
                            ui,
                            app,
                            "search",
                            ICON_SEARCH,
                            14.0,
                            pal.muted,
                            ct.group_search_placeholder,
                        );
                        ui.text_input(&mut draft.search)
                            .placeholder(ct.group_search_placeholder.to_owned())
                            .h(30.0);
                        if !draft.search.is_empty() {
                            let style = Style::row()
                                .w(20.0)
                                .h(20.0)
                                .rounded(tokens::CHIP_RADIUS)
                                .items_center()
                                .justify_center();
                            let container = c::hover_fill_look(ui.container(style), pal);
                            container.children(|ui| {
                                icon(
                                    ui,
                                    app,
                                    "window-close",
                                    ICON_CLOSE,
                                    12.0,
                                    pal.muted,
                                    ct.group_clear_search,
                                );
                                clear_q = c::overlay_click(ui, ct.group_clear_search, true);
                            });
                        }
                    });
                    if clear_q {
                        draft.search.clear();
                    }
                    // Underline category tabs (16px gaps, 2px accent
                    // indicator under the active tab).
                    let tab_labels = [
                        ct.group_tab_all,
                        ct.group_tab_node,
                        ct.group_tab_group,
                        ct.group_tab_chain,
                        ct.group_tab_builtin,
                    ];
                    let mut chosen_tab: Option<usize> = None;
                    ui.column().w(Sizing::FILL).gap(0.0).children(|ui| {
                        ui.row()
                            .w(Sizing::FILL)
                            .gap(16.0)
                            .items_center()
                            .children(|ui| {
                                for (idx, label) in tab_labels.iter().enumerate() {
                                    let active = draft.tab == idx;
                                    let style = Style::column()
                                        .pt(8.0)
                                        .pb(7.0)
                                        .gap(2.0)
                                        .items_center()
                                        .justify_center();
                                    let container = ui.container(style);
                                    container.children(|ui| {
                                        paint_text(
                                            ui,
                                            label,
                                            tokens::TEXT_CAPTION,
                                            weight_medium(),
                                            if active { pal.accent } else { pal.muted },
                                        );
                                        ui.container(
                                            Style::row()
                                                .w(18.0)
                                                .h(2.0)
                                                .rounded(1.0)
                                                .bg(if active { pal.accent } else { pal.surface }),
                                        )
                                        .children(|_| {});
                                        if c::overlay_click(ui, label, true) {
                                            chosen_tab = Some(idx);
                                        }
                                    });
                                }
                            });
                        ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
                            .children(|_| {});
                    });
                    if let Some(idx) = chosen_tab {
                        draft.tab = idx;
                    }
                    // Pool rows: 41px, px9, my1, r7; 16px checkbox with
                    // check glyph, 19x14 flag/icon, 13px Medium name
                    // (accent when selected), trailing region caption.
                    if filtered.is_empty() {
                        let mut clear2 = false;
                        ui.column()
                            .w(Sizing::FILL)
                            .py(40.0)
                            .items_center()
                            .justify_center()
                            .gap(8.0)
                            .children(|ui| {
                                icon(
                                    ui,
                                    app,
                                    "search",
                                    ICON_SEARCH,
                                    24.0,
                                    pal.muted,
                                    ct.group_no_match,
                                );
                                paint_text(
                                    ui,
                                    ct.group_no_match,
                                    tokens::TEXT_SMALL,
                                    cpui::FontWeight::NORMAL,
                                    pal.muted,
                                );
                                if !draft.search.is_empty() {
                                    let style = Style::row()
                                        .px(8.0)
                                        .py(4.0)
                                        .rounded(tokens::CHIP_RADIUS)
                                        .items_center()
                                        .justify_center();
                                    let container = c::hover_fill_look(ui.container(style), pal);
                                    container.children(|ui| {
                                        paint_text(
                                            ui,
                                            ct.group_clear_search,
                                            tokens::TEXT_CAPTION,
                                            cpui::FontWeight::NORMAL,
                                            pal.accent,
                                        );
                                        clear2 = c::overlay_click(ui, ct.group_clear_search, true);
                                    });
                                }
                            });
                        if clear2 {
                            draft.search.clear();
                        }
                    } else {
                        let members_now = draft.members.clone();
                        for cand in filtered.iter().take(60) {
                            let on = members_now.contains(&cand.name);
                            let mut toggled = false;
                            let row_container = ui.container(
                                Style::row()
                                    .w(Sizing::FILL)
                                    .h(41.0)
                                    .px(9.0)
                                    .my(1.0)
                                    .gap(9.0)
                                    .rounded(7.0)
                                    .bg(if on { pal.selected_fill } else { pal.surface })
                                    .items_center(),
                            );
                            let row_container = if on {
                                row_container
                            } else {
                                c::hover_look(row_container, pal.hover_fill, None)
                            };
                            row_container.children(|ui| {
                                let mut box_style = Style::row()
                                    .w(16.0)
                                    .h(16.0)
                                    .rounded(5.0)
                                    .border(1.0, if on { pal.primary_fill } else { pal.edge })
                                    .items_center()
                                    .justify_center();
                                if on {
                                    box_style = box_style.bg(pal.primary_fill);
                                }
                                ui.container(box_style).children(|ui| {
                                    if on {
                                        icon(
                                            ui,
                                            app,
                                            "check",
                                            ICON_CHECK,
                                            11.0,
                                            pal.on_primary,
                                            &cand.name,
                                        );
                                    }
                                });
                                member_icon(
                                    ui,
                                    app,
                                    pal,
                                    &cand.name,
                                    cand.kind,
                                    &cand.region_code,
                                    19.0,
                                    14.0,
                                );
                                paint_text(
                                    ui,
                                    &cand.display_name,
                                    13.0,
                                    weight_medium(),
                                    if on { pal.accent } else { pal.ink },
                                );
                                if !cand.region_label.is_empty() {
                                    ui.text(cand.region_label.clone())
                                        .text_size(tokens::TEXT_CAPTION)
                                        .text_color(pal.muted);
                                }
                                toggled = c::overlay_click(ui, &cand.name, ready);
                            });
                            if toggled {
                                if let Some(pos) =
                                    draft.members.iter().position(|m| m == &cand.name)
                                {
                                    draft.members.remove(pos);
                                } else {
                                    draft.members.push(cand.name.clone());
                                }
                                if st.error_loc == Some(ErrorLoc::Members) {
                                    st.error.clear();
                                    st.error_loc = None;
                                }
                            }
                        }
                        if filtered.len() > 60 {
                            paint_text(
                                ui,
                                &format!("… {}", filtered.len()),
                                tokens::TEXT_CAPTION,
                                cpui::FontWeight::NORMAL,
                                pal.muted,
                            );
                        }
                    }
                });
                ui.container(Style::column().w(1.0).bg(rule_color(pal)))
                    .children(|_| {});
                // Selected pane (44/100): surface_alt, count badge, rows.
                ui.container(
                    Style::column()
                        .w(Sizing::FILL)
                        .bg(pal.surface_alt)
                        .pt(16.0)
                        .pb(12.0)
                        .px(20.0)
                        .gap(10.0),
                )
                .children(|ui| {
                    let mut clear_sel = false;
                    ui.row()
                        .w(Sizing::FILL)
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .children(|ui| {
                            ui.row().gap(8.0).items_center().children(|ui| {
                                paint_text(ui, ct.group_selected, 14.0, weight_bold(), pal.ink);
                                ui.container(
                                    Style::row()
                                        .h(19.0)
                                        .px(6.0)
                                        .min_w(22.0)
                                        .rounded(tokens::PILL_RADIUS)
                                        .bg(pal.selected_fill)
                                        .items_center()
                                        .justify_center(),
                                )
                                .children(|ui| {
                                    ui.text(draft.members.len().to_string())
                                        .text_size(11.5)
                                        .tabular_nums(true)
                                        .font_weight(weight_semibold())
                                        .text_color(pal.accent);
                                });
                            });
                            let enabled = ready && !draft.members.is_empty();
                            let mut style = Style::row()
                                .px(4.0)
                                .py(2.0)
                                .rounded(tokens::CHIP_RADIUS)
                                .items_center()
                                .justify_center();
                            if draft.members.is_empty() {
                                style = style.opacity(0.0);
                            }
                            let container = ui.container(style);
                            let container = if enabled {
                                c::hover_fill_look(container, pal)
                            } else {
                                container
                            };
                            container.children(|ui| {
                                paint_text(
                                    ui,
                                    ct.group_clear_selected,
                                    tokens::TEXT_CAPTION,
                                    weight_medium(),
                                    pal.accent,
                                );
                                clear_sel = c::overlay_click(ui, ct.group_clear_selected, enabled);
                            });
                        });
                    if clear_sel {
                        draft.members.clear();
                    }
                    if draft.members.is_empty() {
                        ui.column()
                            .w(Sizing::FILL)
                            .py(40.0)
                            .items_center()
                            .justify_center()
                            .gap(8.0)
                            .children(|ui| {
                                icon(
                                    ui,
                                    app,
                                    "layers",
                                    ICON_LAYERS,
                                    24.0,
                                    pal.muted,
                                    ct.group_empty_selected,
                                );
                                paint_text(
                                    ui,
                                    ct.group_empty_selected,
                                    tokens::TEXT_SMALL,
                                    weight_medium(),
                                    pal.muted,
                                );
                                ui.text(ct.group_empty_selected_hint.to_owned())
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.muted.alpha(190.0 / 255.0));
                            });
                    } else {
                        let cand_map: HashMap<String, Candidate> = candidates
                            .iter()
                            .cloned()
                            .map(|c| (c.name.clone(), c))
                            .collect();
                        let members_snapshot = draft.members.clone();
                        for (i, name) in members_snapshot.iter().enumerate() {
                            let cand = cand_map.get(name);
                            let (disp, kind_m, code, missing) = match cand {
                                Some(c) => {
                                    (c.display_name.clone(), c.kind, c.region_code.clone(), false)
                                }
                                None => (
                                    without_flag(name).to_owned(),
                                    MemberKind::Node,
                                    String::new(),
                                    true,
                                ),
                            };
                            let mut up = false;
                            let mut down = false;
                            let mut remove = false;
                            ui.container(
                                Style::row()
                                    .w(Sizing::FILL)
                                    .h(44.0)
                                    .px(2.0)
                                    .gap(8.0)
                                    .rounded(6.0)
                                    .items_center(),
                            )
                            .children(|ui| {
                                // Grip + up/down reorder (CPUI has no drag
                                // responder here; arrows keep NSH order
                                // semantics reachable by keyboard/mouse).
                                ui.container(
                                    Style::row()
                                        .w(20.0)
                                        .h(28.0)
                                        .rounded(tokens::CHIP_RADIUS)
                                        .items_center()
                                        .justify_center(),
                                )
                                .children(|ui| {
                                    icon(
                                        ui,
                                        app,
                                        "grip-vertical",
                                        ICON_GRIP,
                                        14.0,
                                        pal.muted.alpha(175.0 / 255.0),
                                        strings_t().custom.group_drag_hint,
                                    );
                                });
                                if missing {
                                    icon(ui, app, "info", ICON_INFO, 15.0, pal.warn, name);
                                } else {
                                    member_icon(ui, app, pal, name, kind_m, &code, 19.0, 14.0);
                                }
                                paint_text(
                                    ui,
                                    &disp,
                                    13.0,
                                    weight_medium(),
                                    if missing { pal.warn } else { pal.ink },
                                );
                                if missing {
                                    paint_text(
                                        ui,
                                        ct.group_member_missing,
                                        11.0,
                                        cpui::FontWeight::NORMAL,
                                        pal.warn,
                                    );
                                }
                                if up_btn(ui, pal, i > 0) {
                                    up = true;
                                }
                                if down_btn(ui, pal, i + 1 < members_snapshot.len()) {
                                    down = true;
                                }
                                let style = Style::row()
                                    .w(24.0)
                                    .h(24.0)
                                    .rounded(tokens::CHIP_RADIUS)
                                    .items_center()
                                    .justify_center();
                                let container = ui.container(style);
                                let container = if ready {
                                    c::hover_look(
                                        container,
                                        danger_soft(pal),
                                        Some(tokens::PRESSED_OPACITY),
                                    )
                                } else {
                                    container
                                };
                                container.children(|ui| {
                                    icon(
                                        ui,
                                        app,
                                        "window-close",
                                        ICON_CLOSE,
                                        13.0,
                                        pal.muted,
                                        ct.group_member_remove,
                                    );
                                    remove = c::overlay_click(ui, ct.group_member_remove, ready);
                                });
                            });
                            ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
                                .children(|_| {});
                            if up && i > 0 {
                                draft.members.swap(i, i - 1);
                            } else if down && i + 1 < draft.members.len() {
                                draft.members.swap(i, i + 1);
                            }
                            if remove {
                                draft.members.retain(|m| m != name);
                            }
                        }
                    }
                    ui.text(if kind == "fallback" {
                        strings_t().custom.group_drag_fallback_hint.to_owned()
                    } else {
                        strings_t().custom.group_drag_order_hint.to_owned()
                    })
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
                });
            });
        ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
            .children(|_| {});
        // Footer: local-only note left; Cancel + Save (or discard
        // confirmation while `confirm_discard` is armed).
        let mut do_cancel = false;
        let mut do_save = false;
        let mut keep = false;
        let mut discard = false;
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .py(12.0)
            .items_center()
            .justify_between()
            .gap(12.0)
            .children(|ui| {
                if st.confirm_discard {
                    paint_text(
                        ui,
                        ct.group_unsaved_title,
                        tokens::TEXT_SMALL,
                        weight_medium(),
                        pal.warn,
                    );
                } else {
                    ui.row().gap(6.0).items_center().children(|ui| {
                        icon(
                            ui,
                            app,
                            "lock",
                            ICON_LOCK,
                            13.0,
                            pal.muted,
                            ct.group_local_only,
                        );
                        paint_text(
                            ui,
                            ct.group_local_only,
                            tokens::TEXT_CAPTION,
                            cpui::FontWeight::NORMAL,
                            pal.muted,
                        );
                    });
                }
                ui.row().gap(8.0).items_center().children(|ui| {
                    if st.confirm_discard {
                        keep = bordered_btn(ui, pal, ct.group_keep_editing, true);
                        discard = solid_btn(
                            ui,
                            pal,
                            ct.group_discard,
                            true,
                            34.0,
                            16.0,
                            pal.danger_fill,
                            pal.on_primary,
                            13.0,
                            weight_semibold(),
                            pal.danger_hover,
                        );
                    } else {
                        do_cancel = solid_btn(
                            ui,
                            pal,
                            strings.common.cancel,
                            true,
                            34.0,
                            12.0,
                            pal.surface,
                            pal.ink,
                            13.0,
                            weight_medium(),
                            pal.hover_fill,
                        );
                        do_save = solid_btn(
                            ui,
                            pal,
                            ct.group_save,
                            can_save,
                            34.0,
                            16.0,
                            pal.primary_fill,
                            pal.on_primary,
                            13.0,
                            weight_semibold(),
                            pal.accent_hover,
                        );
                    }
                });
            });
        if keep {
            st.confirm_discard = false;
            return;
        }
        if discard {
            st.confirm_discard = false;
            st.editing_group = false;
            return;
        }
        if do_cancel {
            if draft.dirty() {
                st.confirm_discard = true;
            } else {
                st.editing_group = false;
            }
            return;
        }
        if do_save {
            let kind_now = GROUP_KINDS[draft.kind_idx.min(GROUP_KINDS.len() - 1)];
            match validate_group(
                &draft.name,
                kind_now,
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
                    st.error_loc = None;
                    st.editing_group = false;
                }
                Err(e) => {
                    st.error_loc = Some(match e {
                        GroupError::NameEmpty
                        | GroupError::NameInvalid
                        | GroupError::NameConflict => ErrorLoc::Name,
                        GroupError::MembersEmpty
                        | GroupError::SelfReference
                        | GroupError::Cycle => ErrorLoc::Members,
                        GroupError::UrlInvalid => ErrorLoc::Url,
                        GroupError::IntervalInvalid => ErrorLoc::Interval,
                    });
                    if matches!(st.error_loc, Some(ErrorLoc::Url | ErrorLoc::Interval)) {
                        draft.probe_open = true;
                    }
                    st.error = group_error_message(e).to_owned();
                    app.notify(ToastLevel::Warn, st.error.clone());
                }
            }
        }
    });
    closed
}

fn up_btn(ui: &mut Ui<'_>, pal: &Palette, enabled: bool) -> bool {
    let label = strings_t().custom.chain_move_up;
    let mut style = Style::row()
        .w(20.0)
        .h(24.0)
        .rounded(tokens::CHIP_RADIUS)
        .items_center()
        .justify_center();
    if !enabled {
        style = style.opacity(tokens::DISABLED_OPACITY);
    }
    let container = ui.container(style);
    let container = if enabled {
        c::hover_fill_look(container, pal)
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        paint_text(ui, "↑", 12.0, weight_medium(), pal.muted);
        clicked = c::overlay_click(ui, label, enabled);
    });
    clicked
}

fn down_btn(ui: &mut Ui<'_>, pal: &Palette, enabled: bool) -> bool {
    let label = strings_t().custom.chain_move_down;
    let mut style = Style::row()
        .w(20.0)
        .h(24.0)
        .rounded(tokens::CHIP_RADIUS)
        .items_center()
        .justify_center();
    if !enabled {
        style = style.opacity(tokens::DISABLED_OPACITY);
    }
    let container = ui.container(style);
    let container = if enabled {
        c::hover_fill_look(container, pal)
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        paint_text(ui, "↓", 12.0, weight_medium(), pal.muted);
        clicked = c::overlay_click(ui, label, enabled);
    });
    clicked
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

fn candidate_matches_query(name: &str, proto: Option<&str>, q_lower: &str) -> bool {
    if q_lower.is_empty() {
        return true;
    }
    name.to_lowercase().contains(q_lower)
        || proto.is_some_and(|p| p.to_lowercase().contains(q_lower))
}

/// One selector row (NSH `selector_item_row`): 32px, px8, r6 chip, 16px
/// icon, TEXT_SMALL name (Medium/accent when selected), proto + delay
/// captions, "used" caption when disabled, check on the current value.
#[allow(clippy::too_many_arguments)]
fn selector_row(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    name: &str,
    is_group: bool,
    proto: Option<&str>,
    delay_ms: Option<u64>,
    selected: bool,
    disabled_used: bool,
) -> bool {
    let ct = &strings_t().custom;
    let mut style = Style::row()
        .w(Sizing::FILL)
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .rounded(tokens::CHIP_RADIUS)
        .items_center();
    if selected {
        style = style.bg(pal.selected_fill);
    }
    if disabled_used {
        style = style.opacity(0.45);
    }
    let container = ui.container(style);
    let container = if selected || disabled_used {
        container
    } else {
        c::hover_fill_look(container, pal)
    };
    let mut clicked = false;
    container.children(|ui| {
        if is_group {
            ui.container(Style::row().w(16.0).h(16.0).items_center().justify_center())
                .children(|ui| {
                    icon(ui, app, "layers", ICON_LAYERS, 14.0, pal.muted, name);
                });
        } else {
            let code = node_region_code(name, proto).unwrap_or_default();
            ui.container(Style::row().w(16.0).h(16.0).items_center().justify_center())
                .children(|ui| {
                    if code.is_empty() {
                        icon(ui, app, "earth", ICON_EARTH, 15.0, pal.muted, name);
                    } else {
                        ui.text(flag_emoji(&code)).text_size(12.0);
                    }
                });
        }
        paint_text(
            ui,
            name,
            tokens::TEXT_SMALL,
            if selected {
                weight_medium()
            } else {
                cpui::FontWeight::NORMAL
            },
            if selected { pal.accent } else { pal.ink },
        );
        if let Some(p) = proto
            && !p.is_empty()
            && p != "—"
        {
            paint_text(
                ui,
                p,
                tokens::TEXT_CAPTION,
                cpui::FontWeight::NORMAL,
                pal.muted,
            );
        }
        if disabled_used {
            paint_text(
                ui,
                ct.chain_pick_used,
                tokens::TEXT_CAPTION,
                cpui::FontWeight::NORMAL,
                pal.muted,
            );
        } else if let Some(ms) = delay_ms {
            if ms > 0 {
                ui.text(format!("{ms}ms"))
                    .text_size(tokens::TEXT_CAPTION)
                    .tabular_nums(true)
                    .text_color(latency_color(pal, ms));
            } else {
                paint_text(
                    ui,
                    "—",
                    tokens::TEXT_CAPTION,
                    cpui::FontWeight::NORMAL,
                    pal.warn,
                );
            }
        }
        if selected && !disabled_used {
            icon(ui, app, "check", ICON_CHECK, 13.0, pal.accent, name);
        }
        clicked = c::overlay_click(ui, name, !disabled_used);
    });
    clicked
}

#[allow(clippy::too_many_arguments)]
fn render_chain_editor(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    st: &mut UiState,
    lists: &Lists,
    snap: &clashlite::proxy::Snapshot,
    ready: bool,
    panel_inner: f32,
) -> bool {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let width = 576.0f32.min(panel_inner);
    let draft = &mut st.chain;
    let (concrete, entry) = chain_candidates(snap, lists, draft.name.trim());
    let group_set: HashSet<&str> = entry.iter().map(String::as_str).collect();
    let can_interact = ready;
    let closed = false;
    centered_panel(ui, width, |ui| {
        // Header: 17px SemiBold title + close (= Cancel; picker first).
        let mut cancel = false;
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .pt(20.0)
            .pb(12.0)
            .items_center()
            .justify_between()
            .gap(12.0)
            .children(|ui| {
                paint_text(
                    ui,
                    if draft.editing.is_some() {
                        ct.edit_chain
                    } else {
                        ct.new_chain
                    },
                    17.0,
                    weight_semibold(),
                    pal.ink,
                );
                cancel = close_x(ui, app, pal);
            });
        if cancel {
            if draft.open_picker.is_some() {
                draft.open_picker = None;
                draft.picker_query.clear();
            } else if draft.dirty() && !st.confirm_discard {
                st.confirm_discard = true;
            } else {
                st.editing_chain = false;
                st.confirm_discard = false;
            }
            return;
        }
        // Name row: 68px muted label + 30px underline field.
        let name_err = matches!(st.error_loc, Some(ErrorLoc::Name)) && !st.error.is_empty();
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .items_center()
            .gap(16.0)
            .children(|ui| {
                ui.container(Style::row().w(68.0).items_center())
                    .children(|ui| {
                        paint_text(
                            ui,
                            ct.chain_name,
                            tokens::TEXT_SMALL,
                            cpui::FontWeight::NORMAL,
                            pal.muted,
                        );
                    });
                ui.column().gap(0.0).children(|ui| {
                    ui.text_input(&mut draft.name)
                        .placeholder(ct.chain_name_placeholder.to_owned())
                        .h(30.0);
                    ui.container(
                        Style::row()
                            .w(Sizing::FILL)
                            .h(1.5)
                            .rounded(1.0)
                            .bg(if name_err { pal.danger } else { pal.edge }),
                    )
                    .children(|_| {});
                });
            });
        if !draft.name.trim().is_empty() && st.error_loc == Some(ErrorLoc::Name) {
            st.error.clear();
            st.error_loc = None;
        }
        // Order header: "链路顺序" + filled/max ratio (filled count).
        let filled = draft.hops.iter().filter(|h| !h.trim().is_empty()).count();
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .pt(8.0)
            .items_center()
            .justify_between()
            .children(|ui| {
                paint_text(
                    ui,
                    ct.chain_order_label,
                    tokens::TEXT_SMALL,
                    weight_semibold(),
                    pal.ink,
                );
                ui.text(ct.chain_hops_ratio(filled, MAX_CHAIN_HOPS))
                    .text_size(tokens::TEXT_CAPTION)
                    .tabular_nums(true)
                    .text_color(pal.muted);
            });
        let len = draft.hops.len();
        let transits = len.saturating_sub(2);
        let show_moves = transits >= 2;
        // Hop timeline rows (46px): 22px marker column, 46px role label,
        // picker, 58px trailing column for transit rows.
        ui.column()
            .w(Sizing::FILL)
            .px(24.0)
            .gap(0.0)
            .children(|ui| {
                for idx in 0..len {
                    let is_entry = idx == 0;
                    let is_exit = idx + 1 == len;
                    let is_transit = !is_entry && !is_exit;
                    let role = hop_label(idx, len);
                    let placeholder: &str = if is_entry {
                        ct.chain_pick_entry
                    } else if is_exit {
                        ct.chain_pick_exit
                    } else {
                        ct.chain_pick_transit
                    };
                    let current = draft.hops[idx].clone();
                    let row_err = st.error_loc == Some(ErrorLoc::Hop(idx));
                    let picker_open = draft.open_picker == Some(idx);
                    let used_elsewhere: HashSet<String> = draft
                        .hops
                        .iter()
                        .enumerate()
                        .filter(|(j, h)| *j != idx && !h.trim().is_empty())
                        .map(|(_, h)| h.clone())
                        .collect();
                    let mut toggle_picker = false;
                    let mut picked: Option<String> = None;
                    let mut remove = false;
                    let mut move_up = false;
                    let mut move_down = false;
                    let mut add_transit = false;
                    ui.row()
                        .w(Sizing::FILL)
                        .h(46.0)
                        .items_center()
                        .children(|ui| {
                            // Timeline marker.
                            ui.container(Style::column().w(22.0).items_center().justify_center())
                                .children(|ui| {
                                    if is_entry {
                                        ui.container(
                                            Style::row()
                                                .w(11.0)
                                                .h(11.0)
                                                .rounded(99.0)
                                                .bg(pal.surface)
                                                .border(2.0, pal.accent),
                                        )
                                        .children(|_| {});
                                    } else if is_exit {
                                        icon(
                                            ui,
                                            app,
                                            "map-pin",
                                            ICON_MAP_PIN,
                                            15.0,
                                            pal.mint,
                                            role,
                                        );
                                    } else {
                                        ui.container(
                                            Style::row()
                                                .w(7.0)
                                                .h(7.0)
                                                .rounded(99.0)
                                                .bg(pal.muted.alpha(190.0 / 255.0)),
                                        )
                                        .children(|_| {});
                                    }
                                });
                            ui.container(Style::row().w(46.0).items_center())
                                .children(|ui| {
                                    paint_text(
                                        ui,
                                        role,
                                        tokens::TEXT_SMALL,
                                        cpui::FontWeight::NORMAL,
                                        pal.muted,
                                    );
                                });
                            // Picker trigger (36px, px6) + 1px underline.
                            ui.column().gap(0.0).children(|ui| {
                                let style = Style::row()
                                    .w(Sizing::FILL)
                                    .h(36.0)
                                    .px(6.0)
                                    .rounded(tokens::CONTROL_RADIUS)
                                    .items_center()
                                    .justify_between()
                                    .gap(8.0);
                                let container = ui.container(style);
                                let container = if can_interact {
                                    c::hover_fill_look(container, pal)
                                } else {
                                    container.opacity(tokens::DISABLED_OPACITY)
                                };
                                container.children(|ui| {
                                    if current.is_empty() {
                                        paint_text(
                                            ui,
                                            placeholder,
                                            13.25,
                                            cpui::FontWeight::NORMAL,
                                            pal.muted,
                                        );
                                    } else {
                                        let is_group_val = group_set.contains(current.as_str());
                                        hop_badge_icon(ui, app, pal, &current, snap, lists);
                                        paint_text(ui, &current, 13.25, weight_medium(), pal.ink);
                                        if is_group_val {
                                            paint_text(
                                                ui,
                                                "│",
                                                tokens::TEXT_CAPTION,
                                                cpui::FontWeight::NORMAL,
                                                pal.edge,
                                            );
                                            paint_text(
                                                ui,
                                                ct.chain_group_kind,
                                                tokens::TEXT_CAPTION,
                                                cpui::FontWeight::NORMAL,
                                                pal.muted,
                                            );
                                        }
                                    }
                                    icon(
                                        ui,
                                        app,
                                        "chevron-down",
                                        ICON_CHEVRON_DOWN,
                                        13.0,
                                        if row_err { pal.danger } else { pal.muted },
                                        placeholder,
                                    );
                                    toggle_picker = c::overlay_click(
                                        ui,
                                        if current.is_empty() {
                                            placeholder
                                        } else {
                                            &current
                                        },
                                        can_interact,
                                    );
                                });
                                ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(
                                    if picker_open {
                                        pal.accent
                                    } else if row_err {
                                        pal.danger
                                    } else {
                                        pal.edge
                                    },
                                ))
                                .children(|_| {});
                                // Searchable picker panel (NSH popover inlined
                                // below the trigger: search + grouped rows).
                                if picker_open {
                                    let options: Vec<String> = if is_entry {
                                        entry.clone()
                                    } else {
                                        concrete.clone()
                                    };
                                    let q = draft.picker_query.trim().to_lowercase();
                                    ui.container(
                                        Style::column()
                                            .w(Sizing::FILL)
                                            .p(10.0)
                                            .gap(8.0)
                                            .rounded(tokens::CARD_RADIUS)
                                            .bg(pal.surface)
                                            .border(1.0, pal.edge),
                                    )
                                    .children(|ui| {
                                        ui.container(
                                            Style::row()
                                                .w(Sizing::FILL)
                                                .h(tokens::BTN_H)
                                                .px(10.0)
                                                .gap(8.0)
                                                .rounded(tokens::CONTROL_RADIUS)
                                                .bg(pal.control)
                                                .border(1.0, pal.edge)
                                                .items_center(),
                                        )
                                        .children(|ui| {
                                            icon(
                                                ui,
                                                app,
                                                "search",
                                                ICON_SEARCH,
                                                13.0,
                                                pal.muted,
                                                ct.chain_search_nodes,
                                            );
                                            ui.text_input(&mut draft.picker_query)
                                                .placeholder(
                                                    (if is_entry {
                                                        ct.chain_search_nodes
                                                    } else {
                                                        ct.chain_search_concrete
                                                    })
                                                    .to_owned(),
                                                )
                                                .h(tokens::BTN_H);
                                            if !draft.picker_query.is_empty() {
                                                let mut clear = false;
                                                c::hover_fill_look(
                                                    ui.container(
                                                        Style::row()
                                                            .w(18.0)
                                                            .h(18.0)
                                                            .rounded(4.0)
                                                            .items_center()
                                                            .justify_center(),
                                                    ),
                                                    pal,
                                                )
                                                .children(|ui| {
                                                    icon(
                                                        ui,
                                                        app,
                                                        "window-close",
                                                        ICON_CLOSE,
                                                        11.0,
                                                        pal.muted,
                                                        strings.common.clear,
                                                    );
                                                    clear = c::overlay_click(
                                                        ui,
                                                        strings.common.clear,
                                                        true,
                                                    );
                                                });
                                                if clear {
                                                    draft.picker_query.clear();
                                                }
                                            }
                                        });
                                        ui.column().w(Sizing::FILL).gap(2.0).children(|ui| {
                                            let matched_groups: Vec<&String> = if is_entry {
                                                options
                                                    .iter()
                                                    .filter(|n| {
                                                        group_set.contains(n.as_str())
                                                            && candidate_matches_query(n, None, &q)
                                                    })
                                                    .collect()
                                            } else {
                                                Vec::new()
                                            };
                                            let matched_nodes: Vec<&String> = options
                                                .iter()
                                                .filter(|n| {
                                                    !group_set.contains(n.as_str())
                                                        && candidate_matches_query(
                                                            n,
                                                            snap.nodes
                                                                .get(*n)
                                                                .map(|m| m.kind.as_str()),
                                                            &q,
                                                        )
                                                })
                                                .collect();
                                            if matched_groups.is_empty() && matched_nodes.is_empty()
                                            {
                                                ui.container(
                                                    Style::column()
                                                        .w(Sizing::FILL)
                                                        .py(24.0)
                                                        .items_center()
                                                        .justify_center(),
                                                )
                                                .children(|ui| {
                                                    paint_text(
                                                        ui,
                                                        ct.chain_no_match,
                                                        tokens::TEXT_SMALL,
                                                        cpui::FontWeight::NORMAL,
                                                        pal.muted,
                                                    );
                                                });
                                            }
                                            if !matched_groups.is_empty() {
                                                ui.text(ct.chain_group_kind.to_owned())
                                                    .text_size(tokens::TEXT_CAPTION)
                                                    .text_color(pal.muted);
                                                for n in &matched_groups {
                                                    let used = used_elsewhere.contains(*n);
                                                    if selector_row(
                                                        ui,
                                                        app,
                                                        pal,
                                                        n,
                                                        true,
                                                        None,
                                                        None,
                                                        current == **n,
                                                        used,
                                                    ) {
                                                        picked = Some((*n).clone());
                                                    }
                                                }
                                            }
                                            if !matched_nodes.is_empty() {
                                                if !matched_groups.is_empty() {
                                                    ui.container(
                                                        Style::row()
                                                            .w(Sizing::FILL)
                                                            .h(1.0)
                                                            .my(4.0)
                                                            .bg(rule_color(pal)),
                                                    )
                                                    .children(|_| {});
                                                }
                                                ui.text(strings_t().targets.node.to_owned())
                                                    .text_size(tokens::TEXT_CAPTION)
                                                    .text_color(pal.muted);
                                                for n in &matched_nodes {
                                                    let meta = snap.nodes.get(*n);
                                                    let used = used_elsewhere.contains(*n);
                                                    if selector_row(
                                                        ui,
                                                        app,
                                                        pal,
                                                        n,
                                                        false,
                                                        meta.map(|m| m.kind.as_str()),
                                                        meta.and_then(|m| m.delay),
                                                        current == **n,
                                                        used,
                                                    ) {
                                                        picked = Some((*n).clone());
                                                    }
                                                }
                                            }
                                        });
                                    });
                                }
                            });
                            // Trailing column (58px): transit rows carry
                            // up/down (only when >=2 transits, NSH move menu)
                            // + remove-transit; entry/exit stay empty.
                            ui.container(
                                Style::row().w(58.0).items_center().justify_end().gap(2.0),
                            )
                            .children(|ui| {
                                if is_transit {
                                    if show_moves {
                                        if up_btn(ui, pal, idx > 1 && can_interact) {
                                            move_up = true;
                                        }
                                        if down_btn(ui, pal, idx + 2 < len && can_interact) {
                                            move_down = true;
                                        }
                                    }
                                    let style = Style::row()
                                        .w(22.0)
                                        .h(22.0)
                                        .rounded(tokens::CHIP_RADIUS)
                                        .items_center()
                                        .justify_center()
                                        .opacity(0.48);
                                    let container = ui.container(style);
                                    let container = if can_interact {
                                        c::hover_look(
                                            container,
                                            danger_soft(pal),
                                            Some(tokens::PRESSED_OPACITY),
                                        )
                                    } else {
                                        container
                                    };
                                    container.children(|ui| {
                                        icon(
                                            ui,
                                            app,
                                            "minus",
                                            ICON_MINUS,
                                            13.0,
                                            pal.muted,
                                            ct.chain_remove_transit,
                                        );
                                        remove = c::overlay_click(
                                            ui,
                                            ct.chain_remove_transit,
                                            can_interact,
                                        );
                                    });
                                }
                            });
                        });
                    if toggle_picker {
                        draft.open_picker = if picker_open { None } else { Some(idx) };
                        draft.picker_query.clear();
                    }
                    if let Some(choice) = picked {
                        draft.hops[idx] = choice;
                        draft.open_picker = None;
                        draft.picker_query.clear();
                        st.confirm_discard = false;
                        if st.error_loc == Some(ErrorLoc::Hop(idx)) {
                            st.error.clear();
                            st.error_loc = None;
                        }
                    }
                    if move_up && idx > 1 {
                        draft.hops.swap(idx, idx - 1);
                        st.confirm_discard = false;
                    }
                    if move_down && idx + 2 < len {
                        draft.hops.swap(idx, idx + 1);
                        st.confirm_discard = false;
                    }
                    if remove && len > 2 {
                        draft.hops.remove(idx);
                        draft.open_picker = None;
                        st.confirm_discard = false;
                        st.error.clear();
                        st.error_loc = None;
                    }
                    // "+ 添加中转" row between the last transit and the exit.
                    if is_transit && idx + 2 == len || (len == 2 && idx == 0) {
                        let can_add = len < MAX_CHAIN_HOPS && can_interact;
                        let label = if len >= MAX_CHAIN_HOPS {
                            ct.chain_max_hops(MAX_CHAIN_HOPS)
                        } else {
                            ct.chain_add_transit.to_owned()
                        };
                        ui.row()
                            .w(Sizing::FILL)
                            .h(34.0)
                            .items_center()
                            .children(|ui| {
                                ui.container(Style::row().w(68.0)).children(|_| {});
                                let mut style = Style::row()
                                    .h(26.0)
                                    .px(8.0)
                                    .ml(-8.0)
                                    .gap(5.0)
                                    .rounded(tokens::CHIP_RADIUS)
                                    .items_center()
                                    .justify_center();
                                if !can_add {
                                    style = style.opacity(tokens::DISABLED_OPACITY);
                                }
                                let container = ui.container(style);
                                let container = if can_add {
                                    c::hover_fill_look(container, pal)
                                } else {
                                    container
                                };
                                container.children(|ui| {
                                    icon(
                                        ui,
                                        app,
                                        "plus",
                                        ICON_PLUS,
                                        12.0,
                                        if can_add { pal.accent } else { pal.muted },
                                        &label,
                                    );
                                    paint_text(
                                        ui,
                                        &label,
                                        tokens::TEXT_SMALL,
                                        weight_medium(),
                                        if can_add { pal.accent } else { pal.muted },
                                    );
                                    add_transit = c::overlay_click(ui, &label, can_add);
                                });
                            });
                        if add_transit && len < MAX_CHAIN_HOPS {
                            let at = draft.hops.len().saturating_sub(1).max(1);
                            draft.hops.insert(at, String::new());
                            st.confirm_discard = false;
                            st.error.clear();
                            st.error_loc = None;
                        }
                    }
                }
            });
        if !st.error.is_empty() {
            ui.text(st.error.clone())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.danger);
        }
        // Footer: hairline, local-only note left; Cancel + Save (or the
        // discard confirmation while armed).
        ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color(pal)))
            .children(|_| {});
        let mut do_cancel = false;
        let mut do_save = false;
        let mut keep = false;
        let mut discard = false;
        ui.row()
            .w(Sizing::FILL)
            .px(24.0)
            .py(12.0)
            .items_center()
            .justify_between()
            .gap(12.0)
            .children(|ui| {
                if st.confirm_discard {
                    paint_text(
                        ui,
                        ct.chain_unsaved_title,
                        tokens::TEXT_SMALL,
                        weight_medium(),
                        pal.warn,
                    );
                } else {
                    ui.row().gap(6.0).items_center().children(|ui| {
                        icon(
                            ui,
                            app,
                            "lock",
                            ICON_LOCK,
                            13.0,
                            pal.muted,
                            ct.chain_local_only,
                        );
                        paint_text(
                            ui,
                            ct.chain_local_only,
                            tokens::TEXT_CAPTION,
                            cpui::FontWeight::NORMAL,
                            pal.muted,
                        );
                    });
                }
                ui.row().gap(8.0).items_center().children(|ui| {
                    if st.confirm_discard {
                        keep = bordered_btn(ui, pal, ct.chain_keep_editing, true);
                        discard = solid_btn(
                            ui,
                            pal,
                            ct.chain_discard,
                            true,
                            tokens::BTN_H,
                            12.0,
                            pal.danger_fill,
                            pal.on_primary,
                            tokens::TEXT_SMALL,
                            weight_medium(),
                            pal.danger_hover,
                        );
                    } else {
                        do_cancel = solid_btn(
                            ui,
                            pal,
                            strings.common.cancel,
                            true,
                            tokens::BTN_H,
                            12.0,
                            pal.surface,
                            pal.muted,
                            tokens::TEXT_SMALL,
                            weight_medium(),
                            pal.hover_fill,
                        );
                        do_save = solid_btn(
                            ui,
                            pal,
                            ct.chain_save,
                            can_interact,
                            tokens::BTN_H,
                            16.0,
                            pal.primary_fill,
                            pal.on_primary,
                            tokens::TEXT_SMALL,
                            weight_medium(),
                            pal.accent_hover,
                        );
                    }
                });
            });
        if keep {
            st.confirm_discard = false;
            return;
        }
        if discard {
            st.confirm_discard = false;
            st.editing_chain = false;
            return;
        }
        if do_cancel {
            if draft.open_picker.is_some() {
                draft.open_picker = None;
                draft.picker_query.clear();
            } else if draft.dirty() {
                st.confirm_discard = true;
            } else {
                st.editing_chain = false;
            }
            return;
        }
        if do_save {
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
                    st.error_loc = None;
                    st.editing_chain = false;
                }
                Err(e) => {
                    st.error_loc = Some(match e {
                        ChainError::NameEmpty
                        | ChainError::NameInvalid
                        | ChainError::NameConflict
                        | ChainError::TooFewHops
                        | ChainError::TooManyHops => ErrorLoc::Name,
                        ChainError::EmptyHop(i)
                        | ChainError::DuplicateHop(i)
                        | ChainError::NonConcreteHop(i)
                        | ChainError::Cycle(i) => ErrorLoc::Hop(i),
                    });
                    st.error = e.message();
                    app.notify(ToastLevel::Warn, st.error.clone());
                }
            }
        }
    });
    closed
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
            provider_error: None,
            provider_update: false,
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
            fixed_targets: Default::default(),
            local_groups: Default::default(),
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
            provider: Default::default(),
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
            h.find(Role::Button, clashlite::i18n::t().custom.chain_new_short)
                .is_some()
        );
        h.click(Role::RadioButton, clashlite::i18n::t().custom.groups_title);
        assert!(
            h.find(Role::Button, clashlite::i18n::t().custom.new_group)
                .is_some()
        );
    }

    #[test]
    fn new_group_editor_opens_and_validates_name_conflict() {
        let mut h = harness_with_card(vec![], vec![]);
        h.resize(1200, 2400);
        h.click(Role::Button, clashlite::i18n::t().custom.new_group);
        assert!(
            h.find(Role::Button, clashlite::i18n::t().custom.group_save)
                .is_some()
        );
        // NSH state: Save stays disabled until a name and a member exist.
        // The editor extends below the fold of the shell scroll pane.
        h.scroll_at((600.0, 1200.0), 0.0, 400.0);
        h.click(Role::Button, "cpui-node-a");
        let name_center = h.all(Role::TextInput)[0].center();
        h.click_at(name_center);
        h.type_text("cpui-node-a");
        h.frame();
        h.scroll_at((600.0, 1200.0), 0.0, 400.0);
        h.click(Role::Button, clashlite::i18n::t().custom.group_save);
        assert!(
            h.all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(clashlite::i18n::t().custom.group_name_conflict))
                || h.app
                    .toasts
                    .iter()
                    .any(|t| t.message == clashlite::i18n::t().custom.group_name_conflict)
        );
    }

    #[test]
    fn new_chain_editor_opens_with_entry_and_exit_pickers() {
        let mut h = harness_with_card(vec![], vec![]);
        h.resize(1200, 720);
        h.click(Role::RadioButton, clashlite::i18n::t().custom.chains_title);
        h.click(Role::Button, clashlite::i18n::t().custom.chain_new_short);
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
        let close = clashlite::i18n::t().common.close;
        // On Windows/Linux the custom titlebar also exposes a "Close" button;
        // the centered custom dialog's close button sits below it.
        let dialog_close = h
            .all(Role::Button)
            .into_iter()
            .filter(|w| w.name() == Some(close))
            .max_by(|a, b| a.center().1.total_cmp(&b.center().1))
            .expect("custom dialog close button")
            .center();
        h.click_at(dialog_close);
        assert!(!h.app.drafts.dialog_open("custom"));
    }
}
