use super::*;
use crate::ipinfo::Route;
use crate::preferences::Dashboard;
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

/// The chart sits in an inset panel with its legend and time axis; live rates and
/// totals follow in a strip of equal columns.
fn traffic(s: &session::HomeTraffic, window: Signal<usize>) -> View {
    let d = &t().dashboard;
    let secs = window.get();
    let legend = |color: AdaptiveColor, label: &str| {
        view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(status_dot(color, 8.))
            .child(
                text(label.to_owned())
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
    };
    let chart = if s.samples.is_empty() {
        view()
            .h(px(CHART_EMPTY_HEIGHT))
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
            upload_tint_hex(),
        );
        // Live frames rarely repeat. Use the same SVG drawing without retaining
        // each plot in the shared image cache.
        canvas(nsh_core::svg::drawing(&plot).unwrap_or_default())
            .w_full()
            .h(px(CHART_HEIGHT))
            .into_element()
    };
    let axis = |label: String| text(label).text_size(px(TEXT_CAPTION)).text_color(muted());
    let plot = inset(
        view().gap_2().child(chart).child(
            view()
                .flex_row()
                .justify_between()
                .child(axis(d.ago(secs)))
                .child(axis(d.ago(secs / 2)))
                .child(axis(d.now.into())),
        ),
    );
    let live = |label: &'static str, value: Option<u64>, color: AdaptiveColor| {
        figure(
            label,
            text(value.map_or("—".into(), rate))
                .text_color(if value.is_some() { color } else { muted() })
                .into_element(),
        )
    };
    // Each pair needs room for two values, including the direction icons.
    let pair_min = 240.;
    let strip = inset(
        view()
            .test_id("home-traffic-summary")
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(12.))
            // Pairs wrap together, so a narrow card shows two rows of two.
            .child(
                view()
                    .flex_row()
                    .flex_1()
                    .items_start()
                    .min_w(px(pair_min))
                    .child(live(d.live_up, s.rate.map(|r| r.up), upload_tint()))
                    .child(live(d.live_down, s.rate.map(|r| r.down), accent())),
            )
            .child(
                view()
                    .flex_row()
                    .flex_1()
                    .items_start()
                    .min_w(px(pair_min))
                    .child(figure(d.today, totals(s.traffic.today)))
                    .child(figure(d.month, totals(s.traffic.month))),
            ),
    );
    view()
        .gap_3()
        .child(section_header(
            d.traffic,
            (!s.samples.is_empty()).then(|| d.samples(s.samples.len().min(secs + 1))),
            Some(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(segmented_bar(
                        [(60usize, d.window_1m), (300usize, d.window_5m)]
                            .into_iter()
                            .map(|(w, label)| {
                                segment_button(label, secs == w, true, move || window.set(w))
                                    .into_element()
                            })
                            .collect(),
                    ))
                    .child(legend(upload_tint(), d.upload))
                    .child(legend(accent(), d.download))
                    .into_element(),
            ),
        ))
        .child(plot)
        .child(strip)
}

const CHART_HEIGHT: f32 = 112.;
/// An empty chart keeps the waiting label and axis without a large blank plot.
const CHART_EMPTY_HEIGHT: f32 = 44.;
/// Content width at which the summary grid gets two columns.
// Keep the 2-column switch below the 860px auto-collapse width band
// (~630px expanded <-> ~753px collapsed) so the four bottom cards don't jump
// between 1 column and 2x2 mid-collapse.
pub(super) const TWO_COLUMNS: usize = 520;

pub(super) fn is_two_columns(width: usize) -> bool {
    width >= TWO_COLUMNS
}

/// A lighter panel inside a card that holds one block of data.
pub(super) fn inset(content: impl IntoElement) -> View {
    view()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
        .bg(surface_alt())
        .child(content)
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

/// Downloaded and uploaded bytes over one period.
fn totals((down, up): (u64, u64)) -> AnyElement {
    let amount = |arrow: &'static str, value: u64, color: AdaptiveColor| {
        view()
            .flex_row()
            .items_center()
            .gap(px(3.))
            .child(symbol(arrow, 14., color))
            .child(text(bytes(value)).number_of_lines(1))
    };
    view()
        .gap_1()
        .items_start()
        .child(amount(ARROW_UP, up, upload_tint()))
        .child(amount(ARROW_DOWN, down, accent()))
        .into_element()
}

/// The last 30 days of traffic recorded on this device.
fn history(s: &session::HomeTraffic) -> impl IntoElement + use<> {
    let d = &t().dashboard;
    let days = &s.traffic.days;
    let total = days
        .iter()
        .fold((0u64, 0u64), |a, (_, down, up)| (a.0 + down, a.1 + up));
    let label = |day: i64| {
        let (_, m, d) = crate::logs::civil(day);
        format!("{m}/{d}")
    };
    let plot = history_plot(days, edge_hex(), accent_hex(), upload_tint_hex());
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
                    // Daily bars change as traffic accumulates; draw directly instead of
                    // caching every historical SVG string in the process image cache.
                    v.child(
                        canvas(nsh_core::svg::drawing(&plot).unwrap_or_default())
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
        )
}

fn heading(page: Signal<Page>, id: Page, label: &'static str) -> impl IntoElement {
    heading_action(id, label, move || navigate(page, id))
}
fn heading_action(id: Page, label: &'static str, open: impl Fn() + 'static) -> impl IntoElement {
    button()
        .flex_row()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_press(open)
        .hover(|v| v.opacity(PRESSED_OPACITY))
        .child(view().text_color(accent()).child(glyph(id)))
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
        let mut meta = view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .child(subtle(format!("{source}{nodes}  ·  {}", age(c.updated))));
        if c.remote {
            let id = c.id;
            let ready = !s.library.busy && s.phase != Phase::Starting;
            meta = meta.child(compact(t().common.update, ready, move || {
                session::send(Message::Subscription(Operation::Update(id)))
            }));
        }
        body = body.child(meta);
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
    card(body).test_id("home-subscription").into_element()
}

/// Follows the selection from the first visible group down to the server that carries traffic.
pub(super) fn exit_node(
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
            .bg(surface_alt())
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
                                .text_color(pages::latency(ms)),
                        )
                    }),
            )
            .child(
                text(t().dashboard.exit_via(path.join(" → ")))
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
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
                            .text_color(accent())
                            .text_size(px(TEXT_SMALL)),
                    ),
                ),
        );
    }
    card(body).test_id("home-groups").into_element()
}

#[derive(Clone, Copy)]
pub(super) struct IpLookup {
    result: Signal<Option<Result<crate::ipinfo::IpInfo, String>>>,
    busy: Signal<bool>,
    key: Signal<Option<String>>,
    generation: Signal<u64>,
    pub(super) fetch: fn(Route) -> Result<crate::ipinfo::IpInfo, String>,
}
impl IpLookup {
    pub(super) fn new() -> Self {
        Self {
            result: signal(None),
            busy: signal(false),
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

fn ip(i: Inputs, s: &Status) -> AnyElement {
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
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(icon_badge(Page::Links, accent(), 30.))
        .child(title(t().dashboard.ip))
        .when(route == Some(Route::Local), |v| v.child(subtle(it.local)))
        .child(view().flex_1())
        .when_some(route, |v, route| {
            v.child(task_action(
                if result.is_some() {
                    it.refresh
                } else {
                    it.query
                },
                true,
                lookup.busy.get(),
                false,
                move || lookup.refresh(i.owner, route),
            ))
        });
    let mut body = view().gap_2().child(header);
    body = match (route, result) {
        (None, _) => body.child(subtle(it.unavailable)),
        (Some(Route::Local), None) => body.child(subtle(it.local_hint)),
        (Some(_), None) => body.child(subtle(it.hint)),
        (_, Some(Err(e))) => body.child(text(e).text_color(danger_color())),
        (_, Some(Ok(info))) => {
            let (kind, tint) = if info.hosting == Some(true) {
                (it.hosting, accent())
            } else if info.mobile {
                (it.mobile, accent())
            } else {
                (it.unclassified, muted())
            };
            let location = info.location(crate::i18n::current_tag() == "zh-CN");
            body.child(
                view()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .flex_shrink(1.)
                            .when_some(regions::country_flag(&info.country), |v, flag| {
                                v.child(emoji(flag, 44.))
                            })
                            .child(
                                view()
                                    .flex_shrink(1.)
                                    .gap_1()
                                    .child(
                                        text(info.ip.to_string())
                                            .text_size(px(TEXT_TITLE))
                                            .font_weight(FontWeight::BOLD),
                                    )
                                    .child(subtle(location)),
                            ),
                    )
                    .child(
                        view()
                            .items_end()
                            .gap_1()
                            .child(ip_badge(kind, tint))
                            .child(ip_risk(info.risk)),
                    ),
            )
        }
    };
    card(body).test_id("home-ip").into_element()
}

fn ip_risk(score: Option<u8>) -> impl IntoElement {
    let it = &t().exit_ip;
    let (label, color) = match score {
        Some(n) => {
            let color = match n {
                0..=24 => mint(),
                25..=49 => warn_color(),
                50..=74 => tone(0xffa16e, 0xb85012),
                _ => danger_color(),
            };
            (format!("{} {n}/100", it.risk), color)
        }
        None => (format!("{} {}", it.risk, it.unknown), muted()),
    };
    ip_badge(label, color)
}

fn ip_badge(label: impl Into<String>, color: AdaptiveColor) -> impl IntoElement {
    text(label.into())
        .text_size(px(TEXT_CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .bg(with_alpha(color, 20))
        .rounded(px(PILL_RADIUS))
        .px_2()
        .py_1()
}

fn sites(page: Signal<Page>, i: Inputs, ready: bool) -> AnyElement {
    let mut body =
        view()
            .gap_2()
            .child(heading_action(Page::Test, t().dashboard.sites, move || {
                i.test_view.set(0);
                navigate(page, Page::Test)
            }));
    for index in [3, 2, 0] {
        let (name, host) = pages::SITES[index];
        let (label, color) = i.checks.summary(index);
        body = body.child(
            button()
                .flex_row()
                .gap_2()
                .items_center()
                .h(px(28.))
                .disabled(!ready)
                .when(ready, |b| b.cursor_pointer().hover(|v| v.bg(surface_alt())))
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
                    .text_color(color),
                ),
        );
    }
    card(body).test_id("home-sites").into_element()
}

/// Approximate card heights used to balance the two home columns. Like the
/// Settings grid they stay fixed so resizing or live updates never remount cards.
const SERVICE_WEIGHT: f32 = 260.;
const TRAFFIC_WEIGHT: f32 = 310.;
const IP_WEIGHT: f32 = 110.;
const GROUPS_WEIGHT: f32 = 110.;
const SUBSCRIPTION_WEIGHT: f32 = 120.;
const SITES_WEIGHT: f32 = 160.;
const PROTECTION_WEIGHT: f32 = 170.;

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
    let mut top = vec![(
        SERVICE_WEIGHT,
        card(status).test_id("home-service").into_element(),
    )];
    if prefs.traffic {
        let chart = card(dynamic(move || {
            let _ = i.home_tick.get();
            let _ = dark();
            let expanded = i.traffic_history.get();
            let label = if expanded {
                t().studio.back
            } else {
                t().probes.tab_traffic
            };
            let body = if expanded {
                history(&session::home_traffic()).into_element()
            } else {
                traffic(&session::home_traffic(), i.traffic_window).into_element()
            };
            view()
                .gap_2()
                .child(body)
                .child(action(label, true, move || {
                    i.traffic_history.set(!expanded)
                }))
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
        items.push((
            SITES_WEIGHT,
            sites(page, i, running && s.http_port.is_some()),
        ));
    }
    if prefs.protection {
        let on = |v| if v { t().common.on } else { t().common.off };
        let d = &t().dashboard;
        let sys = &t().settings.system;
        items.push((
            PROTECTION_WEIGHT,
            card(
                view()
                    .gap_3()
                    .child(heading(page, Page::Settings, d.protection))
                    .child(info_row(sys.secure_dns, on(s.prefs.secure_dns), false))
                    .child(info_row(
                        d.port,
                        s.http_port.map_or("—".into(), |n| n.to_string()),
                        false,
                    )),
            )
            .test_id("home-protection")
            .into_element(),
        ));
    }
    if i.home_top_split.get() && (top.len() + items.len()) > 1 {
        top.extend(items);
        return card_columns(top).into_element();
    }
    let mut grid = view().gap_4();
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
