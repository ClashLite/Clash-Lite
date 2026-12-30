//! Global floating toast layer: top-center, 38px tall, 10px radius,
//! semantic icon + 1.5px edge, monotonic-clock expiry, no slide/animation.

use crate::ui_cpui::theme::Palette;
use cpui::{Color, Style, Ui};
use std::time::{Duration, Instant};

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
    pub expires_at: Instant,
}

impl Toast {
    pub fn new(level: ToastLevel, message: impl Into<String>, now: Instant) -> Self {
        Self {
            level,
            message: message.into(),
            expires_at: now + level.duration(),
        }
    }
    pub fn expired(&self, now: Instant) -> bool {
        now >= self.expires_at
    }
}

/// Drops expired toasts; returns true when anything was removed.
pub fn prune(toasts: &mut Vec<Toast>, now: Instant) -> bool {
    let before = toasts.len();
    toasts.retain(|t| !t.expired(now));
    toasts.len() != before
}

/// Renders the toast stack (at most the newest three) as a top-centered
/// floating overlay so it never shifts page layout and never blocks clicks
/// outside the toast card itself.
pub fn render(ui: &mut Ui<'_>, palette: &Palette, toasts: &[Toast]) {
    if toasts.is_empty() {
        return;
    }
    let (ww, _wh) = ui.window_size();
    let newest: Vec<&Toast> = toasts.iter().rev().take(3).collect();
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
                ui.container(
                    Style::row()
                        .h(38.0)
                        .max_w(420.0)
                        .px(14.0)
                        .gap(8.0)
                        .items_center()
                        .rounded(10.0)
                        .bg(palette.surface)
                        .border(1.5, color),
                )
                .children(|ui| {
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
        assert!(!prune(&mut toasts, now));
        assert!(prune(&mut toasts, now + Duration::from_millis(2100)));
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].message, "b");
    }
}
