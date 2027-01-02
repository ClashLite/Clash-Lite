//! Global floating toast layer: top-center, 38px tall, 10px radius,
//! semantic icon + edge, monotonic-clock expiry. Entrance slides/fades
//! in over the shared 250ms ease-out-expo (snapped when theme motion is
//! off); a semantic countdown border recedes symmetrically from
//! top-center on both halves of the perimeter over the toast lifetime,
//! mirroring NSH `src/ui/toast.rs` `countdown_border_drawing`.

use crate::ui_cpui::theme::{Palette, ease_out_expo};
use crate::ui_shared::motion::MOTION_TOAST_ENTER_SECS;
use crate::ui_shared::motion::half_path_points;
use cpui::{Color, Path, Sizing, StrokeStyle, Style, Ui};
use std::time::{Duration, Instant};

/// Toast card height (NSH `TOAST_HEIGHT`).
const TOAST_HEIGHT: f32 = 38.0;
/// Toast card corner radius (NSH `TOAST_RADIUS`).
const TOAST_RADIUS: f32 = 10.0;
/// Semantic countdown stroke width (NSH `TOAST_STROKE_WIDTH` is 1.55;
/// CPUI spec pins a crisp 1.5).
const TOAST_STROKE: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Warn,
    Error,
}

impl ToastLevel {
    pub fn duration(self) -> Duration {
        match self {
            Self::Info => Duration::from_millis(2000),
            Self::Success => Duration::from_millis(2300),
            Self::Warn => Duration::from_millis(2500),
            Self::Error => Duration::from_millis(4000),
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            Self::Info => "i",
            Self::Success => "✓",
            Self::Warn => "!",
            Self::Error => "×",
        }
    }
    pub fn color(self, palette: &Palette) -> Color {
        match self {
            Self::Info => palette.accent,
            Self::Success => palette.mint,
            Self::Warn => palette.warn,
            Self::Error => palette.danger,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub level: ToastLevel,
    pub message: String,
    pub created_at: Instant,
    pub expires_at: Instant,
}

impl Toast {
    pub fn new(level: ToastLevel, message: impl Into<String>, now: Instant) -> Self {
        Self {
            level,
            message: message.into(),
            created_at: now,
            expires_at: now + level.duration(),
        }
    }
    pub fn expired(&self, now: Instant) -> bool {
        now >= self.expires_at
    }
    /// Total visible lifetime (`expires_at - created_at`).
    pub fn total_duration(&self) -> Duration {
        self.expires_at.saturating_duration_since(self.created_at)
    }
    /// Fraction of the lifetime still remaining at `now`, clamped 0..=1.
    pub fn remaining_fraction(&self, now: Instant) -> f32 {
        let total = self.total_duration().as_secs_f32();
        if total <= 0.0 {
            return 0.0;
        }
        let remaining = self.expires_at.saturating_duration_since(now).as_secs_f32();
        (remaining / total).clamp(0.0, 1.0)
    }
    /// Entrance progress at `now`: 1.0 when motion is off (preview/tests
    /// snap to the final state), otherwise the ease-out-expo curve over
    /// the shared toast-enter duration since `created_at`. A keyed
    /// `animate_with` cannot express this: a new animation key starts at
    /// its target, so the entrance is derived from the creation instant.
    pub fn entrance_progress(&self, now: Instant, motion_enabled: bool) -> f32 {
        if !motion_enabled {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.created_at).as_secs_f32();
        ease_out_expo(MOTION_TOAST_ENTER_SECS)
            .easing
            .at(elapsed / MOTION_TOAST_ENTER_SECS)
    }
}

/// Drops expired toasts; returns true when anything was removed.
pub fn prune(toasts: &mut Vec<Toast>, now: Instant) -> bool {
    let before = toasts.len();
    toasts.retain(|t| !t.expired(now));
    toasts.len() != before
}

/// Half perimeter `L = W + H - 4R + πR` for centerline dimensions `(cw, ch, r)`
/// (NSH `half_perimeter`).
/// Renders the toast stack (at most the newest three) as a top-centered
/// floating overlay so it never shifts page layout and never blocks clicks
/// outside the toast card itself. While any toast is alive the app asks
/// for the next frame (entrance + countdown), then goes idle once the
/// last toast expires.
pub fn render(ui: &mut Ui<'_>, palette: &Palette, toasts: &[Toast]) {
    if toasts.is_empty() {
        return;
    }
    let now = Instant::now();
    if toasts.iter().any(|t| !t.expired(now)) {
        ui.request_repaint();
    }
    let motion_enabled = ui.theme().motion > 0.0;
    let (ww, _wh) = ui.window_size();
    let newest: Vec<&Toast> = toasts.last().into_iter().collect();
    let est_w = newest
        .iter()
        .map(|t| {
            let text_w: f32 = t
                .message
                .chars()
                .map(|c| if c.is_ascii() { 7.6 } else { 14.0 })
                .sum();
            (text_w + 56.0).clamp(112.0, 420.0)
        })
        .fold(112.0_f32, f32::max);
    let x = ((ww - est_w) * 0.5).max(16.0);
    ui.overlay(cpui::Place::At(x, 12.0))
        .gap(6.0)
        .items_center()
        .children(|ui| {
            for toast in newest {
                let color = toast.level.color(palette);
                let progress = 1.0 - toast.remaining_fraction(now);
                let enter = toast.entrance_progress(now, motion_enabled);
                ui.container(
                    Style::row()
                        .h(TOAST_HEIGHT)
                        .max_w(420.0)
                        .px(14.0)
                        .gap(8.0)
                        .items_center()
                        .rounded(TOAST_RADIUS)
                        .bg(palette.surface)
                        // Subtle static base border underneath the
                        // receding semantic countdown stroke.
                        .border(1.0, palette.edge)
                        .opacity(enter)
                        .offset(0.0, -12.0 * (1.0 - enter)),
                )
                .children(|ui| {
                    // Countdown border canvas covering the card (passive,
                    // first in paint order): both perimeter halves are
                    // stroked from the elapsed arc length to bottom-center.
                    ui.container(Style::default().absolute().inset(0.0))
                        .children(|ui| {
                            ui.canvas(Sizing::FILL, Sizing::FILL)
                                .pointer_events_none()
                                .paint(move |p| {
                                    let (w, h) = p.size();
                                    if progress >= 1.0 || w <= TOAST_STROKE || h <= TOAST_STROKE {
                                        return;
                                    }
                                    for side in [1.0f32, -1.0f32] {
                                        let pts = half_path_points(
                                            w,
                                            h,
                                            TOAST_RADIUS,
                                            TOAST_STROKE,
                                            progress,
                                            side,
                                        );
                                        if pts.len() < 2 {
                                            continue;
                                        }
                                        let mut path = Path::new();
                                        for (idx, (px, py)) in pts.iter().enumerate() {
                                            if idx == 0 {
                                                path.move_to(*px, *py);
                                            } else {
                                                path.line_to(*px, *py);
                                            }
                                        }
                                        p.stroke_path(&path, StrokeStyle::new(TOAST_STROKE), color);
                                    }
                                });
                        });
                    ui.text(toast.level.glyph())
                        .text_color(color)
                        .font_semibold();
                    ui.text(toast.message.clone()).text_color(palette.ink);
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_prune() {
        assert_eq!(ToastLevel::Info.duration(), Duration::from_millis(2000));
        assert_eq!(ToastLevel::Error.duration(), Duration::from_millis(4000));
        let now = Instant::now();
        let mut toasts = vec![
            Toast::new(ToastLevel::Info, "a", now),
            Toast::new(ToastLevel::Error, "b", now),
        ];
        assert_eq!(toasts[0].created_at, now);
        assert_eq!(toasts[0].expires_at, now + Duration::from_millis(2000));
        assert!(!prune(&mut toasts, now));
        assert!(prune(&mut toasts, now + Duration::from_millis(2100)));
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].message, "b");
    }

    #[test]
    fn remaining_fraction_counts_down() {
        let now = Instant::now();
        let toast = Toast::new(ToastLevel::Info, "a", now);
        assert_eq!(toast.remaining_fraction(now), 1.0);
        let mid = toast.remaining_fraction(now + Duration::from_millis(1000));
        assert!((mid - 0.5).abs() < 0.01, "mid={mid}");
        assert_eq!(
            toast.remaining_fraction(now + Duration::from_millis(2000)),
            0.0
        );
        assert_eq!(toast.remaining_fraction(now + Duration::from_secs(60)), 0.0);
    }

    #[test]
    fn entrance_progress_eases_and_snaps_when_motion_off() {
        let now = Instant::now();
        let toast = Toast::new(ToastLevel::Info, "a", now);
        // Motion off: always settled (preview/tests stay deterministic).
        assert_eq!(toast.entrance_progress(now, false), 1.0);
        // Motion on: 0 at creation, 1 after the 250ms enter duration,
        // strictly between (ease-out-expo is ahead of linear) mid-way.
        assert_eq!(toast.entrance_progress(now, true), 0.0);
        let mid = toast.entrance_progress(now + Duration::from_millis(125), true);
        assert!(mid > 0.5 && mid < 1.0, "mid={mid}");
        assert_eq!(
            toast.entrance_progress(now + Duration::from_millis(250), true),
            1.0
        );
        assert_eq!(
            toast.entrance_progress(now + Duration::from_secs(2), true),
            1.0
        );
    }

    #[test]
    fn countdown_half_recedes_from_top_center() {
        let (w, h, r, stroke) = (200.0, 38.0, 10.0, 1.5);
        // At progress 0 the full half is drawn: top-center to bottom-center.
        let full = half_path_points(w, h, r, stroke, 0.0, 1.0);
        assert!(full.len() >= 2);
        assert!((full[0].0 - w / 2.0).abs() < 0.01, "{full:?}");
        assert!((full[0].1 - stroke / 2.0).abs() < 0.01);
        assert!((full.last().unwrap().0 - w / 2.0).abs() < 0.01);
        assert!((full.last().unwrap().1 - (h - stroke / 2.0)).abs() < 0.01);
        // Midway, the top-center start has receded down the right side.
        let mid = half_path_points(w, h, r, stroke, 0.5, 1.0);
        assert!(mid.len() >= 2);
        assert!(mid[0].1 > 5.0, "first point receded: {mid:?}");
        assert!(mid[0].0 > w / 2.0);
        // Left half mirrors the right.
        let left = half_path_points(w, h, r, stroke, 0.5, -1.0);
        assert_eq!(left.len(), mid.len());
        for ((lx, ly), (rx, ry)) in left.iter().zip(&mid) {
            assert!((lx + rx - w).abs() < 0.01);
            assert!((ly - ry).abs() < 0.01);
        }
        // All points stay inside the card; nothing drawn at progress 1.
        for (px, py) in &full {
            assert!((0.0..=w).contains(px) && (0.0..=h).contains(py));
        }
        assert!(half_path_points(w, h, r, stroke, 1.0, 1.0).is_empty());
    }
}
