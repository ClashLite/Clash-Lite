//! Continuous morphing sidebar network status card.
//!
//! Expands to a 152×116pt status card (running state + sparkline, system
//! proxy & TUN rows, hairline divider, download/upload speeds) and contracts
//! to a 42×36pt status button anchored at the bottom-left above Settings.
//! A single persistent dot+halo element stays horizontally locked at x = 33pt
//! across the entire transition and glides vertically with the card top.

use super::components::{
    CARD_RADIUS, SPEED_DOWN, SPEED_UP, SUBCARD_RADIUS, accent, busy_dot, edge, group_rule, ink,
    mint, mint_hex, muted, symbol, tone, warn_color, weight_semibold, with_alpha,
};
use super::{
    Inputs, Page, Phase, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, commands, navigate, session, t,
};
use nsh_base::button;
use nsh_core::canvas::{CanvasOp, LineCap, LineJoin, Num, Paint, PathOp};
use nsh_core::element::*;
use nsh_core::prelude::dark;
use std::collections::VecDeque;
use std::sync::Arc;

pub(super) const CARD_HEIGHT_COMPACT: f32 = 36.;
pub(super) const CARD_HEIGHT_EXPANDED: f32 = 116.;
pub(super) const CARD_PAD_X: f32 = 12.;
pub(super) const CARD_WIDTH_EXPANDED: f32 = SIDEBAR_WIDTH - CARD_PAD_X * 2.; // 152pt
pub(super) const CARD_RADIUS_COMPACT: f32 = SUBCARD_RADIUS; // 10pt
pub(super) const CARD_RADIUS_EXPANDED: f32 = CARD_RADIUS; // 12pt
pub(super) const DOT_SIZE: f32 = 8.;
pub(super) const HALO_SIZE: f32 = 18.;
/// Keeps the dot centered at x = 33pt inside the sidebar (`12 + 21`), matching
/// `nav_button_bare` glyphs in both expanded and collapsed states.
pub(super) const DOT_CENTER_X: f32 = 21.;
/// Exact vertical center of the compact 36pt button and Row 1 in the expanded card.
pub(super) const DOT_CENTER_Y: f32 = 18.;
const SPARKLINE_W: f32 = 44.;
const SPARKLINE_H: f32 = 16.;
const SPARKLINE_SAMPLES: usize = 28;
/// Floor prevents tiny idle background pings from spiking across the sparkline.
const SPARKLINE_FLOOR_BPS: f64 = 4096.;

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CardMetrics {
    pub p: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub status_label_opacity: f32,
    pub details_opacity: f32,
    pub sparkline_opacity: f32,
    pub divider_opacity: f32,
    pub details_offset_y: f32,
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

#[cfg(test)]
pub(super) fn card_metrics(rail_width: f32) -> CardMetrics {
    let p = expand_progress(rail_width);
    let details_opacity = smoothstep(0.85, 1.0, p);
    CardMetrics {
        p,
        width: (rail_width - CARD_PAD_X * 2.).max(0.),
        height: lerp(CARD_HEIGHT_COMPACT, CARD_HEIGHT_EXPANDED, p),
        radius: lerp(CARD_RADIUS_COMPACT, CARD_RADIUS_EXPANDED, p),
        status_label_opacity: smoothstep(0.42, 0.78, p),
        details_opacity,
        sparkline_opacity: smoothstep(0.82, 1.0, p),
        divider_opacity: smoothstep(0.82, 1.0, p),
        details_offset_y: (1. - details_opacity) * 3.,
    }
}

pub(super) fn card_bg() -> AdaptiveColor {
    tone(0x1e2025, 0xfefeff)
}

pub(super) fn card_hover_bg() -> AdaptiveColor {
    tone(0x25282f, 0xf5f7fa)
}

pub(super) fn card_border() -> AdaptiveColor {
    tone(0x2e323a, 0xe0e4ea)
}

pub(super) fn card_hover_border() -> AdaptiveColor {
    tone(0x3c424d, 0xcfd5df)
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

pub(super) fn status_hex(s: &clashlite::service::Status) -> u32 {
    let is_dark = dark();
    if s.error.is_some() || s.network_error.is_some() {
        if is_dark { 0xf06e6e } else { 0xc83741 }
    } else if commands::takeover_warning(s).is_some() {
        if is_dark { 0xeab348 } else { 0xb06a00 }
    } else if s.phase == Phase::Running && s.network.active() {
        mint_hex()
    } else if is_dark {
        0x727884
    } else {
        0x9aa2b1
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

/// Formats a byte rate into `(value, unit)` compact enough for one half of the
/// 152pt card without ellipsis or layout jitter across B/s through GiB/s.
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

/// Extracts up to `count` normalized total-rate samples (`down + up`).
pub(super) fn sparkline_points(samples: &VecDeque<(u64, u64)>, count: usize) -> Vec<f32> {
    if count == 0 || samples.is_empty() {
        return Vec::new();
    }
    let start = samples.len().saturating_sub(count);
    let mut totals = Vec::with_capacity(samples.len() - start);
    let mut peak = SPARKLINE_FLOOR_BPS;
    for &(down, up) in samples.iter().skip(start) {
        let total = down.saturating_add(up) as f64;
        if total > peak {
            peak = total;
        }
        totals.push(total);
    }
    totals
        .into_iter()
        .map(|v| (v / peak).clamp(0., 1.) as f32)
        .collect()
}

pub(super) fn sparkline_drawing(
    values: &[f32],
    color_rgb: u32,
    active: bool,
) -> nsh_core::canvas::Drawing {
    let mut drawing = super::view_box_drawing(SPARKLINE_W, SPARKLINE_H, false);
    let pad_y = 2.0_f32;
    let base_y = SPARKLINE_H - pad_y;
    let usable_h = SPARKLINE_H - pad_y * 2.;
    let mut ops = Vec::with_capacity(values.len().max(2));
    if !active || values.len() < 2 {
        ops.push(PathOp::MoveTo(Num::Const(0.75), Num::Const(base_y)));
        ops.push(PathOp::LineTo(
            Num::Const(SPARKLINE_W - 0.75),
            Num::Const(base_y),
        ));
    } else {
        let span_x = SPARKLINE_W - 1.5;
        let step = span_x / (values.len() - 1) as f32;
        for (idx, &v) in values.iter().enumerate() {
            let x = 0.75 + idx as f32 * step;
            let y = base_y - usable_h * v.clamp(0., 1.);
            ops.push(if idx == 0 {
                PathOp::MoveTo(Num::Const(x), Num::Const(y))
            } else {
                PathOp::LineTo(Num::Const(x), Num::Const(y))
            });
        }
    }
    let alpha = if active { 0.95 } else { 0.35 };
    drawing.ops.push(CanvasOp::LineWidth(Num::Const(1.35)));
    drawing.ops.push(CanvasOp::LineCap(LineCap::Round));
    drawing.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(super::color_rgba(
            color_rgb, alpha,
        ))));
    drawing.ops.push(CanvasOp::Stroke(Some(Arc::from(ops))));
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

/// Builds the single persistent status card shared between expanded and
/// collapsed sidebar states. Driven exclusively by `SidebarAnim` signals so
/// toggling the sidebar never remounts or jumps the card or indicator dot.
pub(super) fn sidebar_status_card(
    page: Signal<Page>,
    anim: super::shell::SidebarAnim,
    inputs: Inputs,
) -> impl IntoElement {
    let spark_drawing = signal_with(
        None::<nsh_core::canvas::Drawing>,
        nsh_core::element::reactive::SignalEquals::Never,
    );
    let last_spark = std::rc::Rc::new(std::cell::RefCell::new(None::<(bool, u32, usize, bool)>));
    let last_spark_eff = last_spark.clone();
    effect(move || {
        let _ = inputs.live_rate.get();
        let _ = inputs.sidebar_status_rev.get();
        let collapsed = anim.shown_small.get();
        if collapsed || !session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let s = session::status();
        let active = s.phase == Phase::Running;
        let is_dark = dark();
        let rgb = status_hex(&s);
        let traffic = session::home_traffic();
        let len = traffic.samples.len().min(SPARKLINE_SAMPLES);
        let all_zero = traffic
            .samples
            .iter()
            .rev()
            .take(SPARKLINE_SAMPLES)
            .all(|&(d, u)| d == 0 && u == 0);
        let idle = !active || len < 2 || all_zero;
        let key = (is_dark, rgb, if active { len } else { 0 }, idle);
        if idle && *last_spark_eff.borrow() == Some(key) {
            return;
        }
        *last_spark_eff.borrow_mut() = Some(key);
        let points = if active {
            sparkline_points(&traffic.samples, SPARKLINE_SAMPLES)
        } else {
            Vec::new()
        };
        spark_drawing.set(Some(sparkline_drawing(&points, rgb, active)));
    });

    let title_label = dynamic(move || {
        let _ = inputs.sidebar_status_rev.get();
        let _ = inputs.locale_rev.get();
        let s = session::status();
        text(short_phase_label(&s))
            .text_size(px(12.))
            .font_weight(weight_semibold())
            .text_color(ink())
            .number_of_lines(1)
    });

    let sparkline = view()
        .absolute()
        .right(px(CARD_PAD_X))
        .top(px(10.))
        .w(px(SPARKLINE_W))
        .h(px(SPARKLINE_H))
        .opacity(move || anim.sparkline_opacity.get())
        .child(dynamic(move || match spark_drawing.get() {
            Some(drawing) => canvas(drawing)
                .w(px(SPARKLINE_W))
                .h(px(SPARKLINE_H))
                .into_element(),
            None => view().into_element(),
        }));

    let proxy_rows = dynamic(move || {
        let _ = inputs.sidebar_status_rev.get();
        let _ = inputs.locale_rev.get();
        let s = session::status();
        let (sys_text, sys_on) = system_proxy_label(&s);
        let tun_on = s.network.tun();
        let tun_text = if tun_on {
            t().common.on
        } else {
            t().common.off
        };
        let row = |id: &'static str, label: &'static str, value: &'static str, on: bool| {
            view()
                .test_id(id)
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(18.))
                .gap(px(4.))
                .child(
                    text(label)
                        .text_size(px(11.5))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .child(
                    text(value)
                        .text_size(px(11.5))
                        .font_weight(if on {
                            weight_semibold()
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if on { mint() } else { muted() })
                        .number_of_lines(1)
                        .flex_shrink(0.),
                )
        };
        view()
            .gap(px(2.))
            .child(row(
                "sidebar-system",
                t().common.system_proxy,
                sys_text,
                sys_on,
            ))
            .child(row("sidebar-tun", t().common.tun_mode, tun_text, tun_on))
    });

    let speed_cell =
        |id: &'static str, icon: &'static str, arrow_color: AdaptiveColor, down: bool| {
            let label = if down {
                t().links.down_speed
            } else {
                t().links.up_speed
            };
            view()
                .test_id(id)
                .label(label)
                .flex_row()
                .items_center()
                .gap(px(3.))
                .min_w(px(0.))
                .child(symbol(icon, 11., arrow_color))
                .child(dynamic(move || {
                    let _ = inputs.sidebar_status_rev.get();
                    let running = session::status().phase == Phase::Running;
                    match inputs.live_rate.get() {
                        Some(r) if running => {
                            let (num, unit) = compact_rate_parts(if down { r.down } else { r.up });
                            view()
                                .flex_row()
                                .items_baseline()
                                .gap(px(2.))
                                .child(
                                    text(num)
                                        .tabular_nums()
                                        .text_size(px(12.))
                                        .font_weight(weight_semibold())
                                        .text_color(ink())
                                        .number_of_lines(1),
                                )
                                .child(
                                    text(unit)
                                        .text_size(px(10.))
                                        .text_color(muted())
                                        .number_of_lines(1),
                                )
                                .into_element()
                        }
                        _ => text("—")
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted())
                            .number_of_lines(1)
                            .into_element(),
                    }
                }))
        };

    let speed_row = view()
        .absolute()
        .left(px(CARD_PAD_X))
        .right(px(CARD_PAD_X))
        .top(px(87.))
        .h(px(20.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(4.))
        .child(speed_cell("sidebar-download", SPEED_DOWN, accent(), true))
        .child(speed_cell("sidebar-upload", SPEED_UP, mint(), false));

    let expanded_content = view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w(px(CARD_WIDTH_EXPANDED))
        .h(px(CARD_HEIGHT_EXPANDED))
        .pointer_events(PointerEvents::None)
        .child(
            view()
                .absolute()
                .left(px(36.))
                .top(px(9.))
                .h(px(18.))
                .max_w(px(58.))
                .justify_center()
                .opacity(move || anim.status_label_opacity.get())
                .child(title_label),
        )
        .child(sparkline)
        .child(
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .opacity(move || anim.details_opacity.get())
                .translate_y(move || px((1. - anim.details_opacity.get()) * 3.))
                .child(
                    view()
                        .absolute()
                        .left(px(CARD_PAD_X))
                        .right(px(CARD_PAD_X))
                        .top(px(38.))
                        .child(proxy_rows),
                )
                .child(speed_row),
        )
        .child(
            view()
                .absolute()
                .left(px(CARD_PAD_X))
                .right(px(CARD_PAD_X))
                .top(px(80.))
                .h(px(1.))
                .bg(group_rule())
                .opacity(move || anim.divider_opacity.get()),
        );

    // Single persistent indicator dot + halo shared across expanded/compact.
    // Anchored to card top so as the card shrinks downward, the dot glides
    // vertically while staying locked at x = 33pt in the sidebar.
    let shared_dot = view()
        .test_id("sidebar-status-dot")
        .absolute()
        .left(px(DOT_CENTER_X - HALO_SIZE / 2.))
        .top(px(DOT_CENTER_Y - HALO_SIZE / 2.))
        .w(px(HALO_SIZE))
        .h(px(HALO_SIZE))
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || {
            let _ = inputs.sidebar_status_rev.get();
            let s = session::status();
            let color = status_color(&s);
            let pulsing = busy_dot(&s);
            view()
                .w(px(HALO_SIZE))
                .h(px(HALO_SIZE))
                .rounded(px(HALO_SIZE / 2.))
                .bg(with_alpha(color, 33))
                .items_center()
                .justify_center()
                .when(pulsing, |v| v.animate_pulse())
                .child(
                    view()
                        .w(px(DOT_SIZE))
                        .h(px(DOT_SIZE))
                        .rounded(px(DOT_SIZE / 2.))
                        .bg(color),
                )
        }));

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
                .rounded(px(SUBCARD_RADIUS))
                .bg(super::components::surface_alt())
                .border_1()
                .border_color(edge())
                .child(text(summary).text_size(px(11.5)).text_color(ink()))
                .into_element()
        }));

    let hover_bg = card_hover_bg();
    let hover_edge = card_hover_border();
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
        .w(move || px((anim.rail_width.get() - CARD_PAD_X * 2.).max(0.)))
        .h(move || {
            px(lerp(
                CARD_HEIGHT_COMPACT,
                CARD_HEIGHT_EXPANDED,
                anim.expand_progress.get(),
            ))
        })
        .rounded(move || {
            px(lerp(
                CARD_RADIUS_COMPACT,
                CARD_RADIUS_EXPANDED,
                anim.expand_progress.get(),
            ))
        })
        .overflow_hidden()
        .bg(card_bg())
        .border_1()
        .border_color(card_border())
        .shadow_2xs()
        .hover(move |s| s.bg(hover_bg).border_color(hover_edge))
        .active(|s| s.opacity(super::components::PRESSED_OPACITY).scale(0.985))
        .child(expanded_content)
        .child(shared_dot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_metrics_interpolate_and_keep_dot_and_bottom_anchor_continuous() {
        let compact = card_metrics(SIDEBAR_COLLAPSED_WIDTH);
        assert_eq!(compact.p, 0.);
        assert_eq!(compact.width, 42.);
        assert_eq!(compact.height, CARD_HEIGHT_COMPACT);
        assert_eq!(compact.radius, CARD_RADIUS_COMPACT);
        assert_eq!(compact.status_label_opacity, 0.);
        assert_eq!(compact.details_opacity, 0.);
        assert_eq!(compact.sparkline_opacity, 0.);
        assert_eq!(compact.divider_opacity, 0.);

        let expanded = card_metrics(SIDEBAR_WIDTH);
        assert_eq!(expanded.p, 1.);
        assert_eq!(expanded.width, 152.);
        assert_eq!(expanded.height, CARD_HEIGHT_EXPANDED);
        assert_eq!(expanded.radius, CARD_RADIUS_EXPANDED);
        assert_eq!(expanded.status_label_opacity, 1.);
        assert_eq!(expanded.details_opacity, 1.);
        assert_eq!(expanded.sparkline_opacity, 1.);
        assert_eq!(expanded.divider_opacity, 1.);
        assert_eq!(expanded.details_offset_y, 0.);

        // Staged fade order: at 50% expanded, details/sparkline/divider are hidden
        // while the status label is partially visible.
        let half = card_metrics(lerp(SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, 0.5));
        assert!(half.status_label_opacity > 0. && half.status_label_opacity < 0.5);
        assert_eq!(half.details_opacity, 0.);
        assert_eq!(half.sparkline_opacity, 0.);
        assert_eq!(half.divider_opacity, 0.);

        // At 90% expanded, status label is fully shown and details are mid-fade.
        let late = card_metrics(lerp(SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, 0.9));
        assert_eq!(late.status_label_opacity, 1.);
        assert!(late.details_opacity > 0. && late.details_opacity < 1.);
        assert!(late.sparkline_opacity > 0. && late.sparkline_opacity < 1.);
        assert!(late.details_offset_y > 0. && late.details_offset_y < 3.);

        // Dot center stays locked at sidebar x = 33pt and centered vertically when compact.
        assert_eq!(CARD_PAD_X + DOT_CENTER_X, 33.);
        assert_eq!(DOT_CENTER_Y, CARD_HEIGHT_COMPACT / 2.);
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
    fn sparkline_normalizes_with_floor_and_draws_valid_path() {
        let mut samples = VecDeque::new();
        assert!(sparkline_points(&samples, SPARKLINE_SAMPLES).is_empty());

        // Small background traffic stays low thanks to the 4 KiB/s floor.
        samples.push_back((100, 100));
        samples.push_back((200, 0));
        let low = sparkline_points(&samples, SPARKLINE_SAMPLES);
        assert_eq!(low.len(), 2);
        assert!(low.iter().all(|&v| v < 0.1));
        assert!(!sparkline_drawing(&low, 0x0e8363, true).ops.is_empty());

        // Large peak scales to 1.0 and caps at SPARKLINE_SAMPLES.
        for i in 0..40u64 {
            samples.push_back((i * 1024, 512));
        }
        let scaled = sparkline_points(&samples, SPARKLINE_SAMPLES);
        assert_eq!(scaled.len(), SPARKLINE_SAMPLES);
        assert!((*scaled.last().unwrap() - 1.0).abs() < 1e-4);
        assert!(!sparkline_drawing(&scaled, 0x0e8363, true).ops.is_empty());
        assert!(!sparkline_drawing(&[], 0x9aa2b1, false).ops.is_empty());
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
}
