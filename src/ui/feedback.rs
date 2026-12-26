//! Shared control-level feedback helpers backing the `design.md` notification
//! and control-motion matrix across all pages:
//! - Invalid field focus, warning border, soft outer ring, and 260ms shake.
//! - Copy button icon swap (fade out -> check -> hold -> fade back).
//! - Explicit save/apply button busy/confirmed state ("已保存" for 1.2s).
//! - Row add-expand/flash, duplicate-locate highlight, and delete-collapse.
//! - Switch rollback red ring pulse on failure.
//! - Retry/permission one-shot gentle emphasis pulse.

use super::components::{
    CHECK, CONTROL_RADIUS, DISABLED_OPACITY, LOADER, MOTION_FAST, PRESSED_OPACITY, PRESSED_SCALE,
    TEXT_SMALL, control, edge, hover_fill, ink, mint, muted, on_primary, primary_fill, symbol,
    tone,
};
use super::toast::{shake_duration, shake_offset_x};
use clashlite::preferences::Page;
use nsh_core::prelude::*;
use std::time::{Duration, Instant};

pub(super) const COPY_HOLD_MS: u64 = 1000;
pub(super) const SAVE_CONFIRMED_MS: u64 = 1200;
pub(super) const ROW_ADD_FLASH_MS: u64 = 700;
pub(super) const ROW_HIGHLIGHT_MS: u64 = 1200;
pub(super) const SWITCH_ERROR_MS: u64 = 450;
pub(super) const EMPHASIS_PULSE_MS: u64 = 800;

/// Active warning highlight/shake state for a single form control.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FieldAlert {
    pub target: String,
    pub page: Page,
    pub seq: u64,
    pub shake_seq: u64,
    /// `true` while the outer yellow ring should remain visible (tracks toast lifetime).
    pub ring_active: bool,
}

/// Shared signal bundle for control-level transient feedback inside one window.
#[derive(Clone, Copy)]
pub(super) struct ControlFeedback {
    owner: Owner,
    /// Currently highlighted / shaking field target.
    pub field: Signal<Option<FieldAlert>>,
    pub field_shake_x: Signal<f32>,
    /// Key of the copy button currently showing a confirmed checkmark.
    pub copied: Signal<Option<(String, u64)>>,
    /// Key of an explicit save button currently showing `Saved` (value = seq).
    pub saved: Signal<Option<(String, u64)>>,
    /// Key of a recently added row (`"lib:<id>"`, `"rule:<idx>"`) showing soft green flash.
    pub added_row: Signal<Option<(String, u64)>>,
    /// Key of an existing/duplicate row showing soft yellow highlight.
    pub highlighted_row: Signal<Option<(String, u64)>>,
    /// Key of a switch that just failed to apply (soft red outer ring).
    pub switch_error: Signal<Option<(String, u64)>>,
    /// Key of a retry / authorization / permission control pulsing once.
    pub emphasized: Signal<Option<(String, u64)>>,
    seq: Signal<u64>,
}

impl ControlFeedback {
    pub fn new(owner: Owner) -> Self {
        Self {
            owner,
            field: signal(None),
            field_shake_x: signal(0.),
            copied: signal(None),
            saved: signal(None),
            added_row: signal(None),
            highlighted_row: signal(None),
            switch_error: signal(None),
            emphasized: signal(None),
            seq: signal(0),
        }
    }

    fn next_seq(self) -> u64 {
        let next = self.seq.get_untracked().wrapping_add(1).max(1);
        self.seq.set(next);
        next
    }

    /// Triggers yellow border + soft outer ring + optional single 260ms shake.
    /// Repeating the same active field target refreshes the ring without re-shaking.
    pub fn trigger_field_warn(self, target: &str, page: Page, shake: bool) {
        let current = self.field.get_untracked();
        let same_active = current
            .as_ref()
            .is_some_and(|a| a.target == target && a.page == page && a.ring_active);
        if same_active {
            return;
        }
        let seq = self.next_seq();
        let shake_seq = if shake { seq } else { 0 };
        self.field.set(Some(FieldAlert {
            target: target.to_owned(),
            page,
            seq,
            shake_seq,
            ring_active: true,
        }));
        if shake && !reduce_motion() {
            let start = Instant::now();
            let total = shake_duration().as_secs_f32();
            let field = self.field;
            let shake_x = self.field_shake_x;
            fn step(
                owner: Owner,
                field: Signal<Option<FieldAlert>>,
                shake_x: Signal<f32>,
                shake_seq: u64,
                start: Instant,
                total: f32,
            ) {
                owner.run(|| {
                    request_animation_frame(move |_| {
                        let still_active = field
                            .get_untracked()
                            .is_some_and(|a| a.shake_seq == shake_seq && a.ring_active);
                        if !still_active {
                            shake_x.set(0.);
                            return;
                        }
                        let t = start.elapsed().as_secs_f32() / total;
                        if t >= 1. {
                            shake_x.set(0.);
                        } else {
                            shake_x.set(shake_offset_x(t, false));
                            step(owner, field, shake_x, shake_seq, start, total);
                        }
                    });
                });
            }
            self.field_shake_x.set(shake_offset_x(0.01, false));
            step(self.owner, field, shake_x, shake_seq, start, total);
        } else {
            self.field_shake_x.set(0.);
        }
    }

    /// Ends the field warning highlight and stops any running shake.
    pub fn clear_field(self, target: &str) {
        if self
            .field
            .get_untracked()
            .is_some_and(|a| a.target == target)
        {
            self.field.set(None);
            self.field_shake_x.set(0.);
        }
    }

    /// Called when navigating to a different page so stale field animations stop.
    pub fn on_page_change(self, page: Page) {
        if self.field.get_untracked().is_some_and(|a| a.page != page) {
            self.field.set(None);
            self.field_shake_x.set(0.);
        }
    }

    pub fn is_field_warn(self, target: &str) -> bool {
        self.field
            .get()
            .is_some_and(|a| a.target == target && a.ring_active)
    }

    pub fn field_offset_x(self, target: &str) -> f32 {
        if self
            .field
            .get()
            .is_some_and(|a| a.target == target && a.ring_active)
        {
            self.field_shake_x.get()
        } else {
            0.
        }
    }

    fn set_timed(self, slot: Signal<Option<(String, u64)>>, key: &str, duration_ms: u64) {
        let seq = self.next_seq();
        let key_owned = key.to_owned();
        slot.set(Some((key_owned, seq)));
        self.owner.run(|| {
            set_timeout(Duration::from_millis(duration_ms), move || {
                if slot.get_untracked().is_some_and(|(_, s)| s == seq) {
                    slot.set(None);
                }
            });
        });
    }

    /// Marks a copy control as freshly copied; repeat clicks extend hold without replay.
    pub fn mark_copied(self, key: &str) {
        self.set_timed(self.copied, key, COPY_HOLD_MS);
    }

    pub fn is_copied(self, key: &str) -> bool {
        self.copied.get().is_some_and(|(k, _)| k == key)
    }

    /// Marks an explicit save button as confirmed (`已保存`) for 1.2s.
    pub fn mark_saved(self, key: &str) {
        self.set_timed(self.saved, key, SAVE_CONFIRMED_MS);
    }

    pub fn clear_saved(self, key: &str) {
        if self.saved.get_untracked().is_some_and(|(k, _)| k == key) {
            self.saved.set(None);
        }
    }

    pub fn is_saved(self, key: &str) -> bool {
        self.saved.get().is_some_and(|(k, _)| k == key)
    }

    /// Flashes a newly inserted row with a soft green tint fading out over 700ms.
    pub fn flash_added_row(self, key: &str) {
        self.set_timed(self.added_row, key, ROW_ADD_FLASH_MS);
    }

    pub fn is_added_row(self, key: &str) -> bool {
        self.added_row.get().is_some_and(|(k, _)| k == key)
    }

    /// Highlights an existing/duplicate row with a soft yellow tint for 1.2s.
    pub fn highlight_row(self, key: &str) {
        self.set_timed(self.highlighted_row, key, ROW_HIGHLIGHT_MS);
    }

    pub fn is_highlighted_row(self, key: &str) -> bool {
        self.highlighted_row.get().is_some_and(|(k, _)| k == key)
    }

    /// Shows a one-shot 450ms soft red ring on a switch whose state change failed.
    pub fn pulse_switch_error(self, key: &str) {
        self.set_timed(self.switch_error, key, SWITCH_ERROR_MS);
    }

    pub fn is_switch_error(self, key: &str) -> bool {
        self.switch_error.get().is_some_and(|(k, _)| k == key)
    }

    /// Gently emphasizes a retry or permission/auth entry once for 800ms.
    pub fn pulse_emphasis(self, key: &str) {
        self.set_timed(self.emphasized, key, EMPHASIS_PULSE_MS);
    }

    pub fn is_emphasized(self, key: &str) -> bool {
        self.emphasized.get().is_some_and(|(k, _)| k == key)
    }
}

/// Reusable warning border & outer ring color matching `design.md`.
pub(super) fn warn_ring_border() -> AdaptiveColor {
    AdaptiveColor::rgb(0xF2B617, 0xF2B617)
}

pub(super) fn warn_ring_halo() -> AdaptiveColor {
    AdaptiveColor::rgb(0xF2B617, 0xF2B617).opacity(0.17)
}

pub(super) fn error_ring_halo() -> AdaptiveColor {
    AdaptiveColor::rgb(0xE15150, 0xEF6564).opacity(0.20)
}

pub(super) fn added_row_tint() -> AdaptiveColor {
    AdaptiveColor::rgb(0x11956C, 0x22B587).opacity(0.12)
}

pub(super) fn highlight_row_tint() -> AdaptiveColor {
    AdaptiveColor::rgb(0xF2B617, 0xF2B617).opacity(0.18)
}

pub(super) fn emphasis_halo() -> AdaptiveColor {
    super::components::accent().opacity(0.24)
}

/// Icon swap child for copy buttons: displays `CHECK` in success green while
/// `copied` is true, otherwise `base_icon` in `base_color`.
pub(super) fn copy_glyph(
    base_icon: &'static str,
    size: f32,
    base_color: AdaptiveColor,
    copied: bool,
) -> impl IntoElement {
    let icon = if copied { CHECK } else { base_icon };
    let color = if copied { mint() } else { base_color };
    view()
        .w(px(size))
        .h(px(size))
        .items_center()
        .justify_center()
        .transition()
        .duration(120.)
        .child(symbol(icon, size, color))
}

/// Explicit save/apply action button that locks its minimum width, shows a
/// spinner while `busy`, and shows check + "已保存" for 1.2s after confirmation.
#[allow(clippy::too_many_arguments)]
pub(super) fn save_feedback_button(
    label: &str,
    saved_label: &str,
    enabled: bool,
    busy: bool,
    saved: bool,
    min_width: f32,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let success_bg = AdaptiveColor::rgb(0x11956C, 0x1B9C73);
    let fill = if saved {
        success_bg
    } else if enabled {
        primary_fill()
    } else {
        control()
    };
    let fg = if saved || enabled {
        on_primary()
    } else {
        ink()
    };
    let hover = if saved {
        success_bg
    } else {
        tone(0x3695f8, 0x1266c7)
    };
    let border = if saved {
        success_bg
    } else if enabled {
        primary_fill()
    } else {
        edge()
    };
    let b = nsh_base::button()
        .disabled(!enabled || busy)
        .on_press(press)
        .min_w(px(min_width))
        .px_3()
        .h(px(super::components::BTN_H))
        .flex_row()
        .gap(px(6.))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(border)
        .bg(fill)
        .text_color(fg)
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .when(busy, |b| {
            b.child(
                svg(nsh_core::element::ImageSrc::svg_markup(LOADER))
                    .w(px(14.))
                    .h(px(14.))
                    .text_color(fg)
                    .animate_spin(),
            )
        })
        .when(saved && !busy, |b| b.child(symbol(CHECK, 14., fg)))
        .child(
            text(if saved && !busy {
                saved_label.to_owned()
            } else {
                label.to_owned()
            })
            .font_weight(FontWeight::MEDIUM)
            .number_of_lines(1),
        );
    if !enabled && !saved && !busy {
        b.opacity(DISABLED_OPACITY)
    } else {
        b.cursor_pointer()
            .hover(move |s| s.bg(hover).border_color(hover))
            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
    }
}

/// Helper to wrap a control so an optional soft error/emphasis ring renders
/// around it without changing layout size.
pub(super) fn control_ring_color(error: bool, emphasized: bool) -> AdaptiveColor {
    if error {
        error_ring_halo()
    } else if emphasized {
        emphasis_halo()
    } else {
        rgba(0).into()
    }
}

/// Returns hover fill helper re-export for compact copy buttons.
#[allow(dead_code)]
pub(super) fn copy_button_hover() -> AdaptiveColor {
    hover_fill()
}

/// Neutral icon color re-export for copy controls.
#[allow(dead_code)]
pub(super) fn copy_idle_color() -> AdaptiveColor {
    muted()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_feedback_suppresses_repeat_shake_and_clears_on_edit_or_page_change() {
        #[component]
        fn Probe() -> impl IntoElement {
            let fb = ControlFeedback::new(Owner::current());
            fb.trigger_field_warn("library-url", Page::Files, true);
            let first = fb.field.get_untracked().unwrap();
            assert!(first.ring_active);
            // Repeating the same active field must NOT assign a new shake sequence.
            fb.trigger_field_warn("library-url", Page::Files, true);
            let second = fb.field.get_untracked().unwrap();
            assert_eq!(first.seq, second.seq);
            // Navigating to another page clears stale field warning.
            fb.on_page_change(Page::Settings);
            assert!(fb.field.get_untracked().is_none());
            assert_eq!(fb.field_shake_x.get_untracked(), 0.);
            // Re-trigger and clear directly on valid input.
            fb.trigger_field_warn("library-url", Page::Files, false);
            assert!(fb.field.get_untracked().is_some());
            fb.clear_field("library-url");
            assert!(fb.field.get_untracked().is_none());
            text("field-ok")
        }
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Probe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("field-ok").unwrap();
    }

    #[test]
    fn copy_and_save_feedback_track_keys_and_clear_cleanly() {
        #[component]
        fn Probe() -> impl IntoElement {
            let fb = ControlFeedback::new(Owner::current());
            fb.mark_copied("port");
            assert!(fb.copied.get_untracked().is_some_and(|(k, _)| k == "port"));
            fb.mark_saved("settings-port");
            assert!(
                fb.saved
                    .get_untracked()
                    .is_some_and(|(k, _)| k == "settings-port")
            );
            fb.clear_saved("settings-port");
            assert!(fb.saved.get_untracked().is_none());
            fb.flash_added_row("lib:1");
            assert!(
                fb.added_row
                    .get_untracked()
                    .is_some_and(|(k, _)| k == "lib:1")
            );
            fb.highlight_row("lib:2");
            assert!(
                fb.highlighted_row
                    .get_untracked()
                    .is_some_and(|(k, _)| k == "lib:2")
            );
            fb.pulse_switch_error("system");
            assert!(
                fb.switch_error
                    .get_untracked()
                    .is_some_and(|(k, _)| k == "system")
            );
            fb.pulse_emphasis("retry");
            assert!(
                fb.emphasized
                    .get_untracked()
                    .is_some_and(|(k, _)| k == "retry")
            );
            text("feedback-ok")
        }
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Probe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("feedback-ok").unwrap();
    }
}
