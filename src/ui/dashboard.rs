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
    option!(d.ip, ip);
    option!(d.actions, actions);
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

pub(super) fn rate(value: u64) -> String {
    if value < 1024 {
        format!("{value} B/s")
    } else {
        crate::bandwidth::speed(value)
    }
}

/// The chart sits in an inset panel with its legend and time axis; live rates and
/// totals follow in a strip of equal columns.
fn traffic(s: &Status) -> AnyElement {
    let d = &t().dashboard;
    let legend = |color: u32, label: &str| {
        view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(status_dot(color, 8.))
            .child(
                text(label.to_owned())
                    .text_size(px(TEXT_CAPTION))
                    .text_color(rgb(muted())),
            )
    };
    let chart = if s.samples.is_empty() {
        view()
            .h(px(CHART_HEIGHT))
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
    let axis = |label: String| {
        text(label)
            .text_size(px(TEXT_CAPTION))
            .text_color(rgb(muted()))
    };
    let plot = inset(
        view().gap_2().child(chart).child(
            view()
                .flex_row()
                .justify_between()
                .child(axis(d.ago(CHART_SECONDS)))
                .child(axis(d.ago(CHART_SECONDS / 2)))
                .child(axis(d.now.into())),
        ),
    );
    let live = |label: &'static str, value: Option<u64>| {
        figure(label, text(value.map_or("—".into(), rate)).into_element())
    };
    let strip = inset(
        view()
            .flex_row()
            .flex_wrap()
            .gap_y(px(12.))
            // Pairs wrap together, so a narrow card shows two rows of two.
            .child(
                view()
                    .flex_row()
                    .flex_1()
                    .min_w(px(240.))
                    .child(live(d.live_down, s.rate.map(|r| r.down)))
                    .child(live(d.live_up, s.rate.map(|r| r.up))),
            )
            .child(
                view()
                    .flex_row()
                    .flex_1()
                    .min_w(px(240.))
                    .child(figure(d.today, totals(s.traffic.today)))
                    .child(figure(d.month, totals(s.traffic.month))),
            ),
    );
    card(
        view()
            .gap_3()
            .child(section_header(
                d.traffic,
                (!s.samples.is_empty()).then(|| d.samples(s.samples.len())),
                Some(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(legend(accent(), d.download))
                        .child(legend(upload_tint(), d.upload))
                        .into_element(),
                ),
            ))
            .child(plot)
            .child(strip),
    )
    .into_element()
}

const CHART_HEIGHT: f32 = 112.;
/// The chart keeps 61 one-second samples.
const CHART_SECONDS: usize = 60;
/// Content width at which the summary grid gets two columns.
const TWO_COLUMNS: usize = 640;

/// A lighter panel inside a card that holds one block of data.
fn inset(content: impl IntoElement) -> View {
    view()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
        .bg(rgb(surface_alt()))
        .child(content)
}

/// One column of a figure strip: a caption above its value.
fn figure(label: &str, value: AnyElement) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(0.))
        .items_center()
        .gap_1()
        .child(
            text(label.to_owned())
                .number_of_lines(1)
                .text_size(px(TEXT_CAPTION))
                .text_color(rgb(muted())),
        )
        .child(
            view()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(TEXT_BODY))
                .child(value),
        )
}

/// Downloaded and uploaded bytes over one period.
fn totals((down, up): (u64, u64)) -> AnyElement {
    let amount = |arrow: &str, value: u64, color: u32| {
        view()
            .flex_row()
            .items_center()
            .gap(px(3.))
            .child(text(arrow.to_owned()).text_color(rgb(color)))
            .child(text(bytes(value)).number_of_lines(1))
    };
    view()
        .flex_row()
        .gap_3()
        .child(amount("↓", down, accent()))
        .child(amount("↑", up, upload_tint()))
        .into_element()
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
        .child(view().text_color(rgb(accent())).child(glyph(id)))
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
    card(body).flex_1().into_element()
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
    card(body).flex_1().into_element()
}

/// A square button with an icon above its label, for the site and shortcut cards.
fn tile(enabled: bool) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    button()
        .disabled(!enabled)
        .flex_1()
        .min_w(px(88.))
        .items_center()
        .gap_1()
        .py_3()
        .px_2()
        .rounded(px(SUBCARD_RADIUS))
        .bg(rgb(surface_alt()))
        .transition()
        .duration(MOTION_FAST)
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(move |v| v.bg(rgb(hover)))
                .active(|v| v.opacity(PRESSED_OPACITY))
        })
}

fn sites(page: Signal<Page>, i: Inputs, ready: bool) -> AnyElement {
    let mut tiles = view().flex_row().flex_wrap().gap_2();
    for index in [0, 3, 2, 4] {
        let (name, host) = SITES[index];
        let (label, color) = i.checks.summary(index);
        let label = if ready && label == t().probes.untested {
            t().dashboard.tap_test.into()
        } else {
            label
        };
        tiles = tiles.child(
            tile(ready)
                .on_press(move || i.checks.run(index))
                .child(icons::mark(i, "", "", host, 28.))
                .child(
                    text(name)
                        .number_of_lines(1)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(TEXT_SMALL)),
                )
                .child(
                    text(label)
                        .number_of_lines(1)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(rgb(color)),
                ),
        );
    }
    card(
        view()
            .gap_3()
            .child(heading(page, Page::Test, t().dashboard.sites))
            .child(tiles),
    )
    .flex_1()
    .into_element()
}

/// The exit address of the running proxy. It is looked up again whenever the port,
/// the mode or the node traffic leaves from changes, and on request.
#[derive(Clone, Copy)]
pub(super) struct IpLookup {
    owner: Owner,
    result: Signal<Option<Result<crate::ipinfo::IpInfo, String>>>,
    busy: Signal<bool>,
    key: Signal<String>,
    reveal: Signal<bool>,
}

impl IpLookup {
    pub(super) fn new() -> Self {
        Self {
            owner: Owner::current(),
            result: signal(None),
            busy: signal(false),
            key: signal(String::new()),
            reveal: signal(false),
        }
    }

    fn follow(self, key: String, port: Option<u16>) {
        if self.key.get_untracked() == key {
            return;
        }
        self.key.set(key);
        match port {
            Some(port) => self.refresh(port),
            None => self.result.set(None),
        }
    }

    fn refresh(self, port: u16) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let key = self.key.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(crate::ipinfo::lookup(port));
        });
        run_task(self.owner, async move {
            let answer = rx
                .recv()
                .await
                .unwrap_or(Err(t().probes.test_interrupted.into()));
            // An answer for an exit that has since changed would show the wrong address.
            if key == self.key.get_untracked() {
                self.result.set(Some(answer));
            }
            self.busy.set(false);
        });
    }
}

fn ip(i: Inputs, s: &Status) -> AnyElement {
    let it = &t().ip;
    let running = s.phase == Phase::Running;
    let port = running.then_some(s.http_port).flatten();
    let exit = session::groups()
        .filter(|_| running)
        .and_then(|g| exit_node(&g, s.mode))
        .map(|(_, node)| node)
        .unwrap_or_default();
    i.ip.follow(format!("{port:?}|{:?}|{exit}", s.mode), port);
    let busy = i.ip.busy.get();
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(view().text_color(rgb(accent())).child(glyph(Page::Links)))
        .child(title(t().dashboard.ip))
        .child(view().flex_1())
        .when_some(port, |v, port| {
            v.child(task_action(it.refresh, true, busy, false, move || {
                i.ip.refresh(port)
            }))
        });
    let body = match (port, i.ip.result.get()) {
        (None, _) => subtle(it.idle).into_element(),
        (Some(_), None) => subtle(it.querying).into_element(),
        (Some(_), Some(Err(e))) => text(e)
            .text_size(px(TEXT_SMALL))
            .text_color(rgb(danger_color()))
            .into_element(),
        (Some(_), Some(Ok(info))) => {
            let reveal = i.ip.reveal.get();
            let place = [info.country.clone(), info.location()]
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("  ·  ");
            inset(
                view()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .when_some(regions::country_flag(&info.country), |v, f| {
                                v.child(emoji(f, TEXT_TITLE))
                            })
                            .child(
                                text(place)
                                    .flex_1()
                                    .number_of_lines(1)
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                text(if reveal {
                                    info.ip.clone()
                                } else {
                                    info.masked()
                                })
                                .flex_1()
                                .number_of_lines(1)
                                .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                interactive(button())
                                    .on_press(move || i.ip.reveal.set(!reveal))
                                    .child(
                                        text(if reveal { it.hide } else { it.show })
                                            .text_size(px(TEXT_CAPTION))
                                            .text_color(rgb(accent())),
                                    ),
                            ),
                    )
                    .when(!info.provider().is_empty(), |v| {
                        v.child(info_row(it.provider, info.provider(), false))
                    })
                    .when_some(info.asn(), |v, asn| v.child(info_row("ASN", asn, false)))
                    .when(!info.timezone.is_empty(), |v| {
                        v.child(info_row(it.timezone, info.timezone.clone(), false))
                    }),
            )
            .into_element()
        }
    };
    card(view().gap_3().child(header).child(body))
        .flex_1()
        .into_element()
}

fn actions(page: Signal<Page>, i: Inputs) -> AnyElement {
    let n = &t().pages;
    let p = &t().probes;
    let mut row = view().flex_row().flex_wrap().gap_2();
    for (id, label, tab) in [
        (Page::Rules, n.rules, None),
        (Page::Links, n.links, None),
        (Page::Logs, n.logs, None),
        (Page::Test, p.tab_diagnose, Some(2)),
    ] {
        row = row.child(
            tile(true)
                .on_press(move || {
                    if let Some(tab) = tab {
                        i.test_view.set(tab);
                    }
                    navigate(page, id)
                })
                .child(view().text_color(rgb(accent())).child(glyph(id)))
                .child(
                    text(label)
                        .number_of_lines(1)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(TEXT_SMALL)),
                ),
        );
    }
    card(
        view()
            .gap_3()
            .child(title(t().dashboard.actions))
            .child(row),
    )
    .flex_1()
    .into_element()
}

pub(super) fn layout(page: Signal<Page>, i: Inputs, s: &Status, status: AnyElement) -> AnyElement {
    let prefs = s.prefs.dashboard;
    let running = s.phase == Phase::Running;
    let mut items = Vec::new();
    if prefs.sites {
        items.push(sites(page, i, running && s.http_port.is_some()));
    }
    if prefs.ip {
        items.push(ip(i, s));
    }
    if prefs.groups {
        items.push(groups(page, running, s.mode));
    }
    if prefs.subscription {
        items.push(subscription(page, s));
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
            .flex_1()
            .into_element(),
        );
    }
    if prefs.actions {
        items.push(actions(page, i));
    }
    let mut grid = view()
        .gap_3()
        .child(card(status))
        .when(prefs.traffic, |v| v.child(traffic(s)));
    // Cards share a row and its height, so the grid reads as one block.
    let count = if i.layout.get() >= TWO_COLUMNS { 2 } else { 1 };
    let mut iter = items.into_iter();
    while iter.len() > 0 {
        let mut row = view().flex_row().gap_3();
        let mut placed = 0;
        for item in iter.by_ref().take(count) {
            row = row.child(view().flex_1().min_w(px(0.)).child(item));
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
