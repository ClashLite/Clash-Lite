use super::*;
use crate::ipinfo::Route;
use crate::preferences::{Dashboard, ProxySwitchStyle};
use crate::service::Status;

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
    let mut styles = Vec::new();
    for (style, label) in [
        (ProxySwitchStyle::Standard, d.proxy_switch_standard),
        (ProxySwitchStyle::Compact, d.proxy_switch_compact),
        (ProxySwitchStyle::Detailed, d.proxy_switch_detailed),
    ] {
        styles.push(
            segment_button(label, draft.proxy_switch_style == style, true, move || {
                if let Some(mut layout) = state.get_untracked() {
                    layout.proxy_switch_style = style;
                    save(layout);
                }
            })
            .flex_1()
            .into_element(),
        );
    }
    options = options.child(
        view()
            .gap_2()
            .pt_2()
            .child(
                text(d.proxy_switch_style)
                    .text_size(px(TEXT_SMALL))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(segmented_bar(styles)),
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
        crate::bandwidth::speed(value)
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
fn panel(content: impl IntoElement) -> View {
    panel_frame().px(px(24.)).py(px(22.)).child(content)
}

fn caption(label: &str) -> impl IntoElement {
    text(label.to_owned())
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted())
}

fn traffic(
    sample: impl Fn() -> session::HomeTraffic + Clone + 'static,
    window: Signal<usize>,
    history_open: Signal<bool>,
) -> View {
    let d = &t().dashboard;
    let secs = window.get();
    let expanded = history_open.get();
    let (title, action) = if expanded {
        (d.history_title, t().studio.back)
    } else {
        (d.traffic, t().probes.tab_traffic)
    };
    let chart = if expanded {
        history(sample.clone()).into_element()
    } else {
        let read = sample.clone();
        dynamic(move || {
            let s = read();
            if s.samples.is_empty() {
                view()
                    .h(px(CHART_HEIGHT))
                    .items_center()
                    .justify_center()
                    .child(subtle(d.waiting))
                    .into_element()
            } else {
                let plot = traffic_plot(
                    &s.samples,
                    secs,
                    edge_hex(),
                    accent_hex(),
                    if dark() { 0x44d1ff } else { 0x0ea5e9 },
                );
                // Live frames rarely repeat. Use the same SVG drawing without retaining
                // each plot in the shared image cache.
                canvas(nsh_core::svg::drawing(&plot).unwrap_or_default())
                    .w_full()
                    .h(px(CHART_HEIGHT))
                    .into_element()
            }
        })
        .into_element()
    };
    let strip = dynamic(move || {
        let s = sample();
        let speed_box = |label: &'static str,
                         value: Option<u64>,
                         today: u64,
                         month: u64,
                         color: AdaptiveColor| {
            let (num, unit) = value
                .map(|v| split_metric(rate(v)))
                .unwrap_or_else(|| ("—".into(), String::new()));
            view()
                .flex_1()
                .min_w(px(174.))
                .px(px(14.))
                .py(px(7.))
                .rounded(px(14.))
                .bg(tile())
                .border_1()
                .border_color(hairline())
                .gap(px(3.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(view().w(px(8.)).h(px(3.)).rounded(px(2.)).bg(color))
                        .child(
                            text(label)
                                .number_of_lines(1)
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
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
                                .text_size(px(19.))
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
                        }),
                )
                .child(
                    text(format!(
                        "{} {} · {} {}",
                        d.today,
                        bytes(today),
                        d.month,
                        bytes(month)
                    ))
                    .text_size(px(11.5))
                    .text_color(muted()),
                )
        };
        view()
            .test_id("home-traffic-summary")
            .flex_row()
            .flex_wrap()
            .gap_3()
            .child(speed_box(
                d.live_down,
                s.rate.map(|r| r.down),
                s.traffic.today.0,
                s.traffic.month.0,
                accent(),
            ))
            .child(speed_box(
                d.live_up,
                s.rate.map(|r| r.up),
                s.traffic.today.1,
                s.traffic.month.1,
                tone(0x44d1ff, 0x0ea5e9),
            ))
    });
    view()
        .gap(px(9.))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(caption(title))
                .child(view().flex_1())
                .child(card_action(action, true, !expanded, move || {
                    history_open.set(!expanded)
                }))
                .when(!expanded, |v| {
                    v.child(card_action(d.period(secs), true, false, move || {
                        window.set(if secs == 60 { 300 } else { 60 })
                    }))
                }),
        )
        .child(
            view()
                .h(px(CHART_HEIGHT))
                .when(!expanded, |v| {
                    v.accessible(true)
                        .label(format!("{} – {}", d.ago(secs), d.now))
                })
                .child(chart),
        )
        .child(strip)
}

const CHART_HEIGHT: f32 = 92.;
const HISTORY_BARS_HEIGHT: f32 = CHART_HEIGHT - 44.;
/// Content width at which the summary grid gets two columns.
// Keep the 2-column switch below the 860px auto-collapse width band
// (~630px expanded <-> ~753px collapsed) so the four bottom cards don't jump
// between 1 column and 2x2 mid-collapse.
pub(super) const TWO_COLUMNS: usize = 520;

pub(super) fn is_two_columns(width: usize) -> bool {
    width >= TWO_COLUMNS
}

/// One column of a figure strip: a caption above its value, top-left aligned so
/// single-line and two-line metrics share a clean baseline.
pub(super) fn figure(label: &str, value: AnyElement) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(0.))
        .items_start()
        .gap_1()
        .child(
            text(label.to_owned())
                .number_of_lines(1)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .child(
            view()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(TEXT_BODY))
                .child(value),
        )
}

/// The last 30 days of traffic recorded on this device.
fn history(sample: impl Fn() -> session::HomeTraffic + Clone + 'static) -> impl IntoElement {
    // Only the data layer refreshes. Replacing hovered targets every second
    // dismisses the tooltip even when the pointer has not moved.
    let summary = computed(move || sample().traffic);
    let mut slots = view().absolute().left(px(0.)).right(px(0.)).flex_row();
    for (index, &(day, _, _)) in summary.get_untracked().days.iter().enumerate() {
        slots = slots.child(
            view()
                .flex_1()
                .h_full()
                .test_id(&format!("traffic-day-{day}"))
                .hover(|v| v.bg(with_alpha(accent(), 24)))
                .tooltip(nsh_base::tooltip().delay(0.).child(dynamic(move || {
                    summary.get().days.get(index).map(|&(day, down, up)| {
                        let d = &t().dashboard;
                        let (year, month, date) = crate::logs::civil(day);
                        view()
                            .gap_1()
                            .px_3()
                            .py_2()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(surface())
                            .border_1()
                            .border_color(edge())
                            .shadow_sm()
                            .child(
                                text(format!("{year}-{month:02}-{date:02}"))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted()),
                            )
                            .child(
                                text(bytes(down.saturating_add(up)))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink()),
                            )
                            .child(subtle(d.history_total(bytes(down), bytes(up))))
                    })
                }))),
        );
    }
    view()
        .child(dynamic(move || history_data(&summary.get().days)))
        .child(slots.top(px(20.)).h(px(HISTORY_BARS_HEIGHT)))
}

fn history_data(days: &[(i64, u64, u64)]) -> impl IntoElement + use<> {
    let d = &t().dashboard;
    let total = days
        .iter()
        .fold((0u64, 0u64), |a, (_, down, up)| (a.0 + down, a.1 + up));
    let label = |day: i64| {
        let (_, m, d) = crate::logs::civil(day);
        format!("{m}/{d}")
    };
    let plot = history_plot(
        days,
        edge_hex(),
        accent_hex(),
        if dark() { 0x44d1ff } else { 0x0ea5e9 },
    );
    view()
        .gap(px(4.))
        .child(
            view()
                .h(px(16.))
                .child(subtle(d.history_total(bytes(total.0), bytes(total.1)))),
        )
        .child(
            view()
                .h(px(HISTORY_BARS_HEIGHT))
                .items_center()
                .justify_center()
                .when(total != (0, 0), |v| {
                    // Daily bars change as traffic accumulates; draw directly instead of
                    // caching every historical SVG string in the process image cache.
                    v.child(
                        canvas(nsh_core::svg::drawing(&plot).unwrap_or_default())
                            .w_full()
                            .h(px(HISTORY_BARS_HEIGHT)),
                    )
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

/// 36-segment radial ring SVG for subscription quota progress.
pub(super) fn usage_ring_svg(percent: u8, active_rgb: u32, track_rgb: u32) -> String {
    let total_ticks = 36usize;
    let lit = ((f32::from(percent) / 100. * total_ticks as f32).round() as usize).min(total_ticks);
    let mut svg = String::from(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 88 88">"##);
    let cx = 44.0_f32;
    let cy = 44.0_f32;
    let r_in = 31.0_f32;
    let r_out = 40.0_f32;
    for i in 0..total_ticks {
        let angle =
            (i as f32 / total_ticks as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let (sin, cos) = angle.sin_cos();
        let x1 = cx + r_in * cos;
        let y1 = cy + r_in * sin;
        let x2 = cx + r_out * cos;
        let y2 = cy + r_out * sin;
        let (color, opacity) = if i < lit {
            (active_rgb, 0.92)
        } else {
            (track_rgb, 0.72)
        };
        svg.push_str(&format!(
            r##"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="#{color:06x}" stroke-width="2.4" stroke-linecap="round" opacity="{opacity:.2}"/>"##
        ));
    }
    svg.push_str("</svg>");
    svg
}

fn subscription(page: Signal<Page>, s: &Status, inline: bool) -> View {
    let current = s.library.cards.iter().find(|c| c.active);
    let d = &t().dashboard;
    let name = if s.yaml.is_empty() {
        d.not_imported.to_string()
    } else {
        s.yaml.clone()
    };
    let metadata = current.map(|c| {
        let source = if c.remote { d.remote } else { d.local };
        let nodes = c.nodes.map_or(String::new(), |n| d.nodes(n));
        format!("{source}{nodes}  ·  {}", age(c.updated))
    });
    let header_action = current.and_then(|c| {
        c.remote.then(|| {
            let id = c.id;
            let ready = !s.library.busy && s.phase != Phase::Starting;
            card_action(t().common.update, ready, false, move || {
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
    let manage = card_action(t().common.manage, true, true, move || {
        navigate(page, Page::Files)
    });
    let mut body = if inline {
        view().gap_3().child(
            view()
                .flex_row()
                .items_center()
                .gap_4()
                .child(caption(d.subscription))
                .child(header.flex_1().min_w(px(0.)))
                .when_some(metadata, |v, line| v.child(subtle(line)))
                .child(manage),
        )
    } else {
        view()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(caption(d.subscription))
                    .child(manage),
            )
            .child(header)
            .when_some(metadata, |v, line| v.child(subtle(line)))
    };
    if let Some(c) = current {
        if let Some(u) = c.usage.filter(|u| u.total > 0) {
            let used = u.upload.saturating_add(u.download);
            let remaining = u.total.saturating_sub(used);
            let pct = ((used as f64 / u.total as f64) * 100.)
                .round()
                .clamp(0., 100.) as u8;
            let (rem_num, rem_unit) = split_metric(bytes(remaining));
            let ring_svg = usage_ring_svg(pct, accent_hex(), edge_hex());
            let ring = view()
                .w(px(88.))
                .h(px(88.))
                .flex_shrink(0.)
                .items_center()
                .justify_center()
                .child(
                    view().absolute().inset_0().child(
                        canvas(nsh_core::svg::drawing(&ring_svg).unwrap_or_default())
                            .w(px(88.))
                            .h(px(88.)),
                    ),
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
                let now = crate::subscriptions::now();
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
            .map(|u| usage_line(&u, crate::subscriptions::now()))
            .filter(|line| !line.is_empty())
        {
            body = body.child(subtle(line));
        }
    } else {
        body = body.child(subtle(d.manage_hint));
    }
    panel(body)
        .py(px(if inline { 11. } else { 16. }))
        .px(px(18.))
        .when(inline && current.is_some_and(|c| !c.remote), |v| {
            v.max_w(px(640.))
        })
        .test_id("home-subscription")
}

/// Follows the selection from the first visible group down to the server that carries traffic.
pub(super) fn exit_node(
    snapshot: &crate::proxy::Snapshot,
    mode: crate::proxy::ProxyMode,
) -> Option<(Vec<String>, String)> {
    let first = snapshot
        .groups
        .iter()
        .find(|g| g.shown(mode) && !g.now.is_empty())?;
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

fn groups(page: Signal<Page>, running: bool, mode: crate::proxy::ProxyMode) -> View {
    let d = &t().dashboard;
    let snapshot = running.then(session::groups).flatten();
    let mut body = view().gap_2().child(
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(caption(d.groups))
            .child(card_action(d.switch_node, true, true, move || {
                navigate(page, Page::Proxy)
            })),
    );
    if let Some(snap) = &snapshot
        && let Some((_, name)) = exit_node(snap, mode)
    {
        let delay = snap
            .nodes
            .get(&name)
            .and_then(|n| n.delay)
            .filter(|ms| *ms > 0);
        body = body.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(26.))
                .child(
                    text(regions::without_flag(&name).to_owned())
                        .flex_1()
                        .number_of_lines(1)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(TEXT_SMALL)),
                )
                .child(
                    card_action(
                        delay.map_or_else(
                            || t().home.test_delay.to_owned(),
                            |ms| format!("{ms} ms"),
                        ),
                        !session::status().testing(),
                        false,
                        move || {
                            session::send(Message::Proxy(crate::proxy::Request::NodeDelay(
                                name.clone(),
                            )))
                        },
                    )
                    .accessibility_label(t().home.test_delay),
                ),
        );
    }
    let groups = if running {
        session::group_preview()
    } else {
        vec![]
    };
    if groups.is_empty() {
        body = body.child(subtle(if running { d.no_groups } else { d.groups_idle }));
    } else {
        for (name, node) in groups.into_iter().take(2) {
            let flag = snapshot.as_ref().and_then(|snap| {
                let kind = snap.nodes.get(&node).map(|n| n.kind.as_str());
                regions::node_flag(&node, kind)
            });
            let display = if node.is_empty() {
                d.auto.to_owned()
            } else {
                regions::without_flag(&node).to_owned()
            };
            body = body.child(view().h(px(1.)).bg(hairline())).child(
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
    panel(body).test_id("home-groups")
}

#[derive(Clone, Copy)]
pub(super) struct IpLookup {
    result: Signal<Option<Result<crate::ipinfo::IpInfo, String>>>,
    busy: Signal<bool>,
    masked: Signal<bool>,
    key: Signal<Option<String>>,
    generation: Signal<u64>,
    pub(super) fetch: fn(Route) -> Result<crate::ipinfo::IpInfo, String>,
}
impl IpLookup {
    pub(super) fn new() -> Self {
        Self {
            result: signal(None),
            busy: signal(false),
            masked: signal(false),
            key: signal(None),
            generation: signal(0),
            fetch: crate::ipinfo::lookup,
        }
    }

    fn refresh(self, owner: Owner, route: Route) {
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
            if generation == self.generation.get_untracked() {
                self.result.set(Some(result));
                self.busy.set(false);
            }
        });
    }
}

fn mask_ip(ip: &str) -> String {
    if let Some((prefix, _)) = ip.rsplit_once('.') {
        format!("{prefix}.••")
    } else if let Some((prefix, _)) = ip.rsplit_once(':') {
        format!("{prefix}:••")
    } else {
        "•••".into()
    }
}

fn ip(i: Inputs, s: &Status) -> View {
    let it = &t().exit_ip;
    let lookup = i.ip;
    let route = Route::current(s);
    let key = route.map(|route| match route {
        Route::Local => "local".to_owned(),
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
    let result = lookup.result.get();
    let busy = lookup.busy.get();
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(caption(t().dashboard.exit_address))
        .child(view().flex_1())
        .when_some(route, |v, route| {
            v.child(card_action(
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
        Some(Ok(info)) if lookup.masked.get() => {
            region_map::region_map_backdrop(&info.country, 152., 84.)
        }
        _ => None,
    };
    let mut body = view().gap_3().child(header);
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
            } else if route == Some(Route::Local) {
                Some(it.local)
            } else {
                None
            };
            let location = info.location(crate::i18n::current_tag() == "zh-CN");
            let masked = lookup.masked.get();
            let ip_text = if masked {
                mask_ip(&info.ip.to_string())
            } else {
                info.ip.to_string()
            };
            let ip_size = match ip_text.len() {
                0..=12 => 20.,
                13..=15 => 17.,
                _ => 14.,
            };
            let address = view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(3.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            text(ip_text)
                                .flex_shrink(1.)
                                .min_w(px(0.))
                                .text_size(px(ip_size))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink()),
                        )
                        .child(eye_toggle_button("home-ip-eye", masked, move || {
                            lookup.masked.set(!masked)
                        })),
                )
                .when(!location.is_empty(), |v| {
                    v.child(
                        text(location)
                            .number_of_lines(1)
                            .text_size(px(TEXT_BODY))
                            .text_color(muted()),
                    )
                });
            body.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .when_some(regions::country_flag(&info.country), |v, flag| {
                        v.child(emoji(flag, 46.))
                    })
                    .child(address),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .when_some(kind, |v, k| v.child(tag(k, accent())))
                    .child(ip_risk(info.risk)),
            )
        }
    };
    panel(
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
            (format!("{} {n}/100", it.risk), color)
        }
        None => (it.unknown.to_owned(), muted()),
    };
    view()
        .px(px(9.))
        .py(px(3.))
        .rounded(px(PILL_RADIUS))
        .bg(with_alpha(color, 26))
        .child(
            text(val)
                .number_of_lines(1)
                .text_size(px(TEXT_CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color),
        )
}

fn sites(page: Signal<Page>, i: Inputs, ready: bool) -> View {
    let mut rows = view();
    for (pos, index) in [3usize, 2, 0].into_iter().enumerate() {
        let (name, _) = pages::SITES[index];
        let (label, color) = i.checks.summary(index);
        if pos > 0 {
            rows = rows.child(view().h(px(1.)).bg(hairline()));
        }
        rows = rows.child(
            button()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .py(px(7.))
                .px(px(4.))
                .rounded(px(CHIP_RADIUS))
                .disabled(!ready)
                .when(ready, interactive)
                .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                .on_press(move || i.checks.run(index))
                .child(
                    text(name)
                        .flex_1()
                        .number_of_lines(1)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink()),
                )
                .child(
                    text(if ready && label == t().probes.untested {
                        t().dashboard.tap_test.into()
                    } else {
                        label
                    })
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .font_weight(FontWeight::SEMIBOLD)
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
                .child(caption(t().dashboard.sites)),
        )
        .child(card_action(t().dashboard.retest, ready, false, move || {
            for index in [3, 2, 0] {
                i.checks.run(index);
            }
        }));
    let body = view().gap_2().child(header).child(rows);
    panel(body).test_id("home-sites")
}

pub(super) fn layout(
    page: Signal<Page>,
    i: Inputs,
    s: &Status,
    prefs: Dashboard,
    status: AnyElement,
) -> AnyElement {
    let running = s.phase == Phase::Running;
    let service = panel(status).py(px(16.)).test_id("home-service");
    let mut grid = view().gap(px(18.));
    if prefs.traffic {
        let chart = panel(dynamic(move || {
            traffic(
                move || {
                    let _ = i.home_tick.get();
                    session::home_traffic()
                },
                i.traffic_window,
                i.traffic_history,
            )
        }))
        .py(px(16.))
        .test_id("home-traffic");
        grid = if i.home_top_split.get() {
            grid.child(
                view()
                    .w_full()
                    .flex_row()
                    .gap(px(18.))
                    .items_stretch()
                    .child(service.flex_1().flex_grow(1.18).min_w(px(0.)))
                    .child(chart.flex_1().min_w(px(0.))),
            )
        } else {
            grid.child(service).child(chart)
        };
    } else {
        grid = grid.child(service);
    }
    let protection_card = prefs.protection.then(|| {
        let on = |v| if v { t().common.on } else { t().common.off };
        let d = &t().dashboard;
        let sys = &t().settings.system;
        let kv = |k: &'static str, v: String| {
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(text(k).text_size(px(TEXT_SMALL)).text_color(muted()))
                .child(
                    text(v)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::SEMIBOLD),
                )
        };
        panel(
            view()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(caption(d.protection))
                        .child(card_action(t().pages.settings, true, true, move || {
                            navigate(page, Page::Settings)
                        })),
                )
                .child(kv(sys.secure_dns, on(s.prefs.secure_dns).to_owned()).justify_between())
                .child(
                    kv(d.port, s.http_port.map_or("—".into(), |n| n.to_string())).justify_between(),
                ),
        )
        .py(px(16.))
        .px(px(18.))
        .test_id("home-protection")
    });
    let mut middle: Vec<View> = Vec::new();
    if prefs.ip {
        middle.push(ip(i, s));
    }
    if prefs.groups {
        middle.push(groups(page, running, s.mode));
    }
    if prefs.sites {
        middle.push(sites(page, i, running && s.http_port.is_some()));
    }
    if !middle.is_empty() {
        if i.home_top_split.get() && middle.len() > 1 {
            let mut row = view().w_full().flex_row().gap(px(18.)).items_stretch();
            for item in middle {
                row = row.child(item.flex_1().min_w(px(0.)).min_h(px(175.)));
            }
            grid = grid.child(row);
        } else {
            for item in middle {
                grid = grid.child(item);
            }
        }
    }
    let sub = prefs
        .subscription
        .then(|| subscription(page, s, i.home_top_split.get() && !prefs.protection));
    grid = match (sub, protection_card) {
        (Some(a), Some(b)) if i.home_top_split.get() => grid.child(
            view()
                .flex_row()
                .items_stretch()
                .gap(px(18.))
                .child(a.flex_1().min_w(px(0.)))
                .child(b.flex_1().min_w(px(0.))),
        ),
        (a, b) => grid
            .when_some(a, |v, item| v.child(item))
            .when_some(b, |v, item| v.child(item)),
    };
    grid.into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn HistoryPreview() -> impl IntoElement {
        let down = signal(100u64);
        let sample = move || session::HomeTraffic {
            samples: Default::default(),
            rate: None,
            traffic: std::sync::Arc::new(crate::traffic::Summary {
                days: vec![(1, down.get(), 50), (2, 250, 75)],
                ..Default::default()
            }),
        };
        view()
            .pt(px(180.))
            .on_mouse_enter(move |_: &MouseEvent| {
                set_timeout(std::time::Duration::from_millis(300), move || down.set(120));
            })
            .child(traffic(sample, signal(60), signal(true)))
    }

    #[test]
    fn history_hover_tracks_each_day() {
        let mut config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(600.), px(500.)),
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<HistoryPreview>())
        };
        config.environment.os = nsh_core::platform::Os::Windows;
        config.environment.idiom = nsh_core::platform::Idiom::Desktop;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        let d = &t().dashboard;
        app.wait_for("id:traffic-day-1").unwrap();
        app.hover("id:traffic-day-1").unwrap();
        app.wait_for("150 B").unwrap();
        app.wait_for(&d.history_total("100 B".to_owned(), "50 B".to_owned()))
            .unwrap();
        // A new sample must update the open tip without another pointer event.
        app.wait_for("170 B").unwrap();
        app.hover("id:traffic-day-2").unwrap();
        app.wait_for("325 B").unwrap();
        app.hover(d.history_title).unwrap();
        app.wait_for_gone("325 B", std::time::Duration::from_secs(2))
            .unwrap();
    }
    use crate::proxy::{Group, ProxyMode, Snapshot};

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
