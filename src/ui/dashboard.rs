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
        .child(crate::ui::pages::dialog_title(d.customize, close))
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
                    .font_weight(crate::ui::components::weight_semibold()),
            )
            .child(home_segmented(
                "dashboard-switch-style",
                SegmentSize::Default,
                styles,
            )),
    );
    modal_shell(
        420.,
        None,
        true,
        close,
        options.child(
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
pub(super) fn split_metric(formatted: String) -> (String, String) {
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
fn traffic(i: Inputs) -> View {
    let window = i.traffic_window;
    let initial = session::home_traffic();
    let totals = signal(Totals::of(&initial.traffic));
    effect(move || {
        let _ = i.home_tick.get();
        totals.set(Totals::of(&session::home_traffic().traffic));
    });
    // Fixed canvas updated in place: the memo repaints only when the drawing
    // actually changes, and idle frames return the cached drawing so later
    // idle ticks skip recomputation and repainting completely.
    let last_chart = std::rc::Rc::new(std::cell::RefCell::new(
        None::<(
            (bool, u32, u32, u32, usize, usize, bool),
            nsh_core::canvas::Drawing,
        )>,
    ));
    let chart_drawing = nsh_core::element::computed(move || {
        let _ = i.home_tick.get();
        let is_dark = dark();
        let secs = window.get();
        let s = session::home_traffic();
        let visible = secs.max(1) + 1;
        let visible_len = s.samples.len().min(visible);
        let all_zero = s
            .samples
            .iter()
            .rev()
            .take(visible)
            .all(|&(d, u)| d == 0 && u == 0);
        let accent_rgb = accent_hex();
        let edge_rgb = edge_hex();
        let mint_rgb = mint_hex();
        let key = (
            is_dark,
            accent_rgb,
            edge_rgb,
            mint_rgb,
            secs,
            visible_len,
            all_zero,
        );
        // Without samples the chart is only its grid and baseline, and once
        // the visible window is full of idle zero samples it is flat. Both
        // stay pixel-identical under the same theme and colors, so later idle
        // ticks skip redrawing to keep idle CPU and GPU churn at 0.
        let idle = visible_len == 0 || (all_zero && visible_len == visible);
        if idle
            && let Some((prev_key, drawing)) = &*last_chart.borrow()
            && *prev_key == key
        {
            return drawing.clone();
        }
        let drawing = traffic_drawing(&s.samples, secs, edge_rgb, accent_rgb, mint_rgb);
        *last_chart.borrow_mut() = Some((key, drawing.clone()));
        drawing
    });
    let chart = view()
        .test_id("home-traffic-chart")
        .w_full()
        .h(px(CHART_HEIGHT))
        .child(
            canvas(move || chart_drawing.with(|drawing| drawing.clone()))
                .w_full()
                .h_full(),
        );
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
                                .text_size(px(TEXT_PAGE))
                                .font_weight(crate::ui::components::weight_bold())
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
            .gap(px(4.))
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
            .gap(px(12.))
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
        home_segmented(
            "home-traffic-window",
            SegmentSize::Default,
            [(60usize, d.window_1m), (300usize, d.window_5m)]
                .into_iter()
                .map(|(w, label)| SegmentSpec::new(label, secs == w, true, move || window.set(w)))
                .collect(),
        )
    });
    let header = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(
            title_link(d.traffic, move || i.traffic_history.set(true))
                .test_id("home-traffic-title"),
        )
        .child(view().flex_1())
        .child(window_tabs);
    view()
        .gap_3()
        .child(header)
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
    let header = view().flex_row().items_center().gap_2().child(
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
                    .min_w(px(0.))
                    .number_of_lines(1)
                    .text_size(px(TEXT_TITLE))
                    .font_weight(crate::ui::components::weight_bold()),
            ),
    );
    let mut body = view().gap_2().child(header);
    if let Some(c) = current {
        let source = if c.remote { d.remote } else { d.local };
        let nodes = c.nodes.map_or(String::new(), |n| d.nodes(n));
        let refresh_btn = c.remote.then(|| {
            let id = c.id;
            let refreshing = s.library.refreshing == Some(id);
            let ready = !s.library.busy && s.phase != Phase::Starting;
            let tip = t().home.refresh_profile;
            icon_button(
                REFRESH,
                28.,
                14.,
                ready,
                false,
                refreshing,
                tip,
                move || session::send(Message::Subscription(Operation::Update(id))),
            )
            .test_id("home-subscription-refresh")
            .tooltip(icon_tooltip(tip))
        });
        body = body.child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(subtle(format!("{source}{nodes}  ·  {}", age(c.updated))))
                .when_some(refresh_btn, |v, btn| v.child(btn)),
        );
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
                                .text_size(px(TEXT_TITLE))
                                .font_weight(crate::ui::components::weight_bold()),
                        )
                        .child(
                            text(t().files.used_short)
                                .text_size(px(TEXT_CAPTION))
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
                .gap(px(4.))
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
                                .text_size(px(TEXT_PAGE))
                                .font_weight(crate::ui::components::weight_bold()),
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

pub(super) use clashlite::proxy::exit_node;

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
                            .font_weight(crate::ui::components::weight_bold())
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
    let header = view().flex_row().items_center().gap_2().child(
        title_link(d.groups, move || navigate(page, Page::Proxy)).test_id("home-groups-title"),
    );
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
                                    .font_weight(crate::ui::components::weight_semibold())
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
            masked: signal(true),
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
        // A manual refresh supersedes a pending retry even on the same route.
        let generation = self.generation.get_untracked().wrapping_add(1);
        self.generation.set(generation);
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
    mask_address(ip, cfg!(target_os = "android"))
}

use clashlite::ipinfo::mask_address;

pub(super) fn lookup_key(s: &Status) -> Option<String> {
    clashlite::ipinfo::lookup_key(s, session::groups().as_deref())
}

fn sync_ip(i: Inputs, s: &Status) -> Option<Route> {
    let lookup = i.ip;
    let route = Route::current(s);
    let key = lookup_key(s);
    if key != lookup.key.get_untracked() {
        lookup.key.set(key);
        lookup.result.set(None);
        lookup.busy.set(false);
        if let Some(route) = route {
            lookup.refresh(i.owner, route);
        } else {
            // No replacement request will invalidate the previous route.
            lookup
                .generation
                .set(lookup.generation.get_untracked().wrapping_add(1));
        }
    }
    route
}

/// Share the IP card's request and generation guard for live proxy exit lookups,
/// then fall back to the selected node's region code so the map stays lit even
/// when takeover is off or IP lookup has not succeeded yet. Direct mode always
/// shows the plain world map.
pub(super) fn exit_map(i: Inputs, s: &Status) -> AnyElement {
    if s.mode == clashlite::proxy::ProxyMode::Direct {
        return region_map::world_view();
    }
    if matches!(sync_ip(i, s), Some(Route::Proxy(_)))
        && let Some(Ok(info)) = i.ip.result.get()
        && let Some(map) = region_map::region_map_view(&info.country)
    {
        return map;
    }
    if let Some(snap) = session::groups()
        && let Some((_, name)) = exit_node(&snap, s.mode)
        && let Some(code) =
            regions::node_region(&name, snap.nodes.get(&name).map(|n| n.kind.as_str()))
        && let Some(map) = region_map::region_map_view(&code)
    {
        return map;
    }
    region_map::world_view()
}

#[cfg(any(target_os = "android", test))]
pub(super) fn minimal_region(i: Inputs, s: &Status) -> AnyElement {
    let it = &t().exit_ip;
    let route = sync_ip(i, s);
    let lookup = i.ip;
    let busy = lookup.busy.get();
    let result = lookup.result.get();
    let info = result.as_ref().and_then(|r| r.as_ref().ok());
    let map = info
        .and_then(|v| region_map::region_map_view(&v.country))
        .unwrap_or_else(|| exit_map(i, s));
    let refresh = |r| {
        icon_button(
            REFRESH,
            40.,
            17.,
            !busy,
            false,
            busy,
            it.refresh_tooltip,
            move || lookup.refresh(i.owner, r),
        )
        .test_id("mobile-ip-refresh")
    };
    let mut body = view().w_full().items_center().gap_1().child(map);
    if let Some(info) = info {
        let masked = lookup.masked.get();
        let addr = if masked {
            mask_ip(info.ip)
        } else {
            info.ip.to_string()
        };
        let location = info.location(clashlite::i18n::current_tag() == "zh-CN");
        let source = if route == Some(Route::Local) {
            it.local
        } else {
            t().dashboard.ip
        };
        let meta = if location.is_empty() {
            source.to_owned()
        } else {
            format!("{source} · {location}")
        };
        body = body
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .max_w_full()
                    .child(
                        text(addr)
                            .min_w(px(0.))
                            .text_size(px(if info.ip.is_ipv6() { 15. } else { 22. }))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .when_some(route, |v, r| v.child(refresh(r)))
                    .child(
                        icon_button(
                            if masked { EYE_OFF } else { EYE },
                            40.,
                            17.,
                            true,
                            false,
                            false,
                            String::new(),
                            move || lookup.masked.set(!masked),
                        )
                        .test_id("mobile-ip-mask"),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(subtle(meta))
                    .child(ip_risk(info.risk)),
            );
    } else {
        body = body.child(
            view()
                .flex_row()
                .items_center()
                .child(subtle(match result.as_ref() {
                    Some(Err(reason)) if !busy => reason.as_str(),
                    _ if route.is_none() => it.unavailable,
                    _ => t().dashboard.ip,
                }))
                .when_some(route, |v, r| v.child(refresh(r))),
        );
    }
    body.into_element()
}

pub(super) fn ip(i: Inputs, s: &Status) -> AnyElement {
    let it = &t().exit_ip;
    let lookup = i.ip;
    let route = sync_ip(i, s);
    let result = lookup.result.get();
    let busy = lookup.busy.get();
    let refresh_btn = |route: Route| {
        let tip = it.refresh_tooltip;
        icon_button(REFRESH, 28., 14., !busy, false, busy, tip, move || {
            lookup.refresh(i.owner, route)
        })
        .test_id("home-ip-refresh")
        .tooltip(icon_tooltip(tip))
    };
    let has_ip = matches!(result, Some(Ok(_)));
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(title(t().dashboard.ip))
        .when(route == Some(Route::Local), |v| v.child(subtle(it.local)))
        .child(view().flex_1())
        .when(!has_ip, |v| {
            v.when_some(route, |v, r| v.child(refresh_btn(r)))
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
            let ip_row = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(
                    text(ip_text)
                        .min_w(px(0.))
                        .number_of_lines(1)
                        .text_size(px(TEXT_TITLE))
                        .font_weight(crate::ui::components::weight_bold()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            icon_button(
                                if masked { EYE_OFF } else { EYE },
                                28.,
                                14.,
                                true,
                                false,
                                false,
                                String::new(),
                                move || lookup.masked.set(!masked),
                            )
                            .test_id("home-ip-mask-toggle"),
                        )
                        .when_some(route, |v, r| v.child(refresh_btn(r))),
                );
            body.child(
                view()
                    .gap(px(6.))
                    .child(ip_row)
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
                .font_weight(crate::ui::components::weight_semibold())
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
                        .font_weight(crate::ui::components::weight_semibold()),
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
    let hover = hover_fill();
    let test_all_btn = button()
        .test_id("home-sites-test-all")
        .accessibility_label(t().dashboard.test_all)
        .disabled(!ready)
        .h(px(28.))
        .px(px(8.))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .gap(px(6.))
        .text_color(muted())
        .text_size(px(TEXT_SMALL))
        .when(ready, move |b| {
            b.cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(hover).text_color(ink()))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!ready, |b| b.opacity(DISABLED_OPACITY))
        .on_press(move || {
            for index in [3, 2, 0] {
                i.checks.run(index);
            }
        })
        .child(symbol(MEDIA_PLAY, 14., muted()))
        .child(text(t().dashboard.test_all).font_weight(FontWeight::MEDIUM));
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
        .child(test_all_btn);
    let body = view().gap_2().child(header).child(row);
    card(body).test_id("home-sites").into_element()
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
    let mut grid = view().gap_4();
    if empty_jump {
        grid = grid.child(status);
    } else {
        grid = grid.child(card(status).test_id("home-service"));
    }
    if prefs.traffic {
        let chart = card(dynamic(move || {
            let expanded = i.traffic_history.get();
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
                traffic(i).into_element()
            }
        }))
        .test_id("home-traffic");
        grid = grid.child(chart);
    }
    let mut left: Vec<AnyElement> = Vec::new();
    let mut right: Vec<AnyElement> = Vec::new();
    if prefs.ip {
        left.push(ip(i, s));
    }
    if prefs.subscription {
        left.push(subscription(page, s));
    }
    if prefs.groups {
        right.push(groups(page, running, s.mode));
    }
    if prefs.sites {
        right.push(sites(page, i, i.checks.can_run()));
    }
    let has_left = !left.is_empty();
    let has_right = !right.is_empty();
    if i.home_two_col.get() && has_left && has_right {
        let mut lcol = view().flex_1().min_w(px(0.)).gap_4();
        for card in left {
            lcol = lcol.child(card);
        }
        let mut rcol = view().flex_1().min_w(px(0.)).gap_4();
        for card in right {
            rcol = rcol.child(card);
        }
        grid = grid.child(
            view()
                .w_full()
                .flex_row()
                .gap_4()
                .items_start()
                .child(lcol)
                .child(rcol),
        );
    } else {
        for card in left.into_iter().chain(right) {
            grid = grid.child(card);
        }
    }
    grid.into_element()
}

#[cfg(test)]
mod tests {
    use super::exit_node;
    use super::*;

    // Counts canvas Creates/Removes and per-id draws for the traffic chart.
    fn chart_canvas_counts(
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

    #[test]
    fn traffic_canvas_updates_in_place_and_skips_idle_redraws() {
        #[component]
        fn ChartPreview() -> impl IntoElement {
            let i = Inputs::new();
            let push = move |zero: bool| {
                let mut s = (*session::status()).clone();
                let samples = std::sync::Arc::make_mut(&mut s.samples);
                let &(last_down, _) = samples.back().unwrap_or(&(50_000, 30_000));
                samples.pop_front();
                samples.push_back(if zero {
                    (0, 0)
                } else {
                    (last_down + 7_919, 30_000)
                });
                session::note_status(s);
                i.home_tick.set(i.home_tick.get_untracked().wrapping_add(1));
            };
            view()
                .flex_1()
                .child(
                    button()
                        .on_press(move || push(false))
                        .child(text("chart tick")),
                )
                .child(
                    button()
                        .on_press(move || push(true))
                        .child(text("chart zero tick")),
                )
                .child(traffic(i))
        }
        let _session = crate::ui::tests::preview_session();
        crate::ui::tests::install_demo_session();
        let old = session::status();
        let seeded: std::collections::VecDeque<(u64, u64)> =
            (0..61u64).map(|k| (50_000 + k * 373, 30_000)).collect();
        session::note_status(clashlite::service::Status {
            phase: Phase::Running,
            samples: std::sync::Arc::new(seeded),
            ..Default::default()
        });
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ChartPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("id:home-traffic-chart").unwrap();
        app.settle();
        let observed_items = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = observed_items.clone();
        app.observe(move |_, batch| {
            sink.lock().unwrap().extend(batch.items.iter().cloned());
        });
        for _ in 0..3 {
            app.press("chart tick").unwrap();
            app.settle();
        }
        let (creates, removed, draws) = chart_canvas_counts(&observed_items.lock().unwrap());
        let total_draws: usize = draws.iter().map(|(_, n)| n).sum();
        eprintln!(
            "CHART_ACTIVE creates={creates} removed={removed} ids={} draws={total_draws}",
            draws.len()
        );
        assert_eq!(creates, 0, "chart canvas was recreated on active ticks");
        assert_eq!(removed, 0, "chart canvas was removed on active ticks");
        assert_eq!(draws.len(), 1, "active ticks redrew more than one canvas");
        assert!(total_draws >= 3, "active ticks did not redraw the chart");

        // Flush the visible window with zero samples, then idle ticks must
        // not redraw at all.
        for _ in 0..65 {
            app.press("chart zero tick").unwrap();
        }
        app.settle();
        let idle_base = chart_canvas_counts(&observed_items.lock().unwrap());
        for _ in 0..3 {
            app.press("chart zero tick").unwrap();
            app.settle();
        }
        let (creates, removed, draws) = chart_canvas_counts(&observed_items.lock().unwrap());
        let idle_draws: usize = draws.iter().map(|(_, n)| n).sum();
        let base_draws: usize = idle_base.2.iter().map(|(_, n)| n).sum();
        eprintln!(
            "CHART_IDLE creates={creates} removed={removed} draws={idle_draws} base={base_draws}"
        );
        assert_eq!(creates, 0);
        assert_eq!(removed, 0);
        assert_eq!(idle_draws, base_draws, "idle ticks redrew the chart");
        session::note_status((*old).clone());
    }

    #[test]
    fn android_home_masks_both_address_families_with_stars() {
        for addr in ["192.0.2.31", "::ffff:192.0.2.31"] {
            assert_eq!(
                super::mask_address(addr.parse().unwrap(), true),
                "192.0.***.***"
            );
        }
        assert_eq!(
            super::mask_address("2001:db8::abcd:ef01".parse().unwrap(), true),
            "2001:db8:0:0:0:0:****:****"
        );
    }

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
