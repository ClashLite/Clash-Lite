//! Proxy chain management modal (Empty, Editor, and List states).
//! Uses a flat dropdown list (`entry -> [transit...] -> exit`) backed by
//! `routing.rs` `dialer-proxy` chain expansion — no drag sorting or canvas
//! route animation.

use super::{Lists, chain_candidates};
use crate::ui::components::{
    BTN_H, CONTROL_RADIUS, DISABLED_OPACITY, LAYERS, LOCK, MINUS, MORE_HORIZONTAL, MOTION_FAST,
    PLUS, PRESSED_OPACITY, PRESSED_SCALE, TEXT_CAPTION, TEXT_SMALL, WIN_CLOSE, accent, action,
    cached_svg, compact, danger_color, dropdown, edge, fixed, group_rule, hover_fill, icon_tooltip,
    ink, menu_ending_style, menu_item, menu_popup_style, menu_separator, menu_starting_style,
    muted, primary_fill, selected_fill, setting_tip, surface, symbol, warn_color, weight_medium,
    weight_semibold, with_alpha,
};
use crate::ui::feedback;
use crate::ui::flags::flag_badge;
use crate::ui::regions::node_region;
use crate::ui::{Inputs, Phase, latency, session, t};
use clashlite::routing::editor::{ChainValidationError, Definitions};
use clashlite::routing::{Chain, MAX_CHAIN_HOPS};
use clashlite::service::Message;
use nsh_base::button;
use nsh_core::prelude::*;
use std::collections::HashSet;
use std::time::Duration;

const MODAL_MAX_W: f32 = 576.;

/// Which view inside the single chains modal is currently active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum ChainView {
    List,
    Editor { editing: Option<usize> },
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
    name: Signal<String>,
    /// Draft hops: always length >= 2 (`[0]` = entry, `[1..len-1]` = transit, `[len-1]` = exit).
    hops: Signal<Vec<String>>,
    initial_name: Signal<String>,
    initial_hops: Signal<Vec<String>>,
    error: Signal<String>,
    error_hop: Signal<Option<usize>>,
    confirm_discard: Signal<bool>,
    confirm_delete: Signal<Option<usize>>,
    highlight_name: Signal<Option<String>>,
    pending_save: Signal<Option<PendingSave>>,
    name_focused: Signal<bool>,
    opened_to_editor: Signal<bool>,
}

impl ChainModalState {
    pub(in crate::ui) fn new() -> Self {
        Self {
            view: signal(ChainView::List),
            name: signal(String::new()),
            hops: signal(vec![String::new(), String::new()]),
            initial_name: signal(String::new()),
            initial_hops: signal(vec![String::new(), String::new()]),
            error: signal(String::new()),
            error_hop: signal(None),
            confirm_discard: signal(false),
            confirm_delete: signal(None),
            highlight_name: signal(None),
            pending_save: signal(None),
            name_focused: signal(false),
            opened_to_editor: signal(false),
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
        self.initial_name.set(String::new());
        self.initial_hops.set(vec![String::new(), String::new()]);
    }

    fn open_editor_with(self, editing: Option<usize>, name: String, hops: Vec<String>) {
        self.name.set(name.clone());
        self.hops.set(hops.clone());
        self.initial_name.set(name);
        self.initial_hops.set(hops);
        self.error.set(String::new());
        self.error_hop.set(None);
        self.confirm_discard.set(false);
        self.confirm_delete.set(None);
        self.pending_save.set(None);
        self.view.set(ChainView::Editor { editing });
    }

    fn return_to_list(self) {
        self.error.set(String::new());
        self.error_hop.set(None);
        self.confirm_discard.set(false);
        self.pending_save.set(None);
        self.view.set(ChainView::List);
    }

    fn reset_transient(self) {
        self.confirm_discard.set(false);
        self.confirm_delete.set(None);
        self.error.set(String::new());
        self.error_hop.set(None);
        self.pending_save.set(None);
        self.opened_to_editor.set(false);
    }
}

pub(super) fn suggest_copy_name(base: &str, existing: &HashSet<String>, suffix: &str) -> String {
    crate::ui_shared::custom::suggest_copy_name(base, existing, suffix)
}

/// Validates a draft chain against all repository routing rules.
pub(super) fn validate_chain_draft(
    raw_name: &str,
    hops: &[String],
    lists: &Lists,
    editing_idx: Option<usize>,
    snapshot: &clashlite::proxy::Snapshot,
) -> Result<Chain, ChainValidationError> {
    clashlite::routing::editor::validate_chain_draft(
        raw_name,
        hops,
        &Definitions {
            groups: &lists.groups,
            chains: &lists.chains,
        },
        editing_idx,
        snapshot,
    )
}

/// Builds a compact path display summary for the list view when a chain has >= 5 hops.
pub(super) fn is_compact_path(hops: &[String]) -> bool {
    hops.len() >= 5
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

fn empty_view(
    state: ChainModalState,
    ready: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    view()
        .test_id("chains-empty-view")
        .key("chains-empty")
        .p_6()
        .gap_4()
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
                .py_4()
                .gap_4()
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

fn request_close_modal(state: ChainModalState, close_outer: impl Fn() + Copy + 'static) {
    if matches!(state.view.get_untracked(), ChainView::Editor { .. })
        && state.is_dirty()
        && !state.confirm_discard.get_untracked()
    {
        state.confirm_discard.set(true);
        return;
    }
    if state.confirm_delete.get_untracked().is_some() {
        state.confirm_delete.set(None);
        return;
    }
    state.reset_transient();
    state.view.set(ChainView::List);
    close_outer();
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

    let on_close = move || request_close_modal(state, close_outer);

    let panel_body = dynamic(move || {
        let _ = i.locale_rev.get();
        let _ = i.proxy_rev.get();
        let s = session::status();
        let ready = !s.library.busy;
        let running = s.phase == Phase::Running;
        let Some(lists) = Lists::active() else {
            return view().into_element();
        };
        let snapshot = session::groups().unwrap_or_default();

        match state.view.get() {
            ChainView::List if lists.chains.is_empty() => {
                empty_view(state, ready, on_close).into_element()
            }
            ChainView::List => {
                list_view(i, state, lists, &snapshot, ready, running, on_close).into_element()
            }
            ChainView::Editor { editing } => {
                editor_view(i, state, lists, &snapshot, editing, ready, on_close).into_element()
            }
        }
    });

    let backdrop = view()
        .absolute()
        .inset_0()
        .bg(nsh_core::prelude::rgba(0x00000078))
        .test_id("modal-backdrop")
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

mod list;
use list::list_view;
mod editor;
use editor::editor_view;
#[cfg(test)]
mod tests;
