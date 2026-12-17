use super::*;
use crate::proxy::{Group, Request, Snapshot};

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
fn toggle(set: Signal<std::collections::HashSet<String>>, key: &str) {
    let mut values = set.get_untracked();
    if !values.remove(key) {
        values.insert(key.to_owned());
    }
    set.set(values);
}
pub(in crate::ui) fn proxies(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let running = s.phase == "running";
    let mut data = session::groups().unwrap_or_default();
    let mode = if running { &s.mode } else { &data.mode };
    let mut modes = view()
        .flex_row()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(15.))
        .bg(rgb(control()))
        .items_center();
    for (label, m) in [("规则", "rule"), ("全局", "global"), ("直连", "direct")] {
        modes = modes.child(
            action(label, running, move || {
                session::send(Message::Proxy(Request::Mode(m.into())))
            })
            .px_3()
            .h(px(30.))
            .rounded(px(12.))
            .when(mode == m, selected_button),
        );
    }
    let f = i.proxy;
    let sorted = f.tab.get() == 1;
    let tools = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(modes)
        .child(f.search("搜索代理组或节点"))
        .child(dynamic(move || {
            view().when(!f.query.get().is_empty(), |v| {
                v.child(
                    action("清空", true, move || f.query.set(String::new()))
                        .px_2()
                        .h(px(36.)),
                )
            })
        }))
        .child(
            action("按延迟", true, move || f.tab.set(usize::from(!sorted)))
                .h(px(36.))
                .px_3()
                .when(sorted, selected_button),
        )
        .child(
            action("刷新", !s.yaml.is_empty(), || refresh(Page::Proxy))
                .h(px(36.))
                .px_3(),
        );
    let mut out = view().gap_3().child(tools);
    if s.yaml.is_empty() {
        return out.child(empty(page, "导入订阅后查看节点和代理组。"));
    }
    if let Some(e) = session::error() {
        out = out.child(warning(e));
    }
    if !running {
        out = out.child(empty(page, "当前为配置预览，启动后可切换节点和测速。"));
    }
    data.groups
        .retain(|g| g.name != "GLOBAL" || mode == "global");
    if data.groups.is_empty() && !data.nodes.is_empty() {
        data.groups.push(crate::proxy::Group {
            name: "全部节点".into(),
            kind: "订阅".into(),
            members: data.nodes.keys().cloned().collect(),
            ..Default::default()
        });
    }

    let report = s.bandwidth;
    if running && (report.running || !report.message.is_empty()) {
        out = out.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(subtle(report.message.clone()))
                .child(view().flex_1())
                .when(report.running, |v| {
                    v.child(action("取消测速", true, || {
                        session::send(Message::Bandwidth(None))
                    }))
                }),
        );
    }
    out.child(
        view()
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let count = columns(frame.size.width.0);
                if i.columns.get_untracked() != count {
                    i.columns.set(count);
                }
            })
            .child(dynamic(move || {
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
                    found = true;
                    let open = !q.is_empty()
                        || ((idx < 2 || g.name == "GLOBAL") ^ flips.contains(&g.name));
                    let name = g.name.clone();
                    let desc = if g.now.is_empty() {
                        g.kind.clone()
                    } else {
                        format!("{}  ·  {}", g.kind, g.now)
                    };
                    let mut head = view().flex_row().gap_2().items_center().child(
                        button()
                            .flex_row()
                            .flex_1()
                            .items_center()
                            .gap_2()
                            .h(px(32.))
                            .rounded(px(10.))
                            .cursor_pointer()
                            .hover(|v| v.bg(rgb(tone(0x2b2c32, 0xf3f6fc))))
                            .on_press(move || {
                                toggle(i.flips, &name);
                                f.query.set(String::new());
                            })
                            .child(text(if open { "▾" } else { "▸" }).text_color(rgb(muted())))
                            .child(
                                text(g.name.clone())
                                    .number_of_lines(1)
                                    .max_w(px(144.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(15.))
                                    .tooltip(text(g.name.clone())),
                            )
                            .child(
                                view()
                                    .rounded(px(7.))
                                    .px_2()
                                    .py(px(2.))
                                    .bg(rgb(tone(0x34353c, 0xeef1f7)))
                                    .child(subtle(members.len().to_string())),
                            )
                            .child(
                                text(desc.clone())
                                    .flex_1()
                                    .text_color(rgb(muted()))
                                    .text_size(px(12.))
                                    .number_of_lines(1)
                                    .tooltip(text(desc)),
                            ),
                    );
                    let can = running && !g.members.is_empty() && g.kind != "订阅";
                    if can {
                        let id = g.name.clone();
                        let fixed = g.fixed;
                        head = head.child(
                            action(
                                if fixed { "恢复自动" } else { "测延迟" },
                                !report.running,
                                move || {
                                    session::send(Message::Proxy(if fixed {
                                        Request::Unpin(id.clone())
                                    } else {
                                        Request::Delay(id.clone())
                                    }))
                                },
                            )
                            .h(px(30.))
                            .px_3()
                            .rounded(px(12.))
                            .text_size(px(12.)),
                        );
                    }
                    let mut tile = view()
                        .bg(rgb(surface()))
                        .border_1()
                        .border_color(rgb(edge()))
                        .rounded(px(22.))
                        .gap_2()
                        .p_3()
                        .child(head);
                    if open {
                        if can && !report.running {
                            let mut controls = view()
                                .flex_row()
                                .items_center()
                                .flex_wrap()
                                .gap_2()
                                .child(subtle("GitHub 下载 · 每节点 4 MiB"))
                                .child(view().flex_1());
                            for (label, auto) in [("只测速", false), ("测速并选最快", true)]
                            {
                                if auto && !g.selectable() {
                                    continue;
                                }
                                let name = g.name.clone();
                                controls = controls.child(
                                    action(label, true, move || {
                                        session::send(Message::Bandwidth(Some((
                                            name.clone(),
                                            auto,
                                        ))))
                                    })
                                    .h(px(30.))
                                    .px_3()
                                    .rounded(px(12.))
                                    .text_size(px(12.))
                                    .when(auto, selected_button),
                                );
                            }
                            tile = tile.child(controls);
                        }
                        if sorted {
                            members.sort_by_key(|n| {
                                data.nodes
                                    .get(*n)
                                    .and_then(|n| n.delay)
                                    .filter(|x| *x > 0)
                                    .unwrap_or(u64::MAX)
                            });
                        }
                        let more = members.len() > cols * 10;
                        let expanded = all.contains(&g.name);
                        if !expanded {
                            members.truncate(cols * 10);
                        }
                        if members.is_empty() {
                            tile = tile.child(subtle("暂无节点"));
                        }
                        for chunk in members.chunks(cols) {
                            let mut row = view().flex_row().gap_2();
                            for n in chunk {
                                row = row.child(node(
                                    g,
                                    n,
                                    &data,
                                    running,
                                    report.rates.get(*n).copied(),
                                ));
                            }
                            for _ in chunk.len()..cols {
                                row = row.child(view().flex_1());
                            }
                            tile = tile.child(row);
                        }
                        if more {
                            let name = g.name.clone();
                            tile = tile.child(
                                action(
                                    if expanded {
                                        "收起更多"
                                    } else {
                                        "显示全部节点"
                                    },
                                    true,
                                    move || toggle(i.more, &name),
                                )
                                .h(px(30.)),
                            );
                        }
                    }
                    list = list.child(tile);
                }
                list.when(!found, |v| {
                    v.child(card(subtle(if q.is_empty() {
                        "当前配置没有可显示的代理组。"
                    } else {
                        "没有匹配的代理组或节点"
                    })))
                })
            })),
    )
}

fn node(g: &Group, n: &str, data: &Snapshot, running: bool, rate: Option<u64>) -> impl IntoElement {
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
    let mut top = view().flex_row().items_center().gap_1().child(
        text(n.to_string())
            .text_size(px(13.))
            .font_weight(FontWeight::BOLD)
            .number_of_lines(1)
            .flex_1(),
    );
    if let Some(r) = rate {
        top = top.child(
            text(crate::bandwidth::speed(r))
                .text_size(px(11.))
                .text_color(rgb(accent())),
        );
    }
    if selected {
        top = top.child(
            view()
                .w(px(15.))
                .h(px(15.))
                .rounded(px(8.))
                .items_center()
                .justify_center()
                .bg(rgb(accent()))
                .child(
                    text(if g.fixed { "◆" } else { "✓" })
                        .text_color(rgb(tone(0x13294b, 0xffffff)))
                        .text_size(px(11.)),
                ),
        );
    }
    let bottom = view()
        .flex_row()
        .gap_1()
        .items_center()
        .child(
            text(label)
                .text_color(rgb(muted()))
                .text_size(px(11.))
                .flex_1()
                .number_of_lines(1),
        )
        .child(bars)
        .child(
            text(match ms {
                None => "—".into(),
                Some(0) => "超时".into(),
                Some(t) => format!("{t} ms"),
            })
            .text_size(px(11.))
            .text_color(rgb(color)),
        );
    view().flex_1().child(
        button()
            .flex_col()
            .h(px(60.))
            .justify_center()
            .gap(px(3.))
            .px(px(11.))
            .rounded(px(15.))
            .border_1()
            .bg(rgb(if selected {
                tone(0x28364f, 0xe6efff)
            } else {
                tone(0x28292f, 0xf9faff)
            }))
            .border_color(rgb(if selected { accent() } else { edge() }))
            .text_color(rgb(ink()))
            .disabled(!enabled)
            .when(enabled, interactive)
            .on_press(move || {
                session::send(Message::Proxy(Request::Select(group.clone(), id.clone())))
            })
            .child(top)
            .child(bottom)
            .tooltip(text(n.to_string())),
    )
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
