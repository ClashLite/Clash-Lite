use super::*;
use crate::preferences::Dashboard;
use crate::service::Status;

pub(super) fn editor(state: Signal<Option<Dashboard>>, draft: Dashboard) -> impl IntoElement {
    let close = move || state.set(None);
    let d = &t().dashboard;
    let mut options = view()
        .child(title(d.customize))
        .child(subtle(d.customize_hint));
    macro_rules! option {
        ($label:expr,$key:ident) => {
            options = options.child(setting_switch($label, draft.$key, true, move || {
                state.set(Some(Dashboard {
                    $key: !draft.$key,
                    ..draft
                }));
            }));
        };
    }
    option!(d.traffic, traffic);
    option!(d.subscription, subscription);
    option!(d.groups, groups);
    option!(d.sites, sites);
    option!(d.protection, protection);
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
                .child(action(d.reset, true, move || {
                    state.set(Some(Dashboard::default()))
                }))
                .child(view().flex_1())
                .child(action(t().common.cancel, true, close))
                .child(primary_action(d.save, true, move || {
                    session::send(Message::Set(Change::Dashboard(draft)));
                    close();
                })),
        ),
    )
}

fn rate(value: u64) -> String {
    if value < 1024 {
        format!("{value} B/s")
    } else {
        crate::bandwidth::speed(value)
    }
}

fn traffic(s: &Status) -> AnyElement {
    let peak = s
        .samples
        .iter()
        .fold((0, 0), |(d, u), &(down, up)| (d.max(down), u.max(up)));
    let d = &t().dashboard;
    let rates = view()
        .flex_row()
        .flex_wrap()
        .gap_x(px(32.))
        .gap_y(px(12.))
        .child(live_rate(
            "↓",
            d.download,
            s.rate.map(|r| r.down),
            peak.0,
            accent(),
        ))
        .child(live_rate(
            "↑",
            d.upload,
            s.rate.map(|r| r.up),
            peak.1,
            upload_tint(),
        ));
    let chart = if s.samples.is_empty() {
        view()
            .h(px(CHART_WAITING_HEIGHT))
            .rounded(px(SUBCARD_RADIUS))
            .bg(rgb(surface_alt()))
            .items_center()
            .justify_center()
            .child(subtle(d.waiting))
            .into_element()
    } else {
        let plot = traffic_plot(&s.samples, edge(), accent(), upload_tint());
        svg(nsh_core::element::ImageSrc::svg_markup(&plot))
            .w_full()
            .h(px(CHART_HEIGHT))
            .into_element()
    };
    let totals = view()
        .flex_row()
        .flex_wrap()
        .gap_x(px(24.))
        .gap_y(px(12.))
        .child(total(d.session, s.totals))
        .child(total(d.today, s.traffic.today))
        .child(total(d.month, s.traffic.month));
    card(
        view()
            .gap_3()
            .child(section_header(
                d.traffic,
                (!s.samples.is_empty()).then(|| d.samples(s.samples.len())),
                None,
            ))
            .child(rates)
            .child(chart)
            .child(divider())
            .child(totals),
    )
    .into_element()
}

const CHART_HEIGHT: f32 = 112.;
const CHART_WAITING_HEIGHT: f32 = 72.;
/// Content width from which the side cards move into a column beside the traffic card.
const TWO_COLUMNS: usize = 820;
const SIDE_COLUMN: f32 = 320.;

/// The current rate of one direction in large type, with the peak of the chart window.
fn live_rate(
    arrow: &str,
    label: &str,
    now: Option<u64>,
    peak: u64,
    color: u32,
) -> impl IntoElement {
    view()
        .min_w(px(150.))
        .gap_1()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text(arrow.to_owned())
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(rgb(color)),
                )
                .child(
                    text(label.to_owned())
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(rgb(muted())),
                ),
        )
        .child(
            text(now.map_or("—".into(), rate))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(TEXT_DISPLAY))
                .text_color(rgb(ink()))
                .number_of_lines(1),
        )
        .child(
            text(t().dashboard.peak(rate(peak)))
                .text_size(px(TEXT_CAPTION))
                .text_color(rgb(muted()))
                .number_of_lines(1),
        )
}

/// Downloaded and uploaded bytes over one period.
fn total(label: &str, (down, up): (u64, u64)) -> impl IntoElement {
    let amount = |arrow: &str, value: u64, color: u32| {
        view()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(
                text(arrow.to_owned())
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(rgb(color)),
            )
            .child(
                text(bytes(value))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(TEXT_SMALL))
                    .text_color(rgb(ink()))
                    .number_of_lines(1),
            )
    };
    view()
        .flex_1()
        .min_w(px(150.))
        .gap_1()
        .child(
            text(label.to_owned())
                .text_size(px(TEXT_CAPTION))
                .text_color(rgb(muted()))
                .number_of_lines(1),
        )
        .child(
            view()
                .flex_row()
                .gap_3()
                .child(amount("↓", down, accent()))
                .child(amount("↑", up, upload_tint())),
        )
}

/// The last 30 days of traffic recorded on this device.
pub(super) fn history(s: &Status) -> impl IntoElement + use<> {
    let d = &t().dashboard;
    let days = &s.traffic.days;
    let total = days
        .iter()
        .fold((0u64, 0u64), |a, (_, down, up)| (a.0 + down, a.1 + up));
    let label = |day: i64| {
        let (_, m, d) = crate::logs::civil(day);
        format!("{m}/{d}")
    };
    let plot = history_plot(days, edge(), accent(), upload_tint());
    card(
        view()
            .gap_3()
            .child(section_header(
                d.history_title,
                Some(d.history_total(bytes(total.0), bytes(total.1))),
                None,
            ))
            .child(
                view()
                    .h(px(96.))
                    .items_center()
                    .justify_center()
                    .when(total != (0, 0), |v| {
                        v.child(
                            svg(nsh_core::element::ImageSrc::svg_markup(&plot))
                                .w_full()
                                .h(px(96.)),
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
            ),
    )
}

fn heading(page: Signal<Page>, id: Page, label: &'static str) -> impl IntoElement {
    button()
        .flex_row()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_press(move || navigate(page, id))
        .hover(|v| v.opacity(PRESSED_OPACITY))
        .child(icon_badge(id, accent(), 30.))
        .child(title(label))
        .child(view().flex_1())
        .child(chevron(false))
}

fn subscription(page: Signal<Page>, s: &Status) -> AnyElement {
    let current = s.library.cards.iter().find(|c| c.active);
    let d = &t().dashboard;
    let name = if s.yaml.is_empty() {
        d.not_imported.to_string()
    } else {
        s.yaml.clone()
    };
    let mut body = view()
        .gap_2()
        .child(heading(page, Page::Files, d.subscription))
        .child(
            text(name)
                .number_of_lines(1)
                .text_size(px(TEXT_TITLE))
                .font_weight(FontWeight::SEMIBOLD),
        );
    if let Some(c) = current {
        let source = if c.remote { d.remote } else { d.local };
        let nodes = c.nodes.map_or(String::new(), |n| d.nodes(n));
        body = body.child(subtle(format!("{source}{nodes}  ·  {}", age(c.updated))));
        if let Some(line) = c
            .usage
            .map(|u| usage_line(&u, crate::subscriptions::now()))
            .filter(|line| !line.is_empty())
        {
            body = body.child(subtle(line));
        }
    } else {
        body = body.child(subtle(d.manage_hint));
    }
    card(body).into_element()
}

/// Follows the selection from the first visible group down to the server that carries traffic.
fn exit_node(
    snapshot: &crate::proxy::Snapshot,
    mode: crate::proxy::ProxyMode,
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

fn exit(running: bool, mode: crate::proxy::ProxyMode) -> Option<AnyElement> {
    let snapshot = session::groups().filter(|_| running)?;
    let (path, name) = exit_node(&snapshot, mode)?;
    let node = snapshot.nodes.get(&name);
    let flag = regions::node_flag(&name, node.map(|n| n.kind.as_str()));
    let delay = node.and_then(|n| n.delay).filter(|&ms| ms > 0);
    Some(
        view()
            .gap_1()
            .px_3()
            .py_2()
            .rounded(px(SUBCARD_RADIUS))
            .bg(rgb(surface_alt()))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .when_some(flag, |v, f| v.child(emoji(f, TEXT_TITLE)))
                    .child(
                        text(regions::without_flag(&name).to_owned())
                            .flex_1()
                            .number_of_lines(1)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(TEXT_TITLE)),
                    )
                    .when_some(delay, |v, ms| {
                        v.child(
                            text(format!("{ms} ms"))
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(TEXT_SMALL))
                                .text_color(rgb(pages::latency(ms))),
                        )
                    }),
            )
            .child(
                text(t().dashboard.exit_via(path.join(" → ")))
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(rgb(muted())),
            )
            .into_element(),
    )
}

fn groups(page: Signal<Page>, running: bool, mode: crate::proxy::ProxyMode) -> AnyElement {
    let d = &t().dashboard;
    let mut body = view()
        .gap_3()
        .child(heading(page, Page::Proxy, d.groups))
        .when_some(exit(running, mode), |v, e| v.child(e));
    let groups = if running {
        session::group_preview()
    } else {
        vec![]
    };
    if groups.is_empty() {
        body = body.child(subtle(if running { d.no_groups } else { d.groups_idle }));
    }
    for (name, node) in groups {
        body = body.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().flex_1().child(text(name).number_of_lines(1)))
                .child(
                    view().flex_1().items_end().child(
                        text(if node.is_empty() { d.auto.into() } else { node })
                            .number_of_lines(1)
                            .text_color(rgb(accent()))
                            .text_size(px(TEXT_SMALL)),
                    ),
                ),
        );
    }
    card(body).into_element()
}

fn sites(page: Signal<Page>, i: Inputs, ready: bool) -> AnyElement {
    let mut body = view()
        .gap_2()
        .child(heading(page, Page::Test, t().dashboard.sites));
    for index in [3, 2, 0] {
        let (name, host) = SITES[index];
        let (label, color) = i.checks.summary(index);
        body = body.child(
            button()
                .flex_row()
                .gap_2()
                .items_center()
                .h(px(28.))
                .disabled(!ready)
                .when(ready, |b| {
                    b.cursor_pointer().hover(|v| v.bg(rgb(surface_alt())))
                })
                .on_press(move || i.checks.run(index))
                .child(icons::mark(i, "", "", host, 18.))
                .child(text(name))
                .child(view().flex_1())
                .child(
                    text(if ready && label == t().probes.untested {
                        t().dashboard.tap_test.into()
                    } else {
                        label
                    })
                    .text_size(px(TEXT_SMALL))
                    .text_color(rgb(color)),
                ),
        );
    }
    card(body).into_element()
}

pub(super) fn layout(page: Signal<Page>, i: Inputs, s: &Status, status: AnyElement) -> AnyElement {
    let prefs = s.prefs.dashboard;
    let mut items = Vec::new();
    if prefs.subscription {
        items.push(subscription(page, s));
    }
    if prefs.groups {
        items.push(groups(page, s.phase == Phase::Running, s.mode));
    }
    if prefs.sites {
        items.push(sites(
            page,
            i,
            s.phase == Phase::Running && s.http_port.is_some(),
        ));
    }
    if prefs.protection {
        let on = |v| if v { t().common.on } else { t().common.off };
        let d = &t().dashboard;
        let sys = &t().settings.system;
        items.push(
            card(
                view()
                    .gap_3()
                    .child(heading(page, Page::Settings, d.protection))
                    .child(info_row(sys.fail_closed, on(s.prefs.fail_closed), false))
                    .child(info_row(sys.secure_dns, on(s.prefs.secure_dns), false))
                    .child(info_row(
                        d.port,
                        s.http_port.map_or("—".into(), |n| n.to_string()),
                        false,
                    )),
            )
            .into_element(),
        );
    }
    let grid = view().gap_3().child(card(status));
    let width = i.layout.get();
    // Wide windows put traffic on the left and the summaries in a column on the right,
    // so the first screen holds every card instead of a long single column.
    if width >= TWO_COLUMNS {
        // Summaries go right; the rest follows traffic on the left so both columns end close.
        let summaries = usize::from(prefs.subscription) + usize::from(prefs.groups);
        let rest = items.split_off(summaries.min(items.len()));
        let mut side = view().w(px(SIDE_COLUMN)).gap_3();
        for item in items {
            side = side.child(item);
        }
        let mut main = view()
            .flex_1()
            .min_w(px(0.))
            .gap_3()
            .when(prefs.traffic, |v| v.child(traffic(s)));
        let mut row = view().flex_row().items_start().gap_3();
        for item in rest {
            row = row.child(view().flex_1().min_w(px(0.)).child(item));
        }
        main = main.child(row);
        return grid
            .child(
                view()
                    .flex_row()
                    .items_start()
                    .gap_3()
                    .child(main)
                    .child(side),
            )
            .into_element();
    }
    let mut grid = grid.when(prefs.traffic, |v| v.child(traffic(s)));
    let count = if width >= 570 { 2 } else { 1 };
    let mut iter = items.into_iter();
    while iter.len() > 0 {
        let mut row = view().flex_row().gap_3();
        let mut placed = 0;
        for item in iter.by_ref().take(count) {
            row = row.child(view().flex_1().child(item));
            placed += 1;
        }
        // An odd card keeps the column width instead of stretching across the row.
        for _ in placed..count {
            row = row.child(view().flex_1());
        }
        grid = grid.child(row);
    }
    grid.into_element()
}

#[cfg(test)]
mod tests {
    use super::exit_node;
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
