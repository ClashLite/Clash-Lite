//! Unified motion tokens and reusable helpers backed by NSH's native
//! animation graph (`nsh_core::animation` and `nsh_core::element::motion`).
//!
//! Six principles drive every transition here:
//! 1. Anticipation & ease-out rhythm (fast launch, smooth deceleration).
//! 2. Layered durations: tap (120ms), control (140ms), toast (300ms),
//!    page/expand (340ms), sidebar (320ms).
//! 3. Staggered entrances (35-50ms per item, capped to avoid slow lists).
//! 4. Follow-through lag (secondary content trails the primary by 55-80ms).
//! 5. Immediate response (<16ms visual feedback on press/toggle).
//! 6. Restrained overshoot settling immediately; respects `reduce_motion()`.

use nsh_core::animation::{Easing, KeyframeTiming, MotionChannel, MotionSpec};

/// Immediate press/hover micro-feedback.
pub(super) const MOTION_TAP: f32 = 120.;
/// Toggles and segmented controls (snappy color sync with spring slide).
pub(super) const MOTION_CONTROL: f32 = 140.;
/// Popover menus, context menus, and select dropdowns opening/closing.
pub(super) const MOTION_MENU_IN: f32 = 150.;
pub(super) const MOTION_MENU_OUT: f32 = 100.;
/// Collapsible sections unfolding downward.
pub(super) const MOTION_EXPAND: f32 = 200.;
/// Lightweight transient feedback such as toast pills.
pub(super) const MOTION_TOAST: f32 = 300.;
/// Page switch and accordion/group expansions.
pub(super) const MOTION_PAGE: f32 = 340.;
/// A gentle launch avoids large first-frame jumps at lower refresh rates.
pub(super) const MOTION_PANEL: f32 = 320.;
pub(super) const SIDEBAR_EASING: Easing = Easing::Bezier(0.32, 0.1, 0.26, 1.);

/// Subtle anticipation scale for pressed interactive controls.
pub(super) const PRESSED_SCALE: f32 = 0.96;

/// Fast-launch, smooth-stop deceleration curve matching CSS ease-out-expo feel.
pub(super) const EASE_OUT_EXPO: Easing = Easing::Bezier(0.22, 1., 0.36, 1.);

/// Native GPU-driven spring for sliding pills and toggle thumbs:
/// stiffness 900, mass 1.0, damping 40.0 => ζ ≈ 0.67 (snappy ~6% single overshoot).
pub(super) fn pill_spring() -> nsh_core::element::Spring {
    nsh_core::element::Spring {
        stiffness: 900.,
        damping: 40.,
        mass: 1.,
        velocity: None,
        frame_rate: None,
    }
}

/// Reusable toast pill entrance driven by NSH's native UI-thread motion graph:
/// fades in, scales up gently from 94%, and slides down 14pt into place.
pub(super) fn toast_enter_spec() -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(MOTION_TOAST).easing(EASE_OUT_EXPO))
        .values(MotionChannel::Opacity, [0., 1.])
        .values(MotionChannel::Scale, [0.94, 1.])
        .values(MotionChannel::TranslateY, [-14., 0.])
}

/// Subtle follow-through fade for toast label text, trailing the pill by 55ms.
pub(super) fn toast_text_enter_spec() -> MotionSpec {
    MotionSpec::new(
        KeyframeTiming::new(MOTION_TOAST - 55.)
            .delay(55.)
            .easing(Easing::EaseOut),
    )
    .values(MotionChannel::Opacity, [0., 1.])
}

/// Crisp downward reveal for collapsible sections and expanding panels.
pub(super) fn expand_enter_spec() -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(MOTION_EXPAND).easing(EASE_OUT_EXPO))
        .values(MotionChannel::Opacity, [0., 1.])
        .values(MotionChannel::TranslateY, [-6., 0.])
}

/// Staggered wave pulse for the 8 connectivity-probe strip bars while testing.
pub(super) fn probe_strip_wave_spec(index: usize) -> MotionSpec {
    MotionSpec::new(
        KeyframeTiming::new(720.)
            .delay(index as f32 * 60.)
            .infinite()
            .easing(Easing::EaseInOut),
    )
    .values(MotionChannel::ScaleY, [1., 1.85, 1.])
    .values(MotionChannel::Opacity, [0.45, 1., 0.45])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_motion_specs_start_and_end_at_expected_values() {
        let pill = toast_enter_spec();
        let pill_starts: Vec<_> = pill.start_values().collect();
        assert_eq!(pill.timing.duration_ms, MOTION_TOAST);
        assert!(pill_starts.contains(&(MotionChannel::Opacity, 0.)));
        assert!(pill_starts.contains(&(MotionChannel::Scale, 0.94)));
        assert!(pill_starts.contains(&(MotionChannel::TranslateY, -14.)));

        let text = toast_text_enter_spec();
        let text_starts: Vec<_> = text.start_values().collect();
        assert_eq!(text.timing.delay_ms, 55.);
        assert_eq!(text.timing.duration_ms, MOTION_TOAST - 55.);
        assert!(text_starts.contains(&(MotionChannel::Opacity, 0.)));

        let expand = expand_enter_spec();
        let expand_starts: Vec<_> = expand.start_values().collect();
        assert_eq!(expand.timing.duration_ms, MOTION_EXPAND);
        assert!(expand_starts.contains(&(MotionChannel::Opacity, 0.)));
        assert!(expand_starts.contains(&(MotionChannel::TranslateY, -6.)));

        let bar0 = probe_strip_wave_spec(0);
        let bar3 = probe_strip_wave_spec(3);
        assert_eq!(bar0.timing.duration_ms, 720.);
        assert_eq!(bar0.timing.delay_ms, 0.);
        assert_eq!(bar3.timing.delay_ms, 180.);
        assert_eq!(bar0.timing.iterations, None);
    }
}
