use super::*;
use crate::proxy::{GLOBAL, Group, ProxyMode, Request, Snapshot};
use crate::ui::regions::{node_flag, node_region, region_flag, without_flag};

fn columns(width: f32) -> usize {
    ((width - 26. + 8.) / 180.).floor().max(1.) as usize
}
// Measured nodes first by delay, then timeouts, then untested. Ties keep profile order.
fn sort_members(
    members: &mut [&String],
    nodes: &std::collections::BTreeMap<String, crate::proxy::Node>,
    by_delay: bool,
) {
    if by_delay {
        members.sort_by_key(|n| match nodes.get(n.as_str()).and_then(|v| v.delay) {
            Some(t) if t > 0 => (0, t),
            Some(_) => (1, 0),
            None => (2, 0),
        });
    }
}
pub(super) fn options_bar<T: Copy + PartialEq + 'static>(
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
    let snapshot = session::groups().unwrap_or_default();
    let mode = if running { s.mode } else { snapshot.mode };
    let modes = mode_bar(mode, running);
    let f = i.proxy;
    let gt = &t().groups;

    let tools = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(modes)
        .child(view().flex_1())
        .child(button_group(vec![
            if s.delay_group.is_some() || s.delay_node.is_some() {
                compact(gt.cancel_delay, true, || {
                    session::send(Message::Proxy(Request::CancelDelay))
                })
                .into_element()
            } else {
                task_action(gt.test_delay, running && !s.testing(), false, false, || {
                    session::send(Message::Proxy(Request::Delay(GLOBAL.into())))
                })
                .into_element()
            },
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
            compact(
                t().custom.new_chain,
                !s.yaml.is_empty() && !s.library.busy,
                move || custom::new_chain(i),
            )
            .into_element(),
        ]))
        .child(probe_settings(i, &s));
    let search = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(f.search(gt.search))
        .child(dynamic(move || {
            view().when(!f.query.get().is_empty(), |v| {
                v.child(compact(t().common.clear, true, move || {
                    f.query.set(String::new())
                }))
            })
        }));
    let by_delay = i.node_sort.get() == 1;
    let hide = i.hide_timeouts.get();
    let only_fav = i.only_favorites.get();
    let fav_count = s.favorites.len();
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for (name, node) in &snapshot.nodes {
        if let Some(code) = node_region(name, Some(&node.kind)) {
            *counts.entry(code).or_default() += 1;
        }
    }
    let servers: usize = counts.values().sum();
    let mut regions: Vec<_> = counts.into_iter().collect();
    // Most nodes first; names that give no region go last.
    regions.sort_by_key(|(code, n)| (code.is_empty(), std::cmp::Reverse(*n)));
    let region = i
        .region
        .get()
        .filter(|r| regions.iter().any(|(code, _)| code == r));
    // A subscription can span dozens of regions, so they scroll sideways in one row
    // instead of wrapping into rows that push the nodes off screen.
    let mut places = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(chip(region.is_none(), move || i.region.set(None)).child(text(gt.all(servers))));
    if regions.len() > 1 {
        for (code, n) in regions {
            let active = region.as_deref() == Some(code.as_str());
            let flag = region_flag(&code);
            places = places.child(
                chip(active, move || {
                    i.region.set((!active).then(|| code.clone()))
                })
                .child(emoji(flag, TEXT_SMALL))
                .child(text(n.to_string())),
            );
        }
    }
    let chips = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            chip(by_delay, move || i.node_sort.set(usize::from(!by_delay)))
                .child(text(gt.sort_delay)),
        )
        .child(chip(hide, move || i.hide_timeouts.set(!hide)).child(text(gt.hide_timeouts)))
        .child(
            chip(only_fav, move || i.only_favorites.set(!only_fav))
                .child(text(gt.favorites(fav_count))),
        )
        .child(view().w(px(1.)).h(px(16.)).bg(edge()))
        .child(scroll().horizontal().flex_1().min_w(px(220.)).child(places));
    let mut out = view().gap_4().child(toolbar(
        view()
            .gap_3()
            .child(tools)
            .when(!s.yaml.is_empty(), |v| v.child(search))
            .when(!snapshot.nodes.is_empty(), |v| v.child(chips)),
    ));
    if s.yaml.is_empty() {
        return out.child(no_subscription(page));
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
                .bg(with_alpha(danger_color(), 22))
                .child(warning(banner)),
        );
    }
    if !running {
        out = out.child(empty(page, gt.preview));
    }
    let mut groups: Vec<_> = snapshot
        .groups
        .iter()
        .filter(|g| g.shown(mode))
        .cloned()
        .collect();
    if groups.is_empty() && !snapshot.nodes.is_empty() {
        groups.push(crate::proxy::Group {
            name: gt.all_nodes.into(),
            kind: gt.all_kind.into(),
            members: snapshot.nodes.keys().cloned().collect(),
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
                let chains = custom::chain_names();
                let cols = i.columns.get();
                let q = f.query.get().trim().to_lowercase();
                let flips = i.flips.get();
                let all = i.more.get();
                let mut list = view().gap_3();
                let mut found = false;
                for (idx, g) in groups.iter().enumerate() {
                    let matching = g.name.to_lowercase().contains(&q);
                    let filtering = hide || only_fav || region.is_some();
                    let mut members: Vec<_> = g
                        .members
                        .iter()
                        .filter(|n| {
                            let meta = snapshot.nodes.get(*n);
                            (matching
                                || n.to_lowercase().contains(&q)
                                || meta.is_some_and(|v| v.kind.to_lowercase().contains(&q)))
                                && !(hide && meta.and_then(|v| v.delay) == Some(0))
                                && (!only_fav || s.favorites.contains(*n))
                                && region.as_ref().is_none_or(|r| {
                                    node_region(n, meta.map(|v| v.kind.as_str())).as_ref()
                                        == Some(r)
                                })
                        })
                        .collect();
                    if members.is_empty() && (!matching || filtering) {
                        continue;
                    }
                    sort_members(&mut members, &snapshot.nodes, by_delay);
                    found = true;
                    let open = !q.is_empty()
                        || filtering
                        || ((idx < 2 || g.name == GLOBAL) ^ flips.contains(&g.name));
                    let name = g.name.clone();
                    let now_flag =
                        node_flag(&g.now, snapshot.nodes.get(&g.now).map(|v| v.kind.as_str()));
                    let caption = |value: String| {
                        text(value)
                            .text_color(muted())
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
                            .hover(|v| v.bg(hover_fill()))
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
                        .bg(surface())
                        .border_1()
                        .border_color(edge())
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
                                row = row.child(node(
                                    g,
                                    n,
                                    &snapshot,
                                    running,
                                    &s,
                                    chains.contains(n.as_str()),
                                ));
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
                    v.child(card(subtle(if q.is_empty() && !hide && region.is_none() {
                        gt.none
                    } else {
                        gt.no_match
                    })))
                })
            })),
    )
    .when_some(sources, |v, c| v.child(c))
    .child(custom::chains_card(i))
    .child(custom::groups_card(i))
}

/// A filter that is on or off, in the chip row under the search.
fn chip(active: bool, press: impl Fn() + 'static) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    button()
        .on_press(press)
        .flex_row()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(if active { selected_edge() } else { edge() })
        .bg(if active { selected_fill() } else { control() })
        .text_color(if active { accent() } else { ink() })
        .text_size(px(TEXT_SMALL))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .when(!active, move |b| b.hover(move |v| v.bg(hover)))
        .active(|v| v.opacity(PRESSED_OPACITY))
}

/// The test URL and timeout, which change rarely, in a panel off the toolbar.
fn probe_settings(i: Inputs, s: &crate::service::Status) -> impl IntoElement {
    let gt = &t().groups;
    let prefs = s.prefs;
    let hover = hover_fill();
    let section = |label: &'static str, control: AnyElement| {
        view()
            .gap_2()
            .child(text(label).text_size(px(TEXT_CAPTION)).text_color(muted()))
            .child(control)
    };
    nsh_base::popover()
        .open(Some(i.probe_open.get()))
        .on_open_change(move |e: &nsh_base::PopoverEvent| {
            if let nsh_base::PopoverEvent::OpenChange(open, _) = e {
                i.probe_open.set(*open);
            }
        })
        .align(Align::End)
        .offset(px(6.))
        .margin(px(8.))
        .trigger(
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(BTN_H))
                .px_3()
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(edge())
                .bg(control())
                .cursor_pointer()
                .hover(move |v| v.bg(hover))
                .child(
                    text(gt.probe_settings)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(chevron(true)),
        )
        .child(
            view()
                .gap_4()
                .p_4()
                .rounded(px(CARD_RADIUS))
                .bg(surface())
                .border_1()
                .border_color(edge())
                .shadow_lg()
                .child(section(
                    gt.probe_target,
                    segmented_bar(
                        crate::proxy::ProbeTarget::ALL
                            .into_iter()
                            .map(|target| {
                                segment_button_with_icon(
                                    target.label(),
                                    Some(icons::probe_mark(i, target, 16.)),
                                    prefs.probe_target == target,
                                    !s.testing(),
                                    move || {
                                        let ms = session::status().prefs.probe_timeout_ms;
                                        session::send(Message::Set(Change::Probe(target, ms)));
                                    },
                                )
                                .into_element()
                            })
                            .collect(),
                    )
                    .into_element(),
                ))
                .child(section(
                    gt.timeout,
                    options_bar(
                        crate::proxy::PROBE_TIMEOUTS
                            .map(|ms| (format!("{} s", f32::from(ms) / 1000.), ms)),
                        prefs.probe_timeout_ms,
                        !s.testing(),
                        move |ms| {
                            let target = session::status().prefs.probe_target;
                            session::send(Message::Set(Change::Probe(target, ms)))
                        },
                    )
                    .into_element(),
                )),
        )
}

fn no_subscription(page: Signal<Page>) -> impl IntoElement {
    let gt = &t().groups;
    card(
        view()
            .items_center()
            .gap_3()
            .py(px(48.))
            .child(icon_badge(Page::Files, accent(), ICON_BADGE_SIZE))
            .child(
                text(gt.empty_title)
                    .text_size(px(TEXT_TITLE))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                text(gt.empty)
                    .text_center()
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .child(action(t().common.import_subscription, true, move || {
                navigate(page, Page::Files)
            })),
    )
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
    for p in list.iter() {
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
                .child(text(p.name.clone()).number_of_lines(1).flex_1())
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
    is_chain: bool,
) -> impl IntoElement {
    let can_test = running && !status.testing();
    let busy = status.delay_node.as_deref() == Some(n);
    let meta = data.nodes.get(n);
    let kind = meta.map_or(n, |v| v.kind.as_str());
    let ms = meta.and_then(|v| v.delay);
    let color = ms.map(latency).unwrap_or_else(muted);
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
                .bg(accent())
                .child(symbol(
                    if g.fixed {
                        include_str!("../../../assets/ui/pin.svg")
                    } else {
                        include_str!("../../../assets/ui/check.svg")
                    },
                    12.,
                    tone(0x13294b, 0xffffff),
                )),
        );
    }
    let bottom = view()
        .flex_row()
        .gap_1()
        .items_center()
        .overflow_hidden()
        .child(tag(kind, muted()))
        .when(is_chain, |v| v.child(tag(t().custom.chain_tag, accent())))
        .when(meta.is_some_and(|v| v.udp), |v| {
            v.child(tag("UDP", muted()))
        })
        .when(is_chain && meta.is_some_and(|v| !v.udp), |v| {
            v.child(tag(t().custom.chain_no_udp, muted()))
        });
    let probe = n.to_owned();
    let fav_name = n.to_owned();
    let is_fav = status.favorites.contains(n);
    let fav = button()
        .w(px(24.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(CHIP_RADIUS))
        .cursor_pointer()
        .hover(|v| v.bg(hover_fill()))
        .accessibility_label(t().groups.favorite_toggle)
        .on_press(move || session::send(Message::Proxy(Request::ToggleFavorite(fav_name.clone()))))
        .child(
            text(if is_fav { "★" } else { "☆" })
                .text_size(px(TEXT_SMALL))
                .text_color(if is_fav { accent() } else { muted() }),
        );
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
        .when(busy, |b| {
            b.child(
                svg(nsh_core::element::ImageSrc::svg_markup(include_str!(
                    "../../../assets/ui/loader-circle.svg"
                )))
                .w(px(15.))
                .h(px(15.))
                .text_color(accent())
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
            .text_color(color),
        );
    view()
        .flex_1()
        .flex_row()
        .items_center()
        .h(px(62.))
        .px_1()
        .rounded(px(SUBCARD_RADIUS))
        .border_1()
        .bg(if selected {
            selected_fill()
        } else {
            surface_alt()
        })
        .border_color(if selected { selected_edge() } else { edge() })
        .child(
            button()
                .flex_1()
                .flex_col()
                .h(px(60.))
                .justify_center()
                .gap_1()
                .px_2()
                .rounded(px(CONTROL_RADIUS))
                .text_color(ink())
                .disabled(!enabled)
                .when(enabled, interactive)
                .on_press(move || {
                    session::send(Message::Proxy(Request::Select(group.clone(), id.clone())))
                })
                .child(top)
                .child(bottom),
        )
        .child(fav)
        .child(test)
}

#[test]
fn compact_rows() {
    assert_eq!([520., 750., 1330.].map(columns), [2, 4, 7]);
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
    sort_members(&mut members, &nodes, true);
    assert_eq!(members, ["D", "c", "e", "b", "a"]);
}
