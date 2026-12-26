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

// ---------------------------------------------------------------------------
// State 1: Empty state with animated flight route illustration
// ---------------------------------------------------------------------------

fn empty_view(
    state: ChainModalState,
    ready: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let route_progress = state.route_progress;

    let illustration = canvas(move || {
        let _ = dark();
        let bg_rgb = if dark() { 0x1d1f23 } else { 0xffffff };
        route_drawing(route_progress.get(), accent_hex(), mint_hex(), bg_rgb)
    })
    .w(px(ROUTE_W))
    .h(px(ROUTE_H));

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [-8., 0.])
        });
    }
    view()
        .test_id("chains-empty-view")
        .key("chains-empty")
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
                    text(ct.chains_title)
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
                .pt_2()
                .pb_2()
                .gap_4()
                .child(illustration)
                .child(
                    text(ct.chain_empty_desc)
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .text_center()
                        .max_w(px(340.)),
                )
                .child(
                    button()
                        .test_id("chains-empty-new-btn")
                        .accessibility_label(ct.chain_new_short)
                        .disabled(!ready)
                        .on_press(move || state.open_new())
                        .h(px(BTN_H))
                        .px(px(18.))
                        .rounded(px(CONTROL_RADIUS))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .bg(primary_fill())
                        .text_color(fixed(0xffffff))
                        .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                        .when(ready, |b| {
                            b.cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.opacity(0.92))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        })
                        .child(symbol(PLUS, 14., fixed(0xffffff)))
                        .child(
                            text(ct.chain_new_short)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .number_of_lines(1),
                        ),
                ),
        )
}

// ---------------------------------------------------------------------------
// State 3: Flat chain management list
// ---------------------------------------------------------------------------

fn list_view(
    i: Inputs,
    state: ChainModalState,
    lists: Lists,
    snapshot: &clashlite::proxy::Snapshot,
    ready: bool,
    running: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let s = session::status();
    let count = lists.chains.len();
    let group_set: HashSet<&str> = snapshot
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
        .chain(snapshot.groups.iter().map(|g| g.name.clone()))
        .chain(snapshot.nodes.keys().cloned())
        .collect();

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_6()
        .pt_5()
        .pb_3()
        .child(
            view()
                .flex_row()
                .items_baseline()
                .gap_2()
                .child(
                    text(ct.chains_title)
                        .font_weight(weight_semibold())
                        .text_size(px(17.))
                        .text_color(ink()),
                )
                .child(
                    text(count.to_string())
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .tabular_nums(),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    button()
                        .test_id("chains-list-new-btn")
                        .accessibility_label(ct.chain_new_short)
                        .disabled(!ready)
                        .on_press(move || state.open_new())
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(CONTROL_RADIUS))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(5.))
                        .text_color(accent())
                        .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                        .when(ready, |b| {
                            b.cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(hover_fill()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        })
                        .child(symbol(PLUS, 13., accent()))
                        .child(
                            text(ct.chain_new_short)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .number_of_lines(1),
                        ),
                )
                .child(close_btn(on_close)),
        );

    let mut rows = view().px_6().pb_4();
    let confirm_del = state.confirm_delete.get();
    let highlight = state.highlight_name.get();

    for (k, ch) in lists.chains.iter().enumerate() {
        if k > 0 {
            rows = rows.child(view().h(px(1.)).w_full().bg(group_rule()));
        }

        let edit_clone = ch.clone();
        let copy_clone = ch.clone();
        let existing_for_copy = existing_names.clone();
        let probe_name = ch.name.clone();
        let chain_meta = snapshot.nodes.get(&ch.name);
        let chain_ms = chain_meta.and_then(|v| v.delay);
        let testing_this = s.delay_node.as_deref() == Some(ch.name.as_str());
        let can_test = running && !s.testing() && chain_meta.is_some();

        let mut missing_hops = Vec::new();
        let mut failed_hops = Vec::new();
        let mut no_udp = chain_meta.is_some_and(|v| !v.udp);
        for (idx, hop) in ch.hops.iter().enumerate() {
            let known_in_profile = snapshot.nodes.contains_key(hop)
                || group_set.contains(hop.as_str())
                || lists.chains[..k].iter().any(|prev| prev.name == *hop);
            if !snapshot.nodes.is_empty() && !known_in_profile {
                missing_hops.push(hop.clone());
            }
            if let Some(meta) = snapshot.nodes.get(hop) {
                if !group_set.contains(hop.as_str()) && !meta.udp && meta.kind != "—" {
                    no_udp = true;
                }
                if running && meta.delay == Some(0) {
                    failed_hops.push((idx + 1, hop.clone()));
                }
            }
        }

        let is_highlighted = highlight.as_deref() == Some(ch.name.as_str());
        let is_confirming_del = confirm_del == Some(k);

        // Build path line (full for 2..=4 hops, compact entry -> ... N hops -> exit for 5..=8).
        let full_path_tip = ch.hops.join(" → ");
        let mut path_row = view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .min_w(px(0.))
            .overflow_hidden();
        if is_compact_path(&ch.hops) {
            let first = &ch.hops[0];
            let last = &ch.hops[ch.hops.len() - 1];
            let middle = ch.hops.len() - 2;
            path_row = path_row
                .child(hop_badge_icon(first, snapshot, &group_set))
                .child(
                    text(first.clone())
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .child(
                    text("→")
                        .text_size(px(TEXT_CAPTION))
                        .text_color(with_alpha(muted(), 160)),
                )
                .child(
                    text(format!("··· {}", ct.chain_middle_hops(middle)))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .flex_shrink(0.),
                )
                .child(
                    text("→")
                        .text_size(px(TEXT_CAPTION))
                        .text_color(with_alpha(muted(), 160)),
                )
                .child(hop_badge_icon(last, snapshot, &group_set))
                .child(
                    text(last.clone())
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                );
        } else {
            for (idx, hop) in ch.hops.iter().enumerate() {
                if idx > 0 {
                    path_row = path_row.child(
                        text("→")
                            .text_size(px(TEXT_CAPTION))
                            .text_color(with_alpha(muted(), 160))
                            .flex_shrink(0.),
                    );
                }
                path_row = path_row
                    .child(hop_badge_icon(hop, snapshot, &group_set))
                    .child(
                        text(hop.clone())
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted())
                            .number_of_lines(1),
                    );
            }
        }

        // Compact status hint on the title row (only shown when abnormal or measured).
        let mut status_bits = view().flex_row().items_center().gap(px(8.)).flex_shrink(0.);
        if !missing_hops.is_empty() {
            let tip = missing_hops
                .iter()
                .map(|h| ct.chain_missing_hop(h))
                .collect::<Vec<_>>()
                .join("\n");
            status_bits = status_bits.child(
                view().tooltip(icon_tooltip(tip)).child(
                    text(ct.chain_missing_short)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(danger_color()),
                ),
            );
        } else if !failed_hops.is_empty() {
            let tip = failed_hops
                .iter()
                .map(|(idx, h)| ct.chain_failed_hop(*idx, h))
                .collect::<Vec<_>>()
                .join("\n");
            status_bits = status_bits.child(
                view().tooltip(icon_tooltip(tip)).child(
                    text(ct.chain_timeout_short)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                ),
            );
        } else if running && let Some(ms) = chain_ms {
            status_bits = status_bits.child(if ms > 0 {
                text(format!("{ms} ms"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(latency(ms))
                    .tabular_nums()
            } else {
                text(ct.chain_timeout_short)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color())
            });
        }
        if no_udp {
            status_bits = status_bits.child(
                text(ct.chain_udp_off_short)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }

        if is_confirming_del {
            let refs = chain_references(&ch.name, &lists, Some(k));
            let confirm_msg = ct.chain_delete_confirm(&ch.name);
            let refs_msg = refs
                .any()
                .then(|| ct.chain_delete_refs(refs.rules, refs.groups, refs.chains));
            let del_name = ch.name.clone();
            rows = rows.child(
                view()
                    .test_id(&format!("chain-delete-confirm-{k}"))
                    .py_3()
                    .px_2()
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
                                    .test_id(&format!("chain-delete-yes-{k}"))
                                    .disabled(!ready)
                                    .on_press(move || {
                                        if let Some(mut l) = Lists::active()
                                            && let Some(pos) =
                                                l.chains.iter().position(|c| c.name == del_name)
                                        {
                                            let removed = l.chains.remove(pos);
                                            l.rules.retain(|r| r.target != removed.name);
                                            for g in &mut l.groups {
                                                g.members.retain(|m| *m != removed.name);
                                            }
                                            l.groups.retain(|g| !g.members.is_empty());
                                            l.chains.retain(|other| {
                                                !other.hops.contains(&removed.name)
                                            });
                                            l.save();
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

        let edit_for_menu = edit_clone.clone();
        let more_menu = nsh_base::menu()
            .align(nsh_core::overlay::Align::End)
            .offset(px(4.))
            .margin(px(8.))
            .trigger(
                view()
                    .test_id(&format!("chain-row-menu-{k}"))
                    .tooltip(setting_tip(ct.chain_more_actions))
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(CONTROL_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(MORE_HORIZONTAL, 16., muted())),
            )
            .popup_style(|s| menu_popup_style(s, 152., CONTROL_RADIUS, 4., true))
            .popup_starting_style(|s| menu_starting_style(s, true))
            .popup_ending_style(|s| menu_ending_style(s, true))
            .children(vec![
                menu_item(ct.chain_edit_action, ready, move || {
                    state.open_edit(k, &edit_for_menu);
                })
                .into_element(),
                menu_item(
                    if testing_this {
                        t().home.testing_delay
                    } else {
                        ct.chain_test_delay
                    },
                    can_test,
                    move || {
                        session::send(Message::Proxy(clashlite::proxy::Request::NodeDelay(
                            probe_name.clone(),
                        )))
                    },
                )
                .into_element(),
                menu_item(ct.chain_copy_action, ready, move || {
                    state.open_duplicate(&copy_clone, &existing_for_copy);
                })
                .into_element(),
                menu_separator().into_element(),
                menu_item(ct.chain_delete_action, ready, move || {
                    state.confirm_delete.set(Some(k));
                })
                .into_element(),
            ]);

        let row_body = button()
            .test_id(&format!("chain-row-{k}"))
            .flex_1()
            .min_w(px(0.))
            .py_3()
            .px_2()
            .rounded(px(CONTROL_RADIUS))
            .flex_col()
            .items_start()
            .gap(px(5.))
            .disabled(!ready)
            .cursor_pointer()
            .tooltip(icon_tooltip(full_path_tip))
            .on_press(move || state.open_edit(k, &edit_clone))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(ch.name.clone())
                            .font_weight(weight_medium())
                            .text_size(px(14.))
                            .text_color(ink())
                            .number_of_lines(1)
                            .min_w(px(0.))
                            .flex_1(),
                    )
                    .child(status_bits),
            )
            .child(path_row);

        let hover = hover_fill();
        let hl_bg = selected_fill();
        rows = rows.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .mx(px(-8.))
                .px_1()
                .my(px(2.))
                .rounded(px(CONTROL_RADIUS))
                .bg(if is_highlighted {
                    hl_bg
                } else {
                    nsh_core::prelude::rgba(0).into()
                })
                .transition_colors()
                .duration(220.)
                .hover(move |s| s.bg(if is_highlighted { hl_bg } else { hover }))
                .child(row_body)
                .child(more_menu),
        );
    }

    // Keep unused `i` lint clean if not directly used here.
    let _ = i;

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [-8., 0.])
        });
    }
    view()
        .test_id("chains-list-view")
        .key("chains-list")
        .bind_motion(&enter)
        .child(header)
        .child(
            scroll()
                .w_full()
                .max_h(px(420.))
                .scrollbar(true)
                .child(rows),
        )
}

// ---------------------------------------------------------------------------
// State 2: Route timeline editor
// ---------------------------------------------------------------------------

fn editor_view(
    i: Inputs,
    state: ChainModalState,
    lists: Lists,
    snapshot: &clashlite::proxy::Snapshot,
    editing: Option<usize>,
    ready: bool,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let heading = if editing.is_some() {
        ct.edit_chain
    } else {
        ct.new_chain
    };
    let editing_old_name = editing
        .and_then(|k| lists.chains.get(k))
        .map(|ch| ch.name.as_str())
        .unwrap_or("");
    let (concrete_nodes, entry_groups) = chain_candidates(snapshot, &lists, editing_old_name);
    let concrete_set: std::rc::Rc<HashSet<String>> =
        std::rc::Rc::new(concrete_nodes.iter().cloned().collect());
    let group_set: HashSet<String> = entry_groups.iter().cloned().collect();
    let group_refs: HashSet<&str> = group_set.iter().map(String::as_str).collect();
    let concrete_rc = std::rc::Rc::new(concrete_nodes);
    let groups_rc = std::rc::Rc::new(entry_groups);

    let name_ref = element_ref();
    let name_shake = feedback::field_shake_motion(i.feedback, "chain-name-field");
    let saving = state.pending_save.get().is_some();
    let can_interact = ready && !saving;

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_6()
        .pt_5()
        .pb_3()
        .child(
            text(heading)
                .font_weight(weight_semibold())
                .text_size(px(17.))
                .text_color(ink()),
        )
        .child(close_btn(on_close));

    let err_text = state.error.get();
    let err_hop = state.error_hop.get();
    let name_has_err = !err_text.is_empty() && err_hop.is_none();

    let name_row = view()
        .flex_row()
        .items_center()
        .gap_4()
        .child(
            text(ct.chain_name)
                .w(px(TIMELINE_COL_W + ROLE_COL_W))
                .flex_shrink(0.)
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .bind_motion(&name_shake)
                .child(
                    nsh_base::input()
                        .test_id("chain-name-input")
                        .element_ref(&name_ref)
                        .value(move || state.name.get())
                        .placeholder(ct.chain_name_placeholder)
                        .on_focus(move || state.name_focused.set(true))
                        .on_blur(move || state.name_focused.set(false))
                        .on_change(move |v: &str| {
                            state.name.set(v.to_owned());
                            state.confirm_discard.set(false);
                            if state.error_hop.get_untracked().is_none()
                                && !state.error.get_untracked().is_empty()
                            {
                                state.error.set(String::new());
                            }
                            i.clear_field_warn("chain-name-field");
                        })
                        .w_full()
                        .h(px(30.))
                        .px_0()
                        .text_size(px(14.))
                        .text_color(ink()),
                )
                .child(
                    view()
                        .w_full()
                        .h(px(1.5))
                        .rounded(px(1.))
                        .bg(move || {
                            if name_has_err {
                                danger_color()
                            } else if state.name_focused.get() {
                                accent()
                            } else {
                                edge()
                            }
                        })
                        .transition_colors()
                        .duration(150.),
                ),
        );

    let hops = state.hops.get();
    let total_slots = hops.len();
    let filled_count = hops.iter().filter(|h| !h.trim().is_empty()).count();
    let ratio_label = ct.chain_hops_ratio(filled_count, MAX_CHAIN_HOPS);

    let order_header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .pt_2()
        .child(
            text(ct.chain_order_label)
                .text_size(px(TEXT_SMALL))
                .font_weight(weight_semibold())
                .text_color(ink()),
        )
        .child(
            text(ratio_label)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted())
                .tabular_nums(),
        );

    // Timeline geometry: continuous vertical hairline from entry ring bottom to exit pin top.
    let transits_count = total_slots.saturating_sub(2);
    let can_add_transit = total_slots < MAX_CHAIN_HOPS && can_interact;
    let show_drag_handles = transits_count >= 2;
    let line_top = HOP_ROW_H * 0.5 + 6.;
    let line_bottom = (total_slots as f32 - 0.5) * HOP_ROW_H + ADD_ROW_H - 9.;
    let timeline_line = view()
        .absolute()
        .left(px(TIMELINE_COL_W * 0.5 - 0.5))
        .top(px(line_top))
        .w(px(1.))
        .h(px((line_bottom - line_top).max(0.)))
        .bg(edge())
        .pointer_events(PointerEvents::None);

    let mut hop_rows = view().relative().w_full();
    hop_rows = hop_rows.child(timeline_line);

    let drag_now = state.drag.get();
    for (idx, hop_val) in hops.iter().enumerate() {
        let is_entry = idx == 0;
        let is_exit = idx + 1 == total_slots;
        let is_transit = !is_entry && !is_exit;

        let role_label = if is_entry {
            ct.chain_role_entry
        } else if is_exit {
            ct.chain_role_exit
        } else {
            ct.chain_role_transit
        };
        let placeholder = if is_entry {
            ct.chain_pick_entry
        } else if is_exit {
            ct.chain_pick_exit
        } else {
            ct.chain_pick_transit
        };

        let marker = if is_entry {
            view()
                .w(px(11.))
                .h(px(11.))
                .rounded(px(99.))
                .bg(surface())
                .border_2()
                .border_color(accent())
                .into_element()
        } else if is_exit {
            view()
                .w(px(16.))
                .h(px(16.))
                .items_center()
                .justify_center()
                .bg(surface())
                .child(symbol(MAP_PIN, 15., mint()))
                .into_element()
        } else {
            view()
                .w(px(7.))
                .h(px(7.))
                .rounded(px(99.))
                .bg(with_alpha(muted(), 190))
                .into_element()
        };

        let used_elsewhere: HashSet<String> = hops
            .iter()
            .enumerate()
            .filter(|(j, h)| *j != idx && !h.trim().is_empty())
            .map(|(_, h)| h.clone())
            .collect();

        let picker = hop_selector_popover(
            state,
            idx,
            hop_val.clone(),
            placeholder,
            is_entry,
            groups_rc.clone(),
            concrete_rc.clone(),
            snapshot,
            &group_refs,
            used_elsewhere,
            err_hop == Some(idx),
            can_interact,
        );

        let is_dragging_this = drag_now.is_some_and(|d| d.from == idx);
        let drag_offset_y = if is_transit {
            drag_now.map_or(0., |d| drag_sibling_offset(idx, d))
        } else {
            0.
        };

        // Right-side controls for transit rows: remove button (on hover/focus) + 6-dot handle.
        let trailing = if is_transit {
            let can_up = idx > 1 && can_interact;
            let can_down = idx + 2 < total_slots && can_interact;
            let active_row = state.active_hop_row;

            let remove_btn = button()
                .test_id(&format!("chain-hop-remove-{idx}"))
                .accessibility_label(ct.chain_remove_transit)
                .disabled(!can_interact)
                .on_press(move || {
                    animate_next(true);
                    let mut next = state.hops.get_untracked();
                    if idx > 0 && idx + 1 < next.len() && next.len() > 2 {
                        next.remove(idx);
                        state.hops.set(next);
                        state.confirm_discard.set(false);
                        state.error.set(String::new());
                        state.error_hop.set(None);
                        if state.open_picker.get_untracked() == Some(idx) {
                            state.open_picker.set(None);
                        }
                    }
                })
                .w(px(22.))
                .h(px(22.))
                .rounded(px(CHIP_RADIUS))
                .items_center()
                .justify_center()
                .text_color(muted())
                .cursor_pointer()
                .tooltip(setting_tip(ct.chain_remove_transit))
                .opacity(move || {
                    if active_row.get() == Some(idx) || is_dragging_this {
                        1_f32
                    } else {
                        0.48_f32
                    }
                })
                .transition()
                .duration(MOTION_FAST)
                .hover(|s| s.bg(danger_soft()).text_color(danger_color()).opacity(1.))
                .active(|s| s.opacity(PRESSED_OPACITY))
                .child(symbol(MINUS, 13., muted()));

            let drag_handle = show_drag_handles.then(|| {
                let mut handle_view = view()
                    .test_id(&format!("chain-hop-drag-{idx}"))
                    .w(px(22.))
                    .h(px(26.))
                    .rounded(px(CHIP_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(setting_tip(ct.chain_drag_hint))
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(GRIP_VERTICAL, 14., muted()));
                if can_interact {
                    handle_view = handle_view
                        .claim_touches(TouchClaim::on_start())
                        .keep_touches(true)
                        .on_responder_grant(move |_: &ResponderEvent| {
                            state.open_picker.set(None);
                            state.drag.set(Some(DragState {
                                from: idx,
                                target: idx,
                                delta_y: 0.,
                            }));
                        })
                        .on_responder_move(move |ev: &ResponderEvent| {
                            let len = state.hops.get_untracked().len();
                            let dy = ev.gesture.delta.y.0;
                            let target = compute_drag_target(idx, dy, len);
                            state.drag.set(Some(DragState {
                                from: idx,
                                target,
                                delta_y: dy,
                            }));
                        })
                        .on_responder_release(move |_: &ResponderEvent| {
                            if let Some(d) = state.drag.get_untracked()
                                && let Some(next) = reorder_transit_hops(
                                    &state.hops.get_untracked(),
                                    d.from,
                                    d.target,
                                )
                            {
                                animate_next(true);
                                state.hops.set(next);
                                state.confirm_discard.set(false);
                            }
                            state.drag.set(None);
                        })
                        .on_responder_terminate(move |_: &ResponderEvent| {
                            state.drag.set(None);
                        });
                }
                // Non-drag keyboard/click reorder menu on secondary action if needed.
                let _ = (can_up, can_down);
                handle_view
            });

            let concrete_up = concrete_set.clone();
            let concrete_down = concrete_set.clone();
            // Small non-drag move menu accessible for keyboard / mouse click users.
            let reorder_menu = show_drag_handles.then(|| {
                nsh_base::menu()
                    .align(nsh_core::overlay::Align::End)
                    .offset(px(4.))
                    .margin(px(8.))
                    .trigger(
                        view()
                            .test_id(&format!("chain-hop-move-menu-{idx}"))
                            .w(px(14.))
                            .h(px(22.))
                            .rounded(px(4.))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .opacity(move || {
                                if active_row.get() == Some(idx) {
                                    0.9_f32
                                } else {
                                    0_f32
                                }
                            })
                            .hover(|s| s.opacity(1.).bg(hover_fill()))
                            .child(symbol(MORE_HORIZONTAL, 11., muted())),
                    )
                    .popup_style(|s| menu_popup_style(s, 112., CONTROL_RADIUS, 4., true))
                    .popup_starting_style(|s| menu_starting_style(s, true))
                    .popup_ending_style(|s| menu_ending_style(s, true))
                    .children(vec![
                        menu_item(ct.chain_move_up, can_up, move || {
                            let cur = state.hops.get_untracked();
                            if can_swap_hops(&cur, idx, idx - 1, &concrete_up)
                                && let Some(next) = reorder_transit_hops(&cur, idx, idx - 1)
                            {
                                animate_next(true);
                                state.hops.set(next);
                            }
                        })
                        .into_element(),
                        menu_item(ct.chain_move_down, can_down, move || {
                            let cur = state.hops.get_untracked();
                            if can_swap_hops(&cur, idx, idx + 1, &concrete_down)
                                && let Some(next) = reorder_transit_hops(&cur, idx, idx + 1)
                            {
                                animate_next(true);
                                state.hops.set(next);
                            }
                        })
                        .into_element(),
                    ])
            });

            view()
                .w(px(TRAILING_COL_W))
                .flex_shrink(0.)
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(2.))
                .when_some(reorder_menu, |v, m| v.child(m))
                .child(remove_btn)
                .when_some(drag_handle, |v, h| v.child(h))
                .into_element()
        } else {
            view().w(px(TRAILING_COL_W)).flex_shrink(0.).into_element()
        };

        let row_view = view()
            .test_id(&format!("chain-hop-row-{idx}"))
            .w_full()
            .h(px(HOP_ROW_H))
            .flex_row()
            .items_center()
            .rounded(px(CONTROL_RADIUS))
            .translate_y(px(drag_offset_y))
            .when(is_dragging_this, |v| {
                v.bg(surface_alt()).scale(1.015).shadow_md()
            })
            .when(!is_dragging_this && drag_now.is_some(), |v| {
                v.transition().duration(160.).ease_out()
            })
            .child(
                view()
                    .w(px(TIMELINE_COL_W))
                    .flex_shrink(0.)
                    .items_center()
                    .justify_center()
                    .child(marker),
            )
            .child(
                text(role_label)
                    .w(px(ROLE_COL_W))
                    .flex_shrink(0.)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .child(view().flex_1().min_w(px(0.)).child(picker))
            .child(trailing);

        hop_rows = hop_rows.child(row_view);

        // Insert "+ 添加中转" right between the last transit row and the exit row.
        if idx + 2 == total_slots {
            let add_btn = button()
                .test_id("chain-add-transit-btn")
                .accessibility_label(ct.chain_add_transit)
                .disabled(!can_add_transit)
                .tooltip(icon_tooltip(if total_slots >= MAX_CHAIN_HOPS {
                    ct.chain_max_hops(MAX_CHAIN_HOPS)
                } else {
                    ct.chain_add_transit.to_owned()
                }))
                .on_press(move || {
                    animate_next(true);
                    let mut next = state.hops.get_untracked();
                    if next.len() < MAX_CHAIN_HOPS {
                        let insert_at = next.len() - 1;
                        next.insert(insert_at, String::new());
                        state.hops.set(next);
                        state.confirm_discard.set(false);
                        state.error.set(String::new());
                        state.error_hop.set(None);
                    }
                })
                .h(px(26.))
                .px_2()
                .ml(px(-8.))
                .rounded(px(CHIP_RADIUS))
                .flex_row()
                .items_center()
                .gap(px(5.))
                .text_color(if can_add_transit { accent() } else { muted() })
                .when(!can_add_transit, |b| b.opacity(DISABLED_OPACITY))
                .when(can_add_transit, |b| {
                    b.cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(hover_fill()))
                        .active(|s| s.opacity(PRESSED_OPACITY))
                })
                .child(symbol(
                    PLUS,
                    12.,
                    if can_add_transit { accent() } else { muted() },
                ))
                .child(
                    text(if total_slots >= MAX_CHAIN_HOPS {
                        ct.chain_max_hops(MAX_CHAIN_HOPS)
                    } else {
                        ct.chain_add_transit.to_owned()
                    })
                    .text_size(px(TEXT_SMALL))
                    .font_weight(weight_medium())
                    .number_of_lines(1),
                );

            hop_rows = hop_rows.child(
                view()
                    .w_full()
                    .h(px(ADD_ROW_H))
                    .flex_row()
                    .items_center()
                    .child(view().w(px(TIMELINE_COL_W + ROLE_COL_W)).flex_shrink(0.))
                    .child(add_btn),
            );
        }
    }

    let snapshot_save = snapshot.clone();
    let on_save = move || {
        if !can_interact {
            return;
        }
        let Some(mut l) = Lists::active() else {
            return;
        };
        let raw_name = state.name.get_untracked();
        let draft_hops = state.hops.get_untracked();
        match validate_chain_draft(&raw_name, &draft_hops, &l, editing, &snapshot_save) {
            Ok(chain) => {
                state.error.set(String::new());
                state.error_hop.set(None);
                state.confirm_discard.set(false);
                match editing.filter(|k| *k < l.chains.len()) {
                    Some(k) => {
                        let old = std::mem::replace(&mut l.chains[k], chain.clone());
                        if old.name != chain.name {
                            for r in &mut l.rules {
                                if r.target == old.name {
                                    r.target.clone_from(&chain.name);
                                }
                            }
                            for g in &mut l.groups {
                                for m in &mut g.members {
                                    if *m == old.name {
                                        m.clone_from(&chain.name);
                                    }
                                }
                            }
                            for other in &mut l.chains {
                                for hop in &mut other.hops {
                                    if *hop == old.name {
                                        hop.clone_from(&chain.name);
                                    }
                                }
                            }
                        }
                    }
                    None => l.chains.push(chain.clone()),
                }
                let status = session::status();
                state.pending_save.set(Some(PendingSave {
                    name: chain.name,
                    prev_result: status.library.result.clone(),
                    saw_busy: false,
                }));
                l.save();
            }
            Err(err) => {
                let msg = err.message();
                state.error.set(msg.clone());
                state.error_hop.set(err.hop_index());
                if err.is_name_error() {
                    name_ref.focus();
                    i.notify_field_warn("chain-name-field", &msg, true);
                } else {
                    i.notify_warn(&msg);
                }
            }
        }
    };

    let confirm_discard = state.confirm_discard.get();
    let footer = view()
        .border_t_1()
        .border_color(group_rule())
        .px_6()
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
                    text(ct.chain_unsaved_title)
                        .text_size(px(TEXT_SMALL))
                        .text_color(warn_color())
                        .font_weight(weight_medium()),
                )
                .into_element()
        } else {
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .tooltip(setting_tip(ct.chain_local_only_tip))
                .child(symbol(LOCK, 13., muted()))
                .child(
                    text(ct.chain_local_only)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .into_element()
        })
        .child(if confirm_discard {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(action(ct.chain_keep_editing, true, move || {
                    state.confirm_discard.set(false);
                }))
                .child(
                    button()
                        .test_id("chain-discard-confirm-btn")
                        .on_press(move || {
                            if state.opened_to_editor.get_untracked() {
                                state.reset_transient();
                                state.view.set(ChainView::List);
                                on_close();
                            } else {
                                state.return_to_list();
                            }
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
                            text(ct.chain_discard)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium()),
                        ),
                )
                .into_element()
        } else {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    button()
                        .test_id("chain-cancel-btn")
                        .disabled(saving)
                        .on_press(move || {
                            if state.is_dirty() {
                                state.confirm_discard.set(true);
                            } else if state.opened_to_editor.get_untracked() {
                                state.reset_transient();
                                state.view.set(ChainView::List);
                                on_close();
                            } else {
                                state.return_to_list();
                            }
                        })
                        .h(px(BTN_H))
                        .px_3()
                        .items_center()
                        .justify_center()
                        .rounded(px(CONTROL_RADIUS))
                        .text_color(muted())
                        .when(!saving, |b| {
                            b.cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(hover_fill()).text_color(ink()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        })
                        .child(
                            text(t().common.cancel)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium()),
                        ),
                )
                .child(
                    button()
                        .test_id("chain-save-btn")
                        .disabled(!can_interact)
                        .on_press(on_save)
                        .h(px(BTN_H))
                        .px(px(16.))
                        .items_center()
                        .justify_center()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(primary_fill())
                        .text_color(fixed(0xffffff))
                        .when(!can_interact, |b| b.opacity(DISABLED_OPACITY))
                        .when(can_interact, |b| {
                            b.cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.opacity(0.92))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        })
                        .child(
                            text(if saving {
                                ct.chain_saving
                            } else {
                                ct.chain_save
                            })
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium())
                            .number_of_lines(1),
                        ),
                )
                .into_element()
        });

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(240.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [10., 0.])
        });
    }
    view()
        .test_id("chains-editor-view")
        .key("chains-editor")
        .bind_motion(&enter)
        .child(header)
        .child(
            scroll().w_full().max_h(px(360.)).scrollbar(true).child(
                view()
                    .px_6()
                    .pb_4()
                    .gap_3()
                    .child(name_row)
                    .child(order_header)
                    .child(hop_rows)
                    .when(!err_text.is_empty(), |v| {
                        v.child(
                            text(err_text)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(danger_color()),
                        )
                    }),
            ),
        )
        .child(footer)
}

// ---------------------------------------------------------------------------
// Inline searchable hop selector popover
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn hop_selector_popover(
    state: ChainModalState,
    slot_idx: usize,
    current_val: String,
    placeholder: &'static str,
    allow_groups: bool,
    groups: std::rc::Rc<Vec<String>>,
    concrete: std::rc::Rc<Vec<String>>,
    snapshot: &clashlite::proxy::Snapshot,
    group_set: &HashSet<&str>,
    used_elsewhere: HashSet<String>,
    has_error: bool,
    enabled: bool,
) -> impl IntoElement {
    let ct = &t().custom;
    let open_picker = state.open_picker;
    let picker_query = state.picker_query;
    let picker_hi = state.picker_hi;
    let picker_avail = state.picker_avail;
    let is_open_here = move || open_picker.get() == Some(slot_idx);
    let search_ref = element_ref();
    let snap_arc = Arc::new(snapshot.clone());

    let is_group_val = !current_val.is_empty() && group_set.contains(current_val.as_str());
    let trigger_content = if current_val.is_empty() {
        view()
            .flex_1()
            .min_w(px(0.))
            .child(
                text(placeholder)
                    .text_size(px(TEXT_BODY_OR_SMALL))
                    .text_color(muted())
                    .number_of_lines(1),
            )
            .into_element()
    } else {
        let swap = motion();
        if !reduce_motion() {
            swap.entering(
                MotionSpec::new(KeyframeTiming::new(MOTION_CONTROL).easing(Easing::EaseOut))
                    .values(MotionChannel::Opacity, [0.4, 1.]),
            );
        }
        view()
            .flex_1()
            .min_w(px(0.))
            .flex_row()
            .items_center()
            .gap(px(8.))
            .bind_motion(&swap)
            .child(hop_badge_icon(&current_val, snapshot, group_set))
            .child(
                text(current_val.clone())
                    .text_size(px(TEXT_BODY_OR_SMALL))
                    .font_weight(weight_medium())
                    .text_color(ink())
                    .number_of_lines(1)
                    .flex_shrink(1.),
            )
            .when(is_group_val, |v| {
                v.child(
                    text("│")
                        .text_size(px(TEXT_CAPTION))
                        .text_color(edge())
                        .flex_shrink(0.),
                )
                .child(
                    text(ct.chain_group_kind)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .flex_shrink(0.),
                )
            })
            .into_element()
    };

    let trigger = button()
        .test_id(&format!("chain-hop-trigger-{slot_idx}"))
        .accessibility_label(if current_val.is_empty() {
            placeholder.to_owned()
        } else {
            current_val.clone()
        })
        .disabled(!enabled)
        .w_full()
        .h(px(36.))
        .px(px(6.))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(|s| s.bg(hover_fill()))
        .child(trigger_content)
        .child(
            view()
                .flex_shrink(0.)
                .transition()
                .duration(MOTION_MENU_IN)
                .ease_out()
                .rotate(move || {
                    Radians(if is_open_here() {
                        std::f32::consts::PI
                    } else {
                        0.
                    })
                })
                .child(symbol(
                    crate::ui::components::ARROW_DOWN,
                    13.,
                    if has_error { danger_color() } else { muted() },
                )),
        );

    let line_color = if has_error { danger_color() } else { edge() };

    let trigger_wrapped = view().w_full().child(trigger).child(
        view()
            .w_full()
            .h(px(1.))
            .bg(move || if is_open_here() { accent() } else { line_color })
            .transition_colors()
            .duration(150.),
    );

    fn build_flat(
        q: &str,
        allow_groups: bool,
        groups_r: &[String],
        concrete_r: &[String],
        snap: &clashlite::proxy::Snapshot,
        used: &HashSet<String>,
    ) -> Vec<String> {
        let ql = q.trim().to_lowercase();
        let mut out = Vec::new();
        if allow_groups {
            for g in groups_r {
                if !used.contains(g) && candidate_matches_query(g, None, &ql) {
                    out.push(g.clone());
                }
            }
        }
        for n in concrete_r {
            let proto = snap.nodes.get(n).map(|m| m.kind.as_str());
            if !used.contains(n) && candidate_matches_query(n, proto, &ql) {
                out.push(n.clone());
            }
        }
        out
    }

    // Keyboard navigation while this selector popover is open.
    let groups_k = groups.clone();
    let concrete_k = concrete.clone();
    let snap_k = snap_arc.clone();
    let used_k = used_elsewhere.clone();
    effect(move || {
        if open_picker.get() != Some(slot_idx) {
            return;
        }
        let g_d = groups_k.clone();
        let c_d = concrete_k.clone();
        let s_d = snap_k.clone();
        let u_d = used_k.clone();
        on_key_with(
            "down",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat = build_flat(
                    &picker_query.get_untracked(),
                    allow_groups,
                    &g_d,
                    &c_d,
                    &s_d,
                    &u_d,
                );
                if !flat.is_empty() {
                    let next = match picker_hi.get_untracked() {
                        Some(cur) => (cur + 1) % flat.len(),
                        None => 0,
                    };
                    picker_hi.set(Some(next));
                }
            },
        );

        let g_u = groups_k.clone();
        let c_u = concrete_k.clone();
        let s_u = snap_k.clone();
        let u_u = used_k.clone();
        on_key_with(
            "up",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat = build_flat(
                    &picker_query.get_untracked(),
                    allow_groups,
                    &g_u,
                    &c_u,
                    &s_u,
                    &u_u,
                );
                if !flat.is_empty() {
                    let next = match picker_hi.get_untracked() {
                        Some(0) | None => flat.len() - 1,
                        Some(cur) => cur - 1,
                    };
                    picker_hi.set(Some(next));
                }
            },
        );

        let g_e = groups_k.clone();
        let c_e = concrete_k.clone();
        let s_e = snap_k.clone();
        let u_e = used_k.clone();
        on_key_with(
            "enter",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat = build_flat(
                    &picker_query.get_untracked(),
                    allow_groups,
                    &g_e,
                    &c_e,
                    &s_e,
                    &u_e,
                );
                if let Some(pick) = picker_hi
                    .get_untracked()
                    .and_then(|idx| flat.get(idx))
                    .or_else(|| flat.first())
                {
                    let mut next = state.hops.get_untracked();
                    if slot_idx < next.len() {
                        next[slot_idx] = pick.clone();
                        state.hops.set(next);
                        state.confirm_discard.set(false);
                        if state.error_hop.get_untracked() == Some(slot_idx) {
                            state.error.set(String::new());
                            state.error_hop.set(None);
                        }
                    }
                    open_picker.set(None);
                    picker_query.set(String::new());
                    picker_hi.set(None);
                }
            },
        );
    });

    let search_placeholder = if allow_groups {
        ct.chain_search_nodes
    } else {
        ct.chain_search_concrete
    };
    let no_match_label = ct.chain_no_match;
    let group_header = ct.chain_group_kind;
    let node_header = t().targets.node;
    let used_label = ct.chain_pick_used;

    nsh_base::popover()
        .open(move || Some(open_picker.get() == Some(slot_idx)))
        .on_open_change(move |ev: &nsh_base::PopoverEvent| {
            if let nsh_base::PopoverEvent::OpenChange(open, _) = *ev {
                if open {
                    open_picker.set(Some(slot_idx));
                } else if open_picker.get_untracked() == Some(slot_idx) {
                    open_picker.set(None);
                    picker_query.set(String::new());
                    picker_hi.set(None);
                }
            }
        })
        .on_open(move || {
            picker_hi.set(None);
            search_ref.focus();
        })
        .on_position(move |ev: &nsh_base::PopoverEvent| {
            if let nsh_base::PopoverEvent::Position(_, _, available) = *ev {
                let prev = picker_avail.get_untracked();
                let next = (available.width.0, available.height.0);
                if (next.0 - prev.0).abs() >= 8. || (next.1 - prev.1).abs() >= 8. {
                    picker_avail.set(next);
                }
            }
        })
        .placement(nsh_core::overlay::Placement::Bottom)
        .align(nsh_core::overlay::Align::Start)
        .offset(px(4.))
        .margin(px(8.))
        .close_on_escape(true)
        .close_on_press_outside(true)
        .popup_style(|s| menu_popup_style(s, SELECTOR_POPOVER_MIN_W, CARD_RADIUS, 10., false))
        .popup_starting_style(|s| menu_starting_style(s, false))
        .popup_ending_style(|s| menu_ending_style(s, false))
        .trigger(trigger_wrapped)
        .child(dynamic(move || {
            let (avail_w, avail_h) = picker_avail.get();
            let pop_w = if avail_w > 0. {
                (avail_w - 24.).clamp(SELECTOR_POPOVER_MIN_W, SELECTOR_POPOVER_MAX_W)
            } else {
                340.
            };
            let list_h = if avail_h > 0. {
                (avail_h - 68.).clamp(120., SELECTOR_LIST_MAX_H)
            } else {
                SELECTOR_LIST_MAX_H
            };
            let q = picker_query.get();
            let ql = q.trim().to_lowercase();
            let hi = picker_hi.get();

            let search_bar = view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .h(px(BTN_H))
                .px(px(10.))
                .rounded(px(CONTROL_RADIUS))
                .bg(control())
                .border_1()
                .border_color(edge())
                .child(symbol(SEARCH, 13., muted()))
                .child(
                    nsh_base::input()
                        .test_id(&format!("chain-hop-search-{slot_idx}"))
                        .element_ref(&search_ref)
                        .value(move || picker_query.get())
                        .placeholder(search_placeholder)
                        .on_change(move |s: &str| {
                            picker_query.set(s.to_owned());
                            picker_hi.set(if s.trim().is_empty() { None } else { Some(0) });
                        })
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(BTN_H))
                        .text_size(px(TEXT_SMALL))
                        .text_color(ink()),
                )
                .when(!q.is_empty(), |v| {
                    v.child(
                        button()
                            .accessibility_label(t().common.clear)
                            .on_press(move || {
                                picker_query.set(String::new());
                                picker_hi.set(None);
                                search_ref.focus();
                            })
                            .w(px(18.))
                            .h(px(18.))
                            .rounded(px(4.))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(symbol(WIN_CLOSE, 11., muted())),
                    )
                });

            let matched_groups: Vec<&String> = if allow_groups {
                groups
                    .iter()
                    .filter(|g| candidate_matches_query(g, None, &ql))
                    .collect()
            } else {
                Vec::new()
            };
            let matched_nodes: Vec<&String> = concrete
                .iter()
                .filter(|n| {
                    let proto = snap_arc.nodes.get(*n).map(|m| m.kind.as_str());
                    candidate_matches_query(n, proto, &ql)
                })
                .collect();

            let mut list_body = view().gap(px(2.));
            let mut selectable_idx = 0usize;
            if matched_groups.is_empty() && matched_nodes.is_empty() {
                list_body = list_body.child(
                    view().py(px(24.)).items_center().justify_center().child(
                        text(no_match_label)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
                );
            } else {
                if !matched_groups.is_empty() {
                    list_body = list_body.child(
                        text(group_header)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .px(px(8.))
                            .pt(px(4.))
                            .pb(px(2.)),
                    );
                    for g in &matched_groups {
                        let is_sel = current_val == **g;
                        let is_used = used_elsewhere.contains(*g);
                        let is_hi = !is_used && hi == Some(selectable_idx);
                        if !is_used {
                            selectable_idx += 1;
                        }
                        let pick_val = (*g).clone();
                        list_body = list_body.child(selector_item_row(
                            state, slot_idx, pick_val, true, None, None, is_sel, is_used, is_hi,
                            used_label,
                        ));
                    }
                }
                if !matched_nodes.is_empty() {
                    if !matched_groups.is_empty() {
                        list_body =
                            list_body.child(view().my(px(4.)).h(px(1.)).w_full().bg(group_rule()));
                    }
                    list_body = list_body.child(
                        text(node_header)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .px(px(8.))
                            .pt(px(4.))
                            .pb(px(2.)),
                    );
                    for n in &matched_nodes {
                        let meta = snap_arc.nodes.get(*n);
                        let proto = meta
                            .map(|m| m.kind.as_str())
                            .filter(|p| !p.is_empty() && *p != "—");
                        let ms = meta.and_then(|m| m.delay);
                        let is_sel = current_val == **n;
                        let is_used = used_elsewhere.contains(*n);
                        let is_hi = !is_used && hi == Some(selectable_idx);
                        if !is_used {
                            selectable_idx += 1;
                        }
                        let pick_val = (*n).clone();
                        list_body = list_body.child(selector_item_row(
                            state,
                            slot_idx,
                            pick_val,
                            false,
                            proto.map(str::to_owned),
                            ms,
                            is_sel,
                            is_used,
                            is_hi,
                            used_label,
                        ));
                    }
                }
            }

            view()
                .test_id(&format!("chain-hop-popover-{slot_idx}"))
                .w(px(pop_w - 20.))
                .gap(px(8.))
                .child(search_bar)
                .child(
                    scroll()
                        .w_full()
                        .max_h(px(list_h))
                        .scrollbar(true)
                        .child(list_body),
                )
        }))
}

const TEXT_BODY_OR_SMALL: f32 = 13.25;

#[allow(clippy::too_many_arguments)]
fn selector_item_row(
    state: ChainModalState,
    slot_idx: usize,
    name: String,
    is_group: bool,
    proto: Option<String>,
    delay_ms: Option<u64>,
    selected: bool,
    disabled_used: bool,
    highlighted: bool,
    used_label: &'static str,
) -> impl IntoElement {
    let icon = if is_group {
        view()
            .w(px(16.))
            .h(px(16.))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(symbol(LAYERS, 14., muted()))
            .into_element()
    } else {
        let code = node_region(&name, proto.as_deref()).unwrap_or_default();
        flag_badge(&code).into_element()
    };

    let hover = hover_fill();
    let sel_bg = selected_fill();
    let sel_edge = selected_edge();
    let tip_name = name.clone();
    let pick_name = name.clone();

    button()
        .test_id(&format!("chain-hop-option-{slot_idx}-{name}"))
        .disabled(disabled_used)
        .on_press(move || {
            let mut next = state.hops.get_untracked();
            if slot_idx < next.len() {
                next[slot_idx] = pick_name.clone();
                state.hops.set(next);
                state.confirm_discard.set(false);
                if state.error_hop.get_untracked() == Some(slot_idx) {
                    state.error.set(String::new());
                    state.error_hop.set(None);
                }
            }
            state.open_picker.set(None);
            state.picker_query.set(String::new());
            state.picker_hi.set(None);
        })
        .w_full()
        .h(px(32.))
        .px(px(8.))
        .rounded(px(CHIP_RADIUS))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .tooltip(icon_tooltip(tip_name))
        .bg(if selected {
            sel_bg
        } else if highlighted {
            hover
        } else {
            nsh_core::prelude::rgba(0).into()
        })
        .when(highlighted && !selected, |b| {
            b.border_1().border_color(sel_edge)
        })
        .when(disabled_used, |b| b.opacity(0.45))
        .when(!disabled_used, |b| {
            b.cursor_pointer()
                .transition_colors()
                .duration(MOTION_TAP)
                .hover(move |s| if !selected { s.bg(hover) } else { s })
        })
        .child(icon)
        .child(
            text(name)
                .flex_1()
                .min_w(px(0.))
                .text_size(px(TEXT_SMALL))
                .font_weight(if selected {
                    weight_medium()
                } else {
                    nsh_core::element::FontWeight::NORMAL
                })
                .text_color(if selected { accent() } else { ink() })
                .number_of_lines(1),
        )
        .when_some(proto, |v, p| {
            v.child(
                text(p)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted())
                    .flex_shrink(0.),
            )
        })
        .when_some(delay_ms.filter(|_| !disabled_used), |v, ms| {
            v.child(if ms > 0 {
                text(format!("{ms}ms"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(latency(ms))
                    .tabular_nums()
                    .flex_shrink(0.)
            } else {
                text("—")
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color())
                    .flex_shrink(0.)
            })
        })
        .when(disabled_used, |v| {
            v.child(
                text(used_label)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted())
                    .flex_shrink(0.),
            )
        })
        .when(selected && !disabled_used, |v| {
            v.child(symbol(crate::ui::components::CHECK, 13., accent()))
        })
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::proxy::{Group as ProxyGroup, Node, Snapshot};
    use clashlite::routing::{Custom, Group as CustomGroup};

    fn sample_lists() -> Lists {
        Lists {
            id: 1,
            rules: vec![Custom {
                kind: "DOMAIN".into(),
                value: "example.com".into(),
                target: "Tokyo".into(),
            }],
            rule_sets: vec![],
            groups: vec![CustomGroup {
                name: "MyGroup".into(),
                kind: "select".into(),
                members: vec!["HK-01".into(), "Tokyo".into()],
                url: String::new(),
                interval: 300,
            }],
            chains: vec![
                Chain {
                    name: "Tokyo".into(),
                    hops: vec!["Auto".into(), "SG-01".into(), "JP-02".into()],
                },
                Chain {
                    name: "US-Exit".into(),
                    hops: vec!["HK-01".into(), "US-01".into()],
                },
            ],
        }
    }

    fn sample_snapshot() -> Snapshot {
        let mut nodes = std::collections::BTreeMap::new();
        for name in ["HK-01", "SG-01", "JP-02", "US-01", "TW-01"] {
            nodes.insert(
                name.to_owned(),
                Node {
                    kind: "Shadowsocks".into(),
                    udp: true,
                    delay: Some(80),
                },
            );
        }
        Snapshot {
            groups: vec![ProxyGroup {
                name: "Auto".into(),
                kind: "URLTest".into(),
                now: "SG-01".into(),
                fixed: false,
                members: vec!["HK-01".into(), "SG-01".into(), "JP-02".into()],
            }],
            nodes,
            ..Default::default()
        }
    }

    #[test]
    fn validation_catches_name_hops_duplicates_groups_and_cycles() {
        let lists = sample_lists();
        let snap = sample_snapshot();

        assert_eq!(
            validate_chain_draft("", &["HK-01".into(), "JP-02".into()], &lists, None, &snap),
            Err(ChainValidationError::NameEmpty)
        );
        assert_eq!(
            validate_chain_draft(
                "Tokyo",
                &["HK-01".into(), "JP-02".into()],
                &lists,
                None,
                &snap
            ),
            Err(ChainValidationError::NameConflict)
        );
        assert_eq!(
            validate_chain_draft(
                "HK-01",
                &["SG-01".into(), "JP-02".into()],
                &lists,
                None,
                &snap
            ),
            Err(ChainValidationError::NameConflict)
        );
        assert_eq!(
            validate_chain_draft(
                "Auto",
                &["SG-01".into(), "JP-02".into()],
                &lists,
                None,
                &snap
            ),
            Err(ChainValidationError::NameConflict)
        );
        // Editing an existing chain may keep its own name.
        assert!(
            validate_chain_draft(
                "Tokyo",
                &["Auto".into(), "SG-01".into(), "JP-02".into()],
                &lists,
                Some(0),
                &snap
            )
            .is_ok()
        );
        // Empty slot, duplicate hop, non-concrete later hop.
        assert_eq!(
            validate_chain_draft("New", &["Auto".into(), "".into()], &lists, None, &snap),
            Err(ChainValidationError::EmptyHop(1))
        );
        assert_eq!(
            validate_chain_draft(
                "New",
                &["HK-01".into(), "HK-01".into()],
                &lists,
                None,
                &snap
            ),
            Err(ChainValidationError::DuplicateHop(1))
        );
        assert_eq!(
            validate_chain_draft("New", &["HK-01".into(), "Auto".into()], &lists, None, &snap),
            Err(ChainValidationError::NonConcreteHop(1))
        );
        // Cycle: editing Tokyo so its entry is MyGroup, which already contains Tokyo.
        assert_eq!(
            validate_chain_draft(
                "Tokyo",
                &["MyGroup".into(), "JP-02".into()],
                &lists,
                Some(0),
                &snap
            ),
            Err(ChainValidationError::Cycle(0))
        );
        // Too many hops (> 8).
        let nine: Vec<String> = (0..9).map(|i| format!("N{i}")).collect();
        assert_eq!(
            validate_chain_draft("TooLong", &nine, &lists, None, &snap),
            Err(ChainValidationError::TooManyHops)
        );
    }

    #[test]
    fn copy_name_and_reference_counts_are_accurate() {
        let lists = sample_lists();
        let mut existing = HashSet::new();
        existing.insert("Tokyo".into());
        let first = suggest_copy_name("Tokyo", &existing, "副本");
        assert_eq!(first, "Tokyo 副本");
        existing.insert(first);
        let second = suggest_copy_name("Tokyo", &existing, "副本");
        assert_eq!(second, "Tokyo 副本 2");

        let refs = chain_references("Tokyo", &lists, Some(0));
        assert_eq!(refs.rules, 1);
        assert_eq!(refs.groups, 1);
        assert_eq!(refs.chains, 0);
        assert!(refs.any());
    }

    #[test]
    fn drag_reorder_and_sibling_offsets_keep_entry_and_exit_fixed() {
        let hops: Vec<String> = ["Auto", "SG-01", "TW-01", "HK-01", "JP-02"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            reorder_transit_hops(&hops, 1, 3),
            Some(
                ["Auto", "TW-01", "HK-01", "SG-01", "JP-02"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            )
        );
        // Cannot drag entry (0) or exit (len-1).
        assert_eq!(reorder_transit_hops(&hops, 0, 2), None);
        assert_eq!(reorder_transit_hops(&hops, 2, 4), None);
        assert_eq!(compute_drag_target(1, 999., hops.len()), 3);
        assert_eq!(compute_drag_target(3, -999., hops.len()), 1);

        let drag = DragState {
            from: 1,
            target: 3,
            delta_y: HOP_ROW_H * 2.,
        };
        assert_eq!(drag_sibling_offset(1, drag), HOP_ROW_H * 2.);
        assert_eq!(drag_sibling_offset(2, drag), -HOP_ROW_H);
        assert_eq!(drag_sibling_offset(3, drag), -HOP_ROW_H);
        assert_eq!(drag_sibling_offset(0, drag), 0.);
        assert_eq!(drag_sibling_offset(4, drag), 0.);
    }

    #[test]
    fn route_animation_timeline_and_drawing_are_well_formed() {
        let start = route_frame(0.0);
        assert_eq!(start.ring_alpha, 0.0);
        assert_eq!(start.arc_progress, 0.0);
        assert_eq!(start.pin_alpha, 0.0);

        let mid = route_frame(0.5);
        assert!(mid.ring_alpha > 0.99);
        assert!(mid.arc_progress > 0.0 && mid.arc_progress < 1.0);
        assert!(mid.plane_alpha > 0.5);
        assert!(mid.plane_u > 0.1 && mid.plane_u < PLANE_REST_U);

        let end = route_frame(1.0);
        assert_eq!(end.ring_alpha, 1.0);
        assert_eq!(end.arc_progress, 1.0);
        assert!((end.plane_u - PLANE_REST_U).abs() < 0.001);
        assert_eq!(end.pin_alpha, 1.0);
        assert_eq!(end.ripple_alpha, 0.0);

        let drawing = route_drawing(1.0, 0x53a6ff, 0x38c99b, 0x1d1f23);
        assert!(!drawing.ops.is_empty());
    }
}
