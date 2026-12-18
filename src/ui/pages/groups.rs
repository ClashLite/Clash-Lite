use super::*;
use crate::proxy::{GLOBAL, Group, ProxyMode, Request, Snapshot};
use crate::ui::regions::{node_flag, without_flag};

fn columns(width: f32) -> usize {
    ((width - 26. + 8.) / 180.).floor().max(1.) as usize
}
fn strength(ms: Option<u64>) -> usize {
    match ms {
        None | Some(0) => 0,
        Some(1..=99) => 4,
        Some(100..=299) => 3,
        Some(300..=500) => 2,
        _ => 1,
    }
}
// Measured nodes first by delay, then timeouts, then untested. Ties keep profile order.
fn sort_members(
    members: &mut [&String],
    nodes: &std::collections::BTreeMap<String, crate::proxy::Node>,
    order: usize,
) {
    match order {
        1 => members.sort_by_key(|n| match nodes.get(n.as_str()).and_then(|v| v.delay) {
            Some(t) if t > 0 => (0, t),
            Some(_) => (1, 0),
            None => (2, 0),
        }),
        2 => members.sort_by_key(|n| n.to_lowercase()),
        _ => {}
    }
}
fn options_bar<T: Copy + PartialEq + 'static>(
    items: impl IntoIterator<Item = (String, T)>,
    current: T,
    enabled: bool,
    pick: impl Fn(T) + Copy + 'static,
) -> impl IntoElement {
    segmented_bar(
        items
            .into_iter()
            .map(|(label, value)| {
                segment_button(&label, value == current, enabled, move || pick(value))
                    .into_element()
            })
            .collect(),
    )
}
fn toggle(set: Signal<std::collections::HashSet<String>>, key: &str) {
    let mut values = set.get_untracked();
    if !values.remove(key) {
        values.insert(key.to_owned());
    }
    set.set(values);
}
pub(in crate::ui) fn mode_bar(mode: ProxyMode, running: bool) -> impl IntoElement + use<> {
    segmented_bar(
        ProxyMode::ALL
            .into_iter()
            .map(|m| {
                segment_button(m.label(), mode == m, running, move || {
                    session::send(Message::Proxy(Request::Mode(m)))
                })
                .into_element()
            })
            .collect(),
    )
}
/// The mode control stretched across its parent, with equal segments.
pub(in crate::ui) fn mode_bar_wide(mode: ProxyMode, running: bool) -> impl IntoElement + use<> {
    segmented_bar(
        ProxyMode::ALL
            .into_iter()
            .map(|m| {
                segment_button(m.label(), mode == m, running, move || {
                    session::send(Message::Proxy(Request::Mode(m)))
                })
                .flex_1()
                .into_element()
            })
            .collect(),
    )
}
pub(in crate::ui) fn proxies(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let running = s.phase == Phase::Running;
    let mut data = session::groups().unwrap_or_default();
    let mode = if running { s.mode } else { data.mode };
    let modes = mode_bar(mode, running);
    let f = i.proxy;
    let gt = &t().groups;

    let tools = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(modes)
        .child(f.search(gt.search))
        .child(dynamic(move || {
            view().when(!f.query.get().is_empty(), |v| {
                v.child(compact(t().common.clear, true, move || {
                    f.query.set(String::new())
                }))
            })
        }))
        .child(button_group(vec![
            task_action(
                gt.test_delay,
                running && !s.testing(),
                s.delay_group.as_deref() == Some(GLOBAL),
                false,
                || session::send(Message::Proxy(Request::Delay(GLOBAL.into()))),
            )
            .into_element(),
            compact(t().common.refresh, !s.yaml.is_empty(), || {
                refresh(Page::Proxy)
            })
            .into_element(),
            compact(
                t().custom.new_group,
                !s.yaml.is_empty() && !s.library.busy,
                move || custom::new_group(i),
            )
            .into_element(),
        ]));
    let order = i.node_sort.get();
    let prefs = s.prefs;
    let options = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_x(px(12.))
        .gap_y(px(8.))
        .child(labeled(
            gt.sort,
            options_bar(
                [gt.sort_original, gt.sort_delay, gt.sort_name]
                    .into_iter()
                    .enumerate()
                    .map(|(k, label)| (label.to_owned(), k)),
                order,
                true,
                move |k| i.node_sort.set(k),
            ),
        ))
        .child(labeled(
            gt.probe_target,
            options_bar(
                crate::proxy::ProbeTarget::ALL.map(|t| (t.label().to_owned(), t)),
                prefs.probe_target,
                !s.testing(),
                move |t| {
                    let ms = session::status().prefs.probe_timeout_ms;
                    session::send(Message::Set(Change::Probe(t, ms)))
                },
            ),
        ))
        .child(labeled(
            gt.timeout,
            options_bar(
                crate::proxy::PROBE_TIMEOUTS.map(|ms| (format!("{} s", f32::from(ms) / 1000.), ms)),
                prefs.probe_timeout_ms,
                !s.testing(),
                move |ms| {
                    let target = session::status().prefs.probe_target;
                    session::send(Message::Set(Change::Probe(target, ms)))
                },
            ),
        ));
    let mut out = view().gap_4().child(toolbar(
        view().gap_3().child(tools).child(divider()).child(options),
    ));
    if s.yaml.is_empty() {
        return out.child(empty(page, gt.empty));
    }
    if let Some(e) = session::error() {
        let banner = if session::groups_stale() {
            t().groups.stale(e)
        } else {
            e
        };
        out = out.child(
            view()
                .px_3()
                .py_2()
                .rounded(px(CONTROL_RADIUS))
                .bg(rgba((danger_color() << 8) | 22))
                .child(warning(banner)),
        );
    }
    if !running {
        out = out.child(empty(page, gt.preview));
    }
    data.groups.retain(|g| g.shown(mode));
    if data.groups.is_empty() && !data.nodes.is_empty() {
        data.groups.push(crate::proxy::Group {
            name: gt.all_nodes.into(),
            kind: gt.all_kind.into(),
            members: data.nodes.keys().cloned().collect(),
            ..Default::default()
        });
    }

    let sources = running.then(providers_card);
    out.child(
        view()
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let count = columns(frame.size.width.0);
                if i.columns.get_untracked() != count {
                    i.columns.set(count);
                }
            })
            .child(dynamic(move || {
                let mine = custom::group_names();
                let cols = i.columns.get();
                let q = f.query.get().trim().to_lowercase();
                let flips = i.flips.get();
                let all = i.more.get();
                let mut list = view().gap_3();
                let mut found = false;
                for (idx, g) in data.groups.iter().enumerate() {
                    let matching = g.name.to_lowercase().contains(&q);
                    let mut members: Vec<_> = g
                        .members
                        .iter()
                        .filter(|n| {
                            matching
                                || n.to_lowercase().contains(&q)
                                || data
                                    .nodes
                                    .get(*n)
                                    .is_some_and(|v| v.kind.to_lowercase().contains(&q))
                        })
                        .collect();
                    if !matching && members.is_empty() {
                        continue;
                    }
                    sort_members(&mut members, &data.nodes, order);
                    found = true;
                    let open =
                        !q.is_empty() || ((idx < 2 || g.name == GLOBAL) ^ flips.contains(&g.name));
                    let name = g.name.clone();
                    let now_flag =
                        node_flag(&g.now, data.nodes.get(&g.now).map(|v| v.kind.as_str()));
                    let caption = |value: String| {
                        text(value)
                            .text_color(rgb(muted()))
                            .text_size(px(TEXT_CAPTION))
                            .number_of_lines(1)
                    };
                    let desc = match (&now_flag, g.now.is_empty()) {
                        (_, true) => view().flex_1().child(caption(g.kind.clone())),
                        (Some(flag), _) => view()
                            .flex_1()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(caption(format!("{}  ·", g.kind)))
                            .child(emoji(flag.clone(), TEXT_CAPTION))
                            .child(caption(without_flag(&g.now).to_owned()).flex_1()),
                        (None, _) => view()
                            .flex_1()
                            .child(caption(format!("{}  ·  {}", g.kind, g.now))),
                    };
                    let mut head = view().flex_row().gap_2().items_center().child(
                        button()
                            .flex_row()
                            .flex_1()
                            .items_center()
                            .gap_2()
                            .h(px(32.))
                            .rounded(px(CONTROL_RADIUS))
                            .cursor_pointer()
                            .hover(|v| v.bg(rgb(hover_fill())))
                            .on_press(move || {
                                animate_next(true);
                                toggle(i.flips, &name);
                                f.query.set(String::new());
                            })
                            .child(chevron(open))
                            .child(
                                text(g.name.clone())
                                    .number_of_lines(1)
                                    .max_w(px(240.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(TEXT_BODY)),
                            )
                            .child(status_badge(members.len().to_string(), muted(), false))
                            .when(mine.contains(&g.name), |v| {
                                v.child(status_badge(t().rules.custom.into(), accent(), false))
                            })
                            .child(desc),
                    );
                    let can = running && !g.members.is_empty() && g.kind != gt.all_kind;
                    if can {
                        let id = g.name.clone();
                        let fixed = g.fixed;
                        head = head.child(task_action(
                            if fixed { gt.unpin } else { gt.test_delay },
                            !s.testing(),
                            !fixed && s.delay_group.as_ref() == Some(&id),
                            false,
                            move || {
                                session::send(Message::Proxy(if fixed {
                                    Request::Unpin(id.clone())
                                } else {
                                    Request::Delay(id.clone())
                                }))
                            },
                        ));
                    }
                    let mut tile = view()
                        .bg(rgb(surface()))
                        .border_1()
                        .border_color(rgb(edge()))
                        .rounded(px(CARD_RADIUS))
                        .gap_3()
                        .p_4()
                        .child(head);
                    if open {
                        let more = members.len() > cols * 10;
                        let expanded = all.contains(&g.name);
                        if !expanded {
                            members.truncate(cols * 10);
                        }
                        if members.is_empty() {
                            tile = tile.child(subtle(gt.no_nodes));
                        }
                        for chunk in members.chunks(cols) {
                            let mut row = view().flex_row().gap_2();
                            for n in chunk {
                                row = row.child(node(g, n, &data, running, &s));
                            }
                            for _ in chunk.len()..cols {
                                row = row.child(view().flex_1());
                            }
                            tile = tile.child(row);
                        }
                        if more {
                            let name = g.name.clone();
                            tile = tile.child(compact(
                                if expanded { gt.collapse } else { gt.expand },
                                true,
                                move || {
                                    animate_next(true);
                                    toggle(i.more, &name)
                                },
                            ));
                        }
                    }
                    list = list.child(tile);
                }
                list.when(!found, |v| {
                    v.child(card(subtle(if q.is_empty() {
                        gt.none
                    } else {
                        gt.no_match
                    })))
                })
            })),
    )
    .when_some(sources, |v, c| v.child(c))
    .child(custom::groups_card(i))
}

fn providers_card() -> AnyElement {
    use crate::proxy::ProviderKind;
    let gt = &t().groups;
    let Some(list) = session::providers() else {
        return card(subtle(gt.providers_loading)).into_element();
    };
    if list.is_empty() {
        return view().into_element();
    }
    let busy = session::provider_busy();
    let mut body = view().gap_2().child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(title(gt.providers))
            .child(view().flex_1())
            .child(compact(
                gt.reload,
                busy.is_none(),
                session::reload_providers,
            )),
    );
    for p in list {
        let kind = match p.kind {
            ProviderKind::Proxy => gt.proxy_provider,
            ProviderKind::Rule => gt.rule_provider,
        };
        let count = match p.kind {
            ProviderKind::Proxy => gt.node_count(p.count),
            ProviderKind::Rule => gt.rule_count(p.count),
        };
        let updated = if p.updated.is_empty() {
            gt.not_downloaded.to_owned()
        } else {
            gt.updated(&p.updated)
        };
        let updating = busy.as_deref() == Some(p.name.as_str());
        let remote = p.vehicle == "HTTP";
        let (k, name) = (p.kind, p.name.clone());
        body = body.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .py_1()
                .child(status_badge(kind.into(), muted(), false))
                .child(text(p.name).number_of_lines(1).flex_1())
                .child(subtle(format!("{count}  ·  {updated}")))
                .when(remote, |v| {
                    v.child(task_action(
                        t().common.update,
                        busy.is_none(),
                        updating,
                        false,
                        move || session::update_provider(k, name.clone()),
                    ))
                }),
        );
    }
    card(body).into_element()
}

fn node(
    g: &Group,
    n: &str,
    data: &Snapshot,
    running: bool,
    status: &crate::service::Status,
) -> impl IntoElement {
    let can_test = running && !status.testing();
    let busy = status.delay_node.as_deref() == Some(n);
    let meta = data.nodes.get(n);
    let kind = meta.map_or(n, |v| v.kind.as_str());
    let label = if meta.is_some_and(|v| v.udp) {
        format!("{kind} · UDP")
    } else {
        kind.to_string()
    };
    let ms = meta.and_then(|v| v.delay);
    let color = ms.map(latency).unwrap_or_else(muted);
    let mut bars = view().flex_row().items_end().gap(px(2.));
    for j in 0..4 {
        bars = bars.child(
            view()
                .w(px(3.))
                .h(px(4. + j as f32 * 2.5))
                .rounded(px(1.))
                .bg(rgb(if j < strength(ms) { color } else { edge() })),
        );
    }
    let selected = g.now == n;
    let group = g.name.clone();
    let id = n.to_string();
    let enabled = running && g.selectable();
    let flag = node_flag(n, meta.map(|v| v.kind.as_str()));
    let shown = if flag.is_some() { without_flag(n) } else { n };
    let mut top = view()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .when_some(flag, |v, flag| v.child(emoji(flag, TEXT_BODY)))
        .child(
            text(shown.to_string())
                .text_size(px(TEXT_SMALL))
                .font_weight(FontWeight::BOLD)
                .number_of_lines(1)
                .flex_1(),
        );
    if selected {
        top = top.child(
            view()
                .w(px(15.))
                .h(px(15.))
                .rounded(px(CHIP_RADIUS))
                .items_center()
                .justify_center()
                .bg(rgb(accent()))
                .child(
                    text(if g.fixed { "◆" } else { "✓" })
                        .text_color(rgb(tone(0x13294b, 0xffffff)))
                        .text_size(px(TEXT_CAPTION)),
                ),
        );
    }
    let bottom = view().flex_row().gap_1().items_center().child(
        text(label)
            .text_color(rgb(muted()))
            .text_size(px(TEXT_CAPTION))
            .flex_1()
            .number_of_lines(1),
    );
    let probe = n.to_owned();
    let test = button()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(32.))
        .px_2()
        .rounded(px(CHIP_RADIUS))
        .disabled(!can_test)
        .when(can_test, interactive)
        .on_press(move || session::send(Message::Proxy(Request::NodeDelay(probe.clone()))))
        .when(!busy, |b| b.child(bars))
        .when(busy, |b| {
            b.child(
                svg(nsh_core::element::ImageSrc::svg_markup(include_str!(
                    "../../../assets/ui/loader-circle.svg"
                )))
                .w(px(15.))
                .h(px(15.))
                .text_color(rgb(accent()))
                .animate_spin(),
            )
        })
        .child(
            text(match ms {
                None => "—".into(),
                Some(0) => t().probes.timeout.into(),
                Some(t) => format!("{t} ms"),
            })
            .text_size(px(TEXT_CAPTION))
            .text_color(rgb(color)),
        );
    view()
        .flex_1()
        .flex_row()
        .items_center()
        .h(px(62.))
        .px_1()
        .rounded(px(SUBCARD_RADIUS))
        .border_1()
        .bg(rgb(if selected {
            selected_fill()
        } else {
            surface_alt()
        }))
        .border_color(rgb(if selected { selected_edge() } else { edge() }))
        .child(
            button()
                .flex_1()
                .flex_col()
                .h(px(60.))
                .justify_center()
                .gap_1()
                .px_2()
                .rounded(px(CONTROL_RADIUS))
                .text_color(rgb(ink()))
                .disabled(!enabled)
                .when(enabled, interactive)
                .on_press(move || {
                    session::send(Message::Proxy(Request::Select(group.clone(), id.clone())))
                })
                .child(top)
                .child(bottom),
        )
        .child(test)
}

#[test]
fn compact_rows_and_delay_boundaries() {
    assert_eq!([520., 750., 1330.].map(columns), [2, 4, 7]);
    assert_eq!(
        [0, 99, 100, 299, 300, 500, 501].map(|v| strength(Some(v))),
        [0, 4, 3, 3, 2, 2, 1]
    );
    assert_eq!(strength(None), 0);
}

#[test]
fn delay_order_puts_timeouts_and_untested_last() {
    let node = |delay| crate::proxy::Node {
        delay,
        ..Default::default()
    };
    let nodes: std::collections::BTreeMap<String, _> = [
        ("a", node(None)),
        ("b", node(Some(0))),
        ("c", node(Some(300))),
        ("D", node(Some(80))),
        ("e", node(Some(300))),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let names: Vec<String> = ["a", "b", "c", "D", "e"].map(str::to_owned).into();
    let mut members: Vec<&String> = names.iter().collect();
    sort_members(&mut members, &nodes, 1);
    assert_eq!(members, ["D", "c", "e", "b", "a"]);
    sort_members(&mut members, &nodes, 2);
    assert_eq!(members, ["a", "b", "c", "D", "e"]);
}
