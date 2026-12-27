//! Route-inspired proxy chain management modal (Empty, Editor, and List states).
//! All three states live inside one modal shell and transition smoothly without
//! stacking nested modals.

use super::{Lists, chain_candidates};
use crate::ui::components::{
    BTN_H, CARD_RADIUS, CHIP_RADIUS, CONTROL_RADIUS, DISABLED_OPACITY, GRIP_VERTICAL, LAYERS, LOCK,
    MAP_PIN, MINUS, MORE_HORIZONTAL, MOTION_CONTROL, MOTION_FAST, MOTION_MENU_IN, MOTION_TAP, PLUS,
    PRESSED_OPACITY, PRESSED_SCALE, SEARCH, TEXT_CAPTION, TEXT_SMALL, WIN_CLOSE, accent,
    accent_hex, action, animate_next, cached_svg, control, danger_color, danger_soft, edge, fixed,
    group_rule, hover_fill, icon_tooltip, ink, menu_ending_style, menu_item, menu_popup_style,
    menu_separator, menu_starting_style, mint, mint_hex, muted, primary_fill, selected_edge,
    selected_fill, setting_tip, surface, surface_alt, symbol, warn_color, weight_medium,
    weight_semibold, with_alpha,
};
use crate::ui::feedback;
use crate::ui::flags::flag_badge;
use crate::ui::motion::EASE_OUT_EXPO;
use crate::ui::regions::{node_region, region_matches_query};
use crate::ui::{Inputs, Phase, latency, session, t};
use clashlite::routing::{Chain, MAX_CHAIN_HOPS, valid_field};
use clashlite::service::Message;
use nsh_base::button;
use nsh_core::animation::{Easing, KeyframeTiming, MotionChannel, MotionSpec};
use nsh_core::canvas::{CanvasOp, Drawing, FillRule, LineCap, LineJoin, Num, Paint, PathOp};
use nsh_core::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MODAL_MAX_W: f32 = 576.;
const ROUTE_W: f32 = 300.;
const ROUTE_H: f32 = 76.;
const ROUTE_DURATION_MS: u64 = 800;
const HOP_ROW_H: f32 = 46.;
const ADD_ROW_H: f32 = 34.;
const TIMELINE_COL_W: f32 = 22.;
const ROLE_COL_W: f32 = 46.;
const TRAILING_COL_W: f32 = 58.;
const SELECTOR_POPOVER_MIN_W: f32 = 280.;
const SELECTOR_POPOVER_MAX_W: f32 = 380.;
const SELECTOR_LIST_MAX_H: f32 = 260.;

/// Which view inside the single chains modal is currently active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum ChainView {
    List,
    Editor { editing: Option<usize> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DragState {
    from: usize,
    target: usize,
    delta_y: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingSave {
    name: String,
    prev_result: Option<Result<String, String>>,
    saw_busy: bool,
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct ChainModalState {
    view: Signal<ChainView>,
    /// Incremented on view transitions to drive subtle directional enter motion.
    view_rev: Signal<u64>,
    /// Tracks which `view_rev` already played its enter transition so data edits never replay it.
    entered_rev: Signal<u64>,
    /// True while editing a chain (mirrored for `CustomForm::modal_open`).
    name: Signal<String>,
    /// Draft hops: always length >= 2 (`[0]` = entry, `[1..len-1]` = transit, `[len-1]` = exit).
    hops: Signal<Vec<String>>,
    /// Baseline snapshot used to detect unsaved edits.
    initial_name: Signal<String>,
    initial_hops: Signal<Vec<String>>,
    /// Index of the hop whose inline selector popover is open.
    open_picker: Signal<Option<usize>>,
    picker_query: Signal<String>,
    picker_hi: Signal<Option<usize>>,
    picker_avail: Signal<(f32, f32)>,
    /// Focused or hovered hop row so secondary controls remain reachable via keyboard.
    active_hop_row: Signal<Option<usize>>,
    /// Active drag-to-reorder gesture on a transit row.
    drag: Signal<Option<DragState>>,
    /// Validation error text (empty when valid).
    error: Signal<String>,
    /// Which hop slot currently has an error highlight (`None` = name or general).
    error_hop: Signal<Option<usize>>,
    /// Whether the inline unsaved-changes guard is visible in the editor footer.
    confirm_discard: Signal<bool>,
    /// Index of the chain awaiting inline delete confirmation in the list view.
    confirm_delete: Signal<Option<usize>>,
    /// Recently saved chain name highlighted briefly after returning to the list.
    highlight_name: Signal<Option<String>>,
    /// Pending async `Operation::Custom` save.
    pending_save: Signal<Option<PendingSave>>,
    /// Progress `0.0..=1.0` of the one-shot empty-state flight route animation.
    route_progress: Signal<f32>,
    /// Guard so the empty-state animation plays once per entry and never repeats on redraws.
    route_gen: Signal<u64>,
    /// Whether the name input currently holds focus (switches underline to accent).
    name_focused: Signal<bool>,
    /// Tracks whether the user opened the modal from the context menu directly into editor.
    opened_to_editor: Signal<bool>,
    /// Brief exit animation state when closing the modal.
    closing: Signal<bool>,
}

impl ChainModalState {
    pub(in crate::ui) fn new() -> Self {
        Self {
            view: signal(ChainView::List),
            view_rev: signal(0),
            entered_rev: signal(u64::MAX),
            name: signal(String::new()),
            hops: signal(vec![String::new(), String::new()]),
            initial_name: signal(String::new()),
            initial_hops: signal(vec![String::new(), String::new()]),
            open_picker: signal(None),
            picker_query: signal(String::new()),
            picker_hi: signal(None),
            picker_avail: signal((0., 0.)),
            active_hop_row: signal(None),
            drag: signal(None),
            error: signal(String::new()),
            error_hop: signal(None),
            confirm_discard: signal(false),
            confirm_delete: signal(None),
            highlight_name: signal(None),
            pending_save: signal(None),
            route_progress: signal(1.0),
            route_gen: signal(0),
            name_focused: signal(false),
            opened_to_editor: signal(false),
            closing: signal(false),
        }
    }

    pub(in crate::ui) fn is_editor_open(self) -> bool {
        matches!(self.view.get(), ChainView::Editor { .. })
    }

    fn is_dirty(self) -> bool {
        self.name.get_untracked() != self.initial_name.get_untracked()
            || self.hops.get_untracked() != self.initial_hops.get_untracked()
    }

    pub(super) fn open_new(self) {
        self.open_editor_with(None, String::new(), vec![String::new(), String::new()]);
    }

    pub(super) fn open_edit(self, index: usize, chain: &Chain) {
        let mut hops = chain.hops.clone();
        while hops.len() < 2 {
            hops.push(String::new());
        }
        self.open_editor_with(Some(index), chain.name.clone(), hops);
    }

    pub(super) fn open_duplicate(self, chain: &Chain, existing: &HashSet<String>) {
        let name = suggest_copy_name(&chain.name, existing, t().custom.chain_copy_suffix);
        let mut hops = chain.hops.clone();
        while hops.len() < 2 {
            hops.push(String::new());
        }
        self.open_editor_with(None, name, hops);
        // Mark dirty vs blank so accidentally closing warns before throwing away the copy draft.
        self.initial_name.set(String::new());
        self.initial_hops.set(vec![String::new(), String::new()]);
    }

    fn open_editor_with(self, editing: Option<usize>, name: String, hops: Vec<String>) {
        animate_next(true);
        self.name.set(name.clone());
        self.hops.set(hops.clone());
        self.initial_name.set(name);
        self.initial_hops.set(hops);
        self.open_picker.set(None);
        self.picker_query.set(String::new());
        self.picker_hi.set(None);
        self.active_hop_row.set(None);
        self.drag.set(None);
        self.error.set(String::new());
        self.error_hop.set(None);
        self.confirm_discard.set(false);
        self.confirm_delete.set(None);
        self.pending_save.set(None);
        self.closing.set(false);
        self.view.set(ChainView::Editor { editing });
        self.view_rev
            .set(self.view_rev.get_untracked().wrapping_add(1));
    }

    fn return_to_list(self) {
        animate_next(true);
        self.open_picker.set(None);
        self.picker_query.set(String::new());
        self.picker_hi.set(None);
        self.active_hop_row.set(None);
        self.drag.set(None);
        self.error.set(String::new());
        self.error_hop.set(None);
        self.confirm_discard.set(false);
        self.pending_save.set(None);
        self.view.set(ChainView::List);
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
        self.open_picker.set(None);
        self.picker_query.set(String::new());
        self.picker_hi.set(None);
        self.active_hop_row.set(None);
        self.drag.set(None);
        self.confirm_discard.set(false);
        self.confirm_delete.set(None);
        self.error.set(String::new());
        self.error_hop.set(None);
        self.pending_save.set(None);
        self.opened_to_editor.set(false);
        self.closing.set(false);
    }

    fn trigger_route_anim(self) {
        let next_gen = self.route_gen.get_untracked().wrapping_add(1);
        self.route_gen.set(next_gen);
        if reduce_motion() {
            self.route_progress.set(1.0);
            return;
        }
        self.route_progress.set(0.0);
        let route_progress = self.route_progress;
        let route_gen = self.route_gen;
        let start = Instant::now();
        fn tick(
            start: Instant,
            next_gen: u64,
            route_progress: Signal<f32>,
            route_gen: Signal<u64>,
        ) {
            set_timeout(Duration::from_millis(16), move || {
                if route_gen.get_untracked() != next_gen {
                    return;
                }
                let total = Duration::from_millis(ROUTE_DURATION_MS);
                let t = (start.elapsed().as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0);
                route_progress.set(t);
                if t < 1.0 {
                    tick(start, next_gen, route_progress, route_gen);
                }
            });
        }
        tick(start, next_gen, route_progress, route_gen);
    }

    fn cancel_route_anim(self) {
        self.route_gen
            .set(self.route_gen.get_untracked().wrapping_add(1));
    }
}

/// Counts how many rules, custom groups, and other chains reference `name`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ChainRefs {
    pub rules: usize,
    pub groups: usize,
    pub chains: usize,
}

impl ChainRefs {
    pub fn any(self) -> bool {
        self.rules > 0 || self.groups > 0 || self.chains > 0
    }
}

pub(super) fn chain_references(
    name: &str,
    lists: &Lists,
    skip_chain_idx: Option<usize>,
) -> ChainRefs {
    let rules = lists.rules.iter().filter(|r| r.target == name).count();
    let groups = lists
        .groups
        .iter()
        .filter(|g| g.members.iter().any(|m| m == name))
        .count();
    let chains = lists
        .chains
        .iter()
        .enumerate()
        .filter(|(idx, ch)| Some(*idx) != skip_chain_idx && ch.hops.iter().any(|h| h == name))
        .count();
    ChainRefs {
        rules,
        groups,
        chains,
    }
}

/// Generates a non-conflicting copy name such as `"东京出口 副本"` or `"Tokyo Copy 2"`.
pub(super) fn suggest_copy_name(base: &str, existing: &HashSet<String>, suffix: &str) -> String {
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
    format!("{trimmed} {suffix}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ChainValidationError {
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
    fn message(&self) -> String {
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

    fn hop_index(&self) -> Option<usize> {
        match *self {
            Self::EmptyHop(i)
            | Self::DuplicateHop(i)
            | Self::NonConcreteHop(i)
            | Self::Cycle(i) => Some(i),
            _ => None,
        }
    }

    fn is_name_error(&self) -> bool {
        matches!(
            self,
            Self::NameEmpty | Self::NameInvalid | Self::NameConflict
        )
    }
}

/// Validates a draft chain against all repository routing rules, including
/// reserved names, conflicts with nodes/groups/other chains, concrete-only
/// hops after entry, duplicates, and cross-group/chain cycle detection.
pub(super) fn validate_chain_draft(
    raw_name: &str,
    hops: &[String],
    lists: &Lists,
    editing_idx: Option<usize>,
    snapshot: &clashlite::proxy::Snapshot,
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
        if matches!(h, "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP") {
            return Err(ChainValidationError::NonConcreteHop(idx));
        }
        if !seen.insert(h) {
            return Err(ChainValidationError::DuplicateHop(idx));
        }
        if idx > 0 && group_set.contains(h) {
            return Err(ChainValidationError::NonConcreteHop(idx));
        }
    }

    if would_create_cycle(name, old_name, hops, lists, snapshot, editing_idx) {
        return Err(ChainValidationError::Cycle(0));
    }

    Ok(Chain {
        name: name.to_owned(),
        hops: hops.iter().map(|h| h.trim().to_owned()).collect(),
    })
}

/// Checks for cycles across custom chains, proxy groups, and snapshot groups.
fn would_create_cycle<'a>(
    new_name: &'a str,
    old_name: Option<&'a str>,
    new_hops: &'a [String],
    lists: &'a Lists,
    snapshot: &'a clashlite::proxy::Snapshot,
    editing_idx: Option<usize>,
) -> bool {
    let mut edges: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    let rewrite = |n: &'a str| -> &'a str { if old_name == Some(n) { new_name } else { n } };
    for g in &snapshot.groups {
        edges
            .entry(g.name.as_str())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m.as_str())));
    }
    for g in &lists.groups {
        edges
            .entry(g.name.as_str())
            .or_default()
            .extend(g.members.iter().map(|m| rewrite(m.as_str())));
    }
    for (idx, ch) in lists.chains.iter().enumerate() {
        if Some(idx) == editing_idx {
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
        .extend(new_hops.iter().map(|h| h.trim()));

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

pub(super) fn can_swap_hops(
    hops: &[String],
    a: usize,
    b: usize,
    concrete: &HashSet<String>,
) -> bool {
    if a == b || a >= hops.len() || b >= hops.len() {
        return false;
    }
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    // Never move a non-concrete proxy group into slot >= 1.
    if lo == 0 && !hops[0].is_empty() && !concrete.contains(&hops[0]) {
        return false;
    }
    // Never move a non-concrete item out of index 0.
    if lo == 0 && !hops[hi].is_empty() && !concrete.contains(&hops[hi]) {
        return false;
    }
    true
}

pub(super) fn reorder_transit_hops(hops: &[String], from: usize, to: usize) -> Option<Vec<String>> {
    if hops.len() < 4 || from == to {
        return None;
    }
    let last_transit = hops.len() - 2;
    if from < 1 || from > last_transit || to < 1 || to > last_transit {
        return None;
    }
    let mut next = hops.to_vec();
    let item = next.remove(from);
    next.insert(to, item);
    Some(next)
}

pub(super) fn compute_drag_target(from: usize, delta_y: f32, hops_len: usize) -> usize {
    if hops_len < 4 {
        return from;
    }
    let last_transit = (hops_len - 2) as isize;
    (from as isize + (delta_y / HOP_ROW_H).round() as isize).clamp(1, last_transit) as usize
}

/// Computes the visual Y displacement of a transit row during an active drag.
pub(super) fn drag_sibling_offset(idx: usize, drag: DragState) -> f32 {
    if idx == drag.from {
        return drag.delta_y;
    }
    if drag.from < drag.target && idx > drag.from && idx <= drag.target {
        -HOP_ROW_H
    } else if drag.target < drag.from && idx >= drag.target && idx < drag.from {
        HOP_ROW_H
    } else {
        0.
    }
}

/// Matches a node or group against search text (name, protocol, ISO code, localized region).
pub(super) fn candidate_matches_query(
    name: &str,
    protocol: Option<&str>,
    query_lower: &str,
) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if name.to_lowercase().contains(query_lower) {
        return true;
    }
    if let Some(proto) = protocol
        && proto.to_lowercase().contains(query_lower)
    {
        return true;
    }
    if let Some(code) = node_region(name, protocol)
        && region_matches_query(&code, query_lower)
    {
        return true;
    }
    false
}

/// Builds a compact path display summary for the list view when a chain has >= 5 hops.
pub(super) fn is_compact_path(hops: &[String]) -> bool {
    hops.len() >= 5
}

// ---------------------------------------------------------------------------
// Flight route empty-state illustration (pure geometry + single-shot canvas)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RouteFrame {
    pub ring_alpha: f32,
    pub ring_scale: f32,
    pub arc_progress: f32,
    pub plane_u: f32,
    pub plane_alpha: f32,
    pub plane_x: f32,
    pub plane_y: f32,
    pub plane_angle: f32,
    pub pin_alpha: f32,
    pub ripple_r: f32,
    pub ripple_alpha: f32,
}

const ARC_P0: (f32, f32) = (26., 54.);
const ARC_P1: (f32, f32) = (150., 2.);
const ARC_P2: (f32, f32) = (274., 54.);
const PLANE_REST_U: f32 = 0.54;

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1. - t.clamp(0., 1.);
    1. - u * u * u
}

fn seg_progress(t: f32, start: f32, end: f32) -> f32 {
    ((t - start) / (end - start)).clamp(0., 1.)
}

pub(super) fn quad_bezier(u: f32) -> (f32, f32) {
    let inv = 1. - u;
    let x = inv * inv * ARC_P0.0 + 2. * inv * u * ARC_P1.0 + u * u * ARC_P2.0;
    let y = inv * inv * ARC_P0.1 + 2. * inv * u * ARC_P1.1 + u * u * ARC_P2.1;
    (x, y)
}

pub(super) fn quad_bezier_tangent(u: f32) -> f32 {
    let inv = 1. - u;
    let dx = 2. * inv * (ARC_P1.0 - ARC_P0.0) + 2. * u * (ARC_P2.0 - ARC_P1.0);
    let dy = 2. * inv * (ARC_P1.1 - ARC_P0.1) + 2. * u * (ARC_P2.1 - ARC_P1.1);
    dy.atan2(dx)
}

/// Evaluates the 800ms flight route timeline at normalized time `t ∈ [0, 1]`.
pub(super) fn route_frame(t: f32) -> RouteFrame {
    let t = t.clamp(0., 1.);
    let ring_p = ease_out_cubic(seg_progress(t, 0.0, 0.225));
    let arc_p = ease_out_cubic(seg_progress(t, 0.125, 0.8125));
    let plane_p = ease_out_cubic(seg_progress(t, 0.225, 0.9375));
    let pin_p = ease_out_cubic(seg_progress(t, 0.625, 0.96));
    let ripple_p = seg_progress(t, 0.68, 1.0);

    let plane_u = 0.05 + (PLANE_REST_U - 0.05) * plane_p;
    let (plane_x, plane_y) = quad_bezier(plane_u);
    let plane_angle = quad_bezier_tangent(plane_u);

    RouteFrame {
        ring_alpha: ring_p,
        ring_scale: 0.78 + 0.22 * ring_p,
        arc_progress: arc_p,
        plane_u,
        plane_alpha: (plane_p * 3.0).clamp(0., 1.),
        plane_x,
        plane_y,
        plane_angle,
        pin_alpha: pin_p,
        ripple_r: 6. + 11. * ease_out_cubic(ripple_p),
        ripple_alpha: if ripple_p > 0. && ripple_p < 1. {
            0.28 * (1. - ripple_p)
        } else {
            0.
        },
    }
}

fn color_alpha(hex: u32, alpha: f32) -> Paint {
    Paint::Color(crate::ui::color_rgba(hex, alpha))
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

fn route_drawing(t: f32, accent_rgb: u32, mint_rgb: u32, bg_rgb: u32) -> Drawing {
    let f = route_frame(t);
    let mut drawing = crate::ui::view_box_drawing(ROUTE_W, ROUTE_H, false);
    let ops = &mut drawing.ops;

    // 1. Curved dotted arc drawn progressively from start ring to destination pin,
    // leaving clean breathing gaps around the ring, paper plane, and pin.
    const DOTS: usize = 30;
    for i in 0..=DOTS {
        let u = 0.045 + (0.955 - 0.045) * (i as f32 / DOTS as f32);
        if u > f.arc_progress {
            break;
        }
        // Keep clean whitespace around the paper airplane once it has arrived nearby.
        if f.plane_alpha > 0.1 && (u - f.plane_u).abs() < 0.052 {
            continue;
        }
        let (x, y) = quad_bezier(u);
        let fade = (0.38 + 0.28 * (1. - (u - 0.5).abs() * 1.4).max(0.)).clamp(0.28, 0.72);
        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::FillStyle(color_alpha(accent_rgb, fade)));
        ops.push(CanvasOp::Path(circle_op(x, y, 1.15)));
        ops.push(CanvasOp::Fill(None, FillRule::NonZero));
    }

    // 2. Entry hollow blue ring.
    if f.ring_alpha > 0.01 {
        let r = 4.5 * f.ring_scale;
        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::FillStyle(color_alpha(bg_rgb, f.ring_alpha)));
        ops.push(CanvasOp::Path(circle_op(ARC_P0.0, ARC_P0.1, r)));
        ops.push(CanvasOp::Fill(None, FillRule::NonZero));

        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::StrokeStyle(color_alpha(accent_rgb, f.ring_alpha)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.8)));
        ops.push(CanvasOp::Path(circle_op(ARC_P0.0, ARC_P0.1, r)));
        ops.push(CanvasOp::Stroke(None));
    }

    // 3. Linear paper airplane aligned to the arc's tangent.
    if f.plane_alpha > 0.01 {
        let cos = f.plane_angle.cos();
        let sin = f.plane_angle.sin();
        let xf = |lx: f32, ly: f32| -> (f32, f32) {
            (
                f.plane_x + lx * cos - ly * sin,
                f.plane_y + lx * sin + ly * cos,
            )
        };
        let nose = xf(9.0, 0.0);
        let top_wing = xf(-7.0, -5.8);
        let mid_fold = xf(-3.2, 0.2);
        let bot_wing = xf(-6.0, 5.2);
        let keel = xf(-2.8, 3.0);

        ops.push(CanvasOp::StrokeStyle(color_alpha(
            accent_rgb,
            f.plane_alpha,
        )));
        ops.push(CanvasOp::LineWidth(Num::Const(1.6)));
        ops.push(CanvasOp::LineCap(LineCap::Round));
        ops.push(CanvasOp::LineJoin(LineJoin::Round));
        ops.push(CanvasOp::Stroke(Some(Arc::from([
            PathOp::MoveTo(Num::Const(nose.0), Num::Const(nose.1)),
            PathOp::LineTo(Num::Const(top_wing.0), Num::Const(top_wing.1)),
            PathOp::LineTo(Num::Const(mid_fold.0), Num::Const(mid_fold.1)),
            PathOp::LineTo(Num::Const(nose.0), Num::Const(nose.1)),
            PathOp::MoveTo(Num::Const(mid_fold.0), Num::Const(mid_fold.1)),
            PathOp::LineTo(Num::Const(bot_wing.0), Num::Const(bot_wing.1)),
            PathOp::LineTo(Num::Const(keel.0), Num::Const(keel.1)),
            PathOp::MoveTo(Num::Const(nose.0), Num::Const(nose.1)),
            PathOp::LineTo(Num::Const(keel.0), Num::Const(keel.1)),
        ]))));
    }

    // 4. Destination mint linear map pin + one-shot subtle landing ripple.
    if f.ripple_alpha > 0.01 {
        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::StrokeStyle(color_alpha(mint_rgb, f.ripple_alpha)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.2)));
        ops.push(CanvasOp::Path(circle_op(
            ARC_P2.0,
            ARC_P2.1 + 1.0,
            f.ripple_r,
        )));
        ops.push(CanvasOp::Stroke(None));
    }

    if f.pin_alpha > 0.01 {
        let px_c = ARC_P2.0;
        let py_tip = ARC_P2.1 + 5.5;
        let py_c = py_tip - 9.5;
        ops.push(CanvasOp::StrokeStyle(color_alpha(mint_rgb, f.pin_alpha)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.75)));
        ops.push(CanvasOp::LineCap(LineCap::Round));
        ops.push(CanvasOp::LineJoin(LineJoin::Round));
        ops.push(CanvasOp::Stroke(Some(Arc::from([
            PathOp::MoveTo(Num::Const(px_c), Num::Const(py_tip)),
            PathOp::CubicTo([
                Num::Const(px_c - 6.8),
                Num::Const(py_tip - 4.4),
                Num::Const(px_c - 7.0),
                Num::Const(py_c - 6.0),
                Num::Const(px_c),
                Num::Const(py_c - 6.0),
            ]),
            PathOp::CubicTo([
                Num::Const(px_c + 7.0),
                Num::Const(py_c - 6.0),
                Num::Const(px_c + 6.8),
                Num::Const(py_tip - 4.4),
                Num::Const(px_c),
                Num::Const(py_tip),
            ]),
        ]))));

        ops.push(CanvasOp::BeginPath);
        ops.push(CanvasOp::StrokeStyle(color_alpha(mint_rgb, f.pin_alpha)));
        ops.push(CanvasOp::LineWidth(Num::Const(1.6)));
        ops.push(CanvasOp::Path(circle_op(px_c, py_c + 0.2, 2.3)));
        ops.push(CanvasOp::Stroke(None));
    }

    drawing
}

// ---------------------------------------------------------------------------
// Shared visual helpers
// ---------------------------------------------------------------------------

fn hop_badge_icon(
    name: &str,
    snapshot: &clashlite::proxy::Snapshot,
    group_set: &HashSet<&str>,
) -> impl IntoElement {
    if group_set.contains(name) {
        view()
            .w(px(16.))
            .h(px(16.))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(symbol(LAYERS, 14., muted()))
            .into_element()
    } else {
        let proto = snapshot.nodes.get(name).map(|v| v.kind.as_str());
        let code = node_region(name, proto).unwrap_or_default();
        flag_badge(&code).into_element()
    }
}

fn close_btn(on_press: impl Fn() + 'static) -> impl IntoElement {
    let close_label = t().common.close;
    let hover = hover_fill();
    button()
        .test_id("modal-close")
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

fn request_close_modal(state: ChainModalState, close_outer: impl Fn() + Copy + 'static) {
    if matches!(state.view.get_untracked(), ChainView::Editor { .. }) {
        if state.open_picker.get_untracked().is_some() {
            state.open_picker.set(None);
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
    state.cancel_route_anim();
    if reduce_motion() {
        state.reset_transient();
        state.view.set(ChainView::List);
        close_outer();
        return;
    }
    if state.closing.get_untracked() {
        return;
    }
    state.closing.set(true);
    set_timeout(Duration::from_millis(150), move || {
        state.reset_transient();
        state.view.set(ChainView::List);
        close_outer();
    });
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Renders the complete single-shell Proxy Chains modal (Empty, Editor, List).
pub(in crate::ui) fn chains_modal(
    i: Inputs,
    close_outer: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let state = i.custom.chain_state;

    // Watch async `Operation::Custom` completion for editor saves.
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
                    let hl = state.highlight_name;
                    set_timeout(Duration::from_millis(1100), move || {
                        if hl.get_untracked().as_deref() == Some(saved_name.as_str()) {
                            hl.set(None);
                        }
                    });
                }
                Some(Err(err)) => {
                    state.pending_save.set(None);
                    state.error.set(err.clone());
                }
                None => {
                    // Service cleared busy without an error — assume saved if present.
                    if Lists::active()
                        .is_some_and(|l| l.chains.iter().any(|ch| ch.name == pending.name))
                    {
                        state.highlight_name.set(Some(pending.name));
                        state.return_to_list();
                    } else {
                        state.pending_save.set(None);
                    }
                }
            }
        }
    });

    // Escape cancels active drag -> closes picker -> dismisses inline confirms -> closes modal.
    effect(move || {
        if i.proxy_modal.get() != Some(0) {
            return;
        }
        on_key_with(
            "escape",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                if state.drag.get_untracked().is_some() {
                    state.drag.set(None);
                    return;
                }
                if state.open_picker.get_untracked().is_some() {
                    state.open_picker.set(None);
                    state.picker_query.set(String::new());
                    state.picker_hi.set(None);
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
                request_close_modal(state, close_outer);
            },
        );
    });

    // Reset transient state when the modal opens.
    if state.closing.get_untracked() {
        state.closing.set(false);
    }

    let on_close = move || request_close_modal(state, close_outer);

    let panel_body = dynamic(move || {
        let _ = i.locale_rev.get();
        let _ = i.proxy_rev.get();
        let _ = state.view_rev.get();
        let s = session::status();
        let ready = !s.library.busy;
        let running = s.phase == Phase::Running;
        let Some(lists) = Lists::active() else {
            return view().into_element();
        };
        let snapshot = session::groups().unwrap_or_default();

        match state.view.get() {
            ChainView::List if lists.chains.is_empty() => {
                // Play one-shot flight route illustration when entering empty state.
                if state.route_gen.get_untracked() == 0 {
                    state.trigger_route_anim();
                }
                empty_view(state, ready, on_close).into_element()
            }
            ChainView::List => {
                state.cancel_route_anim();
                // Allow re-playing if the user later deletes the last chain.
                if state.route_gen.get_untracked() != 0 {
                    state.route_gen.set(0);
                }
                list_view(i, state, lists, &snapshot, ready, running, on_close).into_element()
            }
            ChainView::Editor { editing } => {
                state.cancel_route_anim();
                editor_view(i, state, lists, &snapshot, editing, ready, on_close).into_element()
            }
        }
    });

    let closing = state.closing;
    let backdrop_motion = motion();
    backdrop_motion.entering(
        MotionSpec::new(KeyframeTiming::new(220.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.]),
    );
    let panel_motion = motion();
    let panel_enter = if reduce_motion() {
        MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.])
    } else {
        MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
            .values(MotionChannel::Opacity, [0., 1.])
            .values(MotionChannel::Scale, [0.98, 1.])
            .values(MotionChannel::TranslateY, [6., 0.])
    };
    panel_motion.entering(panel_enter);

    let backdrop = view()
        .absolute()
        .inset_0()
        .bg(nsh_core::prelude::rgba(0x00000078))
        .test_id("modal-backdrop")
        .bind_motion(&backdrop_motion)
        .opacity(move || if closing.get() { 0_f32 } else { 1_f32 })
        .transition()
        .duration(160.)
        .ease_in()
        .on_press(on_close);

    let panel = view()
        .test_id("chains-modal-panel")
        .w_full()
        .max_w(px(MODAL_MAX_W))
        .max_h(relative(0.90))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .text_color(ink())
        .rounded(px(14.))
        .shadow_lg()
        .overflow_hidden()
        .bind_motion(&panel_motion)
        .opacity(move || if closing.get() { 0_f32 } else { 1_f32 })
        .scale(move || {
            if reduce_motion() {
                1_f32
            } else if closing.get() {
                0.98_f32
            } else {
                1_f32
            }
        })
        .translate_y(move || {
            if reduce_motion() {
                px(0.)
            } else if closing.get() {
                px(6.)
            } else {
                px(0.)
            }
        })
        .transition()
        .duration(160.)
        .ease_in()
        .child(panel_body);

    nsh_core::element::modal()
        .animation(nsh_core::ModalAnimation::None)
        .on_close(on_close)
        .close_on_escape(false)
        .child(
            view()
                .flex_1()
                .p_5()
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
mod selector;
use selector::hop_selector_popover;
#[cfg(test)]
mod tests;
