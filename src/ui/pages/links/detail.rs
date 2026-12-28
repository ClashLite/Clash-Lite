//! Redesigned Connection Detail modal matching the app's calm, hairline-light
//! design language and the proxy-chains flight-path visual grammar.

use super::{host_only, is_direct};
use crate::ui::components::{
    APP_WINDOW, ARROW_DOWN, ARROW_DOWN_LINE, ARROW_RIGHT, ARROW_UP_LINE, CLOCK, CONTROL_RADIUS,
    COPY, DISABLED_OPACITY, EARTH, LAPTOP, LAYERS, MOTION_TAP, PILL_RADIUS, PRESSED_OPACITY,
    PRESSED_SCALE, TEXT_BODY, TEXT_CAPTION, TEXT_SMALL, UNLINK, WIN_CLOSE, accent, accent_hex,
    danger_color, danger_soft, edge, group_rule, hover_fill, icon_tooltip, ink, mint, muted,
    on_primary, primary_fill, surface, surface_alt, symbol, tone, weight_semibold, with_alpha,
};
use crate::ui::feedback::copy_glyph;
use crate::ui::flags::flag_badge_sized;
use crate::ui::motion::EASE_OUT_EXPO;
use crate::ui::{Inputs, Page, icons, navigate, run_task, session, t};
use clashlite::connections::Flow;
use clashlite::service::Message;
use nsh_base::button;
use nsh_core::animation::{Easing, KeyframeTiming, MotionChannel, MotionSpec};
use nsh_core::canvas::{CanvasOp, LineCap, LineJoin, Num, Paint, PathOp};
use nsh_core::geometry::deg;
use nsh_core::overlay::{Align, Placement};
use nsh_core::prelude::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MODAL_MAX_W: f32 = 600.;
const MODAL_RADIUS: f32 = 16.;
const MODAL_PAD: f32 = 22.;
const MODAL_GAP: f32 = 18.;
const LABEL_COL_W: f32 = 76.;
const COPY_BTN_W: f32 = 28.;
const ICON_SIZE: f32 = 46.;
const NODE_CIRCLE_H: f32 = 42.;
const NODE_CIRCLE_V: f32 = 30.;
const COPY_HOLD_MS: u64 = 1200;
const CLOSE_ANIM_MS: u64 = 160;
const MENU_IN_MS: f32 = 165.;
const MENU_OUT_MS: f32 = 120.;

/// Parsed representation of one node inside the visual proxy chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ChainNode {
    Local,
    Group(String),
    Exit {
        name: String,
        region: Option<String>,
    },
    Direct,
    Reject(String),
    Collapsed {
        count: usize,
        hidden: Vec<String>,
    },
}

/// Splits a formatted byte count (`bytes(n)`) into `(number, unit)` so the
/// number and unit can carry distinct font weights and colors.
pub(super) fn split_bytes(n: u64) -> (String, String) {
    let formatted = super::super::bytes(n);
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (formatted, String::new()),
    }
}

/// Shortens long filesystem paths in the middle while preserving the leading
/// root/application segments and trailing directory/executable name.
pub(super) fn middle_ellipsis(path: &str, max_chars: usize) -> String {
    let total = path.chars().count();
    if max_chars < 8 || total <= max_chars {
        return path.to_owned();
    }
    let sep = if path.contains('\\') && !path.contains('/') {
        '\\'
    } else {
        '/'
    };
    let parts: Vec<&str> = path.split(sep).collect();
    if parts.len() >= 4 {
        let sep_str = sep.to_string();
        // Prefer keeping the first 2 non-empty segments and last 2 segments.
        let lead_count = if parts[0].is_empty() { 3 } else { 2 }.min(parts.len() - 2);
        let tail_count = 2.min(parts.len() - lead_count);
        let head = parts[..lead_count].join(&sep_str);
        let tail = parts[parts.len() - tail_count..].join(&sep_str);
        let candidate = format!("{head}{sep}…{sep}{tail}");
        if candidate.chars().count() <= max_chars {
            return candidate;
        }
        // Try keeping just the leading root/app and executable name.
        let tail1 = parts[parts.len() - 1];
        let compact = format!("{head}{sep}…{sep}{tail1}");
        if compact.chars().count() <= max_chars {
            return compact;
        }
        let head1_count = if parts[0].is_empty() { 2 } else { 1 };
        let head1 = parts[..head1_count].join(&sep_str);
        let minimal = format!("{head1}{sep}…{sep}{tail1}");
        if minimal.chars().count() <= max_chars {
            return minimal;
        }
    }
    let budget = max_chars.saturating_sub(1);
    let head_len = budget / 2;
    let tail_len = budget - head_len;
    let head: String = path.chars().take(head_len).collect();
    let tail: String = path
        .chars()
        .rev()
        .take(tail_len)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}…{tail}")
}

/// Converts the core's `"Group → Node"` chain string into typed visual nodes,
/// always prefixed by `Local` without inventing nonexistent hops.
pub(super) fn parse_chain_hops(chain: &str) -> Vec<ChainNode> {
    let trimmed = chain.trim();
    if trimmed.is_empty() {
        return vec![ChainNode::Local];
    }
    if is_direct(trimmed) {
        return vec![ChainNode::Local, ChainNode::Direct];
    }
    let hops: Vec<&str> = trimmed
        .split(" → ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if hops.is_empty() {
        return vec![ChainNode::Local];
    }
    let mut nodes = Vec::with_capacity(hops.len() + 1);
    nodes.push(ChainNode::Local);
    let last_idx = hops.len() - 1;
    for (idx, hop) in hops.into_iter().enumerate() {
        if idx == last_idx {
            if hop.eq_ignore_ascii_case("DIRECT") {
                nodes.push(ChainNode::Direct);
            } else if hop.eq_ignore_ascii_case("REJECT") {
                nodes.push(ChainNode::Reject(hop.to_owned()));
            } else {
                nodes.push(ChainNode::Exit {
                    name: hop.to_owned(),
                    region: clashlite::regions::region(hop),
                });
            }
        } else {
            nodes.push(ChainNode::Group(hop.to_owned()));
        }
    }
    nodes
}

/// Collapses intermediate nodes when a horizontal chain would exceed 4 nodes
/// (`Local`, first group, `+N`, exit), avoiding horizontal scrolling.
pub(super) fn collapse_chain_nodes(nodes: &[ChainNode], expanded: bool) -> Vec<ChainNode> {
    if expanded || nodes.len() <= 4 {
        return nodes.to_vec();
    }
    let hidden: Vec<String> = nodes[2..nodes.len() - 1]
        .iter()
        .map(|n| match n {
            ChainNode::Group(name) | ChainNode::Reject(name) | ChainNode::Exit { name, .. } => {
                name.clone()
            }
            ChainNode::Local => t().links.local_device.to_owned(),
            ChainNode::Direct => t().links.direct.to_owned(),
            ChainNode::Collapsed { .. } => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect();
    if hidden.is_empty() {
        return nodes.to_vec();
    }
    vec![
        nodes[0].clone(),
        nodes[1].clone(),
        ChainNode::Collapsed {
            count: hidden.len(),
            hidden,
        },
        nodes[nodes.len() - 1].clone(),
    ]
}

/// Total duration (ms) for the one-shot left-to-right proxy chain animation,
/// compressed slightly for longer multi-hop paths so it stays in 450–650ms.
pub(super) fn chain_anim_duration_ms(node_count: usize) -> u64 {
    match node_count {
        0..=1 => 140,
        2 => 460,
        3 => 560,
        _ => 640,
    }
}

/// Computes normalized `[0, 1]` reveal progress for node `idx` inside a chain
/// of `node_count` nodes given overall animation progress `global ∈ [0, 1]`.
pub(super) fn chain_node_progress(global: f32, idx: usize, node_count: usize) -> f32 {
    if node_count <= 1 || global >= 1.0 {
        return global.clamp(0., 1.);
    }
    let span = 0.28_f32;
    let start = (idx as f32 / (node_count - 1) as f32) * (1.0 - span);
    ease_out_cubic((global - start) / span)
}

/// Computes normalized `[0, 1]` reveal progress for the connector leaving node
/// `idx` (towards `idx + 1`).
pub(super) fn chain_seg_progress(global: f32, idx: usize, node_count: usize) -> f32 {
    if node_count <= 1 || global >= 1.0 {
        return global.clamp(0., 1.);
    }
    let seg_count = (node_count - 1) as f32;
    let node_span = 0.28_f32;
    let start = (idx as f32 / seg_count) * (1.0 - node_span) + 0.08;
    let span = ((1.0 - node_span) / seg_count * 0.92).max(0.18);
    ease_out_cubic((global - start) / span)
}

fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0., 1.);
    1. - (1. - x).powi(3)
}

fn horizontal_connector_drawing(
    width: f32,
    height: f32,
    progress: f32,
    color_hex: u32,
) -> nsh_core::canvas::Drawing {
    let w = width.max(12.);
    let h = height.max(8.);
    let cy = h / 2.;
    let mut d = crate::ui::view_box_drawing(w, h, false);
    let end_x = w * progress.clamp(0., 1.);
    if end_x <= 0.5 {
        return d;
    }
    d.ops
        .push(CanvasOp::StrokeStyle(Paint::Color(crate::ui::color_rgba(
            color_hex, 0.52,
        ))));
    d.ops.push(CanvasOp::LineWidth(Num::Const(1.3)));
    d.ops.push(CanvasOp::LineCap(LineCap::Round));
    d.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    d.ops.push(CanvasOp::LineDash(Arc::from([px(4.), px(3.5)])));
    d.ops.push(CanvasOp::Stroke(Some(Arc::from([
        PathOp::MoveTo(Num::Const(0.), Num::Const(cy)),
        PathOp::LineTo(Num::Const(end_x), Num::Const(cy)),
    ]))));
    d
}

fn vertical_connector_drawing(
    width: f32,
    height: f32,
    progress: f32,
    color_hex: u32,
) -> nsh_core::canvas::Drawing {
    let w = width.max(8.);
    let h = height.max(12.);
    let cx = w / 2.;
    let mut d = crate::ui::view_box_drawing(w, h, false);
    let end_y = h * progress.clamp(0., 1.);
    if end_y <= 0.5 {
        return d;
    }
    d.ops
        .push(CanvasOp::StrokeStyle(Paint::Color(crate::ui::color_rgba(
            color_hex, 0.52,
        ))));
    d.ops.push(CanvasOp::LineWidth(Num::Const(1.25)));
    d.ops.push(CanvasOp::LineCap(LineCap::Round));
    d.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    d.ops.push(CanvasOp::LineDash(Arc::from([px(3.), px(3.)])));
    d.ops.push(CanvasOp::Stroke(Some(Arc::from([
        PathOp::MoveTo(Num::Const(cx), Num::Const(0.)),
        PathOp::LineTo(Num::Const(cx), Num::Const(end_y)),
    ]))));
    d
}

fn section_enter_spec(delay_ms: f32) -> MotionSpec {
    if reduce_motion() {
        MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.])
    } else {
        MotionSpec::new(
            KeyframeTiming::new(180.)
                .delay(delay_ms)
                .easing(EASE_OUT_EXPO),
        )
        .values(MotionChannel::Opacity, [0., 1.])
        .values(MotionChannel::TranslateY, [4., 0.])
    }
}

fn chain_circle_bg() -> AdaptiveColor {
    tone(0x252830, 0xedeff3)
}

fn chain_circle_border() -> AdaptiveColor {
    tone(0x333742, 0xe0e3ea)
}

fn chain_circle_hover() -> AdaptiveColor {
    tone(0x2f333e, 0xe3e6ec)
}

fn copy_icon_button(
    i: Inputs,
    copied_key: Signal<Option<(String, u64)>>,
    key: &'static str,
    test_id: &'static str,
    raw_value: String,
    a11y_label: &'static str,
) -> impl IntoElement {
    let enabled = !raw_value.is_empty();
    let tip = icon_tooltip(a11y_label);
    let hover = hover_fill();
    button()
        .test_id(test_id)
        .w(px(26.))
        .h(px(26.))
        .flex_shrink(0.)
        .rounded(px(CONTROL_RADIUS - 2.))
        .items_center()
        .justify_center()
        .accessibility_label(a11y_label)
        .tooltip(tip)
        .disabled(!enabled)
        .when(!enabled, |b| b.opacity(0.35))
        .when(enabled, move |b| {
            b.cursor_pointer()
                .transition()
                .duration(MOTION_TAP)
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        })
        .on_press(move || {
            if raw_value.is_empty() {
                return;
            }
            let text_val = raw_value.clone();
            run_task(i.owner, async move {
                let res = nsh_core::element::set_clipboard_text(text_val).await;
                if matches!(res, nsh_core::element::ClipboardWrite::Failed) {
                    i.notify_error(t().files.copy_failed);
                } else {
                    let seq = copied_key
                        .get_untracked()
                        .map_or(1, |(_, prev)| prev.wrapping_add(1).max(1));
                    copied_key.set(Some((key.to_owned(), seq)));
                    i.notify_info(t().links.copied);
                    set_timeout(Duration::from_millis(COPY_HOLD_MS), move || {
                        if copied_key
                            .get_untracked()
                            .is_some_and(|(k, s)| k == key && s == seq)
                        {
                            copied_key.set(None);
                        }
                    });
                }
            });
        })
        .child(dynamic(move || {
            let is_copied = copied_key.get().is_some_and(|(k, _)| k == key);
            copy_glyph(
                COPY,
                14.,
                if is_copied { mint() } else { muted() },
                is_copied,
            )
        }))
}

struct CopySpec {
    key: &'static str,
    test_id: &'static str,
    label: &'static str,
}

fn detail_row(
    i: Inputs,
    copied_key: Signal<Option<(String, u64)>>,
    label: &'static str,
    display_value: String,
    raw_value: String,
    copy: CopySpec,
) -> impl IntoElement {
    let has_value = !raw_value.is_empty();
    let shown = if display_value.is_empty() {
        "—".to_owned()
    } else {
        display_value
    };
    let tip_text = raw_value.clone();
    view()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .min_h(px(26.))
        .child(
            text(label)
                .w(px(LABEL_COL_W))
                .flex_shrink(0.)
                .number_of_lines(1)
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .when(has_value, |v| v.tooltip(icon_tooltip(tip_text)))
                .child(
                    text(shown)
                        .number_of_lines(1)
                        .text_size(px(13.))
                        .text_color(if has_value { ink() } else { muted() }),
                ),
        )
        .child(
            view()
                .w(px(COPY_BTN_W))
                .flex_shrink(0.)
                .items_end()
                .justify_center()
                .when(has_value, |v| {
                    v.child(copy_icon_button(
                        i,
                        copied_key,
                        copy.key,
                        copy.test_id,
                        raw_value,
                        copy.label,
                    ))
                }),
        )
}

fn chain_node_icon(node: &ChainNode, size: f32) -> AnyElement {
    let icon_sz = if size >= 40. { 19. } else { 16. };
    match node {
        ChainNode::Local => symbol(LAPTOP, icon_sz, accent()).into_element(),
        ChainNode::Group(_) => symbol(LAYERS, icon_sz, accent()).into_element(),
        ChainNode::Direct => symbol(ARROW_RIGHT, icon_sz, mint()).into_element(),
        ChainNode::Reject(_) => symbol(WIN_CLOSE, icon_sz - 2., danger_color()).into_element(),
        ChainNode::Exit { region, .. } => match region.as_deref() {
            Some(code) if !code.is_empty() => {
                let (fw, fh, fr) = if size >= 40. {
                    (24., 18., 3.)
                } else {
                    (20., 15., 2.5)
                };
                flag_badge_sized(code, fw, fh, fr).into_element()
            }
            _ => symbol(EARTH, icon_sz, accent()).into_element(),
        },
        ChainNode::Collapsed { count, .. } => text(t().links.more_hops(*count))
            .text_size(px(TEXT_SMALL))
            .font_weight(weight_semibold())
            .text_color(accent())
            .into_element(),
    }
}

fn chain_node_label(node: &ChainNode) -> String {
    let l = &t().links;
    match node {
        ChainNode::Local => l.local_device.to_owned(),
        ChainNode::Direct => l.direct.to_owned(),
        ChainNode::Group(name) | ChainNode::Reject(name) | ChainNode::Exit { name, .. } => {
            name.clone()
        }
        ChainNode::Collapsed { .. } => String::new(),
    }
}

fn chain_node_tooltip(node: &ChainNode) -> String {
    match node {
        ChainNode::Collapsed { hidden, .. } => {
            format!("{}: {}", t().links.expand_chain, hidden.join(" → "))
        }
        _ => chain_node_label(node),
    }
}

fn horizontal_chain_view(
    nodes: Vec<ChainNode>,
    anim_progress: Signal<f32>,
    expanded: Signal<bool>,
) -> impl IntoElement {
    let count = nodes.len();
    let mut row = view()
        .test_id("flow-chain-horizontal")
        .flex_row()
        .items_start()
        .justify_between()
        .w_full()
        .min_w(px(0.))
        .pt(px(2.))
        .pb(px(4.));
    for (idx, node) in nodes.into_iter().enumerate() {
        let label = chain_node_label(&node);
        let tip = chain_node_tooltip(&node);
        let is_collapsed = matches!(node, ChainNode::Collapsed { .. });
        let circle_bg = chain_circle_bg();
        let circle_edge = chain_circle_border();
        let circle_hov = chain_circle_hover();
        let circle_inner = chain_node_icon(&node, NODE_CIRCLE_H);
        let circle = if is_collapsed {
            button()
                .test_id("flow-chain-expand")
                .w(px(NODE_CIRCLE_H))
                .h(px(NODE_CIRCLE_H))
                .rounded(px(PILL_RADIUS))
                .bg(with_alpha(accent(), 26))
                .border_1()
                .border_color(with_alpha(accent(), 90))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(icon_tooltip(tip.clone()))
                .accessibility_label(t().links.expand_chain)
                .transition()
                .duration(MOTION_TAP)
                .hover(move |s| s.bg(with_alpha(accent(), 42)))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                .on_press(move || expanded.set(true))
                .child(circle_inner)
                .into_element()
        } else {
            view()
                .w(px(NODE_CIRCLE_H))
                .h(px(NODE_CIRCLE_H))
                .rounded(px(PILL_RADIUS))
                .bg(circle_bg)
                .border_1()
                .border_color(circle_edge)
                .items_center()
                .justify_center()
                .tooltip(icon_tooltip(tip.clone()))
                .transition()
                .duration(MOTION_TAP)
                .hover(move |s| s.bg(circle_hov))
                .child(circle_inner)
                .into_element()
        };

        let col = view()
            .flex_shrink(0.)
            .min_w(px(72.))
            .max_w(px(148.))
            .items_center()
            .gap(px(8.))
            .opacity(move || chain_node_progress(anim_progress.get(), idx, count))
            .scale(move || {
                if reduce_motion() {
                    1_f32
                } else {
                    0.92 + 0.08 * chain_node_progress(anim_progress.get(), idx, count)
                }
            })
            .child(circle)
            .child(
                text(if is_collapsed { " ".to_owned() } else { label })
                    .number_of_lines(1)
                    .text_center()
                    .text_size(px(TEXT_SMALL))
                    .text_color(ink())
                    .tooltip(icon_tooltip(tip)),
            );
        row = row.child(col);

        if idx + 1 < count {
            let seg_w = signal(104.0_f32);
            let connector = view()
                .flex_1()
                .min_w(px(28.))
                .h(px(NODE_CIRCLE_H))
                .px(px(4.))
                .items_center()
                .justify_center()
                .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
                    let next = (bounds.size.width.0 - 8.).max(16.);
                    if (next - seg_w.get_untracked()).abs() > 1. {
                        seg_w.set(next);
                    }
                })
                .child(
                    view()
                        .w_full()
                        .h(px(NODE_CIRCLE_H))
                        .relative()
                        .items_center()
                        .justify_center()
                        .child(canvas(move || {
                            let p = chain_seg_progress(anim_progress.get(), idx, count);
                            horizontal_connector_drawing(
                                seg_w.get(),
                                NODE_CIRCLE_H,
                                p,
                                accent_hex(),
                            )
                        }))
                        .child(
                            view()
                                .absolute()
                                .inset_0()
                                .items_center()
                                .justify_center()
                                .opacity(move || {
                                    let p = chain_seg_progress(anim_progress.get(), idx, count);
                                    ((p - 0.38) / 0.25).clamp(0., 1.)
                                })
                                .child(symbol(ARROW_RIGHT, 12., with_alpha(accent(), 235))),
                        ),
                );
            row = row.child(connector);
        }
    }
    row
}

fn vertical_chain_view(
    nodes: Vec<ChainNode>,
    anim_progress: Signal<f32>,
    expanded: Signal<bool>,
    allow_collapse: bool,
) -> impl IntoElement {
    let count = nodes.len();
    let mut stack = view()
        .test_id("flow-chain-vertical")
        .w_full()
        .min_w(px(0.))
        .pt(px(2.));
    for (idx, node) in nodes.into_iter().enumerate() {
        let label = chain_node_label(&node);
        let tip = chain_node_tooltip(&node);
        let circle_bg = chain_circle_bg();
        let circle_edge = chain_circle_border();
        let circle_hov = chain_circle_hover();
        let item = view()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .opacity(move || chain_node_progress(anim_progress.get(), idx, count))
            .scale(move || {
                if reduce_motion() {
                    1_f32
                } else {
                    0.96 + 0.04 * chain_node_progress(anim_progress.get(), idx, count)
                }
            })
            .child(
                view()
                    .w(px(NODE_CIRCLE_V))
                    .h(px(NODE_CIRCLE_V))
                    .flex_shrink(0.)
                    .rounded(px(PILL_RADIUS))
                    .bg(circle_bg)
                    .border_1()
                    .border_color(circle_edge)
                    .items_center()
                    .justify_center()
                    .transition()
                    .duration(MOTION_TAP)
                    .hover(move |s| s.bg(circle_hov))
                    .child(chain_node_icon(&node, NODE_CIRCLE_V)),
            )
            .child(
                text(label)
                    .flex_1()
                    .min_w(px(0.))
                    .number_of_lines(1)
                    .text_size(px(13.))
                    .text_color(ink())
                    .tooltip(icon_tooltip(tip)),
            );
        stack = stack.child(item);

        if idx + 1 < count {
            stack = stack.child(
                view()
                    .w(px(NODE_CIRCLE_V))
                    .h(px(16.))
                    .relative()
                    .items_center()
                    .justify_center()
                    .child(canvas(move || {
                        let p = chain_seg_progress(anim_progress.get(), idx, count);
                        vertical_connector_drawing(NODE_CIRCLE_V, 16., p, accent_hex())
                    }))
                    .child(
                        view()
                            .absolute()
                            .inset_0()
                            .items_center()
                            .justify_center()
                            .opacity(move || {
                                let p = chain_seg_progress(anim_progress.get(), idx, count);
                                ((p - 0.35) / 0.3).clamp(0., 1.)
                            })
                            .child(view().rotate(deg(90.)).child(symbol(
                                ARROW_RIGHT,
                                10.,
                                with_alpha(accent(), 230),
                            ))),
                    ),
            );
        }
    }
    if allow_collapse {
        let hover = hover_fill();
        stack = stack.child(
            view().pt(px(8.)).flex_row().child(
                button()
                    .test_id("flow-chain-collapse")
                    .cursor_pointer()
                    .px(px(8.))
                    .h(px(26.))
                    .rounded(px(CONTROL_RADIUS - 2.))
                    .items_center()
                    .justify_center()
                    .transition()
                    .duration(MOTION_TAP)
                    .hover(move |s| s.bg(hover))
                    .on_press(move || expanded.set(false))
                    .child(
                        text(t().links.collapse_chain)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(accent()),
                    ),
            ),
        );
    }
    stack
}

/// Renders the redesigned Connection Detail modal over a dimmed backdrop.
/// Keeps snapshot data stable across traffic refreshes and guards animations
/// so resize events never replay enter or chain reveal transitions.
pub(super) fn connection_detail_modal(
    i: Inputs,
    page: Signal<Page>,
    flow: Arc<Flow>,
) -> impl IntoElement {
    let l = &t().links;
    let closing = signal(false);
    let disconnecting = signal(false);
    let copied_key: Signal<Option<(String, u64)>> = signal(None);
    let chain_expanded = signal(false);
    let menu_open = signal(false);
    let menu_above = signal(false);
    let narrow_modal = signal(i.links_tier.get_untracked() & 2 != 0 || i.narrow.get_untracked());
    let chain_gen = signal(0u64);
    let chain_progress = signal(if reduce_motion() { 1.0_f32 } else { 0.0_f32 });

    let full_nodes = parse_chain_hops(&flow.chain);
    let anim_ms = chain_anim_duration_ms(full_nodes.len().min(4));

    // One-shot left-to-right chain reveal animation on mount.
    // Stops immediately at `1.0` or when the modal closes / reduces motion.
    if !reduce_motion() {
        let token = 1u64;
        chain_gen.set(token);
        let started = Instant::now();
        let total = Duration::from_millis(anim_ms);
        fn step(
            started: Instant,
            total: Duration,
            token: u64,
            chain_gen: Signal<u64>,
            chain_progress: Signal<f32>,
            closing: Signal<bool>,
        ) {
            if closing.get_untracked() || chain_gen.get_untracked() != token {
                return;
            }
            let elapsed = started.elapsed();
            if elapsed >= total {
                chain_progress.set(1.0);
                return;
            }
            chain_progress.set((elapsed.as_secs_f32() / total.as_secs_f32()).clamp(0., 1.));
            set_timeout(Duration::from_millis(16), move || {
                step(started, total, token, chain_gen, chain_progress, closing);
            });
        }
        set_timeout(Duration::from_millis(60), move || {
            step(started, total, token, chain_gen, chain_progress, closing);
        });
    }

    let request_close = move || {
        if closing.get_untracked() {
            return;
        }
        closing.set(true);
        chain_gen.set(chain_gen.get_untracked().wrapping_add(1));
        if reduce_motion() {
            i.flow_detail.set(None);
        } else {
            set_timeout(Duration::from_millis(CLOSE_ANIM_MS), move || {
                if closing.get_untracked() {
                    i.flow_detail.set(None);
                }
            });
        }
    };

    // Backdrop & panel entrance motions (played once on mount).
    let backdrop_motion = motion();
    backdrop_motion.entering(
        MotionSpec::new(KeyframeTiming::new(180.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.]),
    );
    let panel_motion = motion();
    let panel_enter = if reduce_motion() {
        MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.])
    } else {
        MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
            .values(MotionChannel::Opacity, [0., 1.])
            .values(MotionChannel::Scale, [0.975, 1.])
            .values(MotionChannel::TranslateY, [8., 0.])
    };
    panel_motion.entering(panel_enter);

    // Staggered section motions (0 / 35 / 70 / 105 ms).
    let identity_motion = motion();
    identity_motion.entering(section_enter_spec(0.));
    let stats_motion = motion();
    stats_motion.entering(section_enter_spec(35.));
    let chain_motion = motion();
    chain_motion.entering(section_enter_spec(70.));
    let details_motion = motion();
    details_motion.entering(section_enter_spec(105.));

    let hover = hover_fill();

    // Header (pinned above scroll area)
    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            text(l.detail_title)
                .text_size(px(16.))
                .font_weight(weight_semibold())
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(
            button()
                .test_id("flow-detail-close")
                .w(px(28.))
                .h(px(28.))
                .flex_shrink(0.)
                .rounded(px(CONTROL_RADIUS))
                .items_center()
                .justify_center()
                .accessibility_label(l.close_detail)
                .tooltip(icon_tooltip(t().common.close))
                .cursor_pointer()
                .transition()
                .duration(MOTION_TAP)
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                .on_press(request_close)
                .child(symbol(WIN_CLOSE, 15., muted())),
        );

    // Section 1: Connection Identity
    let full_host = flow.host.clone();
    let host_meta = [
        flow.process.as_str(),
        flow.inbound.as_str(),
        flow.network.as_str(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join("  ·  ");
    let identity = view()
        .flex_row()
        .items_center()
        .gap(px(14.))
        .min_w(px(0.))
        .bind_motion(&identity_motion)
        .child(
            view()
                .w(px(ICON_SIZE))
                .h(px(ICON_SIZE))
                .flex_shrink(0.)
                .items_center()
                .justify_center()
                .child(icons::mark(
                    i,
                    &flow.process,
                    &flow.path,
                    host_only(&flow.host),
                    ICON_SIZE,
                )),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .min_w(px(0.))
                        .child(
                            text(full_host.clone())
                                .flex_shrink(1.)
                                .min_w(px(0.))
                                .number_of_lines(1)
                                .text_size(px(16.5))
                                .font_weight(weight_semibold())
                                .text_color(ink())
                                .tooltip(icon_tooltip(full_host.clone())),
                        )
                        .when(!full_host.is_empty() && full_host != "—", |v| {
                            v.child(copy_icon_button(
                                i,
                                copied_key,
                                "host",
                                "flow-copy-host",
                                full_host.clone(),
                                l.copy_host,
                            ))
                        }),
                )
                .when(!host_meta.is_empty(), |v| {
                    v.child(
                        text(host_meta)
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    )
                }),
        );

    // Section 2: Traffic Stats Container (only clearly tinted box in body)
    let (down_num, down_unit) = split_bytes(flow.down);
    let (up_num, up_unit) = split_bytes(flow.up);
    let started_text = if flow.start.is_empty() {
        "—".to_owned()
    } else {
        flow.start.clone()
    };
    let stat_block = |icon_svg: &'static str,
                      icon_color: AdaptiveColor,
                      label: &'static str,
                      num: String,
                      unit: String| {
        view()
            .flex_1()
            .min_w(px(0.))
            .gap(px(6.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(symbol(icon_svg, 13., icon_color))
                    .child(
                        text(label)
                            .number_of_lines(1)
                            .text_size(px(12.))
                            .text_color(muted()),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_end()
                    .gap(px(4.))
                    .child(
                        text(num)
                            .number_of_lines(1)
                            .tabular_nums()
                            .text_size(px(17.5))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .when(!unit.is_empty(), |v| {
                        v.child(
                            text(unit)
                                .number_of_lines(1)
                                .pb(px(1.5))
                                .text_size(px(12.))
                                .text_color(muted()),
                        )
                    }),
            )
    };
    let started_block = {
        let s = started_text.clone();
        move |wide_col: bool| {
            view()
                .when(wide_col, |v| v.flex_grow(1.45).basis(px(0.)))
                .when(!wide_col, |v| v.w_full())
                .min_w(px(0.))
                .gap(px(6.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(symbol(CLOCK, 13., muted()))
                        .child(
                            text(l.started)
                                .number_of_lines(1)
                                .text_size(px(12.))
                                .text_color(muted()),
                        ),
                )
                .child(
                    text(s.clone())
                        .number_of_lines(1)
                        .tabular_nums()
                        .text_size(px(15.5))
                        .font_weight(weight_semibold())
                        .text_color(ink()),
                )
        }
    };
    let stats_box = view()
        .test_id("flow-detail-stats")
        .bg(surface_alt())
        .rounded(px(11.))
        .px(px(18.))
        .py(px(14.))
        .bind_motion(&stats_motion)
        .child(dynamic(move || {
            let narrow = narrow_modal.get();
            let down_col = stat_block(
                ARROW_DOWN_LINE,
                accent(),
                l.download,
                down_num.clone(),
                down_unit.clone(),
            );
            let up_col = stat_block(
                ARROW_UP_LINE,
                mint(),
                l.upload,
                up_num.clone(),
                up_unit.clone(),
            );
            if narrow {
                view()
                    .gap(px(12.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(16.))
                            .child(down_col)
                            .child(view().w(px(1.)).h(px(34.)).bg(group_rule()))
                            .child(up_col),
                    )
                    .child(view().h(px(1.)).w_full().bg(group_rule()))
                    .child(started_block(false))
                    .into_element()
            } else {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(18.))
                    .child(down_col)
                    .child(view().w(px(1.)).h(px(36.)).bg(group_rule()))
                    .child(up_col)
                    .child(view().w(px(1.)).h(px(36.)).bg(group_rule()))
                    .child(started_block(true))
                    .into_element()
            }
        }));

    // Section 3: Proxy Chain Visualization + Matched Rule
    let full_nodes_clone = full_nodes.clone();
    let has_hidden_hops = full_nodes.len() > 4;
    let chain_section = view()
        .gap(px(12.))
        .min_w(px(0.))
        .bind_motion(&chain_motion)
        .child(
            text(l.chain_title)
                .text_size(px(13.5))
                .font_weight(weight_semibold())
                .text_color(ink()),
        )
        .child(dynamic(move || {
            let narrow = narrow_modal.get();
            let expanded = chain_expanded.get();
            if narrow || expanded {
                vertical_chain_view(
                    full_nodes_clone.clone(),
                    chain_progress,
                    chain_expanded,
                    has_hidden_hops && expanded && !narrow,
                )
                .into_element()
            } else {
                let shown = collapse_chain_nodes(&full_nodes_clone, false);
                horizontal_chain_view(shown, chain_progress, chain_expanded).into_element()
            }
        }))
        .child(detail_row(
            i,
            copied_key,
            l.matched_rule,
            flow.rule.clone(),
            flow.rule.clone(),
            CopySpec {
                key: "rule",
                test_id: "flow-copy-rule",
                label: l.copy_rule,
            },
        ));

    // Section 4: Connection Details
    let display_path = middle_ellipsis(&flow.path, 52);
    let details_section = view()
        .gap(px(10.))
        .min_w(px(0.))
        .bind_motion(&details_motion)
        .child(detail_row(
            i,
            copied_key,
            l.source,
            flow.source.clone(),
            flow.source.clone(),
            CopySpec {
                key: "source",
                test_id: "flow-copy-source",
                label: l.copy_source,
            },
        ))
        .child(detail_row(
            i,
            copied_key,
            l.target_address,
            flow.ip.clone(),
            flow.ip.clone(),
            CopySpec {
                key: "target",
                test_id: "flow-copy-target",
                label: l.copy_target,
            },
        ))
        .child(detail_row(
            i,
            copied_key,
            l.path,
            display_path,
            flow.path.clone(),
            CopySpec {
                key: "path",
                test_id: "flow-copy-path",
                label: l.copy_path,
            },
        ));

    // Footer (pinned outside scroll so actions are always reachable immediately)
    let id = flow.id.clone();
    let can_disconnect = !id.is_empty();
    let danger_hover_bg = danger_soft();
    let disconnect_btn = button()
        .test_id("flow-detail-disconnect")
        .h(px(if cfg!(target_os = "android") {
            44.
        } else {
            34.
        }))
        .px(px(10.))
        .flex_row()
        .items_center()
        .gap(px(7.))
        .rounded(px(CONTROL_RADIUS))
        .disabled(!can_disconnect || disconnecting.get_untracked())
        .when(!can_disconnect, |b| {
            b.opacity(DISABLED_OPACITY)
                .tooltip(icon_tooltip(l.connection_closed_hint))
        })
        .when(can_disconnect, |b| {
            b.cursor_pointer()
                .transition()
                .duration(MOTION_TAP)
                .hover(move |s| s.bg(danger_hover_bg))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        })
        .on_press(move || {
            if !can_disconnect || disconnecting.get_untracked() {
                return;
            }
            disconnecting.set(true);
            session::send(Message::CloseConnections(Some(id.clone())));
            request_close();
        })
        .child(symbol(UNLINK, 15., danger_color()))
        .child(
            text(l.close)
                .number_of_lines(1)
                .text_size(px(TEXT_BODY))
                .font_weight(FontWeight::MEDIUM)
                .text_color(danger_color()),
        );

    let host_domain = clashlite::routing::domain(host_only(&flow.host));
    #[cfg(target_os = "android")]
    let proc_name = flow
        .process
        .split(':')
        .next()
        .filter(|package| crate::ui::apps::exact_package(package))
        .map(str::to_owned);
    #[cfg(not(target_os = "android"))]
    let proc_name = (!flow.process.is_empty()).then(|| flow.process.clone());
    let has_rule_target = host_domain.is_some() || proc_name.is_some();
    let primary_hover = tone(0x3695f8, 0x1266c7);
    let rule_menu_trigger = view()
        .test_id("flow-detail-new-rule")
        .h(px(if cfg!(target_os = "android") {
            44.
        } else {
            34.
        }))
        .px(px(14.))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .rounded(px(CONTROL_RADIUS))
        .bg(primary_fill())
        .text_color(on_primary())
        .when(!has_rule_target, |v| v.opacity(DISABLED_OPACITY))
        .when(has_rule_target, |v| {
            v.cursor_pointer()
                .transition()
                .duration(MOTION_TAP)
                .hover(move |s| s.bg(primary_hover))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        })
        .child(
            text(l.new_rule)
                .number_of_lines(1)
                .text_size(px(TEXT_BODY))
                .font_weight(FontWeight::MEDIUM)
                .text_color(on_primary()),
        )
        .child(
            view()
                .transition()
                .duration(MENU_IN_MS)
                .ease_out()
                .rotate(move || deg(if menu_open.get() { 180. } else { 0. }))
                .child(symbol(ARROW_DOWN, 14., on_primary())),
        );

    let rule_menu_item = |test_id: &'static str,
                          icon_svg: &'static str,
                          title_text: &'static str,
                          subtitle: Option<String>,
                          on_pick: Box<dyn Fn() + 'static>| {
        let enabled = subtitle.is_some();
        let hover_bg = hover_fill();
        #[allow(clippy::redundant_closure)]
        let item = nsh_base::menu_item()
            .test_id(test_id)
            .disabled(!enabled)
            .on_select(move || on_pick());
        item.px(px(10.))
            .py(px(8.))
            .rounded(px(CONTROL_RADIUS))
            .flex_row()
            .items_start()
            .gap(px(10.))
            .when(!enabled, |m| m.opacity(DISABLED_OPACITY))
            .when(enabled, move |m| {
                m.cursor_pointer()
                    .transition()
                    .duration(MOTION_TAP)
                    .hover(move |s| s.bg(hover_bg))
            })
            .child(
                view()
                    .pt(px(2.))
                    .flex_shrink(0.)
                    .child(symbol(icon_svg, 15., muted())),
            )
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .child(
                        text(title_text)
                            .number_of_lines(1)
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if enabled { ink() } else { muted() }),
                    )
                    .when_some(subtitle, |v, sub| {
                        v.child(
                            text(sub)
                                .number_of_lines(1)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                    }),
            )
    };

    let host_for_menu = host_domain.clone();
    let proc_for_menu = proc_name.clone();
    let new_rule_menu = nsh_base::menu()
        .open(move || Some(menu_open.get()))
        .placement(Placement::Bottom)
        .align(Align::End)
        .offset(px(6.))
        .margin(px(10.))
        .on_open_change(move |ev: &nsh_base::MenuEvent| {
            if let nsh_base::MenuEvent::OpenChange(open, _) = ev {
                menu_open.set(*open);
            }
        })
        .on_position(move |ev: &nsh_base::MenuEvent| {
            if let nsh_base::MenuEvent::Position(placement, _, _) = ev {
                menu_above.set(matches!(placement, Placement::Top));
            }
        })
        .trigger(rule_menu_trigger)
        .popup_style(|s| {
            s.w(px(286.))
                .max_w(px(340.))
                .bg(surface())
                .border_1()
                .border_color(edge())
                .rounded(px(12.))
                .p(px(6.))
                .gap(px(2.))
                .shadow_lg()
                .transition_all()
                .duration(MENU_IN_MS)
                .ease_out()
        })
        .popup_starting_style(move |s| {
            let dy = if menu_above.get_untracked() { 4. } else { -4. };
            let s = s.opacity(0.).scale(0.98).translate_y(px(dy));
            if menu_above.get_untracked() {
                s.origin_bottom_right()
            } else {
                s.origin_top_right()
            }
        })
        .popup_ending_style(move |s| {
            let dy = if menu_above.get_untracked() { 4. } else { -4. };
            let s = s
                .opacity(0.)
                .scale(0.98)
                .translate_y(px(dy))
                .transition_all()
                .duration(MENU_OUT_MS)
                .ease_in();
            if menu_above.get_untracked() {
                s.origin_bottom_right()
            } else {
                s.origin_top_right()
            }
        })
        .child(rule_menu_item(
            "flow-rule-by-host",
            EARTH,
            l.new_rule_domain_title,
            host_for_menu.clone(),
            Box::new(move || {
                if let Some(host) = host_for_menu.clone() {
                    i.rules_view.set(0);
                    i.edit_site(&host);
                    i.flow_detail.set(None);
                    navigate(page, Page::Rules);
                }
            }),
        ))
        .child(rule_menu_item(
            "flow-rule-by-process",
            APP_WINDOW,
            l.new_rule_process_title,
            proc_for_menu.clone(),
            Box::new(move || {
                if let Some(proc_n) = proc_for_menu.clone() {
                    i.rules_view.set(0);
                    i.edit_app(&proc_n);
                    i.flow_detail.set(None);
                    navigate(page, Page::Rules);
                }
            }),
        ));

    let footer = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .pt(px(4.))
        .child(disconnect_btn)
        .child(new_rule_menu);

    let scroll_body = scroll().flex_shrink(1.).min_h(px(0.)).w_full().child(
        view()
            .w_full()
            .min_w(px(0.))
            .gap(px(MODAL_GAP))
            .child(identity)
            .child(stats_box)
            .child(chain_section)
            .child(view().h(px(1.)).w_full().bg(group_rule()))
            .child(details_section),
    );

    let backdrop = view()
        .absolute()
        .inset_0()
        .bg(rgba(0x00000078))
        .test_id("modal-backdrop")
        .bind_motion(&backdrop_motion)
        .opacity(move || if closing.get() { 0_f32 } else { 1_f32 })
        .transition()
        .duration(CLOSE_ANIM_MS as f32)
        .ease_in()
        .on_press(request_close);

    let panel = view()
        .test_id("flow-detail-modal")
        .w_full()
        .max_w(px(MODAL_MAX_W))
        .max_h(relative(0.92))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .text_color(ink())
        .rounded(px(MODAL_RADIUS))
        .shadow_lg()
        .overflow_hidden()
        .p(px(MODAL_PAD))
        .gap(px(MODAL_GAP))
        .bind_motion(&panel_motion)
        .opacity(move || if closing.get() { 0_f32 } else { 1_f32 })
        .scale(move || {
            if reduce_motion() {
                1_f32
            } else if closing.get() {
                0.985_f32
            } else {
                1_f32
            }
        })
        .translate_y(move || {
            if reduce_motion() {
                px(0.)
            } else if closing.get() {
                px(4.)
            } else {
                px(0.)
            }
        })
        .transition()
        .duration(CLOSE_ANIM_MS as f32)
        .ease_in()
        .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
            let is_narrow = bounds.size.width.0 < 490.;
            if is_narrow != narrow_modal.get_untracked() {
                narrow_modal.set(is_narrow);
            }
        })
        .child(header)
        .child(scroll_body)
        .child(footer);

    let on_modal_escape = move || {
        if menu_open.get_untracked() {
            menu_open.set(false);
            return;
        }
        if chain_expanded.get_untracked() {
            chain_expanded.set(false);
            return;
        }
        request_close();
    };

    nsh_core::element::modal()
        .animation(nsh_core::ModalAnimation::None)
        .on_cancel(on_modal_escape)
        .on_close(request_close)
        .close_on_escape(false)
        .child(
            view()
                .flex_1()
                .p_5()
                .items_center()
                .justify_center()
                .child(backdrop)
                .child(panel),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_bytes_preserves_number_and_unit() {
        assert_eq!(split_bytes(0), ("0".into(), "B".into()));
        assert_eq!(split_bytes(512), ("512".into(), "B".into()));
        assert_eq!(split_bytes(1024), ("1.0".into(), "KiB".into()));
        assert_eq!(split_bytes(347_136), ("339.0".into(), "KiB".into()));
        assert_eq!(split_bytes(42_598), ("41.6".into(), "KiB".into()));
        assert_eq!(split_bytes(1024 * 1024), ("1.0".into(), "MiB".into()));
    }

    #[test]
    fn middle_ellipsis_preserves_prefix_and_executable() {
        let short = "/usr/bin/curl";
        assert_eq!(middle_ellipsis(short, 48), short);
        let mac =
            "/Applications/Antigravity.app/Contents/Resources/app/extensions/bin/language_server";
        let shortened = middle_ellipsis(mac, 52);
        assert!(shortened.contains('…'), "{shortened}");
        assert!(
            shortened.starts_with("/Applications/Antigravity.app"),
            "{shortened}"
        );
        assert!(shortened.ends_with("/bin/language_server"), "{shortened}");
        assert!(shortened.chars().count() <= 52, "{shortened}");
        let win = r"C:\Program Files\Very Long Vendor Name\Subfolder\Deep\client.exe";
        let win_short = middle_ellipsis(win, 40);
        assert!(win_short.contains('…'), "{win_short}");
        assert!(win_short.ends_with("client.exe"), "{win_short}");
    }

    #[test]
    fn parse_and_collapse_chain_handles_direct_proxy_and_multihop() {
        assert_eq!(parse_chain_hops(""), vec![ChainNode::Local]);
        assert_eq!(
            parse_chain_hops("DIRECT"),
            vec![ChainNode::Local, ChainNode::Direct]
        );
        assert_eq!(
            parse_chain_hops("PROXY → DIRECT"),
            vec![ChainNode::Local, ChainNode::Direct]
        );
        assert_eq!(
            parse_chain_hops("HENET → SG02-Mieru"),
            vec![
                ChainNode::Local,
                ChainNode::Group("HENET".into()),
                ChainNode::Exit {
                    name: "SG02-Mieru".into(),
                    region: Some("SG".into()),
                },
            ]
        );
        assert_eq!(
            parse_chain_hops("REJECT"),
            vec![ChainNode::Local, ChainNode::Reject("REJECT".into())]
        );

        let multi = parse_chain_hops("Auto → GroupA → Relay1 → Relay2 → JP01");
        assert_eq!(multi.len(), 6);
        let collapsed = collapse_chain_nodes(&multi, false);
        assert_eq!(collapsed.len(), 4);
        match &collapsed[2] {
            ChainNode::Collapsed { count, hidden } => {
                assert_eq!(*count, 3);
                assert_eq!(hidden, &vec!["GroupA", "Relay1", "Relay2"]);
            }
            other => panic!("expected collapsed node, got {other:?}"),
        }
        assert_eq!(collapse_chain_nodes(&multi, true).len(), 6);
    }

    #[test]
    fn chain_animation_progress_and_drawings_are_bounded() {
        assert_eq!(chain_anim_duration_ms(2), 460);
        assert_eq!(chain_anim_duration_ms(3), 560);
        assert_eq!(chain_anim_duration_ms(4), 640);
        assert_eq!(chain_node_progress(0., 0, 3), 0.);
        assert_eq!(chain_node_progress(1., 2, 3), 1.);
        assert!(chain_node_progress(0.3, 0, 3) > chain_node_progress(0.3, 2, 3));
        assert_eq!(chain_seg_progress(0., 0, 3), 0.);
        assert_eq!(chain_seg_progress(1., 1, 3), 1.);

        let h_empty = horizontal_connector_drawing(100., 42., 0., 0x53a6ff);
        assert!(
            !h_empty
                .ops
                .iter()
                .any(|op| matches!(op, CanvasOp::Stroke(_)))
        );
        let h_full = horizontal_connector_drawing(100., 42., 1., 0x53a6ff);
        assert!(
            h_full
                .ops
                .iter()
                .any(|op| matches!(op, CanvasOp::LineDash(_)))
        );
        let v_full = vertical_connector_drawing(34., 20., 1., 0x53a6ff);
        assert!(
            v_full
                .ops
                .iter()
                .any(|op| matches!(op, CanvasOp::LineDash(_)))
        );
    }
}
