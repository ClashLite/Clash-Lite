use super::*;
use crate::connections::Flow;
/// A real speed takes its direction color; a missing one stays muted.
fn speed_color(value: Option<u64>, color: AdaptiveColor) -> AdaptiveColor {
    if value.is_some() { color } else { muted() }
}
fn metric(flow: &Flow, index: usize) -> u64 {
    match index {
        1 => flow.down,
        2 => flow.up,
        3 => flow.download_rate.unwrap_or_default(),
        4 => flow.upload_rate.unwrap_or_default(),
        _ => 0,
    }
}
fn matches_flow(flow: &Flow, q: &str) -> bool {
    [&flow.process, &flow.host, &flow.ip, &flow.chain, &flow.rule]
        .iter()
        .any(|v| v.to_lowercase().contains(q))
}
pub(in crate::ui) fn links(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let f = i.links;
    let running = session::status().phase == Phase::Running;
    let paused = signal(session::PAUSED.load(std::sync::atomic::Ordering::Relaxed));
    let tier = i.links_tier.get();
    let wide = tier & 1 != 0;
    let process_width = if tier & 2 != 0 { 100. } else { 138. };
    let metric_width = if wide { 88. } else { 82. };
    let counts = signal((0usize, 0usize));
    let closing_all = signal(false);
    let upload_color = upload_tint();
    let tools = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(f.search(t().links.search))
        .child(dynamic(move || {
            let current = paused.get();
            compact(
                if current {
                    t().links.resume
                } else {
                    t().links.pause
                },
                running,
                move || {
                    session::PAUSED.store(!current, std::sync::atomic::Ordering::Relaxed);
                    paused.set(!current);
                    if current {
                        i.link_rate.set(session::rate());
                        refresh(Page::Links)
                    }
                },
            )
        }))
        .child(dynamic(move || {
            if closing_all.get() {
                view()
                    .flex_row()
                    .gap_2()
                    .child(compact(t().common.cancel, true, move || {
                        closing_all.set(false)
                    }))
                    .child(danger_action(
                        t().links.confirm_close_all,
                        running,
                        move || {
                            closing_all.set(false);
                            session::send(Message::CloseConnections(None));
                        },
                    ))
            } else {
                view().child(compact(t().links.close_all, running, move || {
                    closing_all.set(true)
                }))
            }
        }));
    let summary = dynamic(move || {
        let l = &t().links;
        let (shown, total) = counts.get();
        let filtered = !f.query.get().trim().is_empty();
        let rate = i.link_rate.get();
        let speed = |v: Option<u64>| v.map_or("—".into(), |n| format!("{}/s", bytes(n)));
        let value = |s: String, color: AdaptiveColor| {
            text(s)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .into_element()
        };
        // Placeholders stay muted; only a real rate carries direction color.
        let down = rate.map(|r| r.down);
        let up = rate.map(|r| r.up);
        card(
            view()
                .flex_row()
                .child(crate::ui::dashboard::figure(
                    if filtered { l.matched } else { l.active },
                    value(
                        if filtered {
                            format!("{shown} / {total}")
                        } else {
                            total.to_string()
                        },
                        ink(),
                    ),
                ))
                .child(crate::ui::dashboard::figure(
                    l.down_speed,
                    value(speed(down), speed_color(down, accent())),
                ))
                .child(crate::ui::dashboard::figure(
                    l.up_speed,
                    value(speed(up), speed_color(up, upload_color)),
                )),
        )
    });
    let table_ref = element_ref();
    let details = i.flow_detail.get().map(|flow| {
        let close = move || i.flow_detail.set(None);
        popup(flow_detail(i, page, &flow, close), close)
    });
    view()
        .flex_1()
        .gap_4()
        .when_some(details, |v, popup| v.child(popup))
        .child(toolbar(view().gap_3().child(tools).child(summary)))
        .child(dynamic(move || {
            let q = f.query.get().trim().to_lowercase();
            let (order, desc) = i.sort.get();
            let data = signal_with(
                (Vec::<std::sync::Arc<Flow>>::new(), None::<String>, 0usize),
                nsh_core::element::reactive::SignalEquals::Never,
            );
            let filter = q.clone();
            effect(move || {
                let _ = i.flow_rev.get();
                let q = &filter;
                let (flows, error) = session::flows();
                let mut flows = flows.as_ref().clone();
                let total = flows.len();
                if !q.is_empty() {
                    flows.retain(|flow| matches_flow(flow, q));
                }
                if order != 0 {
                    flows.sort_by_key(|v| metric(v, order));
                    if desc {
                        flows.reverse();
                    }
                }
                counts.set((flows.len(), total));
                data.set((flows, error, total));
            });
            let header = |k: usize, name: &'static str| {
                let arrow = if desc { ARROW_DOWN } else { ARROW_UP };
                button()
                    .cursor_pointer()
                    .w(px(metric_width))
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
            let mut head = view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .bg(surface_alt())
                .h(px(36.))
                .child(view().w(px(process_width)).child(subtle(l.process)))
                .child(view().flex_1().child(subtle(l.host)))
                .child(
                    view()
                        .flex_1()
                        .child(subtle(if wide { l.chain } else { l.chain_rule })),
                );
            if wide {
                head = head
                    .child(view().flex_1().child(subtle(l.rule)))
                    .child(header(1, l.download))
                    .child(header(2, l.upload));
            }
            head = head
                .child(header(3, if wide { l.down_speed } else { l.down }))
                .child(header(4, if wide { l.up_speed } else { l.up }))
                .child(view().w(px(24.)));
            let table = view()
                .flex_1()
                .border_1()
                .border_color(edge())
                .rounded(px(CARD_RADIUS))
                .bg(surface())
                .overflow_hidden()
                .child(head);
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
                    dynamic(move || {
                        let Some(flow) = data.with(|d| d.0.get(at.index()).cloned()) else {
                            return view();
                        };
                        let detail = |content: View| {
                            let flow = flow.clone();
                            button()
                                .flex_1()
                                .cursor_pointer()
                                .accessibility_label(t().links.open_detail)
                                .on_press(move || i.flow_detail.set(Some(flow.clone())))
                                .child(content)
                        };
                        let proc = flow.process.clone();
                        let context = proc.clone();
                        let open = move || {
                            if !context.is_empty() {
                                i.edit_app(&context);
                                navigate(page, Page::Rules);
                            }
                        };
                        let cell = |s: &str| {
                            text(s.to_string())
                                .number_of_lines(1)
                                .text_size(px(TEXT_CAPTION))
                        };
                        let number =
                            |val: String| view().w(px(metric_width)).items_end().child(cell(&val));
                        let speed =
                            |r: Option<u64>| r.map_or("—".into(), |v| format!("{}/s", bytes(v)));
                        let on_click = open.clone();
                        let mut row = view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .h(px(if wide { 41. } else { 54. }))
                            .hover(|v| v.bg(hover_fill()))
                            .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| open())
                            .child(
                                button()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .w(px(process_width))
                                    .on_press(on_click)
                                    .when(!proc.is_empty(), |v| v.cursor_pointer())
                                    .child(icons::mark(i, &proc, &flow.path, "", 19.))
                                    .child(
                                        cell(if proc.is_empty() { "—" } else { &proc }).flex_1(),
                                    ),
                            )
                            .child(detail(view().child(cell(&flow.host)).when(!wide, |v| {
                                v.child(cell(&flow.network).text_color(muted()))
                            })))
                            .child(detail(
                                view()
                                    .child(cell(&flow.chain).text_color(
                                        if flow.chain == "DIRECT" {
                                            accent()
                                        } else {
                                            ink()
                                        },
                                    ))
                                    .when(!wide, |v| v.child(cell(&flow.rule).text_color(muted()))),
                            ));
                        if wide {
                            row = row
                                .child(view().flex_1().child(cell(&flow.rule)))
                                .child(number(bytes(flow.down)))
                                .child(number(bytes(flow.up)));
                        }
                        let (down_rate, up_rate) = (flow.download_rate, flow.upload_rate);
                        row = row
                            .child(
                                view()
                                    .child(
                                        number(speed(down_rate))
                                            .text_color(speed_color(down_rate, accent())),
                                    )
                                    .when(!wide, |v| v.child(number(bytes(flow.down)))),
                            )
                            .child(
                                view()
                                    .child(
                                        number(speed(up_rate))
                                            .text_color(speed_color(up_rate, upload_color)),
                                    )
                                    .when(!wide, |v| v.child(number(bytes(flow.up)))),
                            );
                        let id = flow.id.clone();
                        row = row.child(
                            button()
                                .cursor_pointer()
                                .w(px(24.))
                                .h(px(24.))
                                .items_center()
                                .justify_center()
                                .rounded(px(CHIP_RADIUS))
                                .hover(|v| v.bg(danger_soft()))
                                .accessibility_label(t().links.close)
                                .disabled(id.is_empty())
                                .on_press(move || {
                                    session::send(Message::CloseConnections(Some(id.clone())))
                                })
                                .child(symbol(WIN_CLOSE, 14., muted())),
                        );
                        view().child(divider()).child(row)
                    })
                })
                .element_ref(&table_ref)
                .scrollbar(true)
                .w_full()
                .flex_1();
                body = body.child(rows);
            }
            table.child(body.child(message))
        }))
}
/// Every field the core reports for one connection, as it was when opened.
fn flow_detail<F: Fn() + Copy + 'static>(
    i: Inputs,
    page: Signal<Page>,
    flow: &Flow,
    close: F,
) -> impl IntoElement + use<F> {
    let l = &t().links;
    let or_dash = |s: &str| {
        if s.is_empty() {
            "—".to_owned()
        } else {
            s.to_owned()
        }
    };
    let inbound = [flow.inbound.as_str(), flow.network.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let id = flow.id.clone();
    let host_domain = crate::routing::domain(
        flow.host
            .split_once(':')
            .map_or(flow.host.as_str(), |(h, _)| h),
    );
    let proc_name = (!flow.process.is_empty()).then(|| flow.process.clone());
    let mut actions: Vec<AnyElement> = Vec::new();
    if let Some(host) = host_domain {
        actions.push(
            action(l.rule_by_host, true, move || {
                i.rules_view.set(0);
                i.edit_site(&host);
                close();
                navigate(page, Page::Rules);
            })
            .into_element(),
        );
    }
    if let Some(proc_name) = proc_name {
        actions.push(
            action(l.rule_by_process, true, move || {
                i.rules_view.set(0);
                i.edit_app(&proc_name);
                close();
                navigate(page, Page::Rules);
            })
            .into_element(),
        );
    }
    actions.push(
        danger_action(l.close, !id.is_empty(), move || {
            session::send(Message::CloseConnections(Some(id.clone())));
            close();
        })
        .into_element(),
    );
    view()
        .gap_2()
        .child(title(l.detail_title))
        .child(info_row(l.process, or_dash(&flow.process), false))
        .child(info_row(l.path, or_dash(&flow.path), true))
        .child(info_row(l.host, or_dash(&flow.host), true))
        .child(info_row(l.ip, or_dash(&flow.ip), true))
        .child(info_row(l.source, or_dash(&flow.source), true))
        .child(info_row(l.inbound, or_dash(&inbound), true))
        .child(info_row(l.chain, or_dash(&flow.chain), true))
        .child(info_row(l.rule, or_dash(&flow.rule), true))
        .child(info_row(l.download, bytes(flow.down), true))
        .child(info_row(l.upload, bytes(flow.up), true))
        .child(info_row(l.started, or_dash(&flow.start), true))
        .child(dialog_footer(actions))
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
fn missing_speed_uses_muted_color() {
    assert_eq!(speed_color(None, accent()), muted());
    assert_eq!(speed_color(Some(0), accent()), accent());
    assert_eq!(speed_color(Some(25), upload_tint()), upload_tint());
}
