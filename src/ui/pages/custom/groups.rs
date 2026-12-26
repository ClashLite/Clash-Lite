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

// ---------------------------------------------------------------------------
// State 1: Empty state
// ---------------------------------------------------------------------------

fn empty_view(
    state: GroupModalState,
    ready: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let art_progress = state.art_progress;
    let illustration = canvas(move || {
        let is_dark = dark();
        layers_art_drawing(art_progress.get(), accent_hex(), mint_hex(), is_dark)
    })
    .w(px(ART_W))
    .h(px(ART_H));

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(200.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [-6., 0.])
        });
    }

    let copy_motion = motion();
    if !reduce_motion() {
        copy_motion.entering(
            MotionSpec::new(KeyframeTiming::new(240.).delay(140.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateY, [5., 0.]),
        );
    }

    view()
        .test_id("groups-empty-view")
        .key("groups-empty")
        .p_6()
        .gap_4()
        .bind_motion(&enter)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(ct.groups_title)
                        .font_weight(weight_semibold())
                        .text_size(px(17.))
                        .text_color(ink()),
                )
                .child(close_btn(on_close)),
        )
        .child(
            view()
                .items_center()
                .justify_center()
                .pt_3()
                .pb_5()
                .gap_3()
                .child(illustration)
                .child(
                    view()
                        .items_center()
                        .gap(px(6.))
                        .mt_1()
                        .bind_motion(&copy_motion)
                        .child(
                            text(ct.group_empty_title)
                                .text_size(px(17.))
                                .font_weight(weight_semibold())
                                .text_color(ink())
                                .text_center(),
                        )
                        .child(
                            text(ct.group_empty_desc)
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted())
                                .text_center()
                                .max_w(px(360.)),
                        )
                        .child(
                            button()
                                .test_id("groups-empty-new")
                                .accessibility_label(ct.new_group)
                                .disabled(!ready)
                                .on_press(move || state.open_new(None, false))
                                .mt_3()
                                .h(px(34.))
                                .px_4()
                                .rounded(px(CONTROL_RADIUS))
                                .bg(primary_fill())
                                .text_color(on_primary())
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                                .when(ready, |b| {
                                    b.cursor_pointer()
                                        .transition()
                                        .duration(MOTION_FAST)
                                        .hover(|s| s.opacity(0.92))
                                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                })
                                .child(symbol(PLUS, 14., on_primary()))
                                .child(
                                    text(ct.new_group)
                                        .text_size(px(13.))
                                        .font_weight(weight_semibold())
                                        .number_of_lines(1),
                                ),
                        ),
                ),
        )
}

// ---------------------------------------------------------------------------
// State 2: Management list
// ---------------------------------------------------------------------------

fn list_view(
    i: Inputs,
    state: GroupModalState,
    lists: Lists,
    snapshot: &clashlite::proxy::Snapshot,
    ready: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let total = lists.groups.len();
    let confirm_del = state.confirm_delete.get();
    let highlight = state.highlight_name.get();
    let chain_set: HashSet<&str> = lists.chains.iter().map(|ch| ch.name.as_str()).collect();
    let group_set: HashSet<&str> = snapshot
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
        .collect();

    let mut rows = view().w_full();
    for (k, g) in lists.groups.iter().enumerate() {
        if k > 0 {
            rows = rows.child(view().h(px(1.)).bg(group_rule()));
        }
        let is_highlighted = highlight.as_deref() == Some(g.name.as_str());
        if confirm_del == Some(k) {
            let refs = group_references(&g.name, &lists, Some(k));
            let del_name = g.name.clone();
            let confirm_msg = ct.group_delete_confirm(&g.name);
            let refs_msg = refs
                .any()
                .then(|| ct.group_delete_refs(refs.rules, refs.groups, refs.chains));
            rows = rows.child(
                view()
                    .test_id(&format!("group-delete-confirm-{k}"))
                    .py_3()
                    .px_3()
                    .my_1()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(danger_soft())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                text(confirm_msg)
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(weight_medium())
                                    .text_color(ink())
                                    .number_of_lines(1),
                            )
                            .when_some(refs_msg, |v, m| {
                                v.child(
                                    text(m)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(danger_color())
                                        .number_of_lines(2),
                                )
                            }),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_shrink(0.)
                            .child(action(t().common.cancel, true, move || {
                                state.confirm_delete.set(None);
                            }))
                            .child(
                                button()
                                    .test_id(&format!("group-delete-yes-{k}"))
                                    .disabled(!ready)
                                    .on_press(move || {
                                        if let Some(mut l) = Lists::active()
                                            && let Some(pos) =
                                                l.groups.iter().position(|gr| gr.name == del_name)
                                        {
                                            let removed = l.groups.remove(pos);
                                            l.rules.retain(|r| r.target != removed.name);
                                            for other in &mut l.groups {
                                                other.members.retain(|m| *m != removed.name);
                                            }
                                            l.groups.retain(|gr| !gr.members.is_empty());
                                            l.chains.retain(|ch| !ch.hops.contains(&removed.name));
                                            l.save();
                                            i.notify_success(t().common.remove);
                                        }
                                        state.confirm_delete.set(None);
                                    })
                                    .h(px(BTN_H))
                                    .px_3()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(CONTROL_RADIUS))
                                    .bg(danger_color())
                                    .text_color(fixed(0xffffff))
                                    .cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.opacity(0.9))
                                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                    .child(
                                        text(t().common.remove)
                                            .text_size(px(TEXT_SMALL))
                                            .font_weight(weight_medium()),
                                    ),
                            ),
                    ),
            );
            continue;
        }

        // Up to 3 compact member preview icons + optional "+N" indicator.
        let mut preview = view()
            .flex_row()
            .items_center()
            .gap(px(5.))
            .tooltip(icon_tooltip(g.members.join(" · ")));
        for m in g.members.iter().take(3) {
            let (kind, code) = classify_member(m, snapshot, &group_set, &chain_set);
            preview = preview.child(member_icon(m, kind, &code, 17., 12.));
        }
        if g.members.len() > 3 {
            preview = preview.child(
                text(ct.group_more_members(g.members.len() - 3))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }

        let edit_clone = g.clone();
        let edit_clone_btn = g.clone();
        let hover = hover_fill();
        let hl_bg = selected_fill();
        let summary = format!(
            "{} · {}",
            strategy_label(&g.kind),
            ct.group_members_count(g.members.len())
        );

        rows = rows.child(
            view()
                .test_id(&format!("group-row-{k}"))
                .w_full()
                .min_h(px(68.))
                .px_2()
                .py_3()
                .rounded(px(CONTROL_RADIUS))
                .flex_row()
                .items_center()
                .gap_3()
                .bg(if is_highlighted {
                    hl_bg
                } else {
                    rgba(0).into()
                })
                .transition_colors()
                .duration(260.)
                .hover(move |s| s.bg(if is_highlighted { hl_bg } else { hover }))
                .child(symbol(LAYERS, 18., muted()))
                .child(
                    button()
                        .flex_1()
                        .min_w(px(0.))
                        .flex_col()
                        .items_start()
                        .gap(px(5.))
                        .disabled(!ready)
                        .cursor_pointer()
                        .on_press(move || state.open_edit(k, &edit_clone, false))
                        .child(
                            text(g.name.clone())
                                .text_size(px(14.))
                                .font_weight(weight_semibold())
                                .text_color(ink())
                                .number_of_lines(1),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .flex_wrap()
                                .child(
                                    text(summary)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(muted())
                                        .number_of_lines(1),
                                )
                                .child(preview),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .flex_shrink(0.)
                        .child(
                            button()
                                .test_id(&format!("group-edit-{k}"))
                                .disabled(!ready)
                                .on_press(move || state.open_edit(k, &edit_clone_btn, false))
                                .h(px(28.))
                                .px_2()
                                .rounded(px(CHIP_RADIUS))
                                .items_center()
                                .justify_center()
                                .text_color(accent())
                                .cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(hover_fill()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                .child(
                                    text(t().common.edit)
                                        .text_size(px(TEXT_SMALL))
                                        .font_weight(weight_medium()),
                                ),
                        )
                        .child(
                            button()
                                .test_id(&format!("group-delete-{k}"))
                                .disabled(!ready)
                                .on_press(move || state.confirm_delete.set(Some(k)))
                                .h(px(28.))
                                .px_2()
                                .rounded(px(CHIP_RADIUS))
                                .items_center()
                                .justify_center()
                                .text_color(muted())
                                .cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(danger_soft()).text_color(danger_color()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                .child(
                                    text(t().common.remove)
                                        .text_size(px(TEXT_SMALL))
                                        .font_weight(weight_medium()),
                                ),
                        ),
                ),
        );
    }

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(200.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [-6., 0.])
        });
    }

    view()
        .test_id("groups-list-view")
        .key("groups-list")
        .p_6()
        .gap_3()
        .bind_motion(&enter)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(ct.groups_title)
                        .font_weight(weight_semibold())
                        .text_size(px(17.))
                        .text_color(ink()),
                )
                .child(close_btn(on_close)),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .pt_1()
                .child(
                    text(ct.group_count(total))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .child(
                    button()
                        .test_id("groups-list-new")
                        .disabled(!ready)
                        .on_press(move || state.open_new(None, false))
                        .h(px(28.))
                        .px_2()
                        .rounded(px(CHIP_RADIUS))
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .text_color(accent())
                        .cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(hover_fill()))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        .child(symbol(PLUS, 13., accent()))
                        .child(
                            text(ct.new_group)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .number_of_lines(1),
                        ),
                ),
        )
        .child(
            scroll()
                .w_full()
                .max_h(px(380.))
                .scrollbar(true)
                .child(rows),
        )
        .child(view().h(px(1.)).bg(group_rule()))
        .child(
            text(ct.group_list_note)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted())
                .pt(px(2.)),
        )
}

fn classify_member(
    name: &str,
    snapshot: &clashlite::proxy::Snapshot,
    group_set: &HashSet<&str>,
    chain_set: &HashSet<&str>,
) -> (MemberKind, String) {
    if name == "DIRECT" || name == "REJECT" {
        (MemberKind::Builtin, String::new())
    } else if chain_set.contains(name) {
        (MemberKind::Chain, String::new())
    } else if group_set.contains(name) {
        (MemberKind::Group, String::new())
    } else {
        let proto = snapshot.nodes.get(name).map(|n| n.kind.as_str());
        let code = node_region(name, proto).unwrap_or_default();
        (MemberKind::Node, code)
    }
}

// ---------------------------------------------------------------------------
// State 3: Dual-pane Editor
// ---------------------------------------------------------------------------

fn editor_view(
    i: Inputs,
    state: GroupModalState,
    lists: Lists,
    snapshot: Arc<clashlite::proxy::Snapshot>,
    editing: Option<usize>,
    ready: bool,
    close_outer: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let original_name = editing
        .and_then(|k| lists.groups.get(k))
        .map(|g| g.name.clone());
    let editing_name_cur = state.name.get_untracked();
    let candidates = Arc::new(build_candidates(
        &snapshot,
        &lists,
        &editing_name_cur,
        original_name.as_deref(),
    ));
    let candidate_map: Arc<HashMap<String, usize>> = Arc::new(
        candidates
            .iter()
            .enumerate()
            .map(|(idx, c)| (c.name.clone(), idx))
            .collect(),
    );
    let name_ref = element_ref();
    let name_shake = feedback::field_shake_motion(i.feedback, "group-name-field");

    let on_cancel = move || leave_editor(state, close_outer);

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [8., 0.])
        });
    }

    // Strategy dropdown (controlled `nsh_base::menu` with icons + descriptions + checkmark).
    let strategy_picker = strategy_dropdown(state, ready);

    let name_field_box = view()
        .flex_1()
        .min_w(px(0.))
        .gap(px(6.))
        .child(
            text(ct.group_name)
                .text_size(px(TEXT_SMALL))
                .font_weight(weight_medium())
                .text_color(ink()),
        )
        .child(
            view().w_full().bind_motion(&name_shake).child(
                nsh_base::input()
                    .test_id("group-name-input")
                    .element_ref(&name_ref)
                    .value(move || state.name.get())
                    .placeholder(ct.group_name_placeholder)
                    .disabled(!ready)
                    .on_change(move |v: &str| {
                        state.name.set(v.to_owned());
                        state.confirm_discard.set(false);
                        if state.error_field.get_untracked() == Some(ErrorField::Name) {
                            state.error.set(String::new());
                            state.error_field.set(None);
                            i.clear_field_warn("group-name-field");
                        }
                    })
                    .w_full()
                    .h(px(37.))
                    .px_3()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(move || {
                        if state.error_field.get() == Some(ErrorField::Name) {
                            warn_color()
                        } else {
                            edge()
                        }
                    })
                    .bg(control())
                    .text_color(ink())
                    .text_size(px(14.))
                    .focus(move |s| s.border_color(accent())),
            ),
        )
        .when_some(
            (state.error_field.get() == Some(ErrorField::Name) && !state.error.get().is_empty())
                .then(|| state.error.get()),
            |v, msg| {
                v.child(
                    text(msg)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
            },
        );

    let strategy_field_box = view()
        .w(move || -> nsh_core::element::Length {
            if state.panel_width.get() < 580. {
                relative(1.).into()
            } else {
                px(208.).into()
            }
        })
        .flex_shrink(0.)
        .gap(px(6.))
        .child(
            text(ct.group_strategy_label)
                .text_size(px(TEXT_SMALL))
                .font_weight(weight_medium())
                .text_color(ink()),
        )
        .child(strategy_picker);

    let top_fields = view()
        .w_full()
        .px(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(24.)
            }
        })
        .flex_wrap()
        .flex_row()
        .items_start()
        .gap(move || {
            if state.panel_width.get() < 580. {
                px(12.)
            } else {
                px(16.)
            }
        })
        .child(name_field_box)
        .child(strategy_field_box);

    // Dynamic strategy hint + collapsible "测速设置" toggle.
    let make_probe_toggle = move || {
        button()
            .test_id("group-probe-toggle")
            .on_press(move || state.probe_open.set(!state.probe_open.get_untracked()))
            .flex_row()
            .items_center()
            .gap(px(4.))
            .px_1()
            .py(px(2.))
            .rounded(px(CHIP_RADIUS))
            .text_color(accent())
            .cursor_pointer()
            .transition()
            .duration(MOTION_FAST)
            .hover(|s| s.bg(hover_fill()))
            .child(
                text(move || {
                    if state.probe_open.get() {
                        t().custom.group_probe_collapse
                    } else {
                        t().custom.group_probe_settings
                    }
                })
                .text_size(px(TEXT_CAPTION))
                .font_weight(weight_medium()),
            )
            .child(
                view()
                    .rotate(move || deg(if state.probe_open.get() { 180. } else { 0. }))
                    .transition()
                    .duration(180.)
                    .ease_out()
                    .child(chevron(true)),
            )
    };

    let hint_bar = view()
        .w_full()
        .px(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(24.)
            }
        })
        .pt_3()
        .pb_3()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .flex_1()
                .min_w(px(0.))
                .child(symbol(TOAST_INFO, 14., accent()))
                .child(
                    text(move || strategy_hint(&state.kind.get()))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .number_of_lines(2),
                ),
        )
        .child(when(
            move || state.kind.get() != "select",
            make_probe_toggle,
        ));

    let probe_drawer = when(
        move || state.kind.get() != "select" && state.probe_open.get(),
        move || {
            let enter = motion();
            if !reduce_motion() {
                enter.entering(
                    MotionSpec::new(KeyframeTiming::new(MOTION_EXPAND).easing(EASE_OUT_EXPO))
                        .values(MotionChannel::Opacity, [0., 1.])
                        .values(MotionChannel::TranslateY, [-4., 0.]),
                );
            }
            view()
                .test_id("group-probe-drawer")
                .w_full()
                .px(move || {
                    if state.panel_width.get() < 580. {
                        px(16.)
                    } else {
                        px(24.)
                    }
                })
                .pb_3()
                .flex_row()
                .items_start()
                .gap_4()
                .bind_motion(&enter)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(6.))
                        .child(
                            text(ct.group_test_url_label)
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(weight_medium())
                                .text_color(muted()),
                        )
                        .child(
                            nsh_base::input()
                                .test_id("group-test-url-input")
                                .value(move || state.test_url.get())
                                .placeholder(TEST_URL)
                                .disabled(!ready)
                                .on_change(move |v: &str| {
                                    state.test_url.set(v.to_owned());
                                    if state.error_field.get_untracked() == Some(ErrorField::Url) {
                                        state.error.set(String::new());
                                        state.error_field.set(None);
                                    }
                                })
                                .w_full()
                                .h(px(34.))
                                .px_3()
                                .rounded(px(CONTROL_RADIUS))
                                .border_1()
                                .border_color(move || {
                                    if state.error_field.get() == Some(ErrorField::Url) {
                                        warn_color()
                                    } else {
                                        edge()
                                    }
                                })
                                .bg(control())
                                .text_color(ink())
                                .text_size(px(TEXT_SMALL))
                                .focus(|s| s.border_color(accent())),
                        ),
                )
                .child(
                    view()
                        .w(px(140.))
                        .flex_shrink(0.)
                        .gap(px(6.))
                        .child(
                            text(ct.group_interval_label)
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(weight_medium())
                                .text_color(muted()),
                        )
                        .child(
                            nsh_base::input()
                                .test_id("group-interval-input")
                                .value(move || state.interval.get())
                                .placeholder("300")
                                .disabled(!ready)
                                .on_change(move |v: &str| {
                                    state.interval.set(v.to_owned());
                                    if state.error_field.get_untracked()
                                        == Some(ErrorField::Interval)
                                    {
                                        state.error.set(String::new());
                                        state.error_field.set(None);
                                    }
                                })
                                .w_full()
                                .h(px(34.))
                                .px_3()
                                .rounded(px(CONTROL_RADIUS))
                                .border_1()
                                .border_color(move || {
                                    if state.error_field.get() == Some(ErrorField::Interval) {
                                        warn_color()
                                    } else {
                                        edge()
                                    }
                                })
                                .bg(control())
                                .text_color(ink())
                                .text_size(px(TEXT_SMALL))
                                .focus(|s| s.border_color(accent())),
                        ),
                )
        },
    );

    let left_pane = available_pane(state, candidates.clone(), ready).into_element();
    let right_pane =
        selected_pane(state, candidates.clone(), candidate_map.clone(), ready).into_element();

    // Narrow single-pane switcher (`< 620px`).
    let mobile_switch = when(
        move || state.panel_width.get() < 620.,
        move || {
            view()
                .w_full()
                .px_4()
                .pb_2()
                .flex_row()
                .items_center()
                .justify_center()
                .child(
                    button()
                        .test_id("group-mobile-pane-toggle")
                        .on_press(move || {
                            state
                                .mobile_selected
                                .set(!state.mobile_selected.get_untracked())
                        })
                        .h(px(30.))
                        .px_3()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(selected_fill())
                        .text_color(accent())
                        .cursor_pointer()
                        .child(
                            text(move || {
                                if state.mobile_selected.get() {
                                    t().custom.group_mobile_available.to_owned()
                                } else {
                                    t().custom.group_mobile_selected(state.members.get().len())
                                }
                            })
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium()),
                        ),
                )
        },
    );

    let panes_area = view()
        .w_full()
        .h(move || {
            if state.kind.get() != "select" && state.probe_open.get() {
                px(300.)
            } else {
                px(384.)
            }
        })
        .min_h(px(210.))
        .flex_shrink(1.)
        .border_t_1()
        .border_b_1()
        .border_color(group_rule())
        .flex_row()
        .child(
            view()
                .flex_grow(move || {
                    if state.panel_width.get() < 620. {
                        if state.mobile_selected.get() {
                            0_f32
                        } else {
                            1_f32
                        }
                    } else {
                        56_f32
                    }
                })
                .basis(px(0.))
                .min_w(px(0.))
                .min_h(px(0.))
                .overflow_hidden()
                .opacity(move || {
                    if state.panel_width.get() < 620. && state.mobile_selected.get() {
                        0_f32
                    } else {
                        1_f32
                    }
                })
                .child(left_pane),
        )
        .child(
            view()
                .w(move || {
                    if state.panel_width.get() < 620. {
                        px(0.)
                    } else {
                        px(1.)
                    }
                })
                .h_full()
                .bg(group_rule()),
        )
        .child(
            view()
                .flex_grow(move || {
                    if state.panel_width.get() < 620. {
                        if state.mobile_selected.get() {
                            1_f32
                        } else {
                            0_f32
                        }
                    } else {
                        44_f32
                    }
                })
                .basis(px(0.))
                .min_w(px(0.))
                .min_h(px(0.))
                .overflow_hidden()
                .bg(surface_alt())
                .opacity(move || {
                    if state.panel_width.get() < 620. && !state.mobile_selected.get() {
                        0_f32
                    } else {
                        1_f32
                    }
                })
                .child(right_pane),
        );

    // Inline error for non-name fields (members/url/interval) shown gently above footer.
    let inline_error = when(
        move || !state.error.get().is_empty() && state.error_field.get() != Some(ErrorField::Name),
        move || {
            view()
                .px_6()
                .pt_2()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(symbol(TOAST_INFO, 13., warn_color()))
                .child(
                    text(move || state.error.get())
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
        },
    );

    let snapshot_save = snapshot.clone();
    let on_save = std::rc::Rc::new(move || {
        if !ready || state.pending_save.get_untracked().is_some() {
            return;
        }
        let Some(mut l) = Lists::active() else {
            return;
        };
        let raw_name = state.name.get_untracked();
        let kind = state.kind.get_untracked();
        let raw_members = state.members.get_untracked();
        let raw_url = state.test_url.get_untracked();
        let raw_interval = state.interval.get_untracked();
        match validate_group_draft(
            &raw_name,
            &kind,
            &raw_members,
            &raw_url,
            &raw_interval,
            &l,
            editing,
            &snapshot_save,
        ) {
            Ok(group) => {
                state.error.set(String::new());
                state.error_field.set(None);
                state.confirm_discard.set(false);
                i.clear_field_warn("group-name-field");
                match editing.filter(|k| *k < l.groups.len()) {
                    Some(k) => {
                        let old = std::mem::replace(&mut l.groups[k], group.clone());
                        if old.name != group.name {
                            for r in &mut l.rules {
                                if r.target == old.name {
                                    r.target.clone_from(&group.name);
                                }
                            }
                            for g in &mut l.groups {
                                for m in &mut g.members {
                                    if *m == old.name {
                                        m.clone_from(&group.name);
                                    }
                                }
                            }
                            for ch in &mut l.chains {
                                for hop in &mut ch.hops {
                                    if *hop == old.name {
                                        hop.clone_from(&group.name);
                                    }
                                }
                            }
                        }
                    }
                    None => l.groups.push(group.clone()),
                }
                let status = session::status();
                state.pending_save.set(Some(PendingSave {
                    name: group.name,
                    prev_result: status.library.result.clone(),
                    saw_busy: false,
                }));
                l.save();
            }
            Err(err) => {
                let msg = err.message();
                state.error.set(msg.into());
                state.error_field.set(Some(err.field()));
                if err.field() == ErrorField::Name {
                    name_ref.focus();
                    i.notify_field_warn("group-name-field", msg, true);
                } else {
                    if matches!(err.field(), ErrorField::Url | ErrorField::Interval) {
                        state.probe_open.set(true);
                    }
                    i.notify_warn(msg);
                }
            }
        }
    });

    let footer = dynamic(move || {
        let confirm_discard = state.confirm_discard.get();
        let can_save = ready
            && state.pending_save.get().is_none()
            && !state.name.get().trim().is_empty()
            && !state.members.get().is_empty();
        let narrow = state.panel_width.get() < 540.;

        let on_save = on_save.clone();
        view()
            .w_full()
            .px(if narrow { px(16.) } else { px(24.) })
            .py_3()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(if confirm_discard {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        text(ct.group_unsaved_title)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium())
                            .text_color(warn_color()),
                    )
                    .into_element()
            } else if narrow {
                view().into_element()
            } else {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(symbol(LOCK, 13., muted()))
                    .child(
                        text(ct.group_local_only)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .into_element()
            })
            .child(if confirm_discard {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink(0.)
                    .child(action(ct.group_keep_editing, true, move || {
                        state.confirm_discard.set(false);
                    }))
                    .child(
                        button()
                            .test_id("group-discard-yes")
                            .on_press(move || {
                                state.confirm_discard.set(false);
                                if state.opened_to_editor.get_untracked() {
                                    request_close_modal(state, close_outer);
                                } else {
                                    state.return_to_list();
                                }
                            })
                            .h(px(34.))
                            .px_4()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(danger_color())
                            .text_color(fixed(0xffffff))
                            .cursor_pointer()
                            .transition()
                            .duration(MOTION_FAST)
                            .hover(|s| s.opacity(0.92))
                            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            .child(
                                text(ct.group_discard)
                                    .text_size(px(13.))
                                    .font_weight(weight_semibold()),
                            ),
                    )
                    .into_element()
            } else {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink(0.)
                    .child(
                        button()
                            .test_id("group-editor-cancel")
                            .on_press(on_cancel)
                            .h(px(34.))
                            .px_3()
                            .rounded(px(CONTROL_RADIUS))
                            .items_center()
                            .justify_center()
                            .text_color(ink())
                            .cursor_pointer()
                            .transition()
                            .duration(MOTION_FAST)
                            .hover(|s| s.bg(hover_fill()))
                            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            .child(
                                text(t().common.cancel)
                                    .text_size(px(13.))
                                    .font_weight(weight_medium()),
                            ),
                    )
                    .child(
                        button()
                            .test_id("group-editor-save")
                            .disabled(!can_save)
                            .on_press(move || on_save())
                            .h(px(34.))
                            .px_4()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(primary_fill())
                            .text_color(on_primary())
                            .items_center()
                            .justify_center()
                            .when(!can_save, |b| b.opacity(0.45))
                            .when(can_save, |b| {
                                b.cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.opacity(0.92))
                                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            })
                            .child(
                                text(ct.group_save)
                                    .text_size(px(13.))
                                    .font_weight(weight_semibold()),
                            ),
                    )
                    .into_element()
            })
    });

    view()
        .test_id("groups-editor-view")
        .key("groups-editor")
        .w_full()
        .max_h(relative(1.))
        .flex_col()
        .bind_motion(&enter)
        .child(
            view()
                .w_full()
                .px(move || {
                    if state.panel_width.get() < 580. {
                        px(16.)
                    } else {
                        px(24.)
                    }
                })
                .pt_5()
                .pb_4()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(if editing.is_some() {
                        ct.edit_group
                    } else {
                        ct.new_group
                    })
                    .font_weight(weight_semibold())
                    .text_size(px(18.))
                    .text_color(ink()),
                )
                .child(close_btn(on_cancel)),
        )
        .child(top_fields)
        .child(hint_bar)
        .child(probe_drawer)
        .child(mobile_switch)
        .child(panes_area)
        .child(inline_error)
        .child(footer)
}

fn strategy_dropdown(state: GroupModalState, ready: bool) -> impl IntoElement {
    let open = state.strategy_open;
    let items = GROUP_KINDS
        .into_iter()
        .map(|k| {
            let icon = strategy_icon(k);
            let title = strategy_label(k);
            let desc = strategy_hint(k);
            let active = move || state.kind.get() == k;
            let hover = hover_fill();
            let sel_bg = selected_fill();
            button()
                .test_id(&format!("group-strategy-option-{k}"))
                .on_press(move || {
                    state.kind.set(k.into());
                    if k == "select" {
                        state.probe_open.set(false);
                    }
                    state.strategy_open.set(false);
                })
                .w_full()
                .px_2()
                .py_2()
                .rounded(px(CHIP_RADIUS))
                .flex_row()
                .items_center()
                .gap(px(9.))
                .bg(move || if active() { sel_bg } else { rgba(0).into() })
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(if active() { sel_bg } else { hover }))
                .child(
                    view()
                        .w(px(18.))
                        .items_center()
                        .justify_center()
                        .child(symbol(icon, 15., accent())),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(1.))
                        .child(
                            text(title)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .text_color(move || if active() { accent() } else { ink() })
                                .number_of_lines(1),
                        )
                        .child(
                            text(desc)
                                .text_size(px(11.))
                                .text_color(muted())
                                .number_of_lines(1),
                        ),
                )
                .child(when(active, || symbol(CHECK, 13., accent())))
                .into_element()
        })
        .collect::<Vec<_>>();

    let trigger = view()
        .test_id("group-strategy-trigger")
        .w_full()
        .h(px(37.))
        .px_3()
        .rounded(px(9.))
        .border_1()
        .border_color(move || if open.get() { accent() } else { edge() })
        .bg(control())
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .when(ready, |v| {
            v.cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(|s| s.bg(hover_fill()))
        })
        .when(!ready, |v| v.opacity(DISABLED_OPACITY))
        .child(
            text(move || strategy_label(&state.kind.get()))
                .text_size(px(14.))
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(
            view()
                .rotate(move || deg(if open.get() { 180. } else { 0. }))
                .transition()
                .duration(160.)
                .ease_out()
                .child(chevron(true)),
        );

    nsh_base::menu()
        .open(move || Some(open.get()))
        .on_open_change(move |ev: &nsh_base::MenuEvent| {
            if let nsh_base::MenuEvent::OpenChange(is_open, _) = ev {
                open.set(*is_open);
            }
        })
        .align(nsh_core::overlay::Align::End)
        .offset(px(4.))
        .margin(px(8.))
        .trigger(trigger)
        .popup_style(|s| menu_popup_style(s, 248., CONTROL_RADIUS + 2., 5., true))
        .popup_starting_style(|s| menu_starting_style(s, true))
        .popup_ending_style(|s| menu_ending_style(s, true))
        .children(items)
}

fn available_pane(
    state: GroupModalState,
    candidates: Arc<Vec<CandidateMember>>,
    ready: bool,
) -> impl IntoElement {
    let ct = &t().custom;
    let pool_ref = element_ref();
    let cand_for_filter = candidates.clone();
    let filtered = computed(move || {
        let tab = state.tab.get();
        let q = state.search.get();
        Arc::new(filter_candidates(&cand_for_filter, tab, &q))
    });
    let cand_for_all = candidates.clone();
    let all_label_and_enabled = computed(move || {
        let ids = filtered.get();
        let selected = state.members.get();
        let set: HashSet<&str> = selected.iter().map(String::as_str).collect();
        let all_on = !ids.is_empty()
            && ids
                .iter()
                .all(|&idx| set.contains(cand_for_all[idx].name.as_str()));
        (ids.len(), all_on)
    });

    let cand_toggle_all = candidates.clone();
    let select_all_btn = button()
        .test_id("group-select-all-btn")
        .disabled(move || !ready || all_label_and_enabled.get().0 == 0)
        .on_press(move || {
            let ids = filtered.get_untracked();
            let names: Vec<&str> = ids
                .iter()
                .map(|&idx| cand_toggle_all[idx].name.as_str())
                .collect();
            let next = toggle_all_filtered(&state.members.get_untracked(), &names);
            state.members.set(next);
            state.bump_count();
            if state.error_field.get_untracked() == Some(ErrorField::Members) {
                state.error.set(String::new());
                state.error_field.set(None);
            }
        })
        .px_1()
        .py(px(2.))
        .rounded(px(CHIP_RADIUS))
        .text_color(accent())
        .opacity(move || {
            if all_label_and_enabled.get().0 == 0 {
                0.42_f32
            } else {
                1_f32
            }
        })
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(|s| s.bg(hover_fill()))
        .child(
            text(move || {
                let (count, all_on) = all_label_and_enabled.get();
                if all_on {
                    t().custom.group_deselect_all.to_owned()
                } else {
                    t().custom.group_select_all(count)
                }
            })
            .text_size(px(TEXT_CAPTION))
            .font_weight(weight_medium()),
        );

    let search_box = view()
        .w_full()
        .h(px(34.))
        .px_3()
        .rounded(px(9.))
        .border_1()
        .border_color(edge())
        .bg(control())
        .flex_row()
        .items_center()
        .gap(px(7.))
        .child(symbol(SEARCH, 14., muted()))
        .child(
            nsh_base::input()
                .test_id("group-member-search")
                .value(move || state.search.get())
                .placeholder(ct.group_search_placeholder)
                .on_change(move |v: &str| {
                    state.search.set(v.to_owned());
                    pool_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                })
                .flex_1()
                .min_w(px(0.))
                .h(px(30.))
                .text_size(px(TEXT_SMALL))
                .text_color(ink()),
        )
        .child(when(
            move || !state.search.get().is_empty(),
            move || {
                button()
                    .test_id("group-member-search-clear")
                    .on_press(move || state.search.set(String::new()))
                    .w(px(20.))
                    .h(px(20.))
                    .rounded(px(CHIP_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(WIN_CLOSE, 12., muted()))
            },
        ));

    // Underline category tabs with smooth sliding indicator.
    let tab_labels = [
        ct.group_tab_all,
        ct.group_tab_node,
        ct.group_tab_group,
        ct.group_tab_chain,
        ct.group_tab_builtin,
    ];
    let mut tab_buttons = view().flex_row().items_center().gap(px(16.));
    for (idx, label) in tab_labels.into_iter().enumerate() {
        let active = move || state.tab.get() == idx;
        tab_buttons = tab_buttons.child(
            button()
                .test_id(&format!("group-tab-{idx}"))
                .on_press(move || {
                    state.tab.set(idx);
                    let rects = state.tab_rects.get_untracked();
                    let (x, w) = rects[idx];
                    if w > 0. {
                        state.tab_x.set(x);
                        state.tab_w.set(w);
                    }
                    pool_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                })
                .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
                    let mut rects = state.tab_rects.get_untracked();
                    let entry = (bounds.origin.x.0, bounds.size.width.0);
                    if (rects[idx].0 - entry.0).abs() > 0.5 || (rects[idx].1 - entry.1).abs() > 0.5
                    {
                        rects[idx] = entry;
                        state.tab_rects.set(rects);
                        if state.tab.get_untracked() == idx {
                            state.tab_x.set(entry.0);
                            state.tab_w.set(entry.1);
                        }
                    }
                })
                .pt_2()
                .pb(px(9.))
                .cursor_pointer()
                .text_color(move || if active() { accent() } else { muted() })
                .transition_colors()
                .duration(140.)
                .hover(move |s| s.text_color(if active() { accent() } else { ink() }))
                .child(
                    text(label)
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(weight_medium())
                        .number_of_lines(1),
                ),
        );
    }

    let tabs_bar = view()
        .w_full()
        .relative()
        .border_b_1()
        .border_color(group_rule())
        .child(tab_buttons)
        .child(
            view()
                .absolute()
                .bottom_0()
                .left_0()
                .h(px(2.))
                .w(move || px(state.tab_w.get().max(18.)))
                .translate_x(move || px(state.tab_x.get()))
                .rounded(px(1.))
                .bg(accent())
                .transition()
                .duration(190.)
                .ease_out(),
        );

    let selected_set =
        computed(move || Arc::new(state.members.get().into_iter().collect::<HashSet<String>>()));
    let count_fn = move || filtered.get().len();
    let cand_row = candidates.clone();
    let cand_key = candidates.clone();
    let pool_list = nsh_core::element::list(count_fn, move |at| {
        let cand_row = cand_row.clone();
        dynamic(move || {
            let ids = filtered.get();
            let Some(&cand_idx) = ids.get(at.index()) else {
                return view().into_element();
            };
            let item = &cand_row[cand_idx];
            let name = item.name.clone();
            let name_toggle = name.clone();
            let on = selected_set.with(|s| s.contains(&name));
            let show_region = state.panel_width.get() >= 680. && !item.region_label.is_empty();
            let sel_bg = selected_fill();
            let hover = hover_fill();

            button()
                .test_id(&format!("group-pool-row-{cand_idx}"))
                .disabled(!ready)
                .tooltip(icon_tooltip(item.name.clone()))
                .on_press(move || {
                    let mut m = state.members.get_untracked();
                    if let Some(pos) = m.iter().position(|v| v == &name_toggle) {
                        m.remove(pos);
                    } else {
                        m.push(name_toggle.clone());
                        state.flash_added(name_toggle.clone());
                    }
                    state.members.set(m);
                    state.bump_count();
                    if state.error_field.get_untracked() == Some(ErrorField::Members) {
                        state.error.set(String::new());
                        state.error_field.set(None);
                    }
                })
                .w_full()
                .h(px(POOL_ROW_H))
                .px(px(9.))
                .my(px(1.))
                .rounded(px(7.))
                .flex_row()
                .items_center()
                .gap(px(9.))
                .bg(if on { sel_bg } else { rgba(0).into() })
                .cursor_pointer()
                .transition_colors()
                .duration(130.)
                .hover(move |s| s.bg(if on { sel_bg } else { hover }))
                .child(
                    view()
                        .w(px(16.))
                        .h(px(16.))
                        .flex_shrink(0.)
                        .rounded(px(5.))
                        .border_1()
                        .border_color(if on { primary_fill() } else { edge() })
                        .bg(if on { primary_fill() } else { rgba(0).into() })
                        .items_center()
                        .justify_center()
                        .transition_colors()
                        .duration(140.)
                        .child(
                            view()
                                .opacity(if on { 1_f32 } else { 0_f32 })
                                .scale(if on { 1_f32 } else { 0.72_f32 })
                                .transition()
                                .duration(150.)
                                .ease_out()
                                .child(symbol(CHECK, 11., fixed(0xffffff))),
                        ),
                )
                .child(member_icon(
                    &item.name,
                    item.kind,
                    &item.region_code,
                    FLAG_W,
                    FLAG_H,
                ))
                .child(
                    text(item.display_name.clone())
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(13.))
                        .font_weight(weight_medium())
                        .text_color(if on { accent() } else { ink() })
                        .number_of_lines(1),
                )
                .when(show_region, |b| {
                    b.child(
                        text(item.region_label.clone())
                            .flex_shrink(0.)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .number_of_lines(1),
                    )
                })
                .into_element()
        })
    })
    .element_ref(&pool_ref)
    .key_at(move |idx| {
        filtered
            .get_untracked()
            .get(idx)
            .map(|&ci| cand_key[ci].name.clone())
            .unwrap_or_default()
    })
    .estimated_item_size(px(POOL_ROW_H))
    .empty(
        view()
            .py_10()
            .items_center()
            .justify_center()
            .gap_2()
            .child(symbol(SEARCH, 24., muted()))
            .child(
                text(ct.group_no_match)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .when_some(
                (!state.search.get_untracked().is_empty()).then_some(()),
                |v, _| {
                    v.child(
                        button()
                            .on_press(move || state.search.set(String::new()))
                            .px_2()
                            .py_1()
                            .rounded(px(CHIP_RADIUS))
                            .text_color(accent())
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(text(ct.group_clear_search).text_size(px(TEXT_CAPTION))),
                    )
                },
            ),
    )
    .flex_1()
    .min_h(px(0.))
    .w_full();

    view()
        .w_full()
        .h_full()
        .min_h(px(0.))
        .pt_4()
        .pb_2()
        .pl(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(24.)
            }
        })
        .pr(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(18.)
            }
        })
        .gap(px(10.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    text(ct.group_available)
                        .text_size(px(14.))
                        .font_weight(weight_bold())
                        .text_color(ink()),
                )
                .child(select_all_btn),
        )
        .child(search_box)
        .child(tabs_bar)
        .child(pool_list)
}

fn selected_pane(
    state: GroupModalState,
    candidates: Arc<Vec<CandidateMember>>,
    candidate_map: Arc<HashMap<String, usize>>,
    ready: bool,
) -> impl IntoElement {
    let ct = &t().custom;
    let right_scroll_ref = element_ref();

    let count_badge = dynamic(move || {
        let bump = state.count_bump.get();
        let count = state.members.get().len();
        let m = motion();
        if !reduce_motion() && bump > 0 {
            m.entering(
                MotionSpec::new(KeyframeTiming::new(150.).easing(EASE_OUT_EXPO))
                    .values(MotionChannel::Scale, [0.9, 1.])
                    .values(MotionChannel::Opacity, [0.65, 1.]),
            );
        }
        view()
            .key(format!("cnt-{bump}"))
            .min_w(px(22.))
            .h(px(19.))
            .px(px(6.))
            .rounded(px(999.))
            .bg(selected_fill())
            .items_center()
            .justify_center()
            .bind_motion(&m)
            .child(
                text(count.to_string())
                    .text_size(px(11.5))
                    .font_weight(weight_semibold())
                    .text_color(accent())
                    .tabular_nums(),
            )
    });

    let clear_btn = button()
        .test_id("group-clear-selected")
        .disabled(move || !ready || state.members.get().is_empty())
        .on_press(move || {
            state.members.set(Vec::new());
            state.drag.set(None);
            state.bump_count();
        })
        .px_1()
        .py(px(2.))
        .rounded(px(CHIP_RADIUS))
        .text_color(accent())
        .opacity(move || {
            if state.members.get().is_empty() {
                0_f32
            } else {
                1_f32
            }
        })
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(|s| s.bg(hover_fill()))
        .child(
            text(ct.group_clear_selected)
                .text_size(px(TEXT_CAPTION))
                .font_weight(weight_medium()),
        );

    let list_body = dynamic(move || {
        let selected = state.members.get();
        if selected.is_empty() {
            return view()
                .flex_1()
                .items_center()
                .justify_center()
                .py_10()
                .gap_2()
                .child(symbol(LAYERS, 24., muted()))
                .child(
                    text(ct.group_empty_selected)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(weight_medium())
                        .text_color(muted()),
                )
                .child(
                    text(ct.group_empty_selected_hint)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(with_alpha(muted(), 190)),
                )
                .into_element();
        }

        let drag_now = state.drag.get();
        let exiting = state.exiting_member.get();
        let recently_added = state.recently_added.get();
        let len = selected.len();

        // For large selected counts (>120), use virtualized `list` so "Select all (5000)" stays instant.
        if len > 120 {
            let cand_v = candidates.clone();
            let cmap_v = candidate_map.clone();
            return nsh_core::element::list(
                move || state.members.get().len(),
                move |at| {
                    let cand_v = cand_v.clone();
                    let cmap_v = cmap_v.clone();
                    dynamic(move || {
                        let sel = state.members.get();
                        let Some(name) = sel.get(at.index()).cloned() else {
                            return view().into_element();
                        };
                        let missing = !cmap_v.contains_key(&name);
                        let (display, kind, code) = match cmap_v.get(&name).map(|&idx| &cand_v[idx])
                        {
                            Some(c) => (c.display_name.clone(), c.kind, c.region_code.clone()),
                            None => (
                                without_flag(&name).to_owned(),
                                MemberKind::Node,
                                String::new(),
                            ),
                        };
                        let rm_name = name.clone();
                        view()
                            .w_full()
                            .h(px(SELECTED_ROW_H))
                            .border_b_1()
                            .border_color(group_rule())
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(symbol(GRIP_VERTICAL, 14., with_alpha(muted(), 140)))
                            .child(if missing {
                                symbol(TOAST_INFO, 15., warn_color()).into_element()
                            } else {
                                member_icon(&name, kind, &code, FLAG_W, FLAG_H)
                            })
                            .child(
                                text(display)
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_size(px(13.))
                                    .font_weight(weight_medium())
                                    .text_color(if missing { warn_color() } else { ink() })
                                    .number_of_lines(1),
                            )
                            .when(missing, |v| {
                                v.child(
                                    text(ct.group_member_missing)
                                        .text_size(px(11.))
                                        .text_color(warn_color()),
                                )
                            })
                            .child(
                                button()
                                    .disabled(!ready)
                                    .on_press(move || state.remove_member_animated(rm_name.clone()))
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded(px(CHIP_RADIUS))
                                    .items_center()
                                    .justify_center()
                                    .text_color(muted())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(danger_soft()).text_color(danger_color()))
                                    .child(symbol(WIN_CLOSE, 13., muted())),
                            )
                            .into_element()
                    })
                },
            )
            .estimated_item_size(px(SELECTED_ROW_H))
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .into_element();
        }

        // Standard size (<= 120): full drag-and-drop reorder with sibling displacement,
        // insertion indicator line, edge auto-scroll, and animated add/remove.
        let mut stack = view().w_full();
        for (idx, name) in selected.into_iter().enumerate() {
            let missing = !candidate_map.contains_key(&name);
            let (display, kind, code) = match candidate_map.get(&name).map(|&ci| &candidates[ci]) {
                Some(c) => (c.display_name.clone(), c.kind, c.region_code.clone()),
                None => (
                    without_flag(&name).to_owned(),
                    MemberKind::Node,
                    String::new(),
                ),
            };
            let is_dragging_this = drag_now.is_some_and(|d| d.from == idx);
            let show_drop_before = drag_now.is_some_and(|d| d.from != d.target && d.target == idx);
            let drag_offset_y = drag_now.map_or(0., |d| drag_sibling_offset(idx, d));
            let is_exiting = exiting.as_deref() == Some(name.as_str());
            let is_added = recently_added.as_deref() == Some(name.as_str());

            let rm_name = name.clone();
            let handle = {
                let mut h = view()
                    .test_id(&format!("group-selected-drag-{idx}"))
                    .w(px(20.))
                    .h(px(28.))
                    .rounded(px(CHIP_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(setting_tip(ct.group_drag_hint))
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(GRIP_VERTICAL, 14., with_alpha(muted(), 175)));
                if ready && len > 1 {
                    let scroll_ref_move = right_scroll_ref;
                    h = h
                        .claim_touches(TouchClaim::on_start())
                        .keep_touches(true)
                        .on_responder_grant(move |_: &ResponderEvent| {
                            state.drag.set(Some(DragState {
                                from: idx,
                                target: idx,
                                delta_y: 0.,
                            }));
                        })
                        .on_responder_move(move |ev: &ResponderEvent| {
                            let cur_len = state.members.get_untracked().len();
                            let dy = ev.gesture.delta.y.0;
                            let target = compute_drag_target(idx, dy, cur_len);
                            state.drag.set(Some(DragState {
                                from: idx,
                                target,
                                delta_y: dy,
                            }));
                            // Edge auto-scroll while dragging near viewport bounds.
                            let sy = state.right_scroll_y.get_untracked();
                            let vh = state.right_view_h.get_untracked();
                            let row_y = idx as f32 * SELECTED_ROW_H + dy - sy;
                            if row_y < DRAG_SCROLL_EDGE && sy > 0. {
                                let next_sy = (sy - DRAG_SCROLL_STEP).max(0.);
                                scroll_ref_move.scroll_to_offset(px(next_sy), false);
                                state.right_scroll_y.set(next_sy);
                            } else if row_y + SELECTED_ROW_H > vh - DRAG_SCROLL_EDGE {
                                let max_sy = ((cur_len as f32 * SELECTED_ROW_H) - vh).max(0.);
                                let next_sy = (sy + DRAG_SCROLL_STEP).min(max_sy);
                                if next_sy > sy {
                                    scroll_ref_move.scroll_to_offset(px(next_sy), false);
                                    state.right_scroll_y.set(next_sy);
                                }
                            }
                        })
                        .on_responder_release(move |_: &ResponderEvent| {
                            if let Some(d) = state.drag.get_untracked()
                                && let Some(next) = reorder_selected(
                                    &state.members.get_untracked(),
                                    d.from,
                                    d.target,
                                )
                            {
                                animate_next(true);
                                state.members.set(next);
                            }
                            state.drag.set(None);
                        })
                        .on_responder_terminate(move |_: &ResponderEvent| {
                            state.drag.set(None);
                        });
                }
                h
            };

            let enter = motion();
            if is_added && !reduce_motion() {
                enter.entering(
                    MotionSpec::new(KeyframeTiming::new(180.).easing(EASE_OUT_EXPO))
                        .values(MotionChannel::Opacity, [0., 1.])
                        .values(MotionChannel::TranslateX, [8., 0.])
                        .values(MotionChannel::TranslateY, [3., 0.]),
                );
            }

            let row = view()
                .test_id(&format!("group-selected-row-{idx}"))
                .w_full()
                .h(px(SELECTED_ROW_H))
                .relative()
                .border_b_1()
                .border_color(group_rule())
                .px(px(2.))
                .flex_row()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .bg(if is_dragging_this {
                    surface()
                } else if is_added {
                    selected_fill()
                } else {
                    rgba(0).into()
                })
                .translate_y(px(drag_offset_y))
                .translate_x(if is_exiting { px(8.) } else { px(0.) })
                .opacity(if is_exiting { 0_f32 } else { 1_f32 })
                .when(is_dragging_this, |v| v.scale(1.015).shadow_md())
                .when(
                    !is_dragging_this && (drag_now.is_some() || is_exiting),
                    |v| v.transition().duration(140.).ease_out(),
                )
                .when(is_added && !is_dragging_this, |v| {
                    v.transition_colors().duration(380.)
                })
                .bind_motion(&enter)
                .when(show_drop_before, |v| {
                    v.child(
                        view()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(accent()),
                    )
                })
                .child(handle)
                .child(if missing {
                    symbol(TOAST_INFO, 15., warn_color()).into_element()
                } else {
                    member_icon(&name, kind, &code, FLAG_W, FLAG_H)
                })
                .child(
                    text(display)
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(13.))
                        .font_weight(weight_medium())
                        .text_color(if missing { warn_color() } else { ink() })
                        .number_of_lines(1)
                        .tooltip(icon_tooltip(name.clone())),
                )
                .when(missing, |v| {
                    v.child(
                        text(ct.group_member_missing)
                            .text_size(px(11.))
                            .text_color(warn_color())
                            .flex_shrink(0.),
                    )
                })
                .child(
                    button()
                        .test_id(&format!("group-selected-remove-{idx}"))
                        .accessibility_label(ct.group_member_remove)
                        .disabled(!ready)
                        .on_press(move || state.remove_member_animated(rm_name.clone()))
                        .w(px(24.))
                        .h(px(24.))
                        .rounded(px(CHIP_RADIUS))
                        .items_center()
                        .justify_center()
                        .text_color(muted())
                        .cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(danger_soft()).text_color(danger_color()))
                        .active(|s| s.opacity(PRESSED_OPACITY))
                        .child(symbol(WIN_CLOSE, 13., muted())),
                );

            stack = stack.child(row);
        }

        scroll()
            .element_ref(&right_scroll_ref)
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .on_scroll(move |ev: &nsh_core::element::ScrollEvent| {
                state.right_scroll_y.set(ev.offset.y.0);
            })
            .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
                if bounds.size.height.0 > 0. {
                    state.right_view_h.set(bounds.size.height.0);
                }
            })
            .child(stack)
            .into_element()
    });

    view()
        .w_full()
        .h_full()
        .min_h(px(0.))
        .pt_4()
        .pb_3()
        .px(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(20.)
            }
        })
        .gap(px(10.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(ct.group_selected)
                                .text_size(px(14.))
                                .font_weight(weight_bold())
                                .text_color(ink()),
                        )
                        .child(count_badge),
                )
                .child(clear_btn),
        )
        .child(list_body)
        .child(
            text(move || {
                if state.kind.get() == "fallback" {
                    t().custom.group_drag_fallback_hint
                } else {
                    t().custom.group_drag_order_hint
                }
            })
            .text_size(px(TEXT_CAPTION))
            .text_color(muted())
            .flex_shrink(0.),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::proxy::{Node, Snapshot};

    fn sample_snapshot() -> Snapshot {
        let mut nodes = std::collections::BTreeMap::new();
        for (name, kind) in [
            ("HK01-Mieru", "Mieru"),
            ("🇭🇰 HK02-Mieru", "Mieru"),
            ("JP01-Mieru", "Mieru"),
            ("SG01-Mieru", "Mieru"),
            ("US01-Trojan", "Trojan"),
            ("AutoSelect", "URLTest"),
            ("DIRECT", "Direct"),
            ("REJECT", "Reject"),
        ] {
            nodes.insert(
                name.to_owned(),
                Node {
                    kind: kind.to_owned(),
                    udp: true,
                    delay: None,
                },
            );
        }
        Snapshot {
            nodes,
            groups: vec![clashlite::proxy::Group {
                name: "AutoSelect".into(),
                kind: "URLTest".into(),
                now: "HK01-Mieru".into(),
                fixed: false,
                members: vec!["HK01-Mieru".into()],
            }],
            ..Default::default()
        }
    }

    fn sample_lists() -> Lists {
        Lists {
            id: 1,
            rules: vec![clashlite::routing::Custom {
                kind: "DOMAIN-SUFFIX".into(),
                value: "example.com".into(),
                target: "AsiaBest".into(),
            }],
            rule_sets: Vec::new(),
            groups: vec![
                Group {
                    name: "AsiaBest".into(),
                    kind: "fallback".into(),
                    members: vec!["HK01-Mieru".into(), "SG01-Mieru".into()],
                    url: String::new(),
                    interval: 300,
                },
                Group {
                    name: "Parent".into(),
                    kind: "select".into(),
                    members: vec!["AsiaBest".into()],
                    url: String::new(),
                    interval: 300,
                },
            ],
            chains: vec![clashlite::routing::Chain {
                name: "SG-Relay".into(),
                hops: vec!["HK01-Mieru".into(), "SG01-Mieru".into()],
            }],
        }
    }

    #[test]
    fn candidates_classify_dedup_search_and_batch_toggle_preserve_other_members() {
        let snap = sample_snapshot();
        let lists = sample_lists();
        let cands = build_candidates(&snap, &lists, "NewGroup", None);
        assert!(
            cands
                .iter()
                .any(|c| c.name == "HK01-Mieru" && c.kind == MemberKind::Node)
        );
        assert!(
            cands
                .iter()
                .any(|c| c.name == "🇭🇰 HK02-Mieru" && c.display_name == "HK02-Mieru")
        );
        assert!(
            cands
                .iter()
                .any(|c| c.name == "AutoSelect" && c.kind == MemberKind::Group)
        );
        assert!(
            cands
                .iter()
                .any(|c| c.name == "SG-Relay" && c.kind == MemberKind::Chain)
        );
        assert!(
            cands
                .iter()
                .any(|c| c.name == "DIRECT" && c.kind == MemberKind::Builtin)
        );

        // Search by Chinese, English, and ISO code.
        let hk_zh = filter_candidates(&cands, 0, "香港");
        let hk_en = filter_candidates(&cands, 0, "hong kong");
        let hk_code = filter_candidates(&cands, 0, "hk");
        assert_eq!(hk_zh.len(), 2);
        assert_eq!(hk_en.len(), 2);
        assert_eq!(hk_code.len(), 2);

        // Batch select-all only touches filtered results and keeps existing JP01-Mieru.
        let selected = vec!["JP01-Mieru".to_owned()];
        let hk_names: Vec<&str> = hk_code.iter().map(|&i| cands[i].name.as_str()).collect();
        let added = toggle_all_filtered(&selected, &hk_names);
        assert_eq!(added.len(), 3);
        assert_eq!(added[0], "JP01-Mieru");
        let removed = toggle_all_filtered(&added, &hk_names);
        assert_eq!(removed, vec!["JP01-Mieru".to_owned()]);
    }

    #[test]
    fn validation_catches_conflicts_cycles_urls_and_intervals() {
        let snap = sample_snapshot();
        let lists = sample_lists();

        assert_eq!(
            validate_group_draft(
                "   ",
                "select",
                &["HK01-Mieru".into()],
                "",
                "300",
                &lists,
                None,
                &snap
            ),
            Err(GroupValidationError::NameEmpty)
        );
        assert_eq!(
            validate_group_draft(
                "AsiaBest",
                "select",
                &["HK01-Mieru".into()],
                "",
                "300",
                &lists,
                None,
                &snap
            ),
            Err(GroupValidationError::NameConflict)
        );
        assert_eq!(
            validate_group_draft("Ok", "select", &[], "", "300", &lists, None, &snap),
            Err(GroupValidationError::MembersEmpty)
        );
        // Editing AsiaBest and pointing it at Parent creates a cycle (Parent -> AsiaBest -> Parent).
        assert_eq!(
            validate_group_draft(
                "AsiaBest",
                "fallback",
                &["Parent".into()],
                "",
                "300",
                &lists,
                Some(0),
                &snap
            ),
            Err(GroupValidationError::Cycle)
        );
        assert_eq!(
            validate_group_draft(
                "Ok",
                "url-test",
                &["HK01-Mieru".into()],
                "ftp://bad",
                "300",
                &lists,
                None,
                &snap
            ),
            Err(GroupValidationError::UrlInvalid)
        );
        assert_eq!(
            validate_group_draft(
                "Ok",
                "url-test",
                &["HK01-Mieru".into()],
                "",
                "10",
                &lists,
                None,
                &snap
            ),
            Err(GroupValidationError::IntervalInvalid)
        );
        let ok = validate_group_draft(
            " MyGroup ",
            "fallback",
            &["HK01-Mieru".into(), "SG01-Mieru".into()],
            "",
            "300",
            &lists,
            None,
            &snap,
        )
        .expect("valid group");
        assert_eq!(ok.name, "MyGroup");
        assert_eq!(ok.kind, "fallback");
        assert_eq!(ok.members, vec!["HK01-Mieru", "SG01-Mieru"]);
    }

    #[test]
    fn reorder_and_references_work_accurately() {
        let items = vec!["A".to_owned(), "B".to_owned(), "C".to_owned()];
        assert_eq!(
            reorder_selected(&items, 0, 2),
            Some(vec!["B".to_owned(), "C".to_owned(), "A".to_owned()])
        );
        assert_eq!(compute_drag_target(0, 90., 3), 2);
        assert_eq!(
            drag_sibling_offset(
                1,
                DragState {
                    from: 0,
                    target: 2,
                    delta_y: 88.
                }
            ),
            -SELECTED_ROW_H
        );

        let lists = sample_lists();
        let refs = group_references("AsiaBest", &lists, Some(0));
        assert_eq!(
            refs,
            GroupRefs {
                rules: 1,
                groups: 1,
                chains: 0
            }
        );
    }

    #[test]
    fn empty_state_art_renders_in_light_and_dark() {
        let dark_art = layers_art_drawing(1.0, 0x2186f6, 0x38c99b, true);
        let light_art = layers_art_drawing(1.0, 0x1689fa, 0x11956c, false);
        assert!(!dark_art.ops.is_empty());
        assert!(!light_art.ops.is_empty());
    }

    #[test]
    fn candidates_scale_to_5000_nodes() {
        let mut nodes = std::collections::BTreeMap::new();
        for i in 0..5000usize {
            let prefix = match i % 5 {
                0 => "HK",
                1 => "JP",
                2 => "SG",
                3 => "US",
                _ => "DE",
            };
            nodes.insert(
                format!("{prefix}-{i:04}"),
                Node {
                    kind: "Mieru".into(),
                    udp: true,
                    delay: Some(40),
                },
            );
        }
        let snap = Snapshot {
            nodes,
            ..Default::default()
        };
        let lists = sample_lists();
        let cands = build_candidates(&snap, &lists, "Bench", None);
        assert!(cands.len() >= 5000);
        let hk = filter_candidates(&cands, 1, "香港");
        assert_eq!(hk.len(), 1000);
        let hk_names: Vec<&str> = hk.iter().map(|&idx| cands[idx].name.as_str()).collect();
        let selected = toggle_all_filtered(&["JP-0001".to_owned()], &hk_names);
        assert_eq!(selected.len(), 1001);
        let cleared = toggle_all_filtered(&selected, &hk_names);
        assert_eq!(cleared, vec!["JP-0001".to_owned()]);
    }
}
