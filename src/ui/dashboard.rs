use super::*;
use clashlite::ipinfo::Route;
use clashlite::preferences::{Dashboard, ProxySwitchStyle};
use clashlite::service::Status;

pub(super) fn editor(state: Signal<Option<Dashboard>>, draft: Dashboard) -> impl IntoElement {
    let close = move || state.set(None);
    let save = move |layout| {
        state.set(Some(layout));
        session::send(Message::Set(Change::Dashboard(layout)));
    };
    let d = &t().dashboard;
    let mut options = view()
        .test_id("card-options")
        .child(title(d.customize))
        .child(subtle(d.customize_hint));
    macro_rules! option {
        ($label:expr,$key:ident) => {
            options = options.child(setting_switch($label, draft.$key, true, move || {
                if let Some(mut layout) = state.get_untracked() {
                    layout.$key = !layout.$key;
                    save(layout);
                }
            }));
        };
    }
    option!(d.traffic, traffic);
    option!(d.ip, ip);
    option!(d.subscription, subscription);
    option!(d.groups, groups);
    option!(d.sites, sites);
    option!(d.protection, protection);
    let styles = [
        (ProxySwitchStyle::Standard, d.proxy_switch_standard),
        (ProxySwitchStyle::Compact, d.proxy_switch_compact),
        (ProxySwitchStyle::Detailed, d.proxy_switch_detailed),
    ]
    .into_iter()
    .map(|(style, label)| {
        SegmentSpec::new(label, draft.proxy_switch_style == style, true, move || {
            if let Some(mut layout) = state.get_untracked() {
                layout.proxy_switch_style = style;
                save(layout);
            }
        })
    })
    .collect();
    options = options.child(
        view()
            .gap_2()
            .pt_2()
            .child(
                text(d.proxy_switch_style)
                    .text_size(px(TEXT_SMALL))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(sliding_segmented("dashboard-switch-style", styles)),
    );
    modal_shell(
        420.,
        None,
        true,
        close,
        options.child(divider()).child(
            view()
                .flex_row()
                .gap_2()
                .pt_3()
                .child(action(d.reset, true, move || save(Dashboard::default())))
                .child(view().flex_1())
                .child(primary_action(t().common.close, true, close)),
        ),
    )
}

pub(super) fn rate(value: u64) -> String {
    if value < 1024 {
        format!("{value} B/s")
    } else {
        clashlite::bandwidth::speed(value)
    }
}

/// Splits a formatted rate like `"8.42 MiB/s"` into `("8.42", "MiB/s")` for split-size display.
fn split_metric(formatted: String) -> (String, String) {
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (formatted, String::new()),
    }
}

/// Lightweight borderless accent link used in dashboard card headers.
fn link_action(
    label: impl Into<String>,
    enabled: bool,
    with_chevron: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let label = label.into();
    button()
        .disabled(!enabled)
        .on_press(press)
        .flex_row()
        .items_center()
        .gap(px(2.))
        .px(px(4.))
        .py(px(2.))
        .rounded(px(CHIP_RADIUS))
        .text_size(px(TEXT_SMALL))
        .text_color(if enabled { accent() } else { muted() })
        .when(enabled, |b| pressable(b).hover(|s| s.opacity(0.8)))
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .child(
            text(label)
                .number_of_lines(1)
                .font_weight(FontWeight::MEDIUM),
        )
        .when(with_chevron, |b| {
            b.child(text("›").font_weight(FontWeight::MEDIUM))
        })
}

/// The chart sits beside the stacked live download/upload readouts, with today
/// and month totals aligned on a single footer strip below a hairline divider.
/// Only the live rate text, totals strip, and chart canvas update on 1-second
/// ticks; the header, window selector, labels, and divider stay mounted, and
/// identical idle frames skip canvas repaints completely. Without samples the
/// chart keeps its size and shows only its grid, so arriving data changes no
/// layout.
fn traffic(i: Inputs, toggle_history: AnyElement) -> View {
    let window = i.traffic_window;
    let initial = session::home_traffic();
    let totals = signal(Totals::of(&initial.traffic));
    let chart_drawing = signal_with(
        None::<nsh_core::canvas::Drawing>,
        nsh_core::element::reactive::SignalEquals::Never,
    );
    let last_chart_key = std::rc::Rc::new(std::cell::RefCell::new(
        None::<(bool, u32, usize, usize, bool)>,
    ));
    let last_chart_key_eff = last_chart_key.clone();
    effect(move || {
        let _ = i.home_tick.get();
        let is_dark = dark();
        let secs = window.get();
        let s = session::home_traffic();
        totals.set(Totals::of(&s.traffic));
        let visible = secs.max(1) + 1;
        let visible_len = s.samples.len().min(visible);
        let all_zero = s
            .samples
            .iter()
            .rev()
            .take(visible)
            .all(|&(d, u)| d == 0 && u == 0);
        let accent_rgb = accent_hex();
        let cur_key = (is_dark, accent_rgb, secs, visible_len, all_zero);
        {
            let mut prev = last_chart_key_eff.borrow_mut();
            // Without samples the chart is only its grid and baseline, and once
            // the visible window is full of idle zero samples it is flat. Both
            // stay pixel-identical under the same theme and accent, so later
            // idle ticks skip redrawing to keep idle CPU and GPU churn at 0.
            let idle = visible_len == 0 || (all_zero && visible_len == visible);
            if idle && *prev == Some(cur_key) {
                return;
            }
            *prev = Some(cur_key);
        }
        chart_drawing.set(Some(traffic_drawing(
            &s.samples,
            secs,
            edge_hex(),
            accent_rgb,
            mint_hex(),
        )));
    });
    let chart = view()
        .test_id("home-traffic-chart")
        .w_full()
        .h(px(CHART_HEIGHT))
        .child(dynamic(move || match chart_drawing.get() {
            // Before the first tick the chart already sits in place, grid only.
            None => canvas(traffic_drawing(
                &Default::default(),
                window.get_untracked(),
                edge_hex(),
                accent_hex(),
                mint_hex(),
            ))
            .w_full()
            .h_full()
            .into_element(),
            Some(drawing) => canvas(drawing).w_full().h_full().into_element(),
        }));
    let d = &t().dashboard;
    let axis = |label: String| text(label).text_size(px(TEXT_CAPTION)).text_color(muted());
    let plot = view()
        .flex_1()
        .min_w(px(180.))
        .gap_2()
        .child(chart)
        .child(dynamic(move || {
            let d = &t().dashboard;
            let secs = window.get();
            view()
                .flex_row()
                .justify_between()
                .child(axis(d.ago(secs)))
                .child(axis(d.ago(secs / 2)))
                .child(axis(d.now.into()))
        }));
    let live_metric =
        |arrow: &'static str, label: &'static str, down: bool, color: AdaptiveColor| {
            view()
                .gap(px(2.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .child(symbol(arrow, 12., color))
                        .child(
                            text(label)
                                .number_of_lines(1)
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color),
                        ),
                )
                .child(dynamic(move || {
                    let value = i.live_rate.get().map(|r| if down { r.down } else { r.up });
                    let (num, unit) = value
                        .map(|v| split_metric(rate(v)))
                        .unwrap_or_else(|| ("—".into(), String::new()));
                    view()
                        .flex_row()
                        .items_end()
                        .gap(px(4.))
                        .child(
                            text(num)
                                .number_of_lines(1)
                                .text_size(px(22.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if value.is_some() { ink() } else { muted() }),
                        )
                        .when(!unit.is_empty(), |v| {
                            v.child(
                                text(unit)
                                    .number_of_lines(1)
                                    .pb(px(2.))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted()),
                            )
                        })
                }))
        };
    let rates = view()
        .w(px(138.))
        .flex_shrink(0.)
        .gap_3()
        .child(live_metric(ARROW_DOWN, d.live_down, true, accent()))
        .child(live_metric(ARROW_UP, d.live_up, false, mint()));
    let period_metric = |arrow: &'static str, color: AdaptiveColor, value: Option<u64>| {
        let missing = value.is_none();
        view()
            .flex_row()
            .items_center()
            .gap(px(3.))
            .child(symbol(arrow, 12., color))
            .child(
                text(value.map_or_else(|| "—".into(), bytes))
                    .number_of_lines(1)
                    .text_size(px(TEXT_SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    // A total the service has not computed is unknown, not zero.
                    .when(missing, |t| t.text_color(muted())),
            )
    };
    let period_inline = move |label: &'static str, totals: Option<(u64, u64)>| {
        view()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                text(label)
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(period_metric(ARROW_DOWN, accent(), totals.map(|t| t.0)))
            .child(period_metric(ARROW_UP, mint(), totals.map(|t| t.1)))
    };
    let strip = dynamic(move || {
        let d = &t().dashboard;
        let totals = totals.get();
        // `None` until the service has computed a summary.
        let known = totals.computed.then_some((totals.today, totals.month));
        view()
            .test_id("home-traffic-summary")
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(period_inline(d.today, known.map(|t| t.0)))
            .child(period_inline(d.month, known.map(|t| t.1)))
    });
    let window_tabs = dynamic(move || {
        let d = &t().dashboard;
        let secs = window.get();
        sliding_segmented(
            "home-traffic-window",
            [(60usize, d.window_1m), (300usize, d.window_5m)]
                .into_iter()
                .map(|(w, label)| SegmentSpec::new(label, secs == w, true, move || window.set(w)))
                .collect(),
        )
    });
    view()
        .gap_3()
        .child(section_header(
            d.traffic,
            None,
            Some(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(window_tabs)
                    .child(toggle_history)
                    .into_element(),
            ),
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_4()
                .child(rates)
                .child(plot),
        )
        .child(divider())
        .child(strip)
}

const CHART_HEIGHT: f32 = 112.;

/// Today's and this month's totals, and whether the service has computed them.
#[derive(Clone, Copy, PartialEq)]
struct Totals {
    today: (u64, u64),
    month: (u64, u64),
    computed: bool,
}

impl Totals {
    fn of(summary: &clashlite::traffic::Summary) -> Self {
        Self {
            today: summary.today,
            month: summary.month,
            computed: summary.is_computed(),
        }
    }
}
/// Content width at which the summary grid gets two columns.
// Keep the 2-column switch below the 860px auto-collapse width band
// (~630px expanded <-> ~753px collapsed) so the four bottom cards don't jump
// between 1 column and 2x2 mid-collapse.
pub(super) const TWO_COLUMNS: usize = 520;

pub(super) fn is_two_columns(width: usize) -> bool {
    width >= TWO_COLUMNS
}

/// The last 30 days of traffic recorded on this device.
fn history(s: &session::HomeTraffic, toggle_history: AnyElement) -> impl IntoElement + use<> {
    let d = &t().dashboard;
    let days = &s.traffic.days;
    let total = days
        .iter()
        .fold((0u64, 0u64), |a, (_, down, up)| (a.0 + down, a.1 + up));
    let label = |day: i64| {
        let (_, m, d) = clashlite::logs::civil(day);
        format!("{m}/{d}")
    };
    let plot =
        (total != (0, 0)).then(|| history_drawing(days, edge_hex(), accent_hex(), mint_hex()));
    view()
        .gap_3()
        .child(section_header(
            d.history_title,
            Some(d.history_total(bytes(total.0), bytes(total.1))),
            Some(toggle_history),
        ))
        .child(
            view()
                .h(px(96.))
                .items_center()
                .justify_center()
                .when_some(plot, |v, drawing| {
                    v.child(canvas(drawing).w_full().h(px(96.)))
                })
                .when(total == (0, 0), |v| v.child(subtle(d.history_empty))),
        )
        .child(
            view()
                .flex_row()
                .justify_between()
                .child(subtle(days.first().map_or(String::new(), |d| label(d.0))))
                .child(subtle(d.history_hint))
                .child(subtle(days.last().map_or(String::new(), |d| label(d.0)))),
        )
}

/// 36-segment radial ring drawn directly as canvas ops for subscription quota progress.
pub(in crate::ui) fn usage_ring_drawing(
    percent: u8,
    active_rgb: u32,
    track_rgb: u32,
) -> nsh_core::canvas::Drawing {
    use nsh_core::canvas::{CanvasOp, LineCap, Num, Paint, PathOp};
    use std::sync::Arc;
    let total_ticks = 36usize;
    let lit = ((f32::from(percent) / 100. * total_ticks as f32).round() as usize).min(total_ticks);
    let mut drawing = view_box_drawing(88., 88., false);
    drawing.ops.push(CanvasOp::LineWidth(Num::Const(2.4)));
    drawing.ops.push(CanvasOp::LineCap(LineCap::Round));
    let (cx, cy, r_in, r_out) = (44.0_f32, 44.0_f32, 31.0_f32, 40.0_f32);
    let mut active_ops = Vec::with_capacity(lit * 2);
    let mut track_ops = Vec::with_capacity((total_ticks - lit) * 2);
    for idx in 0..total_ticks {
        let angle =
            (idx as f32 / total_ticks as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let (sin, cos) = angle.sin_cos();
        let x1 = cx + r_in * cos;
        let y1 = cy + r_in * sin;
        let x2 = cx + r_out * cos;
        let y2 = cy + r_out * sin;
        let target = if idx < lit {
            &mut active_ops
        } else {
            &mut track_ops
        };
        target.push(PathOp::MoveTo(Num::Const(x1), Num::Const(y1)));
        target.push(PathOp::LineTo(Num::Const(x2), Num::Const(y2)));
    }
    if !active_ops.is_empty() {
        drawing
            .ops
            .push(CanvasOp::StrokeStyle(Paint::Color(color_rgba(
                active_rgb, 0.92,
            ))));
        drawing
            .ops
            .push(CanvasOp::Stroke(Some(Arc::from(active_ops))));
    }
    if !track_ops.is_empty() {
        drawing
            .ops
            .push(CanvasOp::StrokeStyle(Paint::Color(color_rgba(
                track_rgb, 0.72,
            ))));
        drawing
            .ops
            .push(CanvasOp::Stroke(Some(Arc::from(track_ops))));
    }
    drawing
}

fn subscription(page: Signal<Page>, s: &Status) -> AnyElement {
    let current = s.library.cards.iter().find(|c| c.active);
    let d = &t().dashboard;
    let name = if s.yaml.is_empty() {
        d.not_imported.to_string()
    } else {
        s.yaml.clone()
    };
    let header_action = current.and_then(|c| {
        c.remote.then(|| {
            let id = c.id;
            let ready = !s.library.busy && s.phase != Phase::Starting;
            link_action(t().common.update, ready, false, move || {
                session::send(Message::Subscription(Operation::Update(id)))
            })
            .into_element()
        })
    });
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            button()
                .flex_1()
                .min_w(px(0.))
                .flex_row()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .hover(|v| v.opacity(PRESSED_OPACITY))
                .on_press(move || navigate(page, Page::Files))
                .child(view().text_color(accent()).child(glyph(Page::Files)))
                .child(
                    text(name)
                        .flex_1()
                        .number_of_lines(1)
                        .text_size(px(TEXT_TITLE))
                        .font_weight(FontWeight::BOLD),
                ),
        )
        .when_some(header_action, |v, a| v.child(a));
    let mut body = view().gap_2().child(header);
    if let Some(c) = current {
        let source = if c.remote { d.remote } else { d.local };
        let nodes = c.nodes.map_or(String::new(), |n| d.nodes(n));
        body = body.child(subtle(format!("{source}{nodes}  ·  {}", age(c.updated))));
        if let Some(u) = c.usage.filter(|u| u.total > 0) {
            let used = u.upload.saturating_add(u.download);
            let remaining = u.total.saturating_sub(used);
            let pct = ((used as f64 / u.total as f64) * 100.)
                .round()
                .clamp(0., 100.) as u8;
            let (rem_num, rem_unit) = split_metric(bytes(remaining));
            let ring_drawing = usage_ring_drawing(pct, accent_hex(), edge_hex());
            let ring = view()
                .w(px(88.))
                .h(px(88.))
                .flex_shrink(0.)
                .items_center()
                .justify_center()
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .child(canvas(ring_drawing).w(px(88.)).h(px(88.))),
                )
                .child(
                    view()
                        .items_center()
                        .child(
                            text(format!("{pct}%"))
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(
                            text(t().files.used_short)
                                .text_size(px(10.5))
                                .text_color(muted()),
                        ),
                );
            let expire_note = u.expire.filter(|&e| e > 0).map(|exp| {
                let now = clashlite::subscriptions::now();
                if exp <= now {
                    d.expired_short.into()
                } else {
                    let days = (exp - now).div_ceil(86_400);
                    d.expires_in_days(days)
                }
            });
            let stats = view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(3.))
                .child(
                    text(t().files.remaining_traffic)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_end()
                        .gap(px(4.))
                        .child(
                            text(rem_num)
                                .number_of_lines(1)
                                .text_size(px(20.))
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(
                            text(format!("{rem_unit} / {}", bytes(u.total)))
                                .number_of_lines(1)
                                .pb(px(2.))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        ),
                )
                .when_some(expire_note, |v, note| {
                    v.child(text(note).text_size(px(TEXT_CAPTION)).text_color(muted()))
                });
            body = body.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    .pt_2()
                    .child(ring)
                    .child(stats),
            );
        } else if let Some(line) = c
            .usage
            .map(|u| usage_line(&u, clashlite::subscriptions::now()))
            .filter(|line| !line.is_empty())
        {
            body = body.child(subtle(line));
        }
    } else {
        body = body.child(subtle(d.manage_hint));
    }
    card(body).test_id("home-subscription").into_element()
}

/// Follows the selection from the first visible group down to the server that carries traffic.
pub(super) fn exit_node(
    snapshot: &clashlite::proxy::Snapshot,
    mode: clashlite::proxy::ProxyMode,
) -> Option<(Vec<String>, String)> {
    let first = snapshot.groups.iter().find(|g| g.shown(mode))?;
    let mut path = vec![first.name.clone()];
    let mut now = first.now.clone();
    while let Some(next) = snapshot.groups.iter().find(|g| g.name == now) {
        if path.len() > 8 || path.contains(&next.name) {
            break;
        }
        path.push(next.name.clone());
        now = next.now.clone();
    }
    (!now.is_empty()).then_some((path, now))
}

fn exit(running: bool, mode: clashlite::proxy::ProxyMode) -> Option<AnyElement> {
    let snapshot = session::groups().filter(|_| running)?;
    let (path, name) = exit_node(&snapshot, mode)?;
    let node = snapshot.nodes.get(&name);
    let flag = regions::node_flag(&name, node.map(|n| n.kind.as_str()));
    let delay = node.and_then(|n| n.delay).filter(|&ms| ms > 0);
    Some(
        view()
            .gap(px(2.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        view().w(px(12.)).items_center().justify_center().child(
                            view()
                                .w(px(7.))
                                .h(px(7.))
                                .rounded(px(PILL_RADIUS))
                                .border_1()
                                .border_color(muted()),
                        ),
                    )
                    .child(
                        text(path.join(" → "))
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            )
            .child(
                view()
                    .w(px(12.))
                    .h(px(12.))
                    .items_center()
                    .child(view().w(px(1.)).h_full().bg(edge())),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        view()
                            .w(px(12.))
                            .h(px(12.))
                            .rounded(px(PILL_RADIUS))
                            .bg(with_alpha(accent(), 42))
                            .items_center()
                            .justify_center()
                            .child(status_dot(accent(), 6.)),
                    )
                    .when_some(flag, |v, f| v.child(emoji(f, TEXT_TITLE)))
                    .child(
                        text(regions::without_flag(&name).to_owned())
                            .flex_1()
                            .number_of_lines(1)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(TEXT_TITLE)),
                    )
                    .when_some(delay, |v, ms| {
                        v.child(
                            text(format!("{ms} ms"))
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(TEXT_SMALL))
                                .text_color(pages::latency(ms)),
                        )
                    }),
            )
            .into_element(),
    )
}

fn groups(page: Signal<Page>, running: bool, mode: clashlite::proxy::ProxyMode) -> AnyElement {
    let d = &t().dashboard;
    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(title(d.groups))
        .child(link_action(d.view_all, true, true, move || {
            navigate(page, Page::Proxy)
        }));
    let exit_view = exit(running, mode);
    let snapshot = running.then(session::groups).flatten();
    let mut body = view().gap_3().child(header);
    if let Some(e) = exit_view {
        body = body.child(e);
    }
    let groups = if running {
        session::group_preview()
    } else {
        vec![]
    };
    if groups.is_empty() {
        body = body.child(subtle(if running { d.no_groups } else { d.groups_idle }));
    } else {
        for (name, node) in groups {
            let flag = snapshot.as_ref().and_then(|snap| {
                let kind = snap.nodes.get(&node).map(|n| n.kind.as_str());
                regions::node_flag(&node, kind)
            });
            let display = if node.is_empty() {
                d.auto.to_owned()
            } else {
                regions::without_flag(&node).to_owned()
            };
            body = body.child(divider()).child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        text(name)
                            .flex_1()
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .when_some(flag, |v, f| v.child(emoji(f, TEXT_SMALL)))
                            .child(
                                text(display)
                                    .number_of_lines(1)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink())
                                    .text_size(px(TEXT_SMALL)),
                            ),
                    ),
            );
        }
    }
    card(body).test_id("home-groups").into_element()
}

#[derive(Clone, Copy)]
pub(super) struct IpLookup {
    result: Signal<Option<Result<clashlite::ipinfo::IpInfo, String>>>,
    busy: Signal<bool>,
    masked: Signal<bool>,
    key: Signal<Option<String>>,
    generation: Signal<u64>,
    pub(super) fetch: fn(Route) -> Result<clashlite::ipinfo::IpInfo, String>,
}
impl IpLookup {
    pub(super) fn new() -> Self {
        Self {
            result: signal(None),
            busy: signal(false),
            masked: signal(false),
            key: signal(None),
            generation: signal(0),
            fetch: clashlite::ipinfo::lookup,
        }
    }

    fn refresh(self, owner: Owner, route: Route) {
        self.refresh_inner(owner, route, true);
    }

    fn refresh_inner(self, owner: Owner, route: Route, allow_retry: bool) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let generation = self.generation.get_untracked();
        let fetch = self.fetch;
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(fetch(route));
        });
        run_task(owner, async move {
            let result = rx
                .recv()
                .await
                .unwrap_or_else(|_| Err(t().probes.test_interrupted.into()));
            if generation != self.generation.get_untracked() {
                return;
            }
            let failed = result.is_err();
            self.result.set(Some(result));
            self.busy.set(false);
            // Retry once after a short settle delay if the first probe fails
            // right after toggling TUN / system proxy or switching nodes.
            if failed && allow_retry {
                let (dtx, drx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    let _ = dtx.send_blocking(());
                });
                if drx.recv().await.is_ok() && generation == self.generation.get_untracked() {
                    self.refresh_inner(owner, route, false);
                }
            }
        });
    }
}

fn mask_ip(ip: std::net::IpAddr) -> String {
    match ip.to_canonical() {
        std::net::IpAddr::V4(addr) => {
            let [a, b, ..] = addr.octets();
            format!("{a}.{b}.•••.•••")
        }
        std::net::IpAddr::V6(addr) => {
            let [a, b, c, d, e, f, ..] = addr.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}:{e:x}:{f:x}:••••:••••")
        }
    }
}

fn sync_ip(i: Inputs, s: &Status) -> Option<Route> {
    let lookup = i.ip;
    let route = Route::current(s);
    let key = route.map(|route| match route {
        Route::Local => format!("local|{:?}|{:?}", s.phase, s.network),
        Route::Proxy(port) => format!(
            "{port}|{:?}|{}|{}|{:?}|{:?}",
            s.network,
            s.started_at,
            s.yaml,
            s.mode,
            session::groups()
                .and_then(|g| exit_node(&g, s.mode))
                .map(|(_, node)| node)
        ),
    });
    if key != lookup.key.get_untracked() {
        // A direct → proxy → direct switch can leave two requests for the same route.
        lookup
            .generation
            .set(lookup.generation.get_untracked().wrapping_add(1));
        lookup.key.set(key);
        lookup.result.set(None);
        lookup.busy.set(false);
        if let Some(route) = route {
            lookup.refresh(i.owner, route);
        }
    }
    route
}

/// Share the IP card's request and generation guard. A local lookup must
/// never label a proxy endpoint, including while a new route is pending.
pub(super) fn exit_map(i: Inputs, s: &Status) -> AnyElement {
    if matches!(sync_ip(i, s), Some(Route::Proxy(_)))
        && s.mode != clashlite::proxy::ProxyMode::Direct
        && let Some(Ok(info)) = i.ip.result.get()
        && let Some(map) = region_map::region_map_view(&info.country)
    {
        return map;
    }
    region_map::world_view()
}

fn ip(i: Inputs, s: &Status) -> AnyElement {
    let it = &t().exit_ip;
    let lookup = i.ip;
    let route = sync_ip(i, s);
    let result = lookup.result.get();
    let busy = lookup.busy.get();
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(title(t().dashboard.ip))
        .when(route == Some(Route::Local), |v| v.child(subtle(it.local)))
        .child(view().flex_1())
        .when_some(route, |v, route| {
            v.child(link_action(
                if busy {
                    t().common.busy(it.refresh)
                } else if result.is_some() {
                    it.refresh.to_owned()
                } else {
                    it.query.to_owned()
                },
                !busy,
                false,
                move || lookup.refresh(i.owner, route),
            ))
        });
    let map_backdrop = match &result {
        Some(Ok(info)) => region_map::region_map_backdrop(&info.country, 152., 84.),
        _ => None,
    };
    let mut body = view().gap_2().child(header);
    body = match (route, result) {
        (None, _) => body.child(subtle(it.unavailable)),
        (Some(Route::Local), None) => body.child(subtle(it.local_hint)),
        (Some(_), None) => body.child(subtle(it.hint)),
        (_, Some(Err(e))) => body.child(text(e).text_color(danger_color())),
        (_, Some(Ok(info))) => {
            let kind = if info.hosting == Some(true) {
                Some(it.hosting)
            } else if info.mobile {
                Some(it.mobile)
            } else {
                None
            };
            let location = info.location(clashlite::i18n::current_tag() == "zh-CN");
            let meta = match kind {
                Some(k) if !location.is_empty() => format!("{location} · {k}"),
                Some(k) => k.to_owned(),
                None => location,
            };
            let masked = lookup.masked.get();
            let ip_text = if masked {
                mask_ip(info.ip)
            } else {
                info.ip.to_string()
            };
            body.child(
                view()
                    .gap(px(6.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                text(ip_text)
                                    .number_of_lines(1)
                                    .text_size(px(17.))
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(
                                button()
                                    .w(px(22.))
                                    .h(px(22.))
                                    .rounded(px(CHIP_RADIUS))
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover_fill()))
                                    .on_press(move || lookup.masked.set(!masked))
                                    .child(symbol(
                                        if masked { EYE_OFF } else { EYE },
                                        14.,
                                        muted(),
                                    )),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .when_some(regions::country_flag(&info.country), |v, flag| {
                                v.child(emoji(flag, TEXT_BODY))
                            })
                            .child(
                                text(meta)
                                    .number_of_lines(1)
                                    .text_size(px(TEXT_SMALL))
                                    .text_color(muted()),
                            ),
                    )
                    .child(ip_risk(info.risk)),
            )
        }
    };
    card(
        view()
            .overflow_hidden()
            .when_some(map_backdrop, |v, map| {
                v.child(
                    view()
                        .absolute()
                        .right(px(-16.))
                        .bottom(px(-16.))
                        .child(map),
                )
            })
            .child(body),
    )
    .test_id("home-ip")
    .into_element()
}

fn ip_risk(score: Option<u8>) -> impl IntoElement {
    let it = &t().exit_ip;
    let (val, color) = match score {
        Some(n) => {
            let color = match n {
                0..=24 => mint(),
                25..=49 => warn_color(),
                50..=74 => tone(0xffa16e, 0xb85012),
                _ => danger_color(),
            };
            (format!("{n} / 100"), color)
        }
        None => (it.unknown.to_owned(), muted()),
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .child(
            text(it.risk)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .child(
            text(val)
                .text_size(px(TEXT_CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color),
        )
}

fn sites(page: Signal<Page>, i: Inputs, ready: bool) -> AnyElement {
    let mut row = view().flex_row().gap_2();
    for index in [3, 2, 0] {
        let (name, host) = pages::SITES[index];
        let (label, color) = i.checks.summary(index);
        row = row.child(
            button()
                .flex_1()
                .min_w(px(0.))
                .py_3()
                .px_2()
                .gap(px(6.))
                .items_center()
                .justify_center()
                .rounded(px(SUBCARD_RADIUS))
                .disabled(!ready)
                .when(ready, interactive)
                .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                .on_press(move || i.checks.run(index))
                .child(icons::mark(i, "", "", host, 26.))
                .child(
                    text(name)
                        .number_of_lines(1)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text(if ready && label == t().probes.untested {
                        t().dashboard.tap_test.into()
                    } else {
                        label
                    })
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(color),
                ),
        );
    }
    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            button()
                .cursor_pointer()
                .hover(|v| v.opacity(PRESSED_OPACITY))
                .on_press(move || {
                    i.test_view.set(0);
                    navigate(page, Page::Test);
                })
                .child(title(t().dashboard.sites)),
        )
        .child(link_action(
            t().dashboard.test_all,
            ready,
            false,
            move || {
                for index in [3, 2, 0] {
                    i.checks.run(index);
                }
            },
        ));
    let body = view().gap_2().child(header).child(row);
    card(body).test_id("home-sites").into_element()
}

/// Approximate card heights used to balance the two home columns. Like the
/// Settings grid they stay fixed so resizing or live updates never remount cards.
const SERVICE_WEIGHT: f32 = 195.;
const TRAFFIC_WEIGHT: f32 = 270.;
const IP_WEIGHT: f32 = 110.;
const GROUPS_WEIGHT: f32 = 110.;
const SUBSCRIPTION_WEIGHT: f32 = 120.;
const SITES_WEIGHT: f32 = 125.;
const PROTECTION_WEIGHT: f32 = 140.;

/// Stacks cards into balanced columns by content weight, each column flowing
/// independently so no row-height blank appears under shorter cards.
fn card_columns(cards: Vec<(f32, AnyElement)>) -> View {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let (mut lh, mut rh) = (0f32, 0f32);
    for (weight, card) in cards {
        if lh <= rh {
            left.push(card);
            lh += weight;
        } else {
            right.push(card);
            rh += weight;
        }
    }
    let mut lcol = view().flex_1().min_w(px(0.)).gap_4();
    for card in left {
        lcol = lcol.child(card);
    }
    let mut rcol = view().flex_1().min_w(px(0.)).gap_4();
    for card in right {
        rcol = rcol.child(card);
    }
    view()
        .w_full()
        .flex_row()
        .gap_4()
        .items_start()
        .child(lcol)
        .child(rcol)
}

pub(super) fn layout(
    page: Signal<Page>,
    i: Inputs,
    s: &Status,
    prefs: Dashboard,
    status: AnyElement,
) -> AnyElement {
    let running = s.phase == Phase::Running;
    let empty_jump = s.yaml.is_empty() && s.phase == Phase::Idle && !s.library.busy;
    let (banner_top, mut top): (Option<AnyElement>, Vec<(f32, AnyElement)>) = if empty_jump {
        (Some(status), Vec::new())
    } else {
        (
            None,
            vec![(
                SERVICE_WEIGHT,
                card(status).test_id("home-service").into_element(),
            )],
        )
    };
    if prefs.traffic {
        let chart = card(dynamic(move || {
            let expanded = i.traffic_history.get();
            let label = if expanded {
                t().studio.back
            } else {
                t().probes.tab_traffic
            };
            let toggle = link_action(label, true, !expanded, move || {
                i.traffic_history.set(!expanded)
            })
            .into_element();
            if expanded {
                let days_sig = signal(session::home_traffic().traffic);
                effect(move || {
                    let _ = i.home_tick.get();
                    let next = session::home_traffic().traffic;
                    if next.days != days_sig.get_untracked().days {
                        days_sig.set(next);
                    }
                });
                dynamic(move || {
                    let _ = dark();
                    let traffic = days_sig.get();
                    let s = session::HomeTraffic {
                        rate: None,
                        samples: Default::default(),
                        traffic,
                    };
                    let back_toggle = link_action(t().studio.back, true, false, move || {
                        i.traffic_history.set(false)
                    })
                    .into_element();
                    history(&s, back_toggle)
                })
                .into_element()
            } else {
                traffic(i, toggle).into_element()
            }
        }))
        .test_id("home-traffic");
        top.push((TRAFFIC_WEIGHT, chart.into_element()));
    }
    let mut items: Vec<(f32, AnyElement)> = Vec::new();
    if prefs.ip {
        items.push((IP_WEIGHT, ip(i, s)));
    }
    if prefs.groups {
        items.push((GROUPS_WEIGHT, groups(page, running, s.mode)));
    }
    if prefs.subscription {
        items.push((SUBSCRIPTION_WEIGHT, subscription(page, s)));
    }
    if prefs.sites {
        items.push((SITES_WEIGHT, sites(page, i, i.checks.can_run())));
    }
    if prefs.protection {
        let on = |v| if v { t().common.on } else { t().common.off };
        let d = &t().dashboard;
        let sys = &t().settings.system;
        let kv = |k: &'static str, v: String| {
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(text(k).text_size(px(TEXT_SMALL)).text_color(muted()))
                .child(
                    text(v)
                        .number_of_lines(1)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::SEMIBOLD),
                )
        };
        let header = view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(view().text_color(muted()).child(glyph(Page::Settings)))
                    .child(title(d.protection)),
            )
            .child(link_action(t().pages.settings, true, true, move || {
                navigate(page, Page::Settings)
            }));
        let card_el = card(
            view()
                .gap_3()
                .child(header)
                .child(kv(sys.secure_dns, on(s.prefs.secure_dns).to_owned()))
                .child(divider())
                .child(kv(
                    d.port,
                    s.http_port.map_or("—".into(), |n| n.to_string()),
                )),
        )
        .test_id("home-protection")
        .into_element();
        items.push((PROTECTION_WEIGHT, card_el));
    }
    if i.home_top_split.get() && (top.len() + items.len()) > 1 {
        top.extend(items);
        let cols = card_columns(top);
        return if let Some(banner) = banner_top {
            view().gap_4().child(banner).child(cols).into_element()
        } else {
            cols.into_element()
        };
    }
    let mut grid = view().gap_4();
    if let Some(banner) = banner_top {
        grid = grid.child(banner);
    }
    for (_, card) in top {
        grid = grid.child(card);
    }
    if i.home_two_col.get() && items.len() > 1 {
        grid = grid.child(card_columns(items));
    } else {
        for (_, item) in items {
            grid = grid.child(item);
        }
    }
    grid.into_element()
}

#[cfg(test)]
mod tests {
    use super::exit_node;

    #[test]
    fn mask_ip_hides_last_two_segments() {
        for ip in ["192.0.2.1", "192.0.123.255", "::ffff:192.0.2.1"] {
            assert_eq!(super::mask_ip(ip.parse().unwrap()), "192.0.•••.•••");
        }
        assert_eq!(
            super::mask_ip("2001:db8::abcd:ef01".parse().unwrap()),
            "2001:db8:0:0:0:0:••••:••••"
        );
    }
    use clashlite::proxy::{Group, ProxyMode, Snapshot};

    fn group(name: &str, now: &str) -> Group {
        Group {
            name: name.into(),
            kind: "Selector".into(),
            now: now.into(),
            ..Group::default()
        }
    }

    #[test]
    fn exit_node_follows_nested_groups_and_stops_on_loops() {
        let mut s = Snapshot {
            groups: vec![group("Proxy", "Auto"), group("Auto", "HK 01")],
            ..Snapshot::default()
        };
        let (path, node) = exit_node(&s, ProxyMode::Rule).unwrap();
        assert_eq!(path, ["Proxy", "Auto"]);
        assert_eq!(node, "HK 01");

        s.groups = vec![group("A", "B"), group("B", "A")];
        let (path, _) = exit_node(&s, ProxyMode::Rule).unwrap();
        assert_eq!(path, ["A", "B"]);

        s.groups = vec![group("Empty", "")];
        assert!(exit_node(&s, ProxyMode::Rule).is_none());
    }
}
