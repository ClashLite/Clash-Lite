use super::*;
#[cfg(test)]
use clashlite::connections::matches_flow;
use clashlite::connections::{
    Flow, display_host, exit_node, host_only, is_direct, matches_route, metric,
};

mod detail;

/// Recent samples kept in each traffic sparkline.
const SAMPLE_WINDOW: usize = 45;

/// Only a moving direction earns its color; an idle or unknown rate stays muted.
fn speed_color(value: Option<u64>, color: AdaptiveColor) -> AdaptiveColor {
    match value {
        Some(n) if n > 0 => color,
        _ => muted(),
    }
}
fn speed_weight(value: Option<u64>) -> FontWeight {
    match value {
        Some(n) if n > 0 => FontWeight::MEDIUM,
        _ => FontWeight::NORMAL,
    }
}
/// The five fields `matches_flow` searches, lowercased once and cached per flow.
fn search_fields(flow: &Flow) -> [String; 5] {
    [
        flow.process.to_lowercase(),
        flow.host.to_lowercase(),
        flow.ip.to_lowercase(),
        flow.chain.to_lowercase(),
        flow.rule.to_lowercase(),
    ]
}
fn matches_search_fields(fields: &[String; 5], q: &str) -> bool {
    fields.iter().any(|v| v.contains(q))
}
fn flow_ptr(flow: &std::sync::Arc<Flow>) -> usize {
    std::sync::Arc::as_ptr(flow) as usize
}
/// Positional identity of one pre-sort member: its connection id, or the
/// `Arc` address for the id-less flows used in tests and partial payloads.
#[derive(PartialEq, Eq)]
enum MemberKey {
    Id(String),
    Ptr(usize),
}
impl MemberKey {
    fn of(flow: &std::sync::Arc<Flow>) -> Self {
        if flow.id.is_empty() {
            Self::Ptr(flow_ptr(flow))
        } else {
            Self::Id(flow.id.clone())
        }
    }
    fn matches(&self, flow: &std::sync::Arc<Flow>) -> bool {
        match self {
            Self::Id(id) => id == &flow.id,
            Self::Ptr(ptr) => *ptr == flow_ptr(flow),
        }
    }
}
/// Per-effect filter/sort state for one fixed query/route/order.
///
/// The search cache holds one slot per snapshot position, storing the
/// `Arc` address it was computed for plus that flow's lowercased fields.
/// A slot is reused only when the flow now at that position is the same
/// allocation; a mismatch recomputes and replaces it, and the slots are
/// truncated to the current snapshot. Holding the last snapshot `Arc`
/// keeps the previous allocations alive until they are replaced, so a
/// freed flow's address cannot be mistaken for a new flow. When membership
/// and every sort key are unchanged positionally, the previous stable-sort
/// permutation (then the same reversal for descending) is exact, so
/// re-sorting is skipped without changing tie order; identical `Arc`s
/// reuse the previous result.
#[derive(Default)]
struct LinkViewCache {
    search_slots: Vec<(usize, [String; 5])>,
    snapshot: Option<std::sync::Arc<Vec<std::sync::Arc<Flow>>>>,
    params: Option<(String, usize, usize, bool)>,
    members: Vec<MemberKey>,
    sort_keys: Vec<u64>,
    permutation: Vec<usize>,
    presort_ptrs: Vec<usize>,
    snapshot_ptrs: Vec<usize>,
    result: Option<std::sync::Arc<Vec<std::sync::Arc<Flow>>>>,
}
impl LinkViewCache {
    fn filtered_view(
        &mut self,
        snapshot: &std::sync::Arc<Vec<std::sync::Arc<Flow>>>,
        q: &str,
        route: usize,
        order: usize,
        desc: bool,
    ) -> std::sync::Arc<Vec<std::sync::Arc<Flow>>> {
        let params = (q.to_owned(), route, order, desc);
        if self.params.as_ref() != Some(&params) {
            self.members.clear();
            self.sort_keys.clear();
            self.permutation.clear();
            self.presort_ptrs.clear();
            self.result = None;
        } else if let Some(result) = &self.result {
            let same_snapshot = self
                .snapshot
                .as_ref()
                .is_some_and(|prev| std::sync::Arc::ptr_eq(prev, snapshot));
            let same_flows = self.snapshot_ptrs.len() == snapshot.len()
                && self
                    .snapshot_ptrs
                    .iter()
                    .zip(snapshot.iter())
                    .all(|(ptr, flow)| *ptr == flow_ptr(flow));
            if same_snapshot || same_flows {
                let result = result.clone();
                self.snapshot = Some(snapshot.clone());
                return result;
            }
        }
        let searching = !q.is_empty();
        if !searching {
            // This tick replaces the held snapshot below; drop slots whose
            // allocations that snapshot was keeping alive.
            self.search_slots.clear();
        }
        let mut filtered: Vec<std::sync::Arc<Flow>> = Vec::with_capacity(snapshot.len());
        for (idx, flow) in snapshot.iter().enumerate() {
            if searching {
                let ptr = flow_ptr(flow);
                let fields = match self.search_slots.get_mut(idx) {
                    Some(slot) if slot.0 == ptr => &slot.1,
                    Some(slot) => {
                        *slot = (ptr, search_fields(flow));
                        &slot.1
                    }
                    None => {
                        self.search_slots.push((ptr, search_fields(flow)));
                        &self.search_slots[idx].1
                    }
                };
                if !matches_search_fields(fields, q) {
                    continue;
                }
            }
            if route != 0 && !matches_route(flow, route) {
                continue;
            }
            filtered.push(flow.clone());
        }
        if searching {
            self.search_slots.truncate(snapshot.len());
        }
        let same_ptrs = self.result.is_some()
            && self.presort_ptrs.len() == filtered.len()
            && self
                .presort_ptrs
                .iter()
                .zip(&filtered)
                .all(|(ptr, flow)| *ptr == flow_ptr(flow));
        if same_ptrs {
            let result = self.result.clone().expect("checked above");
            self.snapshot_ptrs = snapshot.iter().map(flow_ptr).collect();
            self.snapshot = Some(snapshot.clone());
            self.params = Some(params);
            return result;
        }
        if order != 0
            && self.result.is_some()
            && self.members.len() == filtered.len()
            && self.sort_keys.len() == filtered.len()
            && self
                .members
                .iter()
                .zip(&filtered)
                .all(|(member, flow)| member.matches(flow))
            && self
                .sort_keys
                .iter()
                .zip(&filtered)
                .all(|(key, flow)| *key == metric(flow, order))
        {
            // The stable permutation depends only on the key sequence, so
            // replaying it on the current `Arc`s is the fresh sort's output.
            let result = std::sync::Arc::new(
                self.permutation
                    .iter()
                    .map(|&i| filtered[i].clone())
                    .collect::<Vec<_>>(),
            );
            self.presort_ptrs = filtered.iter().map(flow_ptr).collect();
            self.snapshot_ptrs = snapshot.iter().map(flow_ptr).collect();
            self.snapshot = Some(snapshot.clone());
            self.params = Some(params);
            self.result = Some(result.clone());
            return result;
        }
        let sort_keys: Vec<u64> = if order != 0 {
            filtered.iter().map(|flow| metric(flow, order)).collect()
        } else {
            Vec::new()
        };
        let permutation: Vec<usize> = if order != 0 {
            let mut indices: Vec<usize> = (0..filtered.len()).collect();
            indices.sort_by_key(|&i| sort_keys[i]);
            if desc {
                indices.reverse();
            }
            indices
        } else {
            Vec::new()
        };
        self.members = if order != 0 {
            filtered.iter().map(MemberKey::of).collect()
        } else {
            Vec::new()
        };
        self.presort_ptrs = filtered.iter().map(flow_ptr).collect();
        let result_vec: Vec<std::sync::Arc<Flow>> = if order != 0 {
            permutation.iter().map(|&i| filtered[i].clone()).collect()
        } else {
            filtered
        };
        let result = std::sync::Arc::new(result_vec);
        self.sort_keys = sort_keys;
        self.permutation = permutation;
        self.snapshot_ptrs = snapshot.iter().map(flow_ptr).collect();
        self.snapshot = Some(snapshot.clone());
        self.params = Some(params);
        self.result = Some(result.clone());
        result
    }
}
/// A compact area sparkline drawn directly as canvas vector operations.
/// Empty or all-zero input draws the flat baseline; no curve is invented.
fn sparkline_drawing(values: &[u64], color: u32) -> nsh_core::canvas::Drawing {
    use nsh_core::canvas::{
        CanvasGradient, CanvasOp, FillRule, GradientShape, LineCap, LineJoin, Num, Paint, PathOp,
    };
    use std::sync::Arc;
    let (width, height, base) = (120.0_f32, 44.0_f32, 40.0_f32);
    let mut drawing = view_box_drawing(width, height, true);
    let peak = values.iter().copied().max().unwrap_or(0).max(1) as f64;
    let mut stroke_ops = Vec::with_capacity(values.len().max(2));
    if values.len() < 2 {
        stroke_ops.push(PathOp::MoveTo(Num::Const(0.), Num::Const(base)));
        stroke_ops.push(PathOp::LineTo(Num::Const(width), Num::Const(base)));
    } else {
        let step = width as f64 / (values.len() - 1) as f64;
        for (idx, v) in values.iter().enumerate() {
            let x = (idx as f64 * step) as f32;
            let y = (base as f64 - 33. * *v as f64 / peak) as f32;
            stroke_ops.push(if idx == 0 {
                PathOp::MoveTo(Num::Const(x), Num::Const(y))
            } else {
                PathOp::LineTo(Num::Const(x), Num::Const(y))
            });
        }
    }
    let mut fill_ops = stroke_ops.clone();
    fill_ops.push(PathOp::LineTo(Num::Const(width), Num::Const(height)));
    fill_ops.push(PathOp::LineTo(Num::Const(0.), Num::Const(height)));
    fill_ops.push(PathOp::Close);
    let gradient = CanvasGradient {
        shape: GradientShape::Linear {
            start: nsh_core::Point::new(px(0.), px(0.)),
            end: nsh_core::Point::new(px(0.), px(height)),
        },
        stops: vec![
            (Percentage(0.0), color_rgba(color, 0.28)),
            (Percentage(1.0), color_rgba(color, 0.0)),
        ],
    };
    drawing
        .ops
        .push(CanvasOp::FillStyle(Paint::Gradient(Arc::new(gradient))));
    drawing
        .ops
        .push(CanvasOp::Fill(Some(Arc::from(fill_ops)), FillRule::NonZero));
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(color_rgba(color, 1.0))));
    drawing.ops.push(CanvasOp::LineWidth(Num::Const(1.6)));
    drawing.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    drawing.ops.push(CanvasOp::LineCap(LineCap::Round));
    drawing
        .ops
        .push(CanvasOp::Stroke(Some(Arc::from(stroke_ops))));
    drawing
}

fn split_rate(value: Option<u64>) -> (String, String) {
    value.map_or_else(
        || ("—".to_owned(), String::new()),
        |n| {
            let formatted = crate::ui::dashboard::rate(n);
            match formatted.split_once(' ') {
                Some((num, unit)) => (num.to_owned(), unit.to_owned()),
                None => (formatted, String::new()),
            }
        },
    )
}
/// One direction line in a connection row: `↓ 1.64 MiB/s`, colored only while moving.
fn rate_line(arrow: &str, value: Option<u64>, color: AdaptiveColor) -> impl IntoElement {
    let label = value.map_or_else(
        || format!("{arrow} —"),
        |n| format!("{arrow} {}", crate::ui::dashboard::rate(n)),
    );
    text(label)
        .number_of_lines(1)
        .text_size(px(TEXT_SMALL))
        .font_weight(speed_weight(value))
        .text_color(speed_color(value, color))
}
pub(in crate::ui) fn live_status(i: Inputs) -> impl IntoElement {
    dynamic(move || {
        let _ = i.locale_rev.get();
        let l = &t().links;
        let (shown, total) = i.links_counts.get();
        let subtitle = if i.links_filtered.get() {
            l.count_filtered(shown, total)
        } else {
            l.count(total)
        };
        text(subtitle)
            .number_of_lines(1)
            .text_size(px(TEXT_SMALL))
            .text_color(muted())
    })
}

pub(in crate::ui) fn running(rev: Signal<u64>) -> nsh_core::element::Memo<bool> {
    nsh_core::element::computed(move || {
        rev.get();
        session::status().phase == Phase::Running
    })
}

// Explicit close commands invalidate a frozen list. Request a fresh snapshot
// after the command so failures and newly opened connections remain visible.
fn disconnect_and_refresh(i: Inputs, id: Option<String>) {
    session::PAUSED.store(false, std::sync::atomic::Ordering::Relaxed);
    i.sync_link_traffic();
    session::send(Message::CloseConnections(id));
    refresh(Page::Links);
}

pub(in crate::ui) fn header_controls(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    let active = running(rev);
    dynamic(move || {
        let _ = i.locale_rev.get();
        let running = active.get();
        let l = &t().links;
        let current = i.links_paused.get();
        let pause_btn = compact(
            if current { l.resume } else { l.pause },
            running,
            move || {
                let next = !current;
                session::PAUSED.store(next, std::sync::atomic::Ordering::Relaxed);
                i.sync_link_traffic();
                if !next {
                    refresh(Page::Links);
                }
            },
        );
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(pause_btn)
            .child(compact(l.close_all, running, move || {
                i.links_close_confirm.set(true);
            }))
    })
}

pub(in crate::ui) fn links(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let f = i.links;
    let running = session::status().phase == Phase::Running;
    let route_filter = f.tab;
    let tier = i.links_tier.get();
    let wide = tier & 1 != 0;
    let extreme = tier & 2 != 0;
    let metric_width = 88.;
    let icon_size = if extreme { 28. } else { 32. };
    let speed_width = if wide || extreme { metric_width } else { 98. };
    let counts = i.links_counts;
    let upload_color = upload_tint();
    let table_ref = element_ref();
    // Searching returns the list to the top so matches are not scrolled past.
    let scroll_ref = table_ref;
    effect(move || {
        let _ = f.query.get();
        scroll_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
    });
    let traffic = {
        let l = &t().links;
        let chart_w = if extreme { 76. } else { 128. };
        let big = if extreme { 20. } else { 24. };
        // Pausing freezes rates and history from one session read.
        let samples = nsh_core::element::computed(move || i.link_traffic.get().1);
        let panel = |label: &'static str,
                     rate: fn(clashlite::core::Rate) -> u64,
                     color_hex: u32,
                     pick: fn((u64, u64)) -> u64| {
            // Only redraw the direction whose visible sample window changed.
            let values = nsh_core::element::computed(move || {
                if !running {
                    return Vec::new();
                }
                samples.with(|history| {
                    history
                        .range(history.len().saturating_sub(SAMPLE_WINDOW)..)
                        .map(|s| pick(*s))
                        .collect::<Vec<_>>()
                })
            });
            let metric =
                nsh_core::element::computed(move || split_rate(i.link_traffic.get().0.map(rate)));
            view()
                .flex_row()
                .flex_1()
                .min_w(px(0.))
                .items_center()
                .gap_3()
                .child(
                    view()
                        .gap(px(2.))
                        .child(
                            text(label)
                                .number_of_lines(1)
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted()),
                        )
                        .child(dynamic(move || {
                            let (num, unit) = metric.get();
                            view()
                                .flex_row()
                                .items_end()
                                .gap(px(4.))
                                .child(
                                    text(num)
                                        .number_of_lines(1)
                                        .font_weight(crate::ui::components::weight_semibold())
                                        .text_size(px(big))
                                        .text_color(ink()),
                                )
                                .when(!unit.is_empty(), |v| {
                                    v.child(
                                        text(unit)
                                            .number_of_lines(1)
                                            .pb(px(2.))
                                            .text_size(px(TEXT_SMALL))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(muted()),
                                    )
                                })
                        })),
                )
                .child(view().flex_1().min_w(px(0.)))
                .child(
                    canvas(move || values.with(|v| sparkline_drawing(v, color_hex)))
                        .w(px(chart_w))
                        .h(px(44.)),
                )
        };
        view()
            .test_id("links-traffic")
            .flex_row()
            .items_center()
            .gap(px(if extreme { 12. } else { 24. }))
            .child(panel(l.down_speed, |r| r.down, accent_hex(), |s| s.0))
            .child(view().w(px(1.)).h(px(48.)).bg(edge()))
            .child(panel(l.up_speed, |r| r.up, mint_hex(), |s| s.1))
    };
    let search = f.search(t().links.search);
    #[cfg(target_os = "android")]
    let search = view().w_full().flex_row().child(search);
    let tools = view()
        .when(!cfg!(target_os = "android"), |v| v.flex_row())
        .items_center()
        .gap_2()
        .child(search)
        .child(dynamic(move || {
            let l = &t().links;
            let current = route_filter.get();
            let item = |label: &'static str, route: usize| {
                SegmentSpec::new(label, current == route, true, move || {
                    route_filter.set(route);
                    table_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                })
            };
            sliding_segmented(
                "links-route-filter",
                vec![
                    item(l.filter_all, 0),
                    item(l.filter_proxy, 1),
                    item(l.filter_direct, 2),
                ],
            )
        }));
    let details = dynamic(move || {
        i.flow_detail.get().map_or_else(
            || view().into_element(),
            |flow| detail::connection_detail_modal(i, page, flow).into_element(),
        )
    });
    let close_all_popup = dynamic(move || {
        if !i.links_close_confirm.get() {
            return view().into_element();
        }
        let close = move || i.links_close_confirm.set(false);
        popup_sized(
            420.,
            view()
                .gap_3()
                .child(dialog_title(t().links.close_all, close))
                .child(dynamic(move || {
                    let (_, total) = i.links_counts.get();
                    subtle(t().links.count(total))
                }))
                .child(dialog_footer(vec![
                    action(t().common.cancel, true, close).into_element(),
                    danger_action(t().links.confirm_close_all, running, move || {
                        i.links_close_confirm.set(false);
                        disconnect_and_refresh(i, None);
                    })
                    .into_element(),
                ])),
            close,
        )
        .into_element()
    });
    // Keep modal placeholders outside the gapped content column so hidden overlays
    // never contribute phantom vertical gaps above the rate chart.
    let content = view()
        .flex_1()
        .min_h(px(0.))
        .gap_4()
        .child(traffic)
        .child(tools)
        .child(dynamic(move || {
            let q = f.query.get().trim().to_lowercase();
            let route = route_filter.get();
            i.links_filtered.set(route != 0 || !q.is_empty());
            let (order, desc) = i.sort.get();
            let data = signal_with(
                (
                    std::sync::Arc::<Vec<std::sync::Arc<Flow>>>::default(),
                    None::<String>,
                    0usize,
                ),
                nsh_core::element::reactive::SignalEquals::Never,
            );
            let filter = q.clone();
            let view_cache = std::cell::RefCell::new(LinkViewCache::default());
            effect(move || {
                let _ = i.flow_rev.get();
                let q = &filter;
                let (snapshot, error) = session::flows();
                let total = snapshot.len();
                let flows = if q.is_empty() && route == 0 && order == 0 {
                    // Share the session snapshot directly without cloning every Arc<Flow>.
                    snapshot
                } else {
                    view_cache
                        .borrow_mut()
                        .filtered_view(&snapshot, q, route, order, desc)
                };
                let same = data.with_untracked(|(old_flows, old_err, old_total)| {
                    *old_total == total
                        && *old_err == error
                        && (std::sync::Arc::ptr_eq(old_flows, &flows)
                            || (old_flows.is_empty() && flows.is_empty()))
                });
                // A rebuilt empty table also has to clear the previous count.
                if counts.get_untracked() != (flows.len(), total) {
                    counts.set((flows.len(), total));
                }
                if !same {
                    data.set((flows, error, total));
                }
            });
            let header_sort = |k: usize, name: &'static str| {
                let arrow = if desc { ARROW_DOWN } else { ARROW_UP };
                button()
                    .cursor_pointer()
                    .w(px(metric_width))
                    .flex_none()
                    .items_end()
                    .justify_center()
                    .min_h(px(20.))
                    .on_press(move || {
                        i.sort.set(next_sort((order, desc), k));
                        table_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                    })
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                text(name)
                                    .number_of_lines(1)
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(if k == order { accent() } else { muted() }),
                            )
                            .when(k == order, |v| v.child(symbol(arrow, 12., accent()))),
                    )
            };
            let l = &t().links;
            let sort_mode = button()
                .cursor_pointer()
                .w(px(speed_width))
                .h(px(20.))
                .items_end()
                .justify_center()
                .accessibility_label(sort_label((order, desc)))
                .on_press(move || {
                    i.sort.set(next_sort_mode((order, desc)));
                    table_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            text(sort_label((order, desc)))
                                .number_of_lines(1)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(symbol(ARROW_DOWN, 12., muted())),
                );
            let col_target = |v: View| v.flex_1().min_w(px(0.));
            let mut head = view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .bg(surface_alt())
                .h(px(36.))
                .child(col_target(view()).child(subtle(l.target_process)));
            if !extreme {
                head = head.child(col_target(view()).child(subtle(if wide {
                    l.exit
                } else {
                    l.exit_rule
                })));
            }
            if wide {
                head = head
                    .child(col_target(view()).child(subtle(l.rule)))
                    .child(header_sort(1, l.download))
                    .child(header_sort(2, l.upload))
                    .child(header_sort(3, l.down_speed))
                    .child(header_sort(4, l.up_speed));
            } else {
                head = head.child(sort_mode);
            }
            head = head.child(view().w(px(16.)).flex_none());
            let table = view()
                .flex_1()
                .border_1()
                .border_color(edge())
                .rounded(px(CARD_RADIUS))
                .bg(surface())
                .overflow_hidden()
                .child(head);
            // Only the empty state needs clearance. Live rows scroll under the dock.
            #[cfg(target_os = "android")]
            let table = table.mb(move || {
                px(if !running || data.with(|d| d.0.is_empty()) {
                    (crate::ui::shell_mobile::dock_space() - 20.).max(0.)
                } else {
                    0.
                })
            });
            let message = dynamic(move || {
                data.with(|(flows, error, total)| {
                    let mut message = view();
                    if !running || flows.is_empty() {
                        let reason = if !running {
                            t().links.not_running
                        } else if let Some(e) = error.as_deref() {
                            e
                        } else if *total > 0 {
                            t().links.no_match
                        } else {
                            t().links.none
                        };
                        message = message
                            .absolute()
                            .inset_0()
                            .items_center()
                            .justify_center()
                            .child(blank_state(Page::Links, reason.to_string()));
                    }
                    message
                })
            });
            let mut body = view().flex_1();
            let count = move || data.with(|d| d.0.len());
            if running {
                let rows = nsh_core::element::list(count, move |at| {
                    // A recycled cell must follow its new position, but changes
                    // to another connection should not replace its controls.
                    let current = nsh_core::element::computed(move || {
                        data.with(|d| d.0.get(at.index()).cloned())
                    });
                    dynamic(move || {
                        let Some(flow) = current.get() else {
                            return view();
                        };
                        let open_detail = {
                            let flow = flow.clone();
                            move || i.flow_detail.set(Some(flow.clone()))
                        };
                        let proc = flow.process.clone();
                        let context = proc.clone();
                        let open_rule = move || {
                            if !context.is_empty() {
                                i.edit_app(&context);
                                navigate(page, Page::Rules);
                            }
                        };
                        let direct = is_direct(&flow.chain);
                        let exit = exit_node(&flow.chain).to_owned();
                        let exit_label = if direct {
                            t().links.direct.to_owned()
                        } else if exit.is_empty() {
                            "—".to_owned()
                        } else {
                            exit.clone()
                        };
                        let host_text = display_host(&flow.host);
                        let second = if extreme {
                            let proc_text = if proc.is_empty() {
                                "—".to_owned()
                            } else {
                                proc.clone()
                            };
                            format!("{proc_text} · {exit_label}")
                        } else {
                            let proc_text = if proc.is_empty() {
                                "—".to_owned()
                            } else {
                                proc.clone()
                            };
                            [proc_text, flow.network.clone()]
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ")
                        };
                        let cell =
                            |s: &str, color: AdaptiveColor, weight: FontWeight, size: f32| {
                                text(s.to_string())
                                    .number_of_lines(1)
                                    .text_size(px(size))
                                    .font_weight(weight)
                                    .text_color(color)
                            };
                        let (down_rate, up_rate) = (flow.download_rate, flow.upload_rate);
                        let target = col_target(view())
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(icons::mark(
                                i,
                                &proc,
                                &flow.path,
                                host_only(&flow.host),
                                icon_size,
                            ))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(2.))
                                    .child(cell(
                                        &host_text,
                                        ink(),
                                        crate::ui::components::weight_semibold(),
                                        TEXT_BODY,
                                    ))
                                    .child(cell(&second, muted(), FontWeight::NORMAL, TEXT_SMALL)),
                            );
                        let mut content = view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_1()
                            .min_w(px(0.))
                            .child(target);
                        if !extreme {
                            let route_arrow = if direct { "→" } else { "↗" };
                            let route_line = if exit.is_empty() && !direct {
                                "—".to_owned()
                            } else {
                                format!("{route_arrow} {exit_label}")
                            };
                            let rule_text = if flow.rule.is_empty() {
                                "—".to_owned()
                            } else {
                                flow.rule.clone()
                            };
                            let route_cell = col_target(view()).gap(px(2.)).child(cell(
                                &route_line,
                                ink(),
                                FontWeight::MEDIUM,
                                TEXT_SMALL,
                            ));
                            let rule_cell =
                                cell(&rule_text, muted(), FontWeight::NORMAL, TEXT_SMALL);
                            content = if wide {
                                content
                                    .child(route_cell)
                                    .child(col_target(view()).child(rule_cell))
                            } else {
                                content.child(route_cell.child(rule_cell))
                            };
                        }
                        if wide {
                            let number = |val: String| {
                                view()
                                    .w(px(metric_width))
                                    .flex_none()
                                    .items_end()
                                    .child(cell(&val, ink(), FontWeight::NORMAL, TEXT_SMALL))
                            };
                            content = content
                                .child(number(bytes(flow.down)))
                                .child(number(bytes(flow.up)));
                        }
                        let speed = || view().w(px(speed_width)).items_end().flex_none();
                        let down = rate_line("↓", down_rate, accent());
                        let up = rate_line("↑", up_rate, upload_color);
                        content = if wide {
                            content.child(speed().child(down)).child(speed().child(up))
                        } else {
                            content.child(speed().gap(px(2.)).child(down).child(up))
                        };
                        content = content.child(
                            view()
                                .w(px(16.))
                                .items_center()
                                .justify_center()
                                .flex_none()
                                .child(symbol(CHEVRON_RIGHT, 14., muted())),
                        );
                        view().child(divider()).child(
                            view()
                                .flex_row()
                                .items_center()
                                .px_3()
                                .h(px(if wide { 54. } else { 64. }))
                                .hover(|v| v.bg(hover_fill()))
                                // Right-click keeps the quick rule-by-process jump on the row.
                                .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| {
                                    open_rule()
                                })
                                .child(
                                    button()
                                        .flex_1()
                                        .cursor_pointer()
                                        .accessibility_label(t().links.open_detail)
                                        .on_press(open_detail)
                                        .child(content),
                                ),
                        )
                    })
                })
                .key_at(move |idx| {
                    data.with(|d| {
                        d.0.get(idx)
                            .filter(|f| !f.id.is_empty())
                            .map(|f| f.id.clone())
                            .ok_or(idx)
                    })
                })
                .element_ref(&table_ref)
                .scrollbar(true)
                .w_full()
                .flex_1();
                #[cfg(target_os = "android")]
                let rows = rows.footer(view().h(move || px(crate::ui::shell_mobile::dock_space())));
                body = body.child(rows);
            }
            table.child(body.child(message))
        }));
    view()
        .flex_1()
        .min_h(px(0.))
        .child(content)
        .child(details)
        .child(close_all_popup)
}
/// A header cycles through descending, ascending and the core's own order.
fn next_sort((order, desc): (usize, bool), key: usize) -> (usize, bool) {
    if order != key {
        (key, true)
    } else if desc {
        (key, false)
    } else {
        (0, true)
    }
}
/// The single narrow sort button cycles default → download-first → upload-first.
fn next_sort_mode(current: (usize, bool)) -> (usize, bool) {
    match current {
        (3, true) => (4, true),
        (4, true) => (0, true),
        _ => (3, true),
    }
}
fn sort_label((order, desc): (usize, bool)) -> &'static str {
    let l = &t().links;
    match (order, desc) {
        (3, true) => l.sort_down_first,
        (4, true) => l.sort_up_first,
        _ => l.sort_default,
    }
}
#[test]
fn sort_header_returns_to_original_order() {
    let first = next_sort((0, true), 2);
    assert_eq!(first, (2, true));
    let second = next_sort(first, 2);
    assert_eq!(second, (2, false));
    assert_eq!(next_sort(second, 2), (0, true));
    assert_eq!(next_sort(second, 3), (3, true));
}
#[test]
fn sort_mode_cycles_through_the_three_modes() {
    let down = next_sort_mode((0, true));
    assert_eq!(down, (3, true));
    assert_eq!(sort_label(down), t().links.sort_down_first);
    let up = next_sort_mode(down);
    assert_eq!(up, (4, true));
    assert_eq!(sort_label(up), t().links.sort_up_first);
    let back = next_sort_mode(up);
    assert_eq!(back, (0, true));
    assert_eq!(sort_label(back), t().links.sort_default);
    // An ascending click from the wide headers rejoins the cycle at download-first.
    assert_eq!(next_sort_mode((3, false)), (3, true));
}
#[test]
fn flow_filters_and_sort_values() {
    let f = Flow {
        host: "Example.org:443".into(),
        process: "Browser.exe".into(),
        ip: "192.0.2.10".into(),
        down: 2048,
        upload_rate: Some(25),
        ..Default::default()
    };
    for q in ["example", "browser", "192.0.2"] {
        assert!(matches_flow(&f, q));
    }
    assert_eq!(metric(&f, 1), 2048);
    assert_eq!(metric(&f, 4), 25);
}
#[test]
fn route_filter_splits_proxy_from_direct() {
    let proxied = Flow {
        chain: "PROXY → Group → SG01-Mieru".into(),
        ..Default::default()
    };
    let direct = Flow {
        chain: "DIRECT".into(),
        ..Default::default()
    };
    let chained_direct = Flow {
        chain: "PROXY → Group → direct".into(),
        ..Default::default()
    };
    for flow in [&proxied, &direct, &chained_direct] {
        assert!(matches_route(flow, 0));
    }
    assert!(matches_route(&proxied, 1) && !matches_route(&proxied, 2));
    assert!(matches_route(&direct, 2) && !matches_route(&direct, 1));
    assert!(matches_route(&chained_direct, 2));
    assert_eq!(exit_node(&proxied.chain), "SG01-Mieru");
    assert_eq!(exit_node(""), "");
    assert!(!is_direct(""));
}
#[test]
fn display_strips_only_default_ports() {
    assert_eq!(display_host("media.telegram.org:443"), "media.telegram.org");
    assert_eq!(display_host("example.org:80"), "example.org");
    assert_eq!(display_host("example.org:8443"), "example.org:8443");
    assert_eq!(display_host("[2001:db8::1]:443"), "[2001:db8::1]");
    assert_eq!(display_host("2001:db8::1"), "2001:db8::1");
    assert_eq!(host_only("example.org:8443"), "example.org");
    assert_eq!(host_only("[2001:db8::1]:8443"), "[2001:db8::1]");
}
#[test]
fn idle_speed_uses_muted_color() {
    assert_eq!(speed_color(None, accent()), muted());
    assert_eq!(speed_color(Some(0), accent()), muted());
    assert_eq!(speed_weight(Some(0)), FontWeight::NORMAL);
    assert_eq!(speed_color(Some(25), accent()), accent());
    assert_eq!(speed_weight(Some(25)), FontWeight::MEDIUM);
    assert_eq!(speed_color(Some(25), upload_tint()), upload_tint());
}
#[test]
fn sparkline_handles_empty_flat_and_live_samples() {
    use nsh_core::canvas::{CanvasOp, Num, Paint, PathOp};
    for (values, end_y) in [
        (&[][..], 40.),
        (&[42][..], 40.),
        (&[0, 0, 0][..], 40.),
        (&[0, 10, 5, 40][..], 7.),
        (&[0, u64::MAX][..], 7.),
    ] {
        let drawing = sparkline_drawing(values, 0x146cd6);
        assert!(
            drawing
                .ops
                .iter()
                .any(|op| matches!(op, CanvasOp::FillStyle(Paint::Gradient(_))))
        );
        let Some(CanvasOp::Stroke(Some(path))) = drawing.ops.last() else {
            panic!("missing sparkline stroke")
        };
        assert!(matches!(
            path.first(),
            Some(PathOp::MoveTo(Num::Const(0.), Num::Const(40.)))
        ));
        assert!(
            matches!(path.last(),Some(PathOp::LineTo(Num::Const(120.),Num::Const(y))) if *y==end_y)
        );
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn arc_flow(
    id: &str,
    host: &str,
    process: &str,
    ip: &str,
    chain: &str,
    rule: &str,
    down: u64,
    up: u64,
    download_rate: Option<u64>,
    upload_rate: Option<u64>,
) -> std::sync::Arc<Flow> {
    std::sync::Arc::new(Flow {
        id: id.into(),
        host: host.into(),
        process: process.into(),
        ip: ip.into(),
        chain: chain.into(),
        rule: rule.into(),
        down,
        up,
        download_rate,
        upload_rate,
        ..Default::default()
    })
}
#[cfg(test)]
fn baseline_ids(
    snapshot: &[std::sync::Arc<Flow>],
    q: &str,
    route: usize,
    order: usize,
    desc: bool,
) -> Vec<String> {
    let mut filtered: Vec<_> = snapshot
        .iter()
        .filter(|flow| {
            (q.is_empty() || matches_flow(flow, q)) && (route == 0 || matches_route(flow, route))
        })
        .cloned()
        .collect();
    if order != 0 {
        filtered.sort_by_key(|v| metric(v, order));
        if desc {
            filtered.reverse();
        }
    }
    filtered.iter().map(|f| f.id.clone()).collect()
}
#[cfg(test)]
fn cached_ids(
    cache: &mut LinkViewCache,
    snapshot: &std::sync::Arc<Vec<std::sync::Arc<Flow>>>,
    q: &str,
    route: usize,
    order: usize,
    desc: bool,
) -> Vec<String> {
    cache
        .filtered_view(snapshot, q, route, order, desc)
        .iter()
        .map(|f| f.id.clone())
        .collect()
}
#[cfg(test)]
fn parity_fixture() -> Vec<std::sync::Arc<Flow>> {
    vec![
        arc_flow(
            "a",
            "Example.ORG:443",
            "Browser.EXE",
            "192.0.2.10",
            "PROXY → Group → SG01-Mieru",
            "DomainSuffix,example.org",
            300,
            30,
            Some(10),
            Some(1),
        ),
        arc_flow(
            "b",
            "api.telegram.org",
            "浏览器进程.exe",
            "192.0.2.20",
            "PROXY → Group → SG01-Mieru",
            "Domain,telegram.org",
            100,
            90,
            Some(10),
            Some(3),
        ),
        arc_flow(
            "c",
            "media.example.net",
            "Player.exe",
            "198.51.100.5",
            "DIRECT",
            "GeoIP,cn",
            200,
            20,
            Some(5),
            Some(2),
        ),
        arc_flow(
            "d",
            "EXAMPLE.org",
            "浏览器.exe",
            "203.0.113.9",
            "PROXY → Group → direct",
            "",
            200,
            20,
            Some(5),
            Some(2),
        ),
    ]
}
#[test]
fn cached_view_matches_baseline_filter_route_and_sort() {
    let snapshot = std::sync::Arc::new(parity_fixture());
    for q in [
        "",
        "example",
        "browser",
        "浏览器",
        "192.0.2",
        "sg01",
        "domainsuffix",
        "missing",
        "telegram",
    ] {
        for route in [0, 1, 2] {
            for (order, desc) in [
                (0, true),
                (1, true),
                (1, false),
                (2, true),
                (2, false),
                (3, true),
                (3, false),
                (4, true),
                (4, false),
            ] {
                let expected = baseline_ids(&snapshot, q, route, order, desc);
                let mobile =
                    clashlite::connections::select_flows(snapshot.clone(), q, route, order, desc);
                assert_eq!(
                    mobile
                        .iter()
                        .map(|flow| flow.id.clone())
                        .collect::<Vec<_>>(),
                    expected,
                    "shared connection order: q={q}, route={route}, order={order}, desc={desc}"
                );
                let mut cache = LinkViewCache::default();
                assert_eq!(
                    cached_ids(&mut cache, &snapshot, q, route, order, desc),
                    expected
                );
                // Warm-cache tick over a fresh snapshot holding the same Arcs.
                let again = std::sync::Arc::new((*snapshot).clone());
                assert_eq!(
                    cached_ids(&mut cache, &again, q, route, order, desc),
                    expected
                );
            }
        }
    }
}
#[test]
fn cached_sort_preserves_tie_breaks_and_reverse_order() {
    let snapshot = std::sync::Arc::new(parity_fixture());
    let mut cache = LinkViewCache::default();
    // Download-rate ties (a=b=10, c=d=5): ascending keeps snapshot order,
    // descending reverses the whole sorted list, ties included.
    assert_eq!(
        cached_ids(&mut cache, &snapshot, "", 0, 3, false),
        ["c", "d", "a", "b"]
    );
    assert_eq!(
        cached_ids(&mut cache, &snapshot, "", 0, 3, true),
        ["b", "a", "d", "c"]
    );
    // Total-download ties (c=d=200) follow the same rule.
    assert_eq!(
        cached_ids(&mut cache, &snapshot, "", 0, 1, false),
        ["b", "c", "d", "a"]
    );
    assert_eq!(
        cached_ids(&mut cache, &snapshot, "", 0, 1, true),
        ["a", "d", "c", "b"]
    );
    // Default order is the snapshot order.
    assert_eq!(
        cached_ids(&mut cache, &snapshot, "", 0, 0, true),
        ["a", "b", "c", "d"]
    );
}
#[test]
fn cached_view_prunes_disappeared_flows() {
    let a = arc_flow(
        "a",
        "alpha.example.org",
        "Alpha.exe",
        "192.0.2.1",
        "DIRECT",
        "",
        1,
        1,
        Some(1),
        Some(1),
    );
    let b = arc_flow(
        "b",
        "beta.example.org",
        "Beta.exe",
        "192.0.2.2",
        "DIRECT",
        "",
        2,
        2,
        Some(2),
        Some(2),
    );
    let mut cache = LinkViewCache::default();
    let snap1 = std::sync::Arc::new(vec![a.clone(), b.clone()]);
    assert_eq!(cached_ids(&mut cache, &snap1, "alpha", 0, 0, true), ["a"]);
    assert_eq!(cache.search_slots.len(), 2);
    // `a` disappears; its slot is replaced by `b` at position 0.
    let snap2 = std::sync::Arc::new(vec![b.clone()]);
    assert_eq!(
        cached_ids(&mut cache, &snap2, "alpha", 0, 0, true),
        Vec::<String>::new()
    );
    assert_eq!(cache.search_slots.len(), 1);
    assert_eq!(cache.search_slots[0].0, flow_ptr(&b));
    // Reordering recomputes mismatched slots but keeps results exact.
    let snap3 = std::sync::Arc::new(vec![b.clone(), a.clone()]);
    assert_eq!(cached_ids(&mut cache, &snap3, "beta", 0, 0, true), ["b"]);
    assert_eq!(cache.search_slots.len(), 2);
}
#[test]
fn cached_view_reuses_unchanged_result_and_resorts_on_rate_change() {
    let x = arc_flow(
        "x",
        "x.example.org",
        "X.exe",
        "192.0.2.1",
        "DIRECT",
        "",
        1,
        1,
        Some(10),
        Some(1),
    );
    let y = arc_flow(
        "y",
        "y.example.org",
        "Y.exe",
        "192.0.2.2",
        "DIRECT",
        "",
        1,
        1,
        Some(20),
        Some(1),
    );
    let mut cache = LinkViewCache::default();
    let snap1 = std::sync::Arc::new(vec![x.clone(), y.clone()]);
    let r1 = cache.filtered_view(&snap1, "example", 0, 3, true);
    assert_eq!(
        r1.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        ["y", "x"]
    );
    // Fresh snapshot Arc, same flow allocations: identical result Arc.
    let snap1b = std::sync::Arc::new(vec![x.clone(), y.clone()]);
    let r1b = cache.filtered_view(&snap1b, "example", 0, 3, true);
    assert!(std::sync::Arc::ptr_eq(&r1, &r1b));
    // New allocations, same ids: rate change re-sorts and shows fresh data.
    let x2 = arc_flow(
        "x",
        "x.example.org",
        "X2.exe",
        "192.0.2.1",
        "DIRECT",
        "",
        1,
        1,
        Some(30),
        Some(1),
    );
    let y2 = arc_flow(
        "y",
        "y.example.org",
        "Y2.exe",
        "192.0.2.2",
        "DIRECT",
        "",
        1,
        1,
        Some(20),
        Some(1),
    );
    let snap2 = std::sync::Arc::new(vec![x2.clone(), y2.clone()]);
    let r2 = cache.filtered_view(&snap2, "example", 0, 3, true);
    assert_eq!(
        r2.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        ["x", "y"]
    );
    assert_eq!(r2[0].process, "X2.exe");
    // Same ids and rates in fresh allocations: permutation is reused, but
    // the rows still carry the new allocations, not stale ones.
    let x3 = arc_flow(
        "x",
        "x.example.org",
        "X3.exe",
        "192.0.2.1",
        "DIRECT",
        "",
        1,
        1,
        Some(30),
        Some(1),
    );
    let y3 = arc_flow(
        "y",
        "y.example.org",
        "Y3.exe",
        "192.0.2.2",
        "DIRECT",
        "",
        1,
        1,
        Some(20),
        Some(1),
    );
    let snap3 = std::sync::Arc::new(vec![x3, y3]);
    let r3 = cache.filtered_view(&snap3, "example", 0, 3, true);
    assert_eq!(
        r3.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        ["x", "y"]
    );
    assert_eq!(r3[0].process, "X3.exe");
    assert!(!std::sync::Arc::ptr_eq(&r2, &r3));
}

#[cfg(test)]
mod pause_tests {
    use super::*;

    #[test]
    fn hidden_modals_add_no_top_gap_above_traffic_chart() {
        #[component]
        fn LinksTopPreview() -> impl IntoElement {
            let i = Inputs::new();
            view()
                .test_id("links-host")
                .size_full()
                .child(links(i, signal(Page::Links)))
        }
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LinksTopPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(1000.), px(700.)))
            .unwrap();
        app.wait_for("id:links-traffic").unwrap();
        let host = app
            .screen()
            .layout("id:links-host")
            .unwrap()
            .unwrap()
            .bounds;
        let traffic = app
            .screen()
            .layout("id:links-traffic")
            .unwrap()
            .unwrap()
            .bounds;
        let top_gap = traffic.origin.y.0 - host.origin.y.0;
        assert!(
            top_gap <= 2.,
            "hidden modals added phantom top gap above traffic chart: {top_gap}px"
        );
    }

    #[component]
    fn TrafficPreview() -> impl IntoElement {
        let i = Inputs::new();
        view()
            .size_full()
            .child(header_controls(i, signal(0)))
            .child(compact("refresh-sample", true, move || {
                i.sync_link_traffic()
            }))
            .child(dynamic(move || {
                let (rate, samples) = i.link_traffic.get();
                text(format!(
                    "sample-{}-{}",
                    rate.unwrap().down,
                    samples.front().unwrap().0
                ))
            }))
    }

    #[test]
    fn connections_freeze_rate_and_history_and_resume_after_cache_release() {
        let _guard = crate::ui::tests::preview_session();
        crate::ui::tests::install_demo_session();
        let prior = session::status();
        let update = |down, first| {
            let mut status = clashlite::service::Status {
                phase: Phase::Running,
                yaml: "fixture.yaml".into(),
                rate: Some(clashlite::core::Rate { down, up: 0 }),
                ..Default::default()
            };
            status.samples = std::sync::Arc::new([(first, 0), (down, 0)].into());
            session::note_status(status);
        };
        update(10, 50);
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<TrafficPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("sample-10-50").unwrap();
        app.press(t().links.pause).unwrap();
        update(25, 60);
        app.press("refresh-sample").unwrap();
        app.wait_for(t().links.resume).unwrap();
        assert!(app.shows("sample-10-50"));
        app.press(t().links.resume).unwrap();
        app.wait_for("sample-25-60").unwrap();
        update(25, 70);
        app.press("refresh-sample").unwrap();
        app.wait_for("sample-25-70").unwrap();
        app.press(t().links.pause).unwrap();
        app.wait_for(t().links.resume).unwrap();
        session::release_ui_caches();
        update(40, 80);
        app.press("refresh-sample").unwrap();
        app.wait_for(t().links.pause).unwrap();
        app.wait_for("sample-40-80").unwrap();
        drop(app);
        session::note_status((*prior).clone());
    }
}

#[cfg(test)]
mod route_touch_tests {
    use super::*;
    use nsh_testing::{TouchAction, TouchPointer};

    #[component]
    fn RulePreview() -> impl IntoElement {
        let i = Inputs::new();
        let page = signal(Page::Links);
        let flow = std::sync::Arc::new(Flow {
            id: "qa".into(),
            host: "one.test:443".into(),
            process: "org.demo.app".into(),
            network: "TCP".into(),
            chain: "DIRECT".into(),
            ..Default::default()
        });
        i.flow_detail.set(Some(flow.clone()));
        view().size_full().child(dynamic(move || {
            if page.get() == Page::Rules && i.route_open.get() && i.flow_detail.get().is_none() {
                let kind = if i.site.get() { "domain" } else { "package" };
                return text(format!("{kind}-{}", i.process.get())).into_element();
            }
            detail::connection_detail_modal(i, page, flow.clone()).into_element()
        }))
    }

    #[test]
    fn connection_rule_menu_accepts_taps_and_ignores_touch_cancel() {
        let _guard = crate::ui::tests::preview_session();
        for (item, expected) in [
            ("flow-rule-by-host", "domain-one.test"),
            ("flow-rule-by-process", "package-org.demo.app"),
        ] {
            let config = nsh_engine::EngineConfig {
                ui_sets: vec![widget_registry()],
                ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<RulePreview>())
            };
            let mut app = nsh_testing::Headless::start(config).unwrap();
            app.set_viewport(nsh_core::Size::new(px(360.), px(800.)))
                .unwrap();
            let trigger = "id:flow-detail-new-rule";
            app.wait_for(trigger).unwrap();
            // Headless touch dispatches raw contacts. A completed platform tap
            // also sends PressUp/Press, which Headless::press supplies.
            app.touch(&[TouchPointer::new(
                1,
                vec![
                    TouchAction::Down {
                        target: trigger.into(),
                        position: None,
                    },
                    TouchAction::Cancel,
                ],
            )])
            .unwrap();
            let item = format!("id:{item}");
            assert!(!app.shows(&item));
            app.press(trigger).unwrap();
            app.wait_for(&item).unwrap();
            app.press(&item).unwrap();
            app.wait_for(expected).unwrap();
        }
    }
}
