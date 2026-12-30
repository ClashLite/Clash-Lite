//! Borderless morphing sidebar service status & live speed region.
//!
//! Directly integrated onto the sidebar rail background (no card fill, border,
//! or shadow). Expands to show a hairline service-status header, system proxy &
//! TUN mode rows, and side-by-side download/upload speeds with smoothed area
//! sparklines. Collapses smoothly into a centered vertical download/upload
//! stack (chevron -> semibold tabular number -> unit) anchored above Settings.

use super::components::{
    accent_hex, busy_dot, edge, group_rule, ink, mint, mint_hex, muted, warn_color,
    weight_semibold, with_alpha,
};
use super::{
    Inputs, Page, Phase, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, commands, navigate, session, t,
};
use nsh_base::button;
use nsh_core::canvas::{
    CanvasGradient, CanvasOp, FillRule, GradientShape, LineCap, LineJoin, Num, Paint, PathOp,
};
use nsh_core::element::*;
use nsh_core::prelude::dark;
use std::collections::VecDeque;
use std::sync::Arc;

pub(super) const STACK_HEIGHT: f32 = 128.;
pub(super) const RAIL_PAD_X: f32 = 12.;
/// Inner horizontal centers relative to the `footer_status` container
/// (whose left edge sits at `x = 12pt` inside the sidebar).
/// - Compact (`p = 0`): both lanes center at `21pt` (`12 + 21 = 33pt`, midpoint of `66pt`).
/// - Expanded (`p = 1`): download at `32pt` (`44pt`), upload at `120pt` (`132pt`) — symmetric quarters of `176pt`.
pub(super) const LANE_X_COMPACT: f32 = 21.;
pub(super) const DOWN_X_EXPANDED: f32 = 32.;
pub(super) const UP_X_EXPANDED: f32 = 120.;
/// Vertical centers inside the fixed `128pt` container (matches `motion.swift` shifted by `-78pt`).
pub(super) const DOWN_Y_COMPACT: f32 = 39.;
pub(super) const UP_Y_COMPACT: f32 = 100.;
pub(super) const RATE_Y_EXPANDED: f32 = 78.;
/// Rate typography sizes interpolated from compact (`13pt`) to expanded (`14pt`).
pub(super) const NUM_SIZE_COMPACT: f32 = 13.;
pub(super) const NUM_SIZE_EXPANDED: f32 = 14.;
const UNIT_SIZE: f32 = 10.;
/// Chevron geometry: `9×4.5pt` rounded V/Λ with `2pt` stroke inside a `14×10pt` canvas.
const CHEVRON_W: f32 = 14.;
const CHEVRON_H: f32 = 10.;
const CHEVRON_HALF_W: f32 = 4.5;
const CHEVRON_HALF_H: f32 = 2.25;
const CHEVRON_STROKE: f32 = 2.0;
/// Status dot + concentric halo in the expanded header row (`x = 33pt` in rail).
pub(super) const DOT_SIZE: f32 = 7.;
pub(super) const HALO_SIZE: f32 = 14.;
/// Mini smoothed area sparklines (download & upload).
const SPARKLINE_W: f32 = 54.;
const SPARKLINE_H: f32 = 18.;
const SPARKLINE_SAMPLES: usize = 18;
/// Floor prevents tiny idle background pings from spiking across the sparkline.
const SPARKLINE_FLOOR_BPS: f64 = 4096.;
/// Wrapper dimensions around each rate lane so chevron, number, unit, and
/// sparkline share one smoothly moving coordinate frame.
const LANE_W: f32 = 72.;
/// One direction's sparkline state: normalized points, stroke color, and
/// whether it draws active (full color) instead of the muted idle baseline.
type SparkState = (Vec<f32>, u32, bool);

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StackMetrics {
    pub p: f32,
    pub width: f32,
    pub info_opacity: f32,
    pub rate_progress: f32,
    pub down_x: f32,
    pub down_y: f32,
    pub up_x: f32,
    pub up_y: f32,
    pub num_size: f32,
    pub unit_offset_y: f32,
    pub spark_scale: f32,
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(super) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1. } else { 0. };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn expand_progress(rail_width: f32) -> f32 {
    ((rail_width - SIDEBAR_COLLAPSED_WIDTH) / (SIDEBAR_WIDTH - SIDEBAR_COLLAPSED_WIDTH))
        .clamp(0., 1.)
}

/// Header + proxy rows fade in during the final 20% of expansion (`motion.swift`).
pub(super) fn info_opacity(p: f32) -> f32 {
    smoothstep(0.80, 1.0, p)
}

/// Rate layout morph, chevron arc, and sparkline reveal run across `p ∈ [0.42, 0.89]`.
pub(super) fn rate_progress(p: f32) -> f32 {
    smoothstep(0.42, 0.89, p)
}

/// Quarter-circle arc offset of the chevron center relative to the lane anchor `(x, y)`.
/// At `k = 0` (compact) the chevron sits directly above the number `(0, -17)`.
/// At `k = 1` (expanded) the chevron sits directly to the left of the number `(-(num_w/2 + 2.5), 0)`.
pub(super) fn chevron_offset(num_w: f32, k: f32) -> (f32, f32) {
    let angle = k * std::f32::consts::FRAC_PI_2;
    let dx = -(num_w * 0.5 + 2.5) * angle.sin();
    let dy = -17. * angle.cos();
    (dx, dy)
}

fn estimated_rate_width(s: &str, font_size: f32) -> f32 {
    let mut units = 0.0_f32;
    for ch in s.chars() {
        units += match ch {
            '0'..='9' => 0.60,
            '.' => 0.28,
            '—' => 0.90,
            _ => 0.55,
        };
    }
    units * font_size
}

#[cfg(test)]
pub(super) fn stack_metrics(rail_width: f32) -> StackMetrics {
    let p = expand_progress(rail_width);
    let k = rate_progress(p);
    StackMetrics {
        p,
        width: (rail_width - RAIL_PAD_X * 2.).max(0.),
        info_opacity: info_opacity(p),
        rate_progress: k,
        down_x: lerp(LANE_X_COMPACT, DOWN_X_EXPANDED, p),
        down_y: lerp(DOWN_Y_COMPACT, RATE_Y_EXPANDED, k),
        up_x: lerp(LANE_X_COMPACT, UP_X_EXPANDED, p),
        up_y: lerp(UP_Y_COMPACT, RATE_Y_EXPANDED, k),
        num_size: lerp(NUM_SIZE_COMPACT, NUM_SIZE_EXPANDED, k),
        unit_offset_y: 16. - 2. * k,
        spark_scale: lerp(0.72, 1.0, k),
    }
}

/// Preserves the existing service-status color priority without collapsing
/// core running, system proxy, and TUN into one condition.
pub(super) fn status_color(s: &clashlite::service::Status) -> AdaptiveColor {
    if s.error.is_some() || s.network_error.is_some() {
        super::components::danger_color()
    } else if commands::takeover_warning(s).is_some() {
        warn_color()
    } else if s.phase == Phase::Running && s.network.active() {
        mint()
    } else {
        muted()
    }
}

pub(super) fn short_phase_label(s: &clashlite::service::Status) -> &'static str {
    match s.phase {
        Phase::Starting => t().phase.checking,
        Phase::Idle if s.library.busy => t().phase.processing,
        Phase::Idle if s.yaml.is_empty() => t().phase.no_profile,
        Phase::Running => t().home.running,
        _ if s.error.is_some() => t().phase.failed,
        _ => t().phase.stopped,
    }
}

/// Resolves the System Proxy value label while preserving Windows external and
/// unknown owner states.
pub(super) fn system_proxy_label(s: &clashlite::service::Status) -> (&'static str, bool) {
    let enabled = s.network.system();
    if cfg!(windows) {
        use clashlite::network::ProxyOwner;
        match s.system_proxy.as_ref().map(|p| p.owner) {
            Some(ProxyOwner::External) => (t().system_proxy.external_short, false),
            Some(ProxyOwner::Unknown) => ("—", false),
            Some(ProxyOwner::None) => (t().common.off, false),
            _ if enabled => (t().common.on, true),
            _ => (t().common.off, false),
        }
    } else if enabled {
        (t().common.on, true)
    } else {
        (t().common.off, false)
    }
}

/// Formats a byte rate into `(value, unit)` compact enough for both the
/// `66pt` collapsed rail and half of the `176pt` expanded sidebar without
/// clipping, ellipsis, or mid-morph precision jumps.
pub(super) fn compact_rate_parts(value: u64) -> (String, &'static str) {
    const KIB: f64 = 1024.;
    const MIB: f64 = 1024. * 1024.;
    const GIB: f64 = 1024. * 1024. * 1024.;
    if value < 1024 {
        (value.to_string(), "B/s")
    } else if value < 1024 * 1024 {
        (format!("{:.0}", value as f64 / KIB), "KiB/s")
    } else if value < 1024 * 1024 * 1024 {
        let m = value as f64 / MIB;
        if m >= 100. {
            (format!("{m:.0}"), "MiB/s")
        } else {
            (format!("{m:.1}"), "MiB/s")
        }
    } else {
        let g = value as f64 / GIB;
        if g >= 10. {
            (format!("{g:.0}"), "GiB/s")
        } else {
            (format!("{g:.1}"), "GiB/s")
        }
    }
}

fn compact_rate_text(value: u64) -> String {
    let (num, unit) = compact_rate_parts(value);
    format!("{num} {unit}")
}

/// Extracts up to `count` normalized single-direction samples (`down` or `up`).
pub(super) fn sparkline_points(
    samples: &VecDeque<(u64, u64)>,
    count: usize,
    down: bool,
) -> Vec<f32> {
    if count == 0 || samples.is_empty() {
        return Vec::new();
    }
    let start = samples.len().saturating_sub(count);
    let mut values = Vec::with_capacity(samples.len() - start);
    let mut peak = SPARKLINE_FLOOR_BPS;
    for &(d, u) in samples.iter().skip(start) {
        let v = (if down { d } else { u }) as f64;
        if v > peak {
            peak = v;
        }
        values.push(v);
    }
    values
        .into_iter()
        .map(|v| (v / peak).clamp(0., 1.) as f32)
        .collect()
}

/// Draws a rounded `9×4.5pt` chevron (`down = true` -> blue V, `false` -> green Λ)
/// with `2pt` stroke and rounded caps/joins.
pub(super) fn chevron_drawing(down: bool, color_rgb: u32) -> nsh_core::canvas::Drawing {
    let mut drawing = super::view_box_drawing(CHEVRON_W, CHEVRON_H, false);
    let cx = CHEVRON_W * 0.5;
    let cy = CHEVRON_H * 0.5;
    let dir = if down { 1.0_f32 } else { -1.0_f32 };
    let ops = [
        PathOp::MoveTo(
            Num::Const(cx - CHEVRON_HALF_W),
            Num::Const(cy - CHEVRON_HALF_H * dir),
        ),
        PathOp::LineTo(Num::Const(cx), Num::Const(cy + CHEVRON_HALF_H * dir)),
        PathOp::LineTo(
            Num::Const(cx + CHEVRON_HALF_W),
            Num::Const(cy - CHEVRON_HALF_H * dir),
        ),
    ];
    drawing
        .ops
        .push(CanvasOp::LineWidth(Num::Const(CHEVRON_STROKE)));
    drawing.ops.push(CanvasOp::LineCap(LineCap::Round));
    drawing.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(super::color_rgba(
            color_rgb, 1.0,
        ))));
    drawing.ops.push(CanvasOp::Stroke(Some(Arc::from(ops))));
    drawing
}

/// Draws a smoothed cubic Bézier sparkline with a faint vertical gradient fill
/// underneath. Falls back to a muted flat baseline when inactive or all-zero.
pub(super) fn sparkline_drawing(
    values: &[f32],
    color_rgb: u32,
    active: bool,
) -> nsh_core::canvas::Drawing {
    let mut drawing = super::view_box_drawing(SPARKLINE_W, SPARKLINE_H, true);
    let pad_top = 2.0_f32;
    let base_y = SPARKLINE_H - 1.5;
    let usable_h = base_y - pad_top;
    let mut stroke_ops = Vec::with_capacity(values.len().max(2));
    if !active || values.len() < 2 {
        stroke_ops.push(PathOp::MoveTo(Num::Const(0.75), Num::Const(base_y)));
        stroke_ops.push(PathOp::LineTo(
            Num::Const(SPARKLINE_W - 0.75),
            Num::Const(base_y),
        ));
    } else {
        let span_x = SPARKLINE_W - 1.5;
        let step = span_x / (values.len() - 1) as f32;
        let pts: Vec<(f32, f32)> = values
            .iter()
            .enumerate()
            .map(|(idx, &v)| {
                (
                    0.75 + idx as f32 * step,
                    base_y - usable_h * v.clamp(0., 1.),
                )
            })
            .collect();
        stroke_ops.push(PathOp::MoveTo(Num::Const(pts[0].0), Num::Const(pts[0].1)));
        for pair in pts.windows(2) {
            let (prev, cur) = (pair[0], pair[1]);
            let mid_x = (prev.0 + cur.0) * 0.5;
            stroke_ops.push(PathOp::CubicTo([
                Num::Const(mid_x),
                Num::Const(prev.1),
                Num::Const(mid_x),
                Num::Const(cur.1),
                Num::Const(cur.0),
                Num::Const(cur.1),
            ]));
        }
        let mut fill_ops = stroke_ops.clone();
        fill_ops.push(PathOp::LineTo(
            Num::Const(pts[pts.len() - 1].0),
            Num::Const(SPARKLINE_H),
        ));
        fill_ops.push(PathOp::LineTo(
            Num::Const(pts[0].0),
            Num::Const(SPARKLINE_H),
        ));
        fill_ops.push(PathOp::Close);
        let gradient = CanvasGradient {
            shape: GradientShape::Linear {
                start: nsh_core::Point::new(px(0.), px(pad_top)),
                end: nsh_core::Point::new(px(0.), px(SPARKLINE_H)),
            },
            stops: vec![
                (Percentage(0.0), super::color_rgba(color_rgb, 0.16)),
                (Percentage(1.0), super::color_rgba(color_rgb, 0.0)),
            ],
        };
        drawing
            .ops
            .push(CanvasOp::FillStyle(Paint::Gradient(Arc::new(gradient))));
        drawing
            .ops
            .push(CanvasOp::Fill(Some(Arc::from(fill_ops)), FillRule::NonZero));
    }
    let alpha = if active { 1.0 } else { 0.28 };
    drawing.ops.push(CanvasOp::LineWidth(Num::Const(1.2)));
    drawing.ops.push(CanvasOp::LineCap(LineCap::Round));
    drawing.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(super::color_rgba(
            color_rgb, alpha,
        ))));
    drawing
        .ops
        .push(CanvasOp::Stroke(Some(Arc::from(stroke_ops))));
    drawing
}

fn compact_tooltip_text(
    s: &clashlite::service::Status,
    live_rate: Option<clashlite::core::Rate>,
) -> String {
    let running = s.phase == Phase::Running;
    let (sys_val, _) = system_proxy_label(s);
    let tun_val = if s.network.tun() {
        t().common.on
    } else {
        t().common.off
    };
    let down = match live_rate {
        Some(r) if running => compact_rate_text(r.down),
        _ => "—".to_owned(),
    };
    let up = match live_rate {
        Some(r) if running => compact_rate_text(r.up),
        _ => "—".to_owned(),
    };
    format!(
        "{}\n{}：{}\n{}：{}\n{}：{}\n{}：{}",
        short_phase_label(s),
        t().common.system_proxy,
        sys_val,
        t().common.tun_mode,
        tun_val,
        t().links.down_speed,
        down,
        t().links.up_speed,
        up
    )
}

/// Builds the borderless persistent service-status & live-speed region shared
/// across expanded and collapsed sidebar states. Driven solely by `SidebarAnim`
/// signals so toggling never remounts rate lanes or jumps Settings.
pub(super) fn sidebar_status_card(
    page: Signal<Page>,
    anim: super::shell::SidebarAnim,
    inputs: Inputs,
) -> impl IntoElement {
    // Per-direction sparkline state (normalized points, color, drawn active).
    // Each direction is memoized separately, so a tick that changes only one
    // direction's sample window never recomputes or repaints the other, and
    // idle, collapsed, or hidden ticks return the previous state unchanged.
    let make_spark = |down: bool| {
        let prev = std::rc::Rc::new(std::cell::RefCell::new(None::<SparkState>));
        nsh_core::element::computed(move || {
            let _ = inputs.live_rate.get();
            let _ = inputs.sidebar_status_rev.get();
            if anim.shown_small.get()
                || !session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            {
                return prev.borrow().clone().unwrap_or_else(|| {
                    (
                        Vec::new(),
                        if down { accent_hex() } else { mint_hex() },
                        false,
                    )
                });
            }
            let active = session::status().phase == Phase::Running;
            let color = if down { accent_hex() } else { mint_hex() };
            let traffic = session::home_traffic();
            let len = traffic.samples.len().min(SPARKLINE_SAMPLES);
            let all_zero = traffic
                .samples
                .iter()
                .rev()
                .take(SPARKLINE_SAMPLES)
                .all(|&(d, u)| d == 0 && u == 0);
            let idle = !active || len < 2 || all_zero;
            let state: SparkState = if idle {
                (Vec::new(), color, false)
            } else {
                (
                    sparkline_points(&traffic.samples, SPARKLINE_SAMPLES, down),
                    color,
                    true,
                )
            };
            *prev.borrow_mut() = Some(state.clone());
            state
        })
    };
    let spark_down = make_spark(true);
    let spark_up = make_spark(false);

    // Expanded header row: `── ● 运行中 ───────────`
    // Outer `left=0, w=10` hairline + `gap=4` puts the `14×14` halo center
    // at local `x = 21pt` (`12 + 21 = 33pt` in sidebar, matching nav icons).
    let status_dot_el = view()
        .test_id("sidebar-status-dot")
        .w(px(HALO_SIZE))
        .h(px(HALO_SIZE))
        .flex_shrink(0.)
        .child(dynamic(move || {
            let _ = inputs.sidebar_status_rev.get();
            let s = session::status();
            let color = status_color(&s);
            let pulsing = busy_dot(&s);
            view()
                .w(px(HALO_SIZE))
                .h(px(HALO_SIZE))
                .rounded(px(HALO_SIZE / 2.))
                .bg(with_alpha(color, 36))
                .items_center()
                .justify_center()
                .when(pulsing && !reduce_motion(), |v| v.animate_pulse())
                .child(
                    view()
                        .w(px(DOT_SIZE))
                        .h(px(DOT_SIZE))
                        .rounded(px(DOT_SIZE / 2.))
                        .bg(color),
                )
        }));

    let header_row = view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .top(px(1.))
        .h(px(20.))
        .flex_row()
        .items_center()
        .child(view().w(px(10.)).h(px(1.)).flex_shrink(0.).bg(group_rule()))
        .child(view().w(px(4.)).flex_shrink(0.))
        .child(status_dot_el)
        .child(view().w(px(6.)).flex_shrink(0.))
        .child(
            text(move || {
                let _ = inputs.sidebar_status_rev.get();
                let _ = inputs.locale_rev.get();
                SharedString::from(short_phase_label(&session::status()))
            })
            .text_size(px(11.))
            .font_weight(weight_semibold())
            .text_color(muted())
            .number_of_lines(1)
            .flex_shrink(1.),
        )
        .child(view().w(px(6.)).flex_shrink(0.))
        .child(view().flex_1().min_w(px(4.)).h(px(1.)).bg(group_rule()));

    // Statically mounted proxy rows so their NodeIds remain invariant across
    // status ticks and page/tab switches.
    let proxy_row = |id: &'static str, is_tun: bool| {
        view()
            .test_id(id)
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(20.))
            .gap(px(4.))
            .child(
                text(move || {
                    let _ = inputs.locale_rev.get();
                    SharedString::from(if is_tun {
                        t().common.tun_mode
                    } else {
                        t().common.system_proxy
                    })
                })
                .text_size(px(11.5))
                .text_color(muted())
                .number_of_lines(1),
            )
            .child(dynamic(move || {
                let _ = inputs.sidebar_status_rev.get();
                let _ = inputs.locale_rev.get();
                let s = session::status();
                let (label, on) = if is_tun {
                    let on = s.network.tun();
                    (if on { t().common.on } else { t().common.off }, on)
                } else {
                    system_proxy_label(&s)
                };
                text(label)
                    .text_size(px(11.5))
                    .font_weight(if on {
                        weight_semibold()
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if on { mint() } else { muted() })
                    .number_of_lines(1)
                    .flex_shrink(0.)
            }))
    };

    let info_layer = view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w(px(SIDEBAR_WIDTH - RAIL_PAD_X * 2.))
        .h(px(66.))
        .pointer_events(PointerEvents::None)
        .opacity(move || anim.info_opacity.get())
        .child(header_row)
        .child(
            view()
                .absolute()
                .left(px(8.))
                .right(px(8.))
                .top(px(24.))
                .child(proxy_row("sidebar-system", false))
                .child(proxy_row("sidebar-tun", true)),
        );

    let rate_lane = |id: &'static str, down: bool, spark: nsh_core::element::Memo<SparkState>| {
        let rate_parts = move || -> (String, &'static str) {
            let _ = inputs.sidebar_status_rev.get();
            let running = session::status().phase == Phase::Running;
            match inputs.live_rate.get() {
                Some(r) if running => compact_rate_parts(if down { r.down } else { r.up }),
                _ => ("—".to_owned(), ""),
            }
        };
        let spark_view = view()
            .absolute()
            .left(px(LANE_W * 0.5 - SPARKLINE_W * 0.5))
            .top(move || px(lerp(22., 12., anim.rate_progress.get()) + 21.))
            .w(px(SPARKLINE_W))
            .h(px(SPARKLINE_H))
            .opacity(move || anim.rate_progress.get())
            .scale(move || lerp(0.72, 1.0, anim.rate_progress.get()))
            .child(
                canvas(move || {
                    spark.with(|(points, color, active)| sparkline_drawing(points, *color, *active))
                })
                .w(px(SPARKLINE_W))
                .h(px(SPARKLINE_H)),
            );

        let chevron_view = view()
            .absolute()
            .left(move || {
                let k = anim.rate_progress.get();
                let (num, _) = rate_parts();
                let size = lerp(NUM_SIZE_COMPACT, NUM_SIZE_EXPANDED, k);
                let (dx, _) = chevron_offset(estimated_rate_width(&num, size), k);
                px(LANE_W * 0.5 + dx - CHEVRON_W * 0.5)
            })
            .top(move || {
                let k = anim.rate_progress.get();
                let cy = lerp(22., 12., k);
                let (_, dy) = chevron_offset(0., k);
                px(cy + dy - CHEVRON_H * 0.5)
            })
            .w(px(CHEVRON_W))
            .h(px(CHEVRON_H))
            .child(
                canvas(move || {
                    let _ = dark();
                    let rgb = if down { accent_hex() } else { mint_hex() };
                    chevron_drawing(down, rgb)
                })
                .w(px(CHEVRON_W))
                .h(px(CHEVRON_H)),
            );

        let num_view = view()
            .absolute()
            .left(move || px(LANE_W * 0.5 + 7. * anim.rate_progress.get() - 30.))
            .top(move || px(lerp(22., 12., anim.rate_progress.get()) - 10.))
            .w(px(60.))
            .h(px(20.))
            .items_center()
            .justify_center()
            .child(
                text(move || SharedString::from(rate_parts().0))
                    .tabular_nums()
                    .text_size(move || {
                        px(lerp(
                            NUM_SIZE_COMPACT,
                            NUM_SIZE_EXPANDED,
                            anim.rate_progress.get(),
                        ))
                    })
                    .font_weight(weight_semibold())
                    .text_color(move || {
                        let _ = inputs.sidebar_status_rev.get();
                        let running = session::status().phase == Phase::Running;
                        if running && inputs.live_rate.get().is_some() {
                            ink()
                        } else {
                            muted()
                        }
                    })
                    .number_of_lines(1),
            );

        let unit_view = view()
            .absolute()
            .left(px(LANE_W * 0.5 - 28.))
            .top(move || {
                let k = anim.rate_progress.get();
                let cy = lerp(22., 12., k);
                px(cy + (16. - 2. * k) - 7.)
            })
            .w(px(56.))
            .h(px(14.))
            .items_center()
            .justify_center()
            .child(
                text(move || SharedString::from(rate_parts().1))
                    .text_size(px(UNIT_SIZE))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(muted())
                    .number_of_lines(1),
            );

        view()
            .test_id(id)
            .label(if down {
                t().links.down_speed
            } else {
                t().links.up_speed
            })
            .absolute()
            .left(move || {
                let p = anim.expand_progress.get();
                let x = lerp(
                    LANE_X_COMPACT,
                    if down { DOWN_X_EXPANDED } else { UP_X_EXPANDED },
                    p,
                );
                px(x - LANE_W * 0.5)
            })
            .top(move || {
                let k = anim.rate_progress.get();
                let y = lerp(
                    if down { DOWN_Y_COMPACT } else { UP_Y_COMPACT },
                    RATE_Y_EXPANDED,
                    k,
                );
                px(y - lerp(22., 12., k))
            })
            .w(px(LANE_W))
            .h(move || px(lerp(44., 62., anim.rate_progress.get())))
            .pointer_events(PointerEvents::None)
            .child(spark_view)
            .child(chevron_view)
            .child(num_view)
            .child(unit_view)
    };

    let tip = view()
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || {
            if !anim.shown_small.get() {
                return view().into_element();
            }
            let _ = inputs.sidebar_status_rev.get();
            let _ = inputs.locale_rev.get();
            let s = session::status();
            let summary = compact_tooltip_text(&s, inputs.live_rate.get());
            view()
                .px_2()
                .py(px(6.))
                .rounded(px(super::components::SUBCARD_RADIUS))
                .bg(super::components::surface_alt())
                .border_1()
                .border_color(edge())
                .child(text(summary).text_size(px(11.5)).text_color(ink()))
                .into_element()
        }));

    button()
        .test_id("sidebar-status-card")
        .accessibility_label(move || {
            let _ = inputs.sidebar_status_rev.get();
            let _ = inputs.locale_rev.get();
            Some(SharedString::from(
                commands::phase_label(&session::status()),
            ))
        })
        .tooltip(tip)
        .on_press(move || navigate(page, Page::Home))
        .cursor_pointer()
        .relative()
        .w(move || px((anim.rail_width.get() - RAIL_PAD_X * 2.).max(0.)))
        .h(px(STACK_HEIGHT))
        .active(|s| s.opacity(super::components::PRESSED_OPACITY))
        .child(info_layer)
        .child(rate_lane("sidebar-download", true, spark_down))
        .child(rate_lane("sidebar-upload", false, spark_up))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_metrics_match_motion_swift_endpoints_and_midpoint() {
        let compact = stack_metrics(SIDEBAR_COLLAPSED_WIDTH);
        assert_eq!(compact.p, 0.);
        assert_eq!(compact.width, 42.);
        assert_eq!(compact.info_opacity, 0.);
        assert_eq!(compact.rate_progress, 0.);
        assert_eq!(compact.down_x, LANE_X_COMPACT);
        assert_eq!(compact.up_x, LANE_X_COMPACT);
        assert_eq!(compact.down_y, DOWN_Y_COMPACT);
        assert_eq!(compact.up_y, UP_Y_COMPACT);
        assert_eq!(compact.num_size, NUM_SIZE_COMPACT);
        assert_eq!(compact.unit_offset_y, 16.);
        assert_eq!(RAIL_PAD_X + compact.down_x, 33.);

        let expanded = stack_metrics(SIDEBAR_WIDTH);
        assert_eq!(expanded.p, 1.);
        assert_eq!(expanded.width, 152.);
        assert_eq!(expanded.info_opacity, 1.);
        assert_eq!(expanded.rate_progress, 1.);
        assert_eq!(expanded.down_y, RATE_Y_EXPANDED);
        assert_eq!(expanded.up_y, RATE_Y_EXPANDED);
        assert_eq!(expanded.num_size, NUM_SIZE_EXPANDED);
        assert_eq!(expanded.unit_offset_y, 14.);
        // Symmetric quarters of the 176pt sidebar.
        assert_eq!(RAIL_PAD_X + expanded.down_x, 44.);
        assert_eq!(RAIL_PAD_X + expanded.up_x, 132.);

        // Midpoint `p = 0.52` matches `motion.swift` `mid.png`:
        // header/proxy rows still hidden, rate lanes mid-morph, sparklines faint.
        let mid = stack_metrics(lerp(SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, 0.52));
        assert_eq!(mid.info_opacity, 0.);
        assert!(mid.rate_progress > 0. && mid.rate_progress < 0.3);
        assert!(mid.down_y > DOWN_Y_COMPACT && mid.down_y < RATE_Y_EXPANDED);
        assert!(mid.up_y < UP_Y_COMPACT && mid.up_y > RATE_Y_EXPANDED);
        assert!(mid.down_x < mid.up_x);

        // Late `p = 0.90`: rates settled, header/proxy rows mid-fade.
        let late = stack_metrics(lerp(SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, 0.90));
        assert_eq!(late.rate_progress, 1.);
        assert!(late.info_opacity > 0. && late.info_opacity < 1.);
    }

    #[test]
    fn chevron_offset_traces_quarter_circle_arc() {
        let (dx0, dy0) = chevron_offset(36., 0.);
        assert!(dx0.abs() < 1e-4);
        assert!((dy0 + 17.).abs() < 1e-4);

        let (dx1, dy1) = chevron_offset(36., 1.);
        assert!((dx1 + 20.5).abs() < 1e-4);
        assert!(dy1.abs() < 1e-4);

        let (dxm, dym) = chevron_offset(36., 0.5);
        assert!(dxm < 0. && dym < 0.);
    }

    #[test]
    fn compact_rate_parts_covers_b_through_gib() {
        assert_eq!(compact_rate_parts(0), ("0".into(), "B/s"));
        assert_eq!(compact_rate_parts(237), ("237".into(), "B/s"));
        assert_eq!(compact_rate_parts(1024), ("1".into(), "KiB/s"));
        assert_eq!(compact_rate_parts(128 * 1024), ("128".into(), "KiB/s"));
        assert_eq!(compact_rate_parts(999 * 1024), ("999".into(), "KiB/s"));
        assert_eq!(
            compact_rate_parts((12.4 * 1024. * 1024.) as u64),
            ("12.4".into(), "MiB/s")
        );
        assert_eq!(
            compact_rate_parts(123 * 1024 * 1024),
            ("123".into(), "MiB/s")
        );
        assert_eq!(
            compact_rate_parts((1.25 * 1024. * 1024. * 1024.) as u64),
            ("1.2".into(), "GiB/s")
        );
        assert_eq!(
            compact_rate_parts(12 * 1024 * 1024 * 1024),
            ("12".into(), "GiB/s")
        );
    }

    #[test]
    fn sparklines_separate_download_and_upload_and_draw_valid_ops() {
        let mut samples = VecDeque::new();
        assert!(sparkline_points(&samples, SPARKLINE_SAMPLES, true).is_empty());

        // Small background traffic stays low thanks to the 4 KiB/s floor.
        samples.push_back((100, 1000));
        samples.push_back((200, 2000));
        let down_low = sparkline_points(&samples, SPARKLINE_SAMPLES, true);
        let up_low = sparkline_points(&samples, SPARKLINE_SAMPLES, false);
        assert!(down_low.iter().all(|&v| v < 0.1));
        assert!(up_low[1] > down_low[1]);

        for i in 0..30u64 {
            samples.push_back((i * 2048, (30 - i) * 1024));
        }
        let down_scaled = sparkline_points(&samples, SPARKLINE_SAMPLES, true);
        let up_scaled = sparkline_points(&samples, SPARKLINE_SAMPLES, false);
        assert_eq!(down_scaled.len(), SPARKLINE_SAMPLES);
        assert_eq!(up_scaled.len(), SPARKLINE_SAMPLES);
        assert!((*down_scaled.last().unwrap() - 1.0).abs() < 1e-4);
        assert!(*up_scaled.first().unwrap() > *up_scaled.last().unwrap());

        assert!(
            !sparkline_drawing(&down_scaled, 0x146cd6, true)
                .ops
                .is_empty()
        );
        assert!(!sparkline_drawing(&[], 0x0e8363, false).ops.is_empty());
        assert!(!chevron_drawing(true, 0x146cd6).ops.is_empty());
        assert!(!chevron_drawing(false, 0x0e8363).ops.is_empty());
    }

    #[test]
    fn status_color_and_label_preserve_priority() {
        let mut s = clashlite::service::Status {
            phase: Phase::Idle,
            ..Default::default()
        };
        assert_eq!(short_phase_label(&s), t().phase.no_profile);
        assert_eq!(status_color(&s), muted());

        s.yaml = "profile.yaml".into();
        assert_eq!(short_phase_label(&s), t().phase.stopped);
        assert_eq!(status_color(&s), muted());

        s.phase = Phase::Starting;
        assert_eq!(short_phase_label(&s), t().phase.checking);

        s.phase = Phase::Running;
        s.network = clashlite::network::Mode::Tun;
        assert_eq!(short_phase_label(&s), t().home.running);
        assert_eq!(status_color(&s), mint());

        s.network_error = Some("boom".into());
        assert_eq!(status_color(&s), super::super::components::danger_color());
    }

    fn spark_canvas_counts(
        items: &[nsh_core::MountItem],
    ) -> (usize, usize, Vec<(nsh_core::NodeId, usize)>) {
        let mut canvas_ids: Vec<nsh_core::NodeId> = Vec::new();
        let mut creates = 0usize;
        let mut draws: Vec<(nsh_core::NodeId, usize)> = Vec::new();
        for item in items {
            match item {
                nsh_core::MountItem::Create {
                    id,
                    kind: nsh_core::ViewKind::Canvas,
                } => {
                    creates += 1;
                    if !canvas_ids.contains(id) {
                        canvas_ids.push(*id);
                    }
                }
                nsh_core::MountItem::Canvas { id, .. } => {
                    if !canvas_ids.contains(id) {
                        canvas_ids.push(*id);
                    }
                    match draws.iter_mut().find(|(seen, _)| seen == id) {
                        Some((_, count)) => *count += 1,
                        None => draws.push((*id, 1)),
                    }
                }
                _ => {}
            }
        }
        let removed = items
            .iter()
            .filter(|item| {
                matches!(item, nsh_core::MountItem::Remove { id } | nsh_core::MountItem::Delete { id } if canvas_ids.contains(id))
            })
            .count();
        (creates, removed, draws)
    }

    fn spark_tick(inputs: Inputs, down: bool) {
        let mut s = (*session::status()).clone();
        // Mutate the newest sample in place, so only one direction's window
        // changes and the other direction's points stay identical.
        let pair = {
            let samples = std::sync::Arc::make_mut(&mut s.samples);
            let slot = samples.back_mut().expect("seeded samples");
            if down {
                slot.0 += 7_919;
            } else {
                slot.1 += 6_001;
            }
            *slot
        };
        s.rate = Some(clashlite::core::Rate {
            down: pair.0,
            up: pair.1,
        });
        session::note_status(s);
        inputs.live_rate.set(session::rate());
        inputs
            .sidebar_status_rev
            .set(inputs.sidebar_status_rev.get_untracked().wrapping_add(1));
    }

    #[test]
    fn sidebar_sparklines_update_in_place_and_skip_unchanged_direction() {
        #[component]
        fn SidebarPreview() -> impl IntoElement {
            let mut inputs = Inputs::new();
            inputs.page = signal(Page::Settings);
            let page = inputs.page;
            let visible = signal(true);
            let rev = signal(0);
            let collapsed = signal(false);
            view()
                .flex_1()
                .child(crate::ui::shell::shell(
                    visible, page, rev, collapsed, inputs,
                ))
                .child(
                    button()
                        .on_press(move || spark_tick(inputs, true))
                        .child(text("spark down tick")),
                )
                .child(
                    button()
                        .on_press(move || spark_tick(inputs, false))
                        .child(text("spark up tick")),
                )
        }
        let _session = crate::ui::tests::preview_session();
        crate::ui::dashboard::tests::install_preview_session();
        let old = session::status();
        let was_visible = session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed);
        session::VISIBLE.store(true, std::sync::atomic::Ordering::Relaxed);
        let seeded: VecDeque<(u64, u64)> = (0..45).map(|_| (50_000, 30_000)).collect();
        session::note_status(clashlite::service::Status {
            phase: Phase::Running,
            rate: Some(clashlite::core::Rate {
                down: 50_000,
                up: 30_000,
            }),
            samples: std::sync::Arc::new(seeded),
            ..Default::default()
        });
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SidebarPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
            .unwrap();
        app.wait_for("id:sidebar-status-card").unwrap();
        app.settle();
        // The headless window reports itself hidden on mount; the sparkline
        // effect only runs while the window is visible.
        session::VISIBLE.store(true, std::sync::atomic::Ordering::Relaxed);
        let observed_items = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = observed_items.clone();
        app.observe(move |_, batch| {
            sink.lock().unwrap().extend(batch.items.iter().cloned());
        });
        for _ in 0..3 {
            app.press("spark down tick").unwrap();
            app.settle();
        }
        let (creates, removed, draws) = spark_canvas_counts(&observed_items.lock().unwrap());
        eprintln!("SIDEBAR_DOWN creates={creates} removed={removed} draws={draws:?}");
        assert_eq!(creates, 0, "sparkline canvas was recreated on ticks");
        assert_eq!(removed, 0, "sparkline canvas was removed on ticks");
        assert_eq!(draws.len(), 1, "download-only ticks redrew both sparklines");
        assert_eq!(draws[0].1, 3, "each download tick should redraw once");
        let down_id = draws[0].0;

        for _ in 0..2 {
            app.press("spark up tick").unwrap();
            app.settle();
        }
        let (creates, removed, draws) = spark_canvas_counts(&observed_items.lock().unwrap());
        eprintln!(
            "SIDEBAR_UP creates={creates} removed={removed} draws={draws:?} down_id={down_id:?}"
        );
        assert_eq!(creates, 0, "sparkline canvas was recreated on ticks");
        assert_eq!(removed, 0, "sparkline canvas was removed on ticks");
        assert_eq!(draws.len(), 2, "upload ticks should redraw only upload");
        let down_draws = draws.iter().find(|(id, _)| *id == down_id).map(|(_, n)| *n);
        let up_draws = draws
            .iter()
            .filter(|(id, _)| *id != down_id)
            .map(|(_, n)| *n)
            .sum::<usize>();
        assert_eq!(down_draws, Some(3), "upload ticks redrew download");
        assert_eq!(up_draws, 2, "each upload tick should redraw upload once");

        session::note_status((*old).clone());
        session::VISIBLE.store(was_visible, std::sync::atomic::Ordering::Relaxed);
    }
}
