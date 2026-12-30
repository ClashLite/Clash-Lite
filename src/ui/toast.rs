//! Single-instance floating notification model, priority/deduplication state
//! machine, and symmetric arc-length rounded-rectangle countdown geometry.

use super::components::{TOAST_ERROR, TOAST_INFO, TOAST_SUCCESS, TOAST_WARN};
use clashlite::preferences::Page;
pub(super) use clashlite::session::ToastLevel;
use nsh_core::canvas::{CanvasOp, Drawing, LineCap, LineJoin, Num, Paint, PathOp};
use nsh_core::prelude::AdaptiveColor;
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use std::time::Duration;

pub(super) const TOAST_HEIGHT: f32 = 38.;
pub(super) const TOAST_RADIUS: f32 = 10.;
pub(super) const TOAST_MAX_WIDTH: f32 = 420.;
pub(super) const TOAST_STROKE_WIDTH: f32 = 1.55;
pub(super) const TOAST_PAD_X: f32 = 15.;
pub(super) const TOAST_ICON_SIZE: f32 = 17.;
pub(super) const TOAST_GAP: f32 = 9.;
pub(super) const TOAST_FONT_SIZE: f32 = 14.;
/// Hold full colored outline after entering before the countdown starts.
pub(super) const TOAST_HOLD_MS: u64 = 240;
/// Delay before showing a `Working` notification so short tasks skip the spinner.
pub(super) const TOAST_WORKING_DELAY_MS: u64 = 350;
/// Protection window during which `Warn`/`Error` ignore lower-priority messages.
pub(super) const TOAST_PROTECT_MS: u64 = 1500;
/// Extra stay granted to two-line messages.
pub(super) const TOAST_MULTILINE_BONUS_MS: u64 = 1000;

/// RGB hex for canvas countdown strokes (selected for current theme).
pub(super) fn level_border_hex(level: ToastLevel, is_dark: bool) -> u32 {
    match (level, is_dark) {
        (ToastLevel::Warn, _) => 0xF2B617,
        (ToastLevel::Success, false) => 0x11956C,
        (ToastLevel::Success, true) => 0x22B587,
        (ToastLevel::Error, false) => 0xE15150,
        (ToastLevel::Error, true) => 0xEF6564,
        (ToastLevel::Info | ToastLevel::Working, false) => 0x287CE3,
        (ToastLevel::Info | ToastLevel::Working, true) => 0x4A97F5,
    }
}

/// Icon color deepens amber slightly in light mode so the white glyph stays crisp.
pub(super) fn level_icon_color(level: ToastLevel) -> AdaptiveColor {
    match level {
        ToastLevel::Warn => AdaptiveColor::rgb(0xE0A000, 0xF2B617),
        ToastLevel::Success => AdaptiveColor::rgb(0x11956C, 0x22B587),
        ToastLevel::Error => AdaptiveColor::rgb(0xE15150, 0xEF6564),
        ToastLevel::Info | ToastLevel::Working => AdaptiveColor::rgb(0x287CE3, 0x4A97F5),
    }
}

pub(super) fn level_svg(level: ToastLevel) -> &'static str {
    match level {
        ToastLevel::Warn => TOAST_WARN,
        ToastLevel::Success => TOAST_SUCCESS,
        ToastLevel::Error => TOAST_ERROR,
        ToastLevel::Info | ToastLevel::Working => TOAST_INFO,
    }
}

/// Net countdown duration (excluding entrance/hold/exit animations).
pub(super) fn countdown_duration_ms(level: ToastLevel, multiline: bool) -> u64 {
    let base = match level {
        ToastLevel::Working => 0,
        ToastLevel::Info => 2000,
        ToastLevel::Success => 2300,
        ToastLevel::Warn => 2500,
        ToastLevel::Error => 4000,
    };
    if base == 0 {
        0
    } else if multiline {
        base + TOAST_MULTILINE_BONUS_MS
    } else {
        base
    }
}

/// Strips trailing sentence periods for concise toast display while preserving
/// intentional ellipses.
pub(super) fn clean_toast_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.ends_with("...") || trimmed.ends_with('…') {
        trimmed.to_owned()
    } else {
        trimmed.trim_end_matches(['。', '.']).to_owned()
    }
}

/// Approximate check for whether text may wrap onto two lines inside the max card width.
pub(super) fn estimate_multiline(text: &str) -> bool {
    let units: usize = text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    // ~24 CJK glyphs or ~48 ASCII chars fit comfortably on one line at 14px in 420px.
    text.contains('\n') || units > 44
}

/// A typed floating notification request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ToastRequest {
    pub level: ToastLevel,
    pub text: String,
    pub task: Option<String>,
    pub target: Option<String>,
    pub page: Option<Page>,
}

impl ToastRequest {
    pub fn new(level: ToastLevel, text: impl Into<String>) -> Self {
        Self {
            level,
            text: clean_toast_text(&text.into()),
            task: None,
            target: None,
            page: None,
        }
    }

    pub fn with_task(mut self, task: impl Into<String>) -> Self {
        self.task = Some(task.into());
        self
    }

    pub fn with_target(mut self, target: impl Into<String>, page: Page) -> Self {
        self.target = Some(target.into());
        self.page = Some(page);
        self
    }
}

/// Result of submitting a request to [`ToastController`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToastDecision {
    /// Ignored because a higher-priority notification is protected or text is empty.
    Ignored,
    /// Same message triggered again: keep content/position, refresh full border & deadline.
    Refreshed { seq: u64 },
    /// Replaced or updated in place (includes same-task Working -> Result).
    Replaced { seq: u64, same_task: bool },
    /// First notification shown from an empty/exited state.
    Entered { seq: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ActiveToast {
    pub seq: u64,
    pub request: ToastRequest,
    pub shown_at_ms: u64,
    pub countdown_start_ms: u64,
    pub duration_ms: u64,
    pub multiline: bool,
    pub exiting: bool,
}

#[cfg(test)]
impl ActiveToast {
    pub fn progress_at(&self, now_ms: u64) -> f32 {
        if self.request.level == ToastLevel::Working || self.duration_ms == 0 {
            return 0.;
        }
        if now_ms <= self.countdown_start_ms {
            return 0.;
        }
        let elapsed = now_ms.saturating_sub(self.countdown_start_ms);
        (elapsed as f32 / self.duration_ms as f32).clamp(0., 1.)
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        if self.request.level == ToastLevel::Working || self.duration_ms == 0 {
            return false;
        }
        now_ms >= self.countdown_start_ms.saturating_add(self.duration_ms)
    }

    pub fn deadline_ms(&self) -> Option<u64> {
        if self.request.level == ToastLevel::Working || self.duration_ms == 0 {
            None
        } else {
            Some(self.countdown_start_ms.saturating_add(self.duration_ms))
        }
    }
}

/// Pure, clock-injected single-instance toast controller for deterministic testing.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct ToastController {
    next_seq: u64,
    current: Option<ActiveToast>,
}

impl ToastController {
    pub fn current(&self) -> Option<&ActiveToast> {
        self.current.as_ref()
    }

    pub fn is_same_message(a: &ToastRequest, b: &ToastRequest) -> bool {
        a.level == b.level && a.text == b.text && a.task == b.task && a.target == b.target
    }

    /// Submits a notification at `now_ms` while the user is on `active_page`.
    pub fn submit(
        &mut self,
        request: ToastRequest,
        now_ms: u64,
        active_page: Option<Page>,
    ) -> ToastDecision {
        if request.text.is_empty() {
            return ToastDecision::Ignored;
        }
        let multiline = estimate_multiline(&request.text);
        let duration_ms = countdown_duration_ms(request.level, multiline);

        if let Some(cur) = self.current.as_mut() {
            // Identical message while visible: keep text/position, reset border & deadline.
            if !cur.exiting && Self::is_same_message(&cur.request, &request) {
                cur.shown_at_ms = now_ms;
                cur.countdown_start_ms = now_ms.saturating_add(TOAST_HOLD_MS);
                cur.duration_ms = duration_ms;
                cur.multiline = multiline;
                return ToastDecision::Refreshed { seq: cur.seq };
            }

            // Same-task update (e.g. Working -> Result) always replaces in place.
            let same_task = request.task.is_some() && cur.request.task == request.task;
            if !same_task && !cur.exiting {
                let protected = matches!(cur.request.level, ToastLevel::Warn | ToastLevel::Error)
                    && now_ms < cur.shown_at_ms.saturating_add(TOAST_PROTECT_MS);
                let cross_page_warn = cur.request.level == ToastLevel::Warn
                    && cur.request.page.is_some()
                    && active_page.is_some()
                    && cur.request.page != active_page
                    && request.page == active_page;
                if protected && request.level < cur.request.level && !cross_page_warn {
                    return ToastDecision::Ignored;
                }
            }

            self.next_seq = self.next_seq.wrapping_add(1).max(1);
            let seq = self.next_seq;
            self.current = Some(ActiveToast {
                seq,
                request,
                shown_at_ms: now_ms,
                countdown_start_ms: now_ms.saturating_add(TOAST_HOLD_MS),
                duration_ms,
                multiline,
                exiting: false,
            });
            return ToastDecision::Replaced { seq, same_task };
        }

        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        let seq = self.next_seq;
        self.current = Some(ActiveToast {
            seq,
            request,
            shown_at_ms: now_ms,
            countdown_start_ms: now_ms.saturating_add(TOAST_HOLD_MS),
            duration_ms,
            multiline,
            exiting: false,
        });
        ToastDecision::Entered { seq }
    }

    /// Clears the active toast only when `seq` matches the current instance.
    pub fn dismiss_if_seq(&mut self, seq: u64) -> bool {
        if self.current.as_ref().is_some_and(|t| t.seq == seq) {
            self.current = None;
            true
        } else {
            false
        }
    }

    /// Marks the active toast as exiting if `seq` matches.
    pub fn begin_exit_if_seq(&mut self, seq: u64) -> bool {
        if let Some(cur) = self.current.as_mut()
            && cur.seq == seq
            && !cur.exiting
        {
            cur.exiting = true;
            return true;
        }
        false
    }

    /// Clears a task's notification (e.g., when a user cancels an async task).
    pub fn dismiss_task(&mut self, task: &str) -> bool {
        if self
            .current
            .as_ref()
            .is_some_and(|t| t.request.task.as_deref() == Some(task))
        {
            self.current = None;
            true
        } else {
            false
        }
    }

    /// Clears a field-linked notification when the user starts fixing the field.
    pub fn dismiss_target(&mut self, target: &str) -> bool {
        if self
            .current
            .as_ref()
            .is_some_and(|t| t.request.target.as_deref() == Some(target))
        {
            self.current = None;
            true
        } else {
            false
        }
    }

    /// Called when the window hides: drop any non-persistent notification so
    /// stale messages never replay when the window opens again.
    pub fn on_window_hidden(&mut self) {
        if self
            .current
            .as_ref()
            .is_some_and(|t| t.request.level != ToastLevel::Working)
        {
            self.current = None;
        }
    }

    /// Converts a batch outcome into a single summary notification level.
    #[cfg(test)]
    pub fn batch_level(succeeded: usize, failed: usize) -> ToastLevel {
        if failed == 0 {
            ToastLevel::Success
        } else if succeeded > 0 {
            ToastLevel::Warn
        } else {
            ToastLevel::Error
        }
    }
}

/// Half perimeter `L = W + H - 4R + πR` for centerline dimensions `(cw, ch, r)`.
pub(super) fn half_perimeter(cw: f32, ch: f32, r: f32) -> f32 {
    (cw + ch - 4. * r + PI * r).max(0.)
}

/// Samples a single mirrored half-path from top-center to bottom-center,
/// returning only points inside normalized arc-length range `[u * L, L]`.
/// `side = 1.0` produces the right half; `side = -1.0` produces the left half.
pub(super) fn half_path_points(
    w: f32,
    h: f32,
    radius: f32,
    stroke_w: f32,
    u: f32,
    side: f32,
) -> Vec<(f32, f32)> {
    let u = u.clamp(0., 1.);
    if u >= 1. || w <= stroke_w || h <= stroke_w {
        return Vec::new();
    }
    let inset = stroke_w * 0.5;
    let cw = (w - stroke_w).max(0.);
    let ch = (h - stroke_w).max(0.);
    let r = (radius - inset).max(0.).min(cw * 0.5).min(ch * 0.5);
    let total_l = half_perimeter(cw, ch, r);
    if total_l <= 0.001 {
        return Vec::new();
    }

    let start_s = u * total_l;
    let cx_mid = w * 0.5;
    let seg_top = (cw * 0.5 - r).max(0.);
    let seg_arc = FRAC_PI_2 * r;
    let seg_side = (ch - 2. * r).max(0.);
    let seg_bot = seg_top;

    let s0 = 0.;
    let s1 = s0 + seg_top;
    let s2 = s1 + seg_arc;
    let s3 = s2 + seg_side;
    let s4 = s3 + seg_arc;
    let s5 = s4 + seg_bot;

    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(28);
    let push_pt = |pts: &mut Vec<(f32, f32)>, pt: (f32, f32)| {
        if pts
            .last()
            .is_none_or(|p| (p.0 - pt.0).abs() > 0.01 || (p.1 - pt.1).abs() > 0.01)
        {
            pts.push(pt);
        }
    };

    // Helper mapping local half-path offset `lx >= 0` onto right or left side.
    let map_x = |lx: f32| cx_mid + side * lx;
    let inner_x = (cw * 0.5 - r).max(0.);
    let outer_x = cw * 0.5;
    let top_y = inset;
    let bot_y = h - inset;
    let arc_top_cy = inset + r;
    let arc_bot_cy = h - inset - r;

    // Segment 0: top center -> start of top corner arc.
    if seg_top > 0. && start_s < s1 {
        let a = start_s.max(s0);
        push_pt(&mut pts, (map_x(a - s0), top_y));
        push_pt(&mut pts, (map_x(inner_x), top_y));
    }

    // Segment 1: top corner arc (angle 0 -> π/2 from top vertical to horizontal side).
    if seg_arc > 0. && start_s < s2 {
        let from_s = start_s.max(s1);
        let a0 = (from_s - s1) / r;
        let a1 = FRAC_PI_2;
        let steps = (((a1 - a0) / (FRAC_PI_2 / 12.)).ceil() as usize).max(1);
        for k in 0..=steps {
            let a = a0 + (a1 - a0) * (k as f32 / steps as f32);
            let lx = inner_x + r * a.sin();
            let y = arc_top_cy - r * a.cos();
            push_pt(&mut pts, (map_x(lx), y));
        }
    }

    // Segment 2: vertical side from top corner end -> bottom corner start.
    if seg_side > 0. && start_s < s3 {
        let a = start_s.max(s2);
        push_pt(&mut pts, (map_x(outer_x), arc_top_cy + (a - s2)));
        push_pt(&mut pts, (map_x(outer_x), arc_bot_cy));
    }

    // Segment 3: bottom corner arc (angle 0 -> π/2 from horizontal side to bottom edge).
    if seg_arc > 0. && start_s < s4 {
        let from_s = start_s.max(s3);
        let a0 = (from_s - s3) / r;
        let a1 = FRAC_PI_2;
        let steps = (((a1 - a0) / (FRAC_PI_2 / 12.)).ceil() as usize).max(1);
        for k in 0..=steps {
            let a = a0 + (a1 - a0) * (k as f32 / steps as f32);
            let lx = inner_x + r * a.cos();
            let y = arc_bot_cy + r * a.sin();
            push_pt(&mut pts, (map_x(lx), y));
        }
    }

    // Segment 4: bottom corner end -> bottom center.
    if seg_bot > 0. && start_s < s5 {
        let a = start_s.max(s4);
        push_pt(&mut pts, (map_x(inner_x - (a - s4)), bot_y));
        push_pt(&mut pts, (map_x(0.), bot_y));
    } else if pts.is_empty() && start_s < total_l {
        push_pt(&mut pts, (map_x(0.), bot_y));
    }

    pts
}

/// Builds the NSH Canvas drawing for the symmetric bidirectional countdown border.
/// When `u >= 1.0` or `level == Working`, emits no colored stroke ops.
pub(super) fn countdown_border_drawing(
    w: f32,
    h: f32,
    radius: f32,
    stroke_w: f32,
    progress: f32,
    color_rgb: u32,
    reduce_motion: bool,
) -> Drawing {
    // Draw directly in the canvas's own logical point space so the stroke hugs
    // the card perimeter 1:1 with no ViewBoxFit aspect scaling.
    let mut drawing = Drawing::default();
    let u = if reduce_motion {
        0.
    } else {
        progress.clamp(0., 1.)
    };
    if u >= 1. || w <= stroke_w || h <= stroke_w {
        return drawing;
    }

    // Both strokes travel the same arc length. Reflect the sampled points
    // instead of sampling both rounded corners a second time.
    let pts = half_path_points(w, h, radius, stroke_w, u, 1.);
    let push_half = |drawing: &mut Drawing, mirror: bool| {
        if pts.len() < 2 {
            return;
        }
        let mut ops = Vec::with_capacity(pts.len());
        for (idx, &(x, y)) in pts.iter().enumerate() {
            let x = if mirror { w - x } else { x };
            ops.push(if idx == 0 {
                PathOp::MoveTo(Num::Const(x), Num::Const(y))
            } else {
                PathOp::LineTo(Num::Const(x), Num::Const(y))
            });
        }
        drawing.ops.push(CanvasOp::Stroke(Some(Arc::from(ops))));
    };

    drawing.ops.push(CanvasOp::LineWidth(Num::Const(stroke_w)));
    drawing.ops.push(CanvasOp::LineCap(if u <= 0. {
        LineCap::Butt
    } else {
        LineCap::Round
    }));
    drawing.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(super::color_rgba(
            color_rgb, 1.0,
        ))));
    push_half(&mut drawing, false);
    push_half(&mut drawing, true);
    drawing
}

/// Damped horizontal shake offset (px) for invalid field submissions.
/// Exact curve: `3.6 * sin(4πt) * (1 - t)^1.25` for `t ∈ [0, 1]`.
pub(super) fn shake_offset_x(t: f32, reduce_motion: bool) -> f32 {
    if reduce_motion || !(0.0..1.0).contains(&t) {
        return 0.;
    }
    3.6 * (4. * PI * t).sin() * (1. - t).powf(1.25)
}

pub(super) fn shake_duration() -> Duration {
    Duration::from_millis(260)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_geometry_is_symmetric_continuous_and_clears_at_end() {
        for (w, h) in [(160., 38.), (420., 38.), (420., 62.)] {
            let r = TOAST_RADIUS;
            let sw = TOAST_STROKE_WIDTH;
            for &u in &[0., 0.25, 0.5, 0.75] {
                let right = half_path_points(w, h, r, sw, u, 1.);
                let left = half_path_points(w, h, r, sw, u, -1.);
                let drawing = countdown_border_drawing(w, h, r, sw, u, 0xF2B617, false);
                let Some(CanvasOp::Stroke(Some(path))) = drawing.ops.last() else {
                    panic!("missing mirrored stroke");
                };
                assert_eq!(path.len(), left.len());
                for (op, &(x, y)) in path.iter().zip(&left) {
                    match op {
                        PathOp::MoveTo(Num::Const(px), Num::Const(py))
                        | PathOp::LineTo(Num::Const(px), Num::Const(py)) => {
                            assert!((px - x).abs() < 0.02 && (py - y).abs() < 0.02);
                        }
                        _ => panic!("unexpected stroke segment"),
                    }
                }
                assert_eq!(right.len(), left.len(), "u={u} w={w} h={h}");
                assert!(!right.is_empty());
                for (rp, lp) in right.iter().zip(left.iter()) {
                    assert!((rp.0 + lp.0 - w).abs() < 0.02, "x symmetry failed at u={u}");
                    assert!((rp.1 - lp.1).abs() < 0.02, "y symmetry failed at u={u}");
                }
                // Ends cleanly at bottom center.
                let end_r = *right.last().unwrap();
                assert!((end_r.0 - w * 0.5).abs() < 0.05);
                assert!((end_r.1 - (h - sw * 0.5)).abs() < 0.05);
            }
            // At 50%, the cut point MUST sit exactly on the left/right vertical midpoints.
            let right_50 = half_path_points(w, h, r, sw, 0.5, 1.);
            let start_50 = right_50[0];
            assert!(
                (start_50.0 - (w - sw * 0.5)).abs() < 0.05,
                "50% x should be right edge for w={w}, h={h}: got {}",
                start_50.0
            );
            assert!(
                (start_50.1 - h * 0.5).abs() < 0.05,
                "50% y should be vertical midpoint for w={w}, h={h}: got {}",
                start_50.1
            );
            // Must draw directly in logical point space (no ViewBoxFit scaling).
            let full = countdown_border_drawing(w, h, r, sw, 0., 0xF2B617, false);
            assert!(
                full.view_paints.is_empty(),
                "countdown border must not apply ViewBoxFit scaling"
            );
            // At 100%, zero colored stroke ops must be emitted.
            let done = countdown_border_drawing(w, h, r, sw, 1., 0xF2B617, false);
            assert!(
                !done.ops.iter().any(|op| matches!(op, CanvasOp::Stroke(_))),
                "100% must emit no stroke ops"
            );
            // Reduce motion keeps full border regardless of progress.
            let reduced = countdown_border_drawing(w, h, r, sw, 0.75, 0xF2B617, true);
            assert!(
                reduced
                    .ops
                    .iter()
                    .any(|op| matches!(op, CanvasOp::Stroke(Some(_))))
            );
        }
    }

    #[test]
    fn shake_curve_starts_and_ends_at_zero_and_respects_reduce_motion() {
        assert_eq!(shake_offset_x(0., false), 0.);
        assert_eq!(shake_offset_x(1., false), 0.);
        assert_eq!(shake_offset_x(-0.1, false), 0.);
        assert_eq!(shake_offset_x(1.2, false), 0.);
        let peak = (0..=200)
            .map(|i| shake_offset_x(i as f32 / 200., false).abs())
            .fold(0.0_f32, f32::max);
        assert!(peak > 2.5 && peak <= 3.6, "unexpected shake peak: {peak}");
        assert_eq!(shake_offset_x(0.125, true), 0.);
    }

    #[test]
    fn controller_handles_priority_dedup_same_task_stale_seq_and_hide() {
        let mut ctrl = ToastController::default();

        // Enter warning on Library page.
        let r_warn = ToastRequest::new(ToastLevel::Warn, "请先输入订阅链接。")
            .with_target("library-url", Page::Files);
        assert_eq!(r_warn.text, "请先输入订阅链接");
        let d1 = ctrl.submit(r_warn.clone(), 0, Some(Page::Files));
        let seq1 = match d1 {
            ToastDecision::Entered { seq } => seq,
            other => panic!("expected Entered, got {other:?}"),
        };

        // Repeat submit refreshes deadline without creating a new seq.
        assert_eq!(
            ctrl.submit(r_warn.clone(), 500, Some(Page::Files)),
            ToastDecision::Refreshed { seq: seq1 }
        );
        assert_eq!(
            ctrl.current().unwrap().countdown_start_ms,
            500 + TOAST_HOLD_MS
        );

        // Lower-priority info during 1.5s protection window on the same page is ignored.
        let r_info = ToastRequest::new(ToastLevel::Info, "已复制");
        assert_eq!(
            ctrl.submit(r_info.clone(), 800, Some(Page::Files)),
            ToastDecision::Ignored
        );

        // New manual action on a different page may replace a stale warning.
        let r_other_page = ToastRequest::new(ToastLevel::Success, "已保存")
            .with_target("settings-port", Page::Settings);
        let d2 = ctrl.submit(r_other_page, 900, Some(Page::Settings));
        let seq2 = match d2 {
            ToastDecision::Replaced {
                seq,
                same_task: false,
            } => seq,
            other => panic!("expected Replaced, got {other:?}"),
        };
        assert_ne!(seq1, seq2);

        // Stale dismiss callback cannot clear the newer notification.
        assert!(!ctrl.dismiss_if_seq(seq1));
        assert!(ctrl.current().is_some());

        // Same-task Working -> Success always replaces in place even during protection.
        let w = ToastRequest::new(ToastLevel::Working, "正在应用").with_task("apply");
        let seq_w = match ctrl.submit(w, 1000, Some(Page::Files)) {
            ToastDecision::Replaced { seq, .. } => seq,
            other => panic!("expected Replaced, got {other:?}"),
        };
        let done = ToastRequest::new(ToastLevel::Success, "已应用").with_task("apply");
        match ctrl.submit(done, 1100, Some(Page::Files)) {
            ToastDecision::Replaced {
                seq,
                same_task: true,
            } => assert_ne!(seq, seq_w),
            other => panic!("expected same-task Replaced, got {other:?}"),
        }

        // Hiding the window drops finished notifications so they never replay.
        ctrl.on_window_hidden();
        assert!(ctrl.current().is_none());

        // Batch level summary.
        assert_eq!(ToastController::batch_level(3, 0), ToastLevel::Success);
        assert_eq!(ToastController::batch_level(2, 1), ToastLevel::Warn);
        assert_eq!(ToastController::batch_level(0, 2), ToastLevel::Error);

        // Progress and expiry helpers with explicit hold + net duration.
        let r = ToastRequest::new(ToastLevel::Info, "已复制");
        ctrl.submit(r, 2000, Some(Page::Home));
        let cur = ctrl.current().unwrap();
        assert_eq!(cur.deadline_ms(), Some(2000 + TOAST_HOLD_MS + 2000));
        assert_eq!(cur.progress_at(2000 + TOAST_HOLD_MS), 0.);
        assert!((cur.progress_at(2000 + TOAST_HOLD_MS + 1000) - 0.5).abs() < 0.001);
        assert!(!cur.is_expired(2000 + TOAST_HOLD_MS + 1999));
        assert!(cur.is_expired(2000 + TOAST_HOLD_MS + 2000));
    }

    #[test]
    fn clean_toast_text_strips_trailing_period_but_keeps_ellipsis() {
        assert_eq!(clean_toast_text("请先输入订阅链接。"), "请先输入订阅链接");
        assert_eq!(clean_toast_text("Enter link."), "Enter link");
        assert_eq!(
            clean_toast_text("正在校验并应用配置…"),
            "正在校验并应用配置…"
        );
        assert_eq!(clean_toast_text("Working..."), "Working...");
    }
}
