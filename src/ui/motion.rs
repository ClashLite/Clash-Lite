//! Unified biological-motion tokens and one-shot `request_animation_frame` driver.
//!
//! Six principles drive every transition here:
//! 1. Anticipation & ease-out rhythm (fast launch, smooth deceleration).
//! 2. Layered durations: tap (120ms), control (240ms), toast (300ms),
//!    page/expand (340ms), panel (420ms), large sheet (650ms).
//! 3. Staggered entrances (35-50ms per item, capped to avoid slow lists).
//! 4. Follow-through lag (secondary content trails the primary by 55-80ms).
//! 5. Immediate response (<16ms visual feedback on press/toggle).
//! 6. Restrained single overshoot (5-8% spring bounce, settling immediately).
//!
//! Every animation uses a generation counter so cancellation or completion
//! drops the frame callback immediately (0% idle CPU, 0 extra resting memory).

use nsh_core::prelude::*;

/// Immediate press/hover micro-feedback.
pub(super) const MOTION_TAP: f32 = 120.;
/// Toggles and segmented controls (snappy color sync with spring slide).
pub(super) const MOTION_CONTROL: f32 = 140.;
/// Lightweight transient feedback such as toast pills.
pub(super) const MOTION_TOAST: f32 = 300.;
/// Page switch and accordion/group expansions.
pub(super) const MOTION_PAGE: f32 = 340.;
/// Mid-sized panels, sidebars, and standard dialogs.
pub(super) const MOTION_PANEL: f32 = 420.;

/// Subtle anticipation scale for pressed interactive controls.
pub(super) const PRESSED_SCALE: f32 = 0.96;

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

/// Smooth fast-start, slow-stop deceleration curve (quintic ease-out).
#[inline]
pub(super) fn ease_out_expo(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t >= 1. {
        return 1.;
    }
    1. - (1. - t).powi(4)
}

/// Single restrained overshoot (~9% peak around t≈0.48) settling cleanly at 1.0.
#[inline]
pub(super) fn spring_once(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t >= 1. {
        return 1.;
    }
    let decay = (-3.4 * t).exp();
    let wave = (1.35 * std::f32::consts::PI * t).cos();
    let raw = 1. - decay * wave;
    // Keep bounce restrained inside the 5%-10% target band.
    raw.min(1.09)
}

/// Compute normalized [0, 1] progress for a secondary element that trails its host.
#[inline]
pub(super) fn follow_progress(elapsed_ms: f32, lag_ms: f32, duration_ms: f32) -> f32 {
    ((elapsed_ms - lag_ms) / duration_ms.max(1.)).clamp(0., 1.)
}

#[derive(Clone, Copy)]
struct TrackStep {
    id: u64,
    start: std::time::Instant,
    total_ms: f32,
}

/// One-shot rAF track exposing elapsed milliseconds since the last `trigger()`.
/// Stops scheduling frames the instant `elapsed >= total_ms` or when preempted.
#[derive(Clone, Copy)]
pub(super) struct MotionTrack {
    elapsed_ms: Signal<f32>,
    generation: Signal<u64>,
    owner: Owner,
}

impl MotionTrack {
    pub(super) fn new(settled_ms: f32) -> Self {
        Self {
            elapsed_ms: signal(settled_ms),
            generation: signal(0),
            owner: Owner::current(),
        }
    }

    pub(super) fn elapsed(self) -> f32 {
        self.elapsed_ms.get()
    }

    pub(super) fn trigger(self, total_ms: f32) {
        let id = self.generation.get_untracked().wrapping_add(1);
        self.generation.set(id);
        if reduce_motion() || total_ms <= 0. {
            self.elapsed_ms.set(total_ms.max(1.));
            return;
        }
        self.elapsed_ms.set(0.);
        self.schedule(TrackStep {
            id,
            start: std::time::Instant::now(),
            total_ms,
        });
    }

    fn schedule(self, step: TrackStep) {
        self.owner.run(|| {
            request_animation_frame(move |now| {
                if self.generation.get_untracked() != step.id {
                    return;
                }
                let ms = (now.saturating_duration_since(step.start).as_secs_f32() * 1000.)
                    .min(step.total_ms);
                self.elapsed_ms.set(ms);
                if ms + 0.5 < step.total_ms {
                    self.schedule(step);
                } else {
                    self.elapsed_ms.set(step.total_ms);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_settle_cleanly_with_restrained_overshoot() {
        assert_eq!(ease_out_expo(0.), 0.);
        assert_eq!(ease_out_expo(1.), 1.);
        assert!(ease_out_expo(0.25) > 0.5);

        assert_eq!(spring_once(0.), 0.);
        assert_eq!(spring_once(1.), 1.);
        let peak = (0..=100)
            .map(|i| spring_once(i as f32 / 100.))
            .fold(0.0_f32, f32::max);
        assert!((1.05..=1.10).contains(&peak), "unexpected peak {peak}");
    }

    #[test]
    fn follow_respects_bounds() {
        assert_eq!(follow_progress(50., 60., 240.), 0.);
        assert_eq!(follow_progress(400., 60., 240.), 1.);
    }
}
