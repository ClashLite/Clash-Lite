//! Redesigned Custom Groups modal (Empty, Management List, and Dual-Pane Editor).
//! All three states live inside one modal shell with smooth transitions, virtualized
//! candidate lists, SVG flags, drag-and-drop ordering, and responsive single-pane mode.

use super::Lists;
use crate::ui::components::{
    AUTO_GAUGE, BTN_H, CHECK, CHIP_RADIUS, CONTROL_RADIUS, DISABLED_OPACITY, EARTH, GIT_BRANCH,
    GRIP_VERTICAL, LAYERS, LINK, LOCK, MOTION_FAST, PLUS, PRESSED_OPACITY, PRESSED_SCALE, SEARCH,
    SELECT_CURSOR, SPLIT, TEXT_CAPTION, TEXT_SMALL, TOAST_ERROR, TOAST_INFO, WIN_CLOSE, accent,
    accent_hex, action, animate_next, cached_svg, chevron, control, danger_color, danger_soft,
    edge, fixed, group_rule, hover_fill, icon_tooltip, ink, menu_ending_style, menu_popup_style,
    menu_starting_style, mint_hex, muted, on_primary, primary_fill, selected_fill, setting_tip,
    surface, surface_alt, symbol, warn_color, weight_bold, weight_medium, weight_semibold,
    with_alpha,
};
use crate::ui::feedback;
use crate::ui::flags::flag_badge_sized;
use crate::ui::motion::{EASE_OUT_EXPO, MOTION_EXPAND};
use crate::ui::regions::{country_meta, node_region, region_short_label, without_flag};
use crate::ui::{Inputs, session, t};
use clashlite::routing::{GROUP_KINDS, Group, TEST_URL, valid_field};
use nsh_base::button;
use nsh_core::animation::{Easing, KeyframeTiming, MotionChannel, MotionSpec};
use nsh_core::canvas::{CanvasOp, Drawing, FillRule, LineCap, LineJoin, Num, Paint, PathOp};
use nsh_core::geometry::deg;
use nsh_core::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const COMPACT_MODAL_W: f32 = 584.;
const EDITOR_MODAL_W: f32 = 794.;
const ART_W: f32 = 160.;
const ART_H: f32 = 78.;
const ART_DURATION_MS: u64 = 420;
const POOL_ROW_H: f32 = 41.;
const SELECTED_ROW_H: f32 = 44.;
const FLAG_W: f32 = 19.;
const FLAG_H: f32 = 14.;
const FLAG_R: f32 = 2.5;
const TAB_COUNT: usize = 5;
const DRAG_SCROLL_EDGE: f32 = 38.;
const DRAG_SCROLL_STEP: f32 = 12.;

/// Which view inside the single Custom Groups modal is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum GroupView {
    List,
    Editor { editing: Option<usize> },
}

/// Member classification inside the dual-pane picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MemberKind {
    Node,
    Group,
    Chain,
    Builtin,
}

impl MemberKind {
    pub(super) fn from_tab(tab: usize) -> Option<Self> {
        match tab {
            1 => Some(Self::Node),
            2 => Some(Self::Group),
            3 => Some(Self::Chain),
            4 => Some(Self::Builtin),
            _ => None,
        }
    }
}

/// Pre-indexed candidate member for fast searching across thousands of nodes.
#[derive(Clone, Debug)]
pub(super) struct CandidateMember {
    /// Exact raw target string saved in `Group.members`.
    pub(super) name: String,
    /// Display string with any leading emoji flag stripped (never written to config).
    pub(super) display_name: String,
    pub(super) kind: MemberKind,
    /// ISO 3166-1 alpha-2 code (uppercase) for nodes, empty otherwise/unknown.
    pub(super) region_code: String,
    /// Localized right-aligned label shown in the candidate row.
    pub(super) region_label: String,
    /// Pre-lowercased concatenation of name, ISO code, localized/en/zh country names, and kind.
    pub(super) search_blob: String,
}

/// Drag-and-drop state for reordering selected members.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DragState {
    pub(super) from: usize,
    pub(super) target: usize,
    pub(super) delta_y: f32,
}

#[derive(Clone, PartialEq)]
struct PendingSave {
    name: String,
    prev_result: Option<Result<String, String>>,
    saw_busy: bool,
}

/// Persistent reactive state for the Custom Groups modal.
#[derive(Clone, Copy)]
pub(in crate::ui) struct GroupModalState {
    pub(super) view: Signal<GroupView>,
    view_rev: Signal<u64>,
    entered_rev: Signal<u64>,
    closing: Signal<bool>,
    opened_to_editor: Signal<bool>,
    // Draft fields (only committed on Save)
    pub(super) name: Signal<String>,
    pub(super) kind: Signal<String>,
    pub(super) members: Signal<Vec<String>>,
    pub(super) test_url: Signal<String>,
    pub(super) interval: Signal<String>,
    // Baseline snapshot for dirty detection
    initial_name: Signal<String>,
    initial_kind: Signal<String>,
    initial_members: Signal<Vec<String>>,
    initial_url: Signal<String>,
    initial_interval: Signal<String>,
    // UI state inside Editor
    pub(super) search: Signal<String>,
    pub(super) tab: Signal<usize>,
    pub(super) probe_open: Signal<bool>,
    strategy_open: Signal<bool>,
    mobile_selected: Signal<bool>,
    panel_width: Signal<f32>,
    // Interactive motion / transient state
    tab_x: Signal<f32>,
    tab_w: Signal<f32>,
    tab_rects: Signal<[(f32, f32); TAB_COUNT]>,
    drag: Signal<Option<DragState>>,
    right_scroll_y: Signal<f32>,
    right_view_h: Signal<f32>,
    exiting_member: Signal<Option<String>>,
    exit_gen: Signal<u64>,
    recently_added: Signal<Option<String>>,
    added_gen: Signal<u64>,
    count_bump: Signal<u64>,
    // Validation & confirmation
    pub(super) error: Signal<String>,
    pub(super) error_field: Signal<Option<ErrorField>>,
    confirm_discard: Signal<bool>,
    confirm_delete: Signal<Option<usize>>,
    highlight_name: Signal<Option<String>>,
    pending_save: Signal<Option<PendingSave>>,
    // One-shot empty state illustration progress
    art_progress: Signal<f32>,
    art_gen: Signal<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ErrorField {
    Name,
    Members,
    Url,
    Interval,
}

impl GroupModalState {
    pub(in crate::ui) fn new() -> Self {
        Self {
            view: signal(GroupView::List),
            view_rev: signal(0),
            entered_rev: signal(u64::MAX),
            closing: signal(false),
            opened_to_editor: signal(false),
            name: signal(String::new()),
            kind: signal(GROUP_KINDS[0].into()),
            members: signal(Vec::new()),
            test_url: signal(String::new()),
            interval: signal("300".into()),
            initial_name: signal(String::new()),
            initial_kind: signal(GROUP_KINDS[0].into()),
            initial_members: signal(Vec::new()),
            initial_url: signal(String::new()),
            initial_interval: signal("300".into()),
            search: signal(String::new()),
            tab: signal(0),
            probe_open: signal(false),
            strategy_open: signal(false),
            mobile_selected: signal(false),
            panel_width: signal(EDITOR_MODAL_W),
            tab_x: signal(0.),
            tab_w: signal(28.),
            tab_rects: signal([(0., 28.); TAB_COUNT]),
            drag: signal(None),
            right_scroll_y: signal(0.),
            right_view_h: signal(320.),
            exiting_member: signal(None),
            exit_gen: signal(0),
            recently_added: signal(None),
            added_gen: signal(0),
            count_bump: signal(0),
            error: signal(String::new()),
            error_field: signal(None),
            confirm_discard: signal(false),
            confirm_delete: signal(None),
            highlight_name: signal(None),
            pending_save: signal(None),
            art_progress: signal(0.),
            art_gen: signal(0),
        }
    }

    pub(in crate::ui) fn is_open(self) -> bool {
        matches!(self.view.get(), GroupView::Editor { .. })
    }

    pub(super) fn is_dirty(self) -> bool {
        self.name.get_untracked() != self.initial_name.get_untracked()
            || self.kind.get_untracked() != self.initial_kind.get_untracked()
            || self.members.get_untracked() != self.initial_members.get_untracked()
            || self.test_url.get_untracked() != self.initial_url.get_untracked()
            || self.interval.get_untracked() != self.initial_interval.get_untracked()
    }

    pub(in crate::ui) fn open_new(self, initial_member: Option<String>, direct: bool) {
        let members = initial_member.into_iter().collect::<Vec<_>>();
        self.open_editor_with(
            None,
            String::new(),
            GROUP_KINDS[0].into(),
            members,
            String::new(),
            "300".into(),
            direct,
        );
    }

    pub(in crate::ui) fn open_edit(self, index: usize, group: &Group, direct: bool) {
        let interval = group.interval.max(30).to_string();
        self.open_editor_with(
            Some(index),
            group.name.clone(),
            group.kind.clone(),
            group.members.clone(),
            group.url.clone(),
            interval,
            direct,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn open_editor_with(
        self,
        editing: Option<usize>,
        name: String,
        kind: String,
        members: Vec<String>,
        url: String,
        interval: String,
        direct: bool,
    ) {
        self.name.set(name.clone());
        self.kind.set(kind.clone());
        self.members.set(members.clone());
        self.test_url.set(url.clone());
        self.interval.set(interval.clone());
        self.initial_name.set(name);
        self.initial_kind.set(kind);
        self.initial_members.set(members);
        self.initial_url.set(url);
        self.initial_interval.set(interval);
        self.search.set(String::new());
        self.tab.set(0);
        self.probe_open.set(false);
        self.strategy_open.set(false);
        self.mobile_selected.set(false);
        self.drag.set(None);
        self.exiting_member.set(None);
        self.recently_added.set(None);
        self.error.set(String::new());
        self.error_field.set(None);
        self.confirm_discard.set(false);
        self.confirm_delete.set(None);
        self.pending_save.set(None);
        self.closing.set(false);
        self.opened_to_editor.set(direct);
        self.view.set(GroupView::Editor { editing });
        self.view_rev
            .set(self.view_rev.get_untracked().wrapping_add(1));
    }

    fn return_to_list(self) {
        self.strategy_open.set(false);
        self.drag.set(None);
        self.exiting_member.set(None);
        self.recently_added.set(None);
        self.error.set(String::new());
        self.error_field.set(None);
        self.confirm_discard.set(false);
        self.pending_save.set(None);
        self.opened_to_editor.set(false);
        self.view.set(GroupView::List);
        self.view_rev
            .set(self.view_rev.get_untracked().wrapping_add(1));
    }

    fn consume_view_enter(self) -> bool {
        let rev = self.view_rev.get_untracked();
        if self.entered_rev.get_untracked() != rev {
            self.entered_rev.set(rev);
            true
        } else {
            false
        }
    }

    fn reset_transient(self) {
        self.entered_rev.set(u64::MAX);
        self.strategy_open.set(false);
        self.drag.set(None);
        self.exiting_member.set(None);
        self.recently_added.set(None);
        self.confirm_discard.set(false);
        self.confirm_delete.set(None);
        self.error.set(String::new());
        self.error_field.set(None);
        self.pending_save.set(None);
        self.opened_to_editor.set(false);
        self.closing.set(false);
        self.cancel_art_anim();
    }

    fn trigger_art_anim(self) {
        let next_gen = self.art_gen.get_untracked().wrapping_add(1);
        self.art_gen.set(next_gen);
        if reduce_motion() {
            self.art_progress.set(1.0);
            return;
        }
        self.art_progress.set(0.0);
        let start = Instant::now();
        let art_gen = self.art_gen;
        let art_progress = self.art_progress;
        fn step(gen_sig: Signal<u64>, prog_sig: Signal<f32>, my_gen: u64, start: Instant) {
            if gen_sig.get_untracked() != my_gen {
                return;
            }
            let elapsed = start.elapsed().as_millis() as f32;
            let p = (elapsed / ART_DURATION_MS as f32).clamp(0.0, 1.0);
            prog_sig.set(p);
            if p < 1.0 {
                set_timeout(Duration::from_millis(16), move || {
                    step(gen_sig, prog_sig, my_gen, start);
                });
            }
        }
        set_timeout(Duration::from_millis(16), move || {
            step(art_gen, art_progress, next_gen, start);
        });
    }

    fn cancel_art_anim(self) {
        self.art_gen
            .set(self.art_gen.get_untracked().wrapping_add(1));
    }

    fn bump_count(self) {
        self.count_bump
            .set(self.count_bump.get_untracked().wrapping_add(1));
    }

    fn flash_added(self, name: String) {
        if reduce_motion() {
            return;
        }
        let next_gen = self.added_gen.get_untracked().wrapping_add(1);
        self.added_gen.set(next_gen);
        self.recently_added.set(Some(name));
        let added_gen = self.added_gen;
        let recently_added = self.recently_added;
        set_timeout(Duration::from_millis(440), move || {
            if added_gen.get_untracked() == next_gen {
                recently_added.set(None);
            }
        });
    }

    fn remove_member_animated(self, name: String) {
        if reduce_motion() {
            let mut next = self.members.get_untracked();
            next.retain(|m| m != &name);
            self.members.set(next);
            self.bump_count();
            return;
        }
        // Finish any prior pending removal immediately so rapid clicks never leave ghosts.
        if let Some(prev) = self.exiting_member.get_untracked()
            && prev != name
        {
            let mut next = self.members.get_untracked();
            next.retain(|m| m != &prev);
            self.members.set(next);
        }
        let next_gen = self.exit_gen.get_untracked().wrapping_add(1);
        self.exit_gen.set(next_gen);
        self.exiting_member.set(Some(name.clone()));
        let exit_gen = self.exit_gen;
        let exiting = self.exiting_member;
        let members = self.members;
        let state = self;
        set_timeout(Duration::from_millis(120), move || {
            if exit_gen.get_untracked() != next_gen {
                return;
            }
            let mut next = members.get_untracked();
            let before = next.len();
            next.retain(|m| m != &name);
            if next.len() != before {
                animate_next(true);
                members.set(next);
                state.bump_count();
            }
            exiting.set(None);
        });
    }
}

// ---------------------------------------------------------------------------
// Strategy metadata helpers
// ---------------------------------------------------------------------------

pub(super) fn strategy_label(kind: &str) -> &'static str {
    let gt = &t().groups;
    match kind {
        "url-test" => gt.kind_url_test,
        "fallback" => gt.kind_fallback,
        "load-balance" => gt.kind_load_balance,
        _ => gt.kind_selector,
    }
}

pub(super) fn strategy_hint(kind: &str) -> &'static str {
    let ct = &t().custom;
    match kind {
        "url-test" => ct.group_strategy_url_test_hint,
        "fallback" => ct.group_strategy_fallback_hint,
        "load-balance" => ct.group_strategy_lb_hint,
        _ => ct.group_strategy_select_hint,
    }
}

pub(super) fn strategy_icon(kind: &str) -> &'static str {
    match kind {
        "url-test" => AUTO_GAUGE,
        "fallback" => GIT_BRANCH,
        "load-balance" => SPLIT,
        _ => SELECT_CURSOR,
    }
}

// ---------------------------------------------------------------------------
// Candidate indexing, filtering, batching, ordering, and validation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GroupRefs {
    pub(super) rules: usize,
    pub(super) groups: usize,
    pub(super) chains: usize,
}

impl GroupRefs {
    pub(super) fn any(self) -> bool {
        self.rules > 0 || self.groups > 0 || self.chains > 0
    }
}

pub(super) fn group_references(name: &str, lists: &Lists, editing_idx: Option<usize>) -> GroupRefs {
    let rules = lists.rules.iter().filter(|r| r.target == name).count();
    let groups = lists
        .groups
        .iter()
        .enumerate()
        .filter(|(idx, g)| Some(*idx) != editing_idx && g.members.iter().any(|m| m == name))
        .count();
    let chains = lists
        .chains
        .iter()
        .filter(|ch| ch.hops.iter().any(|h| h == name))
        .count();
    GroupRefs {
        rules,
        groups,
        chains,
    }
}

fn is_generated_chain_hop(name: &str, chain_names: &HashSet<&str>) -> bool {
    chain_names.iter().any(|ch| {
        name.strip_prefix(ch)
            .and_then(|rest| rest.strip_prefix(" #"))
            .is_some_and(|idx| !idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn build_search_blob(
    name: &str,
    display_name: &str,
    region_code: &str,
    region_label: &str,
) -> String {
    let mut parts = Vec::with_capacity(6);
    parts.push(name.to_lowercase());
    if display_name != name {
        parts.push(display_name.to_lowercase());
    }
    if !region_code.is_empty() {
        parts.push(region_code.to_ascii_lowercase());
        if let Some(meta) = country_meta(region_code) {
            if !meta.zh.is_empty() {
                parts.push(meta.zh.to_lowercase());
            }
            if !meta.en.is_empty() {
                parts.push(meta.en.to_lowercase());
            }
        }
    }
    if !region_label.is_empty() {
        parts.push(region_label.to_lowercase());
    }
    parts.join(" ")
}

/// Builds the deduplicated candidate pool in stable display order:
/// concrete nodes -> proxy groups -> proxy chains -> built-in policies (`DIRECT`, `REJECT`).
pub(super) fn build_candidates(
    snapshot: &clashlite::proxy::Snapshot,
    lists: &Lists,
    editing_name: &str,
    original_name: Option<&str>,
) -> Vec<CandidateMember> {
    let ct = &t().custom;
    let chain_set: HashSet<&str> = lists.chains.iter().map(|ch| ch.name.as_str()).collect();
    let mut group_set: HashSet<&str> = snapshot.groups.iter().map(|g| g.name.as_str()).collect();
    for g in &lists.groups {
        group_set.insert(g.name.as_str());
    }
    let self_names: HashSet<&str> = [Some(editing_name), original_name]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut nodes = Vec::new();
    let mut groups = Vec::new();
    let mut chains = Vec::new();

    // 1. Concrete nodes from snapshot.
    for (name, meta) in &snapshot.nodes {
        if matches!(
            name.as_str(),
            "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
        ) || group_set.contains(name.as_str())
            || chain_set.contains(name.as_str())
            || is_generated_chain_hop(name, &chain_set)
            || self_names.contains(name.as_str())
        {
            continue;
        }
        if !seen.insert(name.clone()) {
            continue;
        }
        let code = node_region(name, Some(&meta.kind)).unwrap_or_default();
        let region_label = if code.is_empty() {
            String::new()
        } else {
            region_short_label(&code)
        };
        let display_name = without_flag(name).to_owned();
        let search_blob = build_search_blob(name, &display_name, &code, &region_label);
        nodes.push(CandidateMember {
            name: name.clone(),
            display_name,
            kind: MemberKind::Node,
            region_code: code,
            region_label,
            search_blob,
        });
    }
    nodes.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });

    // 2. Proxy groups (snapshot groups + local custom groups).
    for name in snapshot
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
    {
        if name == "GLOBAL"
            || self_names.contains(name)
            || chain_set.contains(name)
            || !seen.insert(name.to_owned())
        {
            continue;
        }
        let display_name = name.to_owned();
        let label = ct.group_kind_group.to_owned();
        let search_blob = build_search_blob(name, &display_name, "", &label);
        groups.push(CandidateMember {
            name: name.to_owned(),
            display_name,
            kind: MemberKind::Group,
            region_code: String::new(),
            region_label: label,
            search_blob,
        });
    }

    // 3. Proxy chains.
    for ch in &lists.chains {
        if self_names.contains(ch.name.as_str()) || !seen.insert(ch.name.clone()) {
            continue;
        }
        let display_name = ch.name.clone();
        let label = ct.group_kind_chain.to_owned();
        let search_blob = build_search_blob(&ch.name, &display_name, "", &label);
        chains.push(CandidateMember {
            name: ch.name.clone(),
            display_name,
            kind: MemberKind::Chain,
            region_code: String::new(),
            region_label: label,
            search_blob,
        });
    }

    // 4. Built-in policies.
    let builtins = [
        ("DIRECT", ct.group_kind_direct),
        ("REJECT", ct.group_kind_reject),
    ]
    .into_iter()
    .filter(|(name, _)| !self_names.contains(name) && seen.insert((*name).to_owned()))
    .map(|(name, label)| CandidateMember {
        name: name.to_owned(),
        display_name: name.to_owned(),
        kind: MemberKind::Builtin,
        region_code: String::new(),
        region_label: label.to_owned(),
        search_blob: build_search_blob(name, name, "", label),
    })
    .collect::<Vec<_>>();

    let mut out = Vec::with_capacity(nodes.len() + groups.len() + chains.len() + builtins.len());
    out.extend(nodes);
    out.extend(groups);
    out.extend(chains);
    out.extend(builtins);
    out
}

/// Filters candidate indices by category tab and normalized search query.
pub(super) fn filter_candidates(
    candidates: &[CandidateMember],
    tab: usize,
    query: &str,
) -> Vec<usize> {
    let kind_filter = MemberKind::from_tab(tab);
    let q = query.trim().to_lowercase();
    candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            if let Some(k) = kind_filter
                && c.kind != k
            {
                return false;
            }
            q.is_empty() || c.search_blob.contains(&q)
        })
        .map(|(idx, _)| idx)
        .collect()
}

/// Toggles all filtered candidates at once without touching members outside the current filter.
/// If every filtered candidate is already selected, removes only those filtered members.
/// Otherwise appends any missing filtered candidates in stable candidate order.
pub(super) fn toggle_all_filtered(
    current_selected: &[String],
    filtered_names: &[&str],
) -> Vec<String> {
    if filtered_names.is_empty() {
        return current_selected.to_vec();
    }
    let selected_set: HashSet<&str> = current_selected.iter().map(String::as_str).collect();
    let all_selected = filtered_names
        .iter()
        .all(|name| selected_set.contains(*name));
    if all_selected {
        let remove_set: HashSet<&str> = filtered_names.iter().copied().collect();
        current_selected
            .iter()
            .filter(|name| !remove_set.contains(name.as_str()))
            .cloned()
            .collect()
    } else {
        let mut next = current_selected.to_vec();
        let mut existing: HashSet<String> = current_selected.iter().cloned().collect();
        for &name in filtered_names {
            if existing.insert(name.to_owned()) {
                next.push(name.to_owned());
            }
        }
        next
    }
}

pub(super) fn reorder_selected(members: &[String], from: usize, to: usize) -> Option<Vec<String>> {
    if members.len() < 2 || from == to || from >= members.len() || to >= members.len() {
        return None;
    }
    let mut next = members.to_vec();
    let item = next.remove(from);
    next.insert(to, item);
    Some(next)
}

pub(super) fn compute_drag_target(from: usize, delta_y: f32, len: usize) -> usize {
    if len < 2 {
        return from;
    }
    let last = (len - 1) as isize;
    (from as isize + (delta_y / SELECTED_ROW_H).round() as isize).clamp(0, last) as usize
}

pub(super) fn drag_sibling_offset(idx: usize, drag: DragState) -> f32 {
    if idx == drag.from {
        return drag.delta_y;
    }
    if drag.from < drag.target && idx > drag.from && idx <= drag.target {
        -SELECTED_ROW_H
    } else if drag.target < drag.from && idx >= drag.target && idx < drag.from {
        SELECTED_ROW_H
    } else {
        0.
    }
}

/// Checks whether saving `new_name` with `new_members` creates a cycle across groups or chains.
pub(super) fn would_create_group_cycle<'a>(
    new_name: &'a str,
    old_name: Option<&'a str>,
    new_members: &'a [String],
    lists: &'a Lists,
    snapshot: &'a clashlite::proxy::Snapshot,
    editing_idx: Option<usize>,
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
        if Some(idx) == editing_idx {
            continue;
        }
        edges
            .entry(g.name.as_str())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m.as_str())));
    }
    for ch in &lists.chains {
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
    fn dfs<'a>(
        node: &'a str,
        edges: &HashMap<&'a str, Vec<&'a str>>,
        state: &mut HashMap<&'a str, u8>,
    ) -> bool {
        match state.get(node).copied().unwrap_or(0) {
            1 => return true,
            2 => return false,
            _ => {}
        }
        state.insert(node, 1);
        if let Some(nexts) = edges.get(node) {
            for &next in nexts {
                if dfs(next, edges, state) {
                    return true;
                }
            }
        }
        state.insert(node, 2);
        false
    }
    dfs(new_name, &edges, &mut state)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum GroupValidationError {
    NameEmpty,
    NameInvalid,
    NameConflict,
    MembersEmpty,
    SelfReference,
    Cycle,
    UrlInvalid,
    IntervalInvalid,
}

impl GroupValidationError {
    pub(super) fn field(&self) -> ErrorField {
        match self {
            Self::NameEmpty | Self::NameInvalid | Self::NameConflict => ErrorField::Name,
            Self::MembersEmpty | Self::SelfReference | Self::Cycle => ErrorField::Members,
            Self::UrlInvalid => ErrorField::Url,
            Self::IntervalInvalid => ErrorField::Interval,
        }
    }

    pub(super) fn message(&self) -> &'static str {
        let ct = &t().custom;
        match self {
            Self::NameEmpty => ct.group_name_empty,
            Self::NameInvalid => ct.group_name_invalid,
            Self::NameConflict => ct.group_name_conflict,
            Self::MembersEmpty => ct.group_members_empty,
            Self::SelfReference | Self::Cycle => ct.group_cycle_error,
            Self::UrlInvalid => ct.group_url_invalid,
            Self::IntervalInvalid => ct.group_interval_invalid,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_group_draft(
    raw_name: &str,
    kind: &str,
    raw_members: &[String],
    raw_url: &str,
    raw_interval: &str,
    lists: &Lists,
    editing: Option<usize>,
    snapshot: &clashlite::proxy::Snapshot,
) -> Result<Group, GroupValidationError> {
    let name = raw_name.trim();
    if name.is_empty() {
        return Err(GroupValidationError::NameEmpty);
    }
    if !valid_field(name) || matches!(name, "DIRECT" | "REJECT" | "GLOBAL") {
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
    if members
        .iter()
        .any(|m| m == name || old_name == Some(m.as_str()))
    {
        return Err(GroupValidationError::SelfReference);
    }
    if would_create_group_cycle(name, old_name, &members, lists, snapshot, editing) {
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

// ---------------------------------------------------------------------------
// Empty-state isometric layered illustration
// ---------------------------------------------------------------------------

fn color_alpha(rgb: u32, alpha: f32) -> Paint {
    let a = (alpha.clamp(0., 1.) * 255.).round() as u32;
    Paint::Color(rgba((rgb << 8) | a).into())
}

fn seg_progress(t: f32, start: f32, end: f32) -> f32 {
    if t <= start {
        0.
    } else if t >= end {
        1.
    } else {
        let u = (t - start) / (end - start);
        1. - (1. - u).powi(3)
    }
}

fn circle_op(cx: f32, cy: f32, r: f32) -> PathOp {
    PathOp::Arc {
        x: Num::Const(cx),
        y: Num::Const(cy),
        radius: Num::Const(r),
        start: Num::Const(0.),
        end: Num::Const(std::f32::consts::TAU),
        ccw: false,
    }
}

fn push_poly(ops: &mut Vec<CanvasOp>, pts: &[(f32, f32)], close: bool) {
    let Some(&(x0, y0)) = pts.first() else {
        return;
    };
    ops.push(CanvasOp::Path(PathOp::MoveTo(
        Num::Const(x0),
        Num::Const(y0),
    )));
    for &(x, y) in &pts[1..] {
        ops.push(CanvasOp::Path(PathOp::LineTo(Num::Const(x), Num::Const(y))));
    }
    if close {
        ops.push(CanvasOp::Path(PathOp::Close));
    }
}

fn layers_art_drawing(progress: f32, accent_rgb: u32, mint_rgb: u32, is_dark: bool) -> Drawing {
    let mut drawing = crate::ui::view_box_drawing(ART_W, ART_H, false);
    let ops = &mut drawing.ops;

    let arc_p = seg_progress(progress, 0.35, 1.0);
    let bot_p = seg_progress(progress, 0.0, 0.56);
    let mid_p = seg_progress(progress, 0.12, 0.68);
    let top_p = seg_progress(progress, 0.24, 0.80);

    let line_rgb = if is_dark { 0x6ea6ff } else { accent_rgb };
    let body_fill = if is_dark { 0x1e3652 } else { 0xe5f0ff };
    let top_fill = if is_dark { 0x265490 } else { 0xc9e1ff };

    // Dashed arcs connecting two subtle nodes to the stacked layers.
    if arc_p > 0.02 {
        ops.push(CanvasOp::LineCap(LineCap::Round));
        ops.push(CanvasOp::LineWidth(Num::Const(1.3)));
        ops.push(CanvasOp::LineDash(Arc::from([
            nsh_core::geometry::px(2.5),
            nsh_core::geometry::px(4.0),
        ])));
        ops.push(CanvasOp::StrokeStyle(color_alpha(line_rgb, 0.48 * arc_p)));
        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::Path(PathOp::MoveTo(
            Num::Const(21.),
            Num::Const(39.),
        )));
        ops.push(CanvasOp::Path(PathOp::QuadTo([
            Num::Const(39.),
            Num::Const(4.),
            Num::Const(66.),
            Num::Const(24.),
        ])));
        ops.push(CanvasOp::Stroke(None));

        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::Path(PathOp::MoveTo(
            Num::Const(100.),
            Num::Const(51.),
        )));
        ops.push(CanvasOp::Path(PathOp::QuadTo([
            Num::Const(123.),
            Num::Const(52.),
            Num::Const(139.),
            Num::Const(40.),
        ])));
        ops.push(CanvasOp::Stroke(None));
        ops.push(CanvasOp::LineDash(Arc::from([])));
    }

    let draw_band = |ops: &mut Vec<CanvasOp>, y_top: f32, p: f32| {
        if p <= 0.01 {
            return;
        }
        let dy = (1. - p) * 5.;
        let yt = y_top + dy;
        let pts = [
            (50., yt),
            (80., yt + 15.),
            (110., yt),
            (110., yt + 7.),
            (80., yt + 22.),
            (50., yt + 7.),
        ];
        ops.push(CanvasOp::BeginPath);
        push_poly(ops, &pts, true);
        ops.push(CanvasOp::FillStyle(color_alpha(body_fill, p)));
        ops.push(CanvasOp::Fill(None, FillRule::NonZero));
        ops.push(CanvasOp::StrokeStyle(color_alpha(line_rgb, p)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.8)));
        ops.push(CanvasOp::LineJoin(LineJoin::Round));
        ops.push(CanvasOp::LineCap(LineCap::Round));
        ops.push(CanvasOp::Stroke(None));
    };

    // Bottom and middle extruded ribbons.
    draw_band(ops, 48., bot_p);
    draw_band(ops, 36., mid_p);

    // Top diamond plate.
    if top_p > 0.01 {
        let dy = (1. - top_p) * 5.;
        let pts = [
            (50., 31. + dy),
            (80., 16. + dy),
            (110., 31. + dy),
            (80., 46. + dy),
        ];
        ops.push(CanvasOp::BeginPath);
        push_poly(ops, &pts, true);
        ops.push(CanvasOp::FillStyle(color_alpha(top_fill, top_p)));
        ops.push(CanvasOp::Fill(None, FillRule::NonZero));
        ops.push(CanvasOp::StrokeStyle(color_alpha(line_rgb, top_p)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.8)));
        ops.push(CanvasOp::LineJoin(LineJoin::Round));
        ops.push(CanvasOp::Stroke(None));
    }

    // Endpoint hollow circles.
    if arc_p > 0.02 {
        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::Path(circle_op(17., 43., 3.8)));
        ops.push(CanvasOp::StrokeStyle(color_alpha(line_rgb, arc_p)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.8)));
        ops.push(CanvasOp::Stroke(None));

        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::Path(circle_op(143., 37., 3.8)));
        ops.push(CanvasOp::StrokeStyle(color_alpha(mint_rgb, arc_p)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.8)));
        ops.push(CanvasOp::Stroke(None));
    }

    drawing
}

// ---------------------------------------------------------------------------
// Shared visual helpers
// ---------------------------------------------------------------------------

fn close_btn(on_press: impl Fn() + 'static) -> impl IntoElement {
    let close_label = t().common.close;
    let hover = hover_fill();
    button()
        .test_id("groups-modal-close")
        .flex_shrink(0.)
        .w(px(28.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS))
        .text_color(muted())
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .tooltip(setting_tip(close_label))
        .accessibility_label(close_label)
        .hover(move |s| s.bg(hover).text_color(ink()))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        .on_press(on_press)
        .child(svg(cached_svg(WIN_CLOSE)).w(px(15.)).h(px(15.)))
}

fn member_icon(name: &str, kind: MemberKind, region_code: &str, w: f32, h: f32) -> AnyElement {
    match kind {
        MemberKind::Node => {
            if region_code.is_empty() {
                view()
                    .w(px(w))
                    .h(px(h))
                    .flex_shrink(0.)
                    .items_center()
                    .justify_center()
                    .child(symbol(EARTH, h + 1., muted()))
                    .into_element()
            } else {
                flag_badge_sized(region_code, w, h, FLAG_R).into_element()
            }
        }
        MemberKind::Group => view()
            .w(px(w))
            .h(px(h))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(symbol(LAYERS, h + 1., muted()))
            .into_element(),
        MemberKind::Chain => view()
            .w(px(w))
            .h(px(h))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(symbol(LINK, h + 1., muted()))
            .into_element(),
        MemberKind::Builtin => {
            let (icon, color) = if name == "REJECT" {
                (TOAST_ERROR, danger_color())
            } else {
                (EARTH, muted())
            };
            view()
                .w(px(w))
                .h(px(h))
                .flex_shrink(0.)
                .items_center()
                .justify_center()
                .child(symbol(icon, h + 1., color))
                .into_element()
        }
    }
}

fn request_close_modal(state: GroupModalState, close_outer: impl Fn() + Copy + 'static) {
    if matches!(state.view.get_untracked(), GroupView::Editor { .. }) {
        if state.strategy_open.get_untracked() {
            state.strategy_open.set(false);
            return;
        }
        if state.drag.get_untracked().is_some() {
            state.drag.set(None);
            return;
        }
        if state.is_dirty() && !state.confirm_discard.get_untracked() {
            state.confirm_discard.set(true);
            return;
        }
    }
    if state.confirm_delete.get_untracked().is_some() {
        state.confirm_delete.set(None);
        return;
    }
    state.cancel_art_anim();
    if reduce_motion() {
        state.reset_transient();
        state.view.set(GroupView::List);
        close_outer();
        return;
    }
    if state.closing.get_untracked() {
        return;
    }
    state.closing.set(true);
    set_timeout(Duration::from_millis(150), move || {
        state.reset_transient();
        state.view.set(GroupView::List);
        close_outer();
    });
}

fn leave_editor(state: GroupModalState, close_outer: impl Fn() + Copy + 'static) {
    if state.is_dirty() && !state.confirm_discard.get_untracked() {
        state.confirm_discard.set(true);
        return;
    }
    if state.opened_to_editor.get_untracked() {
        request_close_modal(state, close_outer);
    } else {
        state.return_to_list();
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Renders the complete single-shell Custom Groups modal (Empty, List, Editor).
pub(in crate::ui) fn groups_modal(
    i: Inputs,
    close_outer: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let state = i.custom.group_state;

    // Watch async `Operation::Custom` save completion.
    effect(move || {
        let s = session::status();
        let Some(mut pending) = state.pending_save.get_untracked() else {
            return;
        };
        if s.library.busy {
            pending.saw_busy = true;
            state.pending_save.set(Some(pending));
            return;
        }
        let result_changed = s.library.result != pending.prev_result;
        if pending.saw_busy || result_changed {
            match s.library.result.as_ref() {
                Some(Ok(_)) => {
                    let saved_name = pending.name.clone();
                    state.highlight_name.set(Some(saved_name.clone()));
                    state.return_to_list();
                    i.notify_success(t().common.saved);
                    let hl = state.highlight_name;
                    set_timeout(Duration::from_millis(650), move || {
                        if hl.get_untracked().as_deref() == Some(saved_name.as_str()) {
                            hl.set(None);
                        }
                    });
                }
                Some(Err(err)) => {
                    state.pending_save.set(None);
                    state.error.set(err.clone());
                    state.error_field.set(Some(ErrorField::Name));
                    i.notify_error(err);
                }
                None => {
                    if Lists::active()
                        .is_some_and(|l| l.groups.iter().any(|g| g.name == pending.name))
                    {
                        let saved_name = pending.name.clone();
                        state.highlight_name.set(Some(saved_name.clone()));
                        state.return_to_list();
                        i.notify_success(t().common.saved);
                        let hl = state.highlight_name;
                        set_timeout(Duration::from_millis(650), move || {
                            if hl.get_untracked().as_deref() == Some(saved_name.as_str()) {
                                hl.set(None);
                            }
                        });
                    } else {
                        state.pending_save.set(None);
                    }
                }
            }
        }
    });

    if state.closing.get_untracked() {
        state.closing.set(false);
    }

    let on_escape = move || {
        if state.strategy_open.get_untracked() {
            state.strategy_open.set(false);
            return;
        }
        if state.drag.get_untracked().is_some() {
            state.drag.set(None);
            return;
        }
        if state.confirm_discard.get_untracked() {
            state.confirm_discard.set(false);
            return;
        }
        if state.confirm_delete.get_untracked().is_some() {
            state.confirm_delete.set(None);
            return;
        }
        if matches!(state.view.get_untracked(), GroupView::Editor { .. }) {
            leave_editor(state, close_outer);
        } else {
            request_close_modal(state, close_outer);
        }
    };
    let on_close = move || request_close_modal(state, close_outer);

    let panel_body = dynamic(move || {
        let _ = i.locale_rev.get();
        let _ = i.proxy_rev.get();
        let _ = state.view_rev.get();
        let s = session::status();
        let ready = !s.library.busy;
        let Some(lists) = Lists::active() else {
            return view().into_element();
        };
        let snapshot = session::groups().unwrap_or_default();

        match state.view.get() {
            GroupView::List if lists.groups.is_empty() => {
                if state.art_gen.get_untracked() == 0 {
                    state.trigger_art_anim();
                }
                empty_view(state, ready, on_close).into_element()
            }
            GroupView::List => {
                state.cancel_art_anim();
                if state.art_gen.get_untracked() != 0 {
                    state.art_gen.set(0);
                }
                list_view(i, state, lists, &snapshot, ready, on_close).into_element()
            }
            GroupView::Editor { editing } => {
                state.cancel_art_anim();
                editor_view(i, state, lists, snapshot, editing, ready, close_outer).into_element()
            }
        }
    });

    let closing = state.closing;
    let backdrop_motion = motion();
    backdrop_motion.entering(
        MotionSpec::new(KeyframeTiming::new(180.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.]),
    );
    let panel_motion = motion();
    let panel_enter = if reduce_motion() {
        MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.])
    } else {
        MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
            .values(MotionChannel::Opacity, [0., 1.])
            .values(MotionChannel::Scale, [0.975, 1.])
            .values(MotionChannel::TranslateY, [8., 0.])
    };
    panel_motion.entering(panel_enter);

    let backdrop = view()
        .absolute()
        .inset_0()
        .bg(rgba(0x00000078))
        .test_id("modal-backdrop")
        .bind_motion(&backdrop_motion)
        .opacity(move || if closing.get() { 0_f32 } else { 1_f32 })
        .transition()
        .duration(160.)
        .ease_in()
        .on_press(on_close);

    let panel = view()
        .test_id("groups-modal-panel")
        .w_full()
        .max_w(move || {
            let is_editor = matches!(state.view.get(), GroupView::Editor { .. });
            px(if is_editor {
                EDITOR_MODAL_W
            } else {
                COMPACT_MODAL_W
            })
        })
        .max_h(relative(0.92))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .text_color(ink())
        .rounded(px(16.))
        .shadow_lg()
        .overflow_hidden()
        .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
            let w = bounds.size.width.0;
            if w > 0. && (w - state.panel_width.get_untracked()).abs() > 2. {
                state.panel_width.set(w);
            }
        })
        .bind_motion(&panel_motion)
        .opacity(move || if closing.get() { 0_f32 } else { 1_f32 })
        .scale(move || {
            if reduce_motion() || !closing.get() {
                1_f32
            } else {
                0.985_f32
            }
        })
        .translate_y(move || {
            if reduce_motion() || !closing.get() {
                px(0.)
            } else {
                px(4.)
            }
        })
        .transition()
        .duration(150.)
        .ease_in()
        .child(panel_body);

    nsh_core::element::modal()
        .animation(nsh_core::ModalAnimation::None)
        .close_on_escape(false)
        .on_cancel(on_escape)
        .on_close(on_close)
        .child(
            view()
                .flex_1()
                .p_4()
                .items_center()
                .justify_center()
                .child(backdrop)
                .child(panel),
        )
}

mod empty;
use empty::empty_view;
mod list;
use list::list_view;
mod editor;
use editor::editor_view;
mod members;
use members::{available_pane, selected_pane};
#[cfg(test)]
mod tests;
