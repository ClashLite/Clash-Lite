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
/// Lightweight transient feedback: floating notification entrance/exit/swap.
pub(super) const MOTION_TOAST_ENTER: f32 = 250.;
pub(super) const MOTION_TOAST_EXIT: f32 = 200.;
pub(super) const MOTION_TOAST_SWAP: f32 = 180.;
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

/// Floating notification entrance: slides down smoothly with opacity 0 -> 1.
/// No bounce, no scale, no pulsing.
pub(super) fn toast_enter_spec(reduce: bool) -> MotionSpec {
    if reduce {
        MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.])
    } else {
        MotionSpec::new(KeyframeTiming::new(MOTION_TOAST_ENTER).easing(EASE_OUT_EXPO))
            .values(MotionChannel::Opacity, [0., 1.])
            .values(MotionChannel::TranslateY, [-12., 0.])
    }
}

/// Floating notification exit: slides up gently while fading out.
pub(super) fn toast_exit_spec(reduce: bool) -> MotionSpec {
    if reduce {
        MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseIn))
            .values(MotionChannel::Opacity, [1., 0.])
    } else {
        MotionSpec::new(KeyframeTiming::new(MOTION_TOAST_EXIT).easing(Easing::EaseIn))
            .values(MotionChannel::Opacity, [1., 0.])
            .values(MotionChannel::TranslateY, [0., -10.])
    }
}

/// Content swap when replacing a live notification with a different message.
pub(super) fn toast_swap_in_spec(reduce: bool) -> MotionSpec {
    if reduce {
        MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.])
    } else {
        MotionSpec::new(KeyframeTiming::new(MOTION_TOAST_SWAP).easing(EASE_OUT_EXPO))
            .values(MotionChannel::Opacity, [0., 1.])
            .values(MotionChannel::TranslateY, [4., 0.])
    }
}

/// Crisp downward reveal for collapsible sections and expanding panels.
pub(super) fn expand_enter_spec() -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(MOTION_EXPAND).easing(EASE_OUT_EXPO))
        .values(MotionChannel::Opacity, [0., 1.])
        .values(MotionChannel::TranslateY, [-6., 0.])
}

/// Crisp damped horizontal shake for invalid form submissions.
/// Sampled directly from `toast::shake_offset_x` over 260ms so it runs on
/// the compositor thread via `MotionChannel::TranslateX`.
pub(super) fn field_shake_spec() -> MotionSpec {
    const SAMPLES: usize = 16;
    let ms = super::toast::shake_duration().as_secs_f32() * 1000.;
    let values = (0..=SAMPLES).map(|idx| {
        let t = idx as f32 / SAMPLES as f32;
        super::toast::shake_offset_x(t, false)
    });
    MotionSpec::new(KeyframeTiming::new(ms).easing(Easing::Linear))
        .values(MotionChannel::TranslateX, values)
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
        let enter = toast_enter_spec(false);
        let enter_starts: Vec<_> = enter.start_values().collect();
        assert_eq!(enter.timing.duration_ms, MOTION_TOAST_ENTER);
        assert!(enter_starts.contains(&(MotionChannel::Opacity, 0.)));
        assert!(enter_starts.contains(&(MotionChannel::TranslateY, -12.)));
        assert!(!enter_starts.iter().any(|(c, _)| *c == MotionChannel::Scale));

        let exit = toast_exit_spec(false);
        let exit_starts: Vec<_> = exit.start_values().collect();
        assert_eq!(exit.timing.duration_ms, MOTION_TOAST_EXIT);
        assert!(exit_starts.contains(&(MotionChannel::Opacity, 1.)));
        assert!(exit_starts.contains(&(MotionChannel::TranslateY, 0.)));

        let swap = toast_swap_in_spec(false);
        let swap_starts: Vec<_> = swap.start_values().collect();
        assert_eq!(swap.timing.duration_ms, MOTION_TOAST_SWAP);
        assert!(swap_starts.contains(&(MotionChannel::Opacity, 0.)));
        assert!(swap_starts.contains(&(MotionChannel::TranslateY, 4.)));

        let reduced = toast_enter_spec(true);
        let reduced_starts: Vec<_> = reduced.start_values().collect();
        assert!(
            !reduced_starts
                .iter()
                .any(|(c, _)| *c == MotionChannel::TranslateY)
        );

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

        let shake = field_shake_spec();
        assert_eq!(shake.timing.duration_ms, 260.);
        let starts: Vec<_> = shake.start_values().collect();
        assert!(starts.contains(&(MotionChannel::TranslateX, 0.)));
        assert_eq!(shake.timing.iterations, Some(1));
        assert!(
            shake
                .tracks
                .iter()
                .find(|(c, _)| *c == MotionChannel::TranslateX)
                .is_some_and(|(_, frames)| {
                    frames.last().is_some_and(|f| f.value == 0.)
                        && frames.iter().map(|f| f.value.abs()).fold(0.0f32, f32::max) > 2.5
                })
        );
    }
}
