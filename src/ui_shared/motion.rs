//! Shared motion tokens: the single source of truth both frontends read.
//!
//! Values mirror NSH `src/ui/motion.rs` (tap 120ms, control 140ms, toast
//! enter/exit 250/200ms, panel/sidebar 320ms, ease-out-expo and sidebar
//! cubic Béziers, pill spring stiffness 900 / damping 40 at mass 1).
//! CPUI consumes them through `ui_cpui::theme` helpers; NSH keeps its own
//! native specs in `src/ui/motion.rs`.

use std::f32::consts::{FRAC_PI_2, PI};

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

/// Half perimeter `L = W + H - 4R + πR` for centerline dimensions `(cw, ch, r)`.
pub fn half_perimeter(cw: f32, ch: f32, r: f32) -> f32 {
    (cw + ch - 4. * r + PI * r).max(0.)
}

/// Samples a single mirrored half-path from top-center to bottom-center,
/// returning only points inside normalized arc-length range `[u * L, L]`.
/// `side = 1.0` produces the right half; `side = -1.0` produces the left half.
pub fn half_path_points(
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

    let map_x = |lx: f32| cx_mid + side * lx;
    let inner_x = (cw * 0.5 - r).max(0.);
    let outer_x = cw * 0.5;
    let top_y = inset;
    let bot_y = h - inset;
    let arc_top_cy = inset + r;
    let arc_bot_cy = h - inset - r;

    if seg_top > 0. && start_s < s1 {
        let a = start_s.max(s0);
        push_pt(&mut pts, (map_x(a - s0), top_y));
        push_pt(&mut pts, (map_x(inner_x), top_y));
    }
    if seg_arc > 0. && start_s < s2 {
        let from_s = start_s.max(s1);
        let a0 = (from_s - s1) / r;
        let a1 = FRAC_PI_2;
        let steps = (((a1 - a0) / (FRAC_PI_2 / 12.)).ceil() as usize).max(1);
        for k in 0..=steps {
            let a = a0 + (a1 - a0) * (k as f32 / steps as f32);
            push_pt(
                &mut pts,
                (map_x(inner_x + r * a.sin()), arc_top_cy - r * a.cos()),
            );
        }
    }
    if seg_side > 0. && start_s < s3 {
        let a = start_s.max(s2);
        push_pt(&mut pts, (map_x(outer_x), arc_top_cy + (a - s2)));
        push_pt(&mut pts, (map_x(outer_x), arc_bot_cy));
    }
    if seg_arc > 0. && start_s < s4 {
        let from_s = start_s.max(s3);
        let a0 = (from_s - s3) / r;
        let a1 = FRAC_PI_2;
        let steps = (((a1 - a0) / (FRAC_PI_2 / 12.)).ceil() as usize).max(1);
        for k in 0..=steps {
            let a = a0 + (a1 - a0) * (k as f32 / steps as f32);
            push_pt(
                &mut pts,
                (map_x(inner_x + r * a.cos()), arc_bot_cy + r * a.sin()),
            );
        }
    }
    if seg_bot > 0. && start_s < s5 {
        let a = start_s.max(s4);
        push_pt(&mut pts, (map_x(inner_x - (a - s4)), bot_y));
        push_pt(&mut pts, (map_x(0.), bot_y));
    } else if pts.is_empty() && start_s < total_l {
        push_pt(&mut pts, (map_x(0.), bot_y));
    }

    pts
}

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
