//! Shared motion tokens: the single source of truth both frontends read.
//!
//! Values mirror NSH `src/ui/motion.rs` (tap 120ms, control 140ms, toast
//! enter/exit 250/200ms, panel/sidebar 320ms, ease-out-expo and sidebar
//! cubic Béziers, pill spring stiffness 900 / damping 40 at mass 1).
//! CPUI consumes them through `ui_cpui::theme` helpers; NSH keeps its own
//! native specs in `src/ui/motion.rs`.

/// Immediate press/hover micro-feedback (NSH `MOTION_TAP`).
pub const MOTION_TAP_SECS: f32 = 0.120;
/// Toggles and segmented controls (NSH `MOTION_CONTROL`).
pub const MOTION_CONTROL_SECS: f32 = 0.140;
/// Floating notification entrance (NSH `MOTION_TOAST_ENTER`).
pub const MOTION_TOAST_ENTER_SECS: f32 = 0.250;
/// Floating notification exit (NSH `MOTION_TOAST_EXIT`).
pub const MOTION_TOAST_EXIT_SECS: f32 = 0.200;
/// Page/panel transitions and the sidebar slide (NSH `MOTION_PANEL`).
pub const MOTION_PANEL_SECS: f32 = 0.320;

/// Fast-launch, smooth-stop curve (NSH `EASE_OUT_EXPO`): `(x1, y1, x2, y2)`.
pub const EASE_OUT_EXPO: (f32, f32, f32, f32) = (0.22, 1.0, 0.36, 1.0);
/// Sidebar collapse/expand curve (NSH `SIDEBAR_EASING`).
pub const SIDEBAR_EASING: (f32, f32, f32, f32) = (0.32, 0.1, 0.26, 1.0);

/// Pill spring natural frequency in rad/s: NSH stiffness 900 at mass 1
/// gives `sqrt(900) = 30`.
pub const PILL_SPRING_FREQUENCY: f32 = 30.0;
/// Pill spring damping ratio: NSH damping 40 / (2 * 30) ≈ 0.67, a snappy
/// spring with a single ~6% overshoot.
pub const PILL_SPRING_DAMPING: f32 = 0.67;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_match_nsh_values() {
        assert_eq!(MOTION_TAP_SECS, 0.120);
        assert_eq!(MOTION_CONTROL_SECS, 0.140);
        assert_eq!(MOTION_TOAST_ENTER_SECS, 0.250);
        assert_eq!(MOTION_TOAST_EXIT_SECS, 0.200);
        assert_eq!(MOTION_PANEL_SECS, 0.320);
        assert_eq!(EASE_OUT_EXPO, (0.22, 1.0, 0.36, 1.0));
        assert_eq!(SIDEBAR_EASING, (0.32, 0.1, 0.26, 1.0));
        // sqrt(900) with damping 40 / (2 * 30), as in NSH `pill_spring`.
        assert_eq!(PILL_SPRING_FREQUENCY, 900f32.sqrt());
        assert!((PILL_SPRING_DAMPING - 40.0 / 60.0).abs() < 0.005);
    }
}
