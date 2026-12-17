use super::*;
use crate::connections::Flow;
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
    let running = session::status().phase == "running";
    let out = view().gap_3().child(
        view()
            .flex_row()
            .gap_2()
            .flex_wrap()
            .child(f.search("按进程、域名、IP 或链路搜索"))
            .child(action("刷新", running, || refresh(Page::Links))),
    );
    if !running {
        return out.child(empty(page, "启动代理后查看活动连接和实时速率。"));
    }

    let (order, desc) = i.sort.get();

    let mut sort = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .items_center()
        .child(subtle("排序"));
    for (k, label) in ["默认", "下载量", "上传量", "下载速度", "上传速度"]
        .iter()
        .enumerate()
    {
        let arrow = if k != order || k == 0 {
            ""
        } else if desc {
            " ↓"
        } else {
            " ↑"
        };
        sort = sort.child(
            action(&format!("{label}{arrow}"), true, move || {
                i.sort.set((k, k != order || !desc));
                f.page.set(0);
            })
            .when(k == order, selected_button),
        );
    }
    out.child(sort).child(dynamic(move || {
        let _ = i.flow_rev.get();
        let (mut flows, err) = session::flows();
        if order != 0 {
            flows.sort_by_key(|v| metric(v, order));
            if desc {
                flows.reverse();
            }
        }
        let q = f.query.get().trim().to_lowercase();
        let rows: Vec<_> = flows.iter().filter(|v| matches_flow(v, &q)).collect();
        let mut list = view().gap_3().child(f.pager(rows.len()));
        if let Some(e) = err {
            list = list.child(warning(e));
        }
        for flow in &rows[f.range(rows.len())] {
            let proc = flow.process.clone();
            let speed = |r: Option<u64>| r.map_or("—".into(), |n| format!("{}/s", bytes(n)));
            let info = format!("{}   {}   ·   {}", flow.network, flow.chain, flow.rule);
            list = list.child(
                view()
                    .gap_2()
                    .child(view().h(px(1.)).bg(rgb(edge())))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .items_center()
                            .child(
                                text(flow.host.clone())
                                    .flex_1()
                                    .number_of_lines(1)
                                    .tooltip(text(flow.host.clone())),
                            )
                            .child(subtle(format!(
                                "↓ {}   {}     ↑ {}   {}",
                                bytes(flow.down),
                                speed(flow.download_rate),
                                bytes(flow.up),
                                speed(flow.upload_rate)
                            )))
                            .when(!proc.is_empty(), |v| {
                                v.child(action(&proc.clone(), true, move || {
                                    i.process.set(proc.clone());
                                    i.site.set(false);
                                    i.target.set(String::new());
                                    navigate(page, Page::Rules);
                                }))
                            }),
                    )
                    .child(subtle(info)),
            );
        }
        card(list.when(rows.is_empty(), |v| v.child(subtle("暂无匹配的活动连接"))))
    }))
}
fn save(op: Operation) {
    session::send(Message::Subscription(op));
}
pub(in crate::ui) fn rules(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let f = i.rules;
    let mut out = view().gap_4();
    let Some(profile) = s.library.cards.iter().find(|v| v.active) else {
        return out.child(empty(
            page,
            "选择一份订阅后，可以查看原始规则并为应用和网站指定出口。",
        ));
    };
    let id = profile.id;
    let ready = !s.library.busy;
    let site = i.site.get();
    let routes = profile.routes.clone();
    let mut targets =
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(action("直连", true, move || {
                i.target.set("DIRECT".into())
            }));
    if let Some(data) = session::groups() {
        for g in data.groups.iter().filter(|g| g.name != "GLOBAL").take(6) {
            let name = g.name.clone();
            targets = targets.child(action(&g.name, true, move || i.target.set(name.clone())));
        }
    }
    let editor = view()
        .gap_3()
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(title("分流设置"))
                .child(view().flex_1())
                .child(
                    action("应用", true, move || {
                        i.site.set(false);
                        i.process.set(String::new());
                    })
                    .when(!site, selected_button),
                )
                .child(
                    action("网站", true, move || {
                        i.site.set(true);
                        i.process.set(String::new());
                    })
                    .when(site, selected_button),
                )
                .child(action("GitHub", true, move || {
                    i.site.set(true);
                    i.process.set("GitHub".into());
                })),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .flex_wrap()
                .child(field(
                    i.process,
                    if site {
                        "域名，例如 github.com"
                    } else {
                        "进程名，例如 Code.exe"
                    },
                ))
                .child(field(i.target, "DIRECT、节点或代理组名称"))
                .child(action("保存分流", ready, move || {
                    let mut name = i.process.get_untracked().trim().to_string();
                    let target = i.target.get_untracked().trim().to_string();
                    if name.is_empty() || target.is_empty() {
                        i.notice.set("请填写分流对象和目标".into());
                        return;
                    }
                    if site && name != crate::routing::GITHUB {
                        let Some(host) = crate::routing::domain(&name) else {
                            i.notice.set("请输入有效域名".into());
                            return;
                        };
                        name = host;
                    }
                    i.notice.set(String::new());
                    save(if site {
                        Operation::Site {
                            id,
                            host: name,
                            target: Some(target),
                        }
                    } else {
                        Operation::Route {
                            id,
                            process: name,
                            target: Some(target),
                        }
                    });
                })),
        )
        .child(targets)
        .when(!i.notice.get().is_empty(), |v| {
            v.child(warning(i.notice.get()))
        })
        .child(library::feedback());
    out = out.child(card(editor));
    if let Some(e) = session::error() {
        out = out.child(warning(e));
    }
    let rules = session::rules();
    let tab = f.tab.get();
    out.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(f.search("搜索进程、域名、规则或目标"))
            .child(f.tabs(&["全部", "订阅规则", "已自定义", "进程"])),
    )
    .child(dynamic(move || {
        let q = f.query.get().trim().to_lowercase();
        let mut list = view().gap_3();
        let mut rows = Vec::new();
        for (site, map) in [(false, &routes.apps), (true, &routes.sites)] {
            for (name, dest) in map {
                let label = format!(
                    "{}   {}  →  {dest}",
                    if site { "网站" } else { "应用" },
                    name
                );
                if tab != 1 && !(site && tab == 3) && label.to_lowercase().contains(&q) {
                    rows.push((label, None, Some((site, name.clone()))));
                }
            }
        }
        for rule in &rules {
            let dest = routes.target(rule);
            if tab == 2 && dest.is_none() || tab == 3 && rule.category != 1 {
                continue;
            }
            let label = format!(
                "{}  {}{}",
                rule.index,
                rule.line,
                dest.map_or(String::new(), |d| format!("  →  {d}"))
            );
            if label.to_lowercase().contains(&q) {
                rows.push((label, Some(rule), None));
            }
        }
        list = list.child(f.pager(rows.len()));
        for (label, rule, custom) in &rows[f.range(rows.len())] {
            let mut row = view().flex_row().gap_2().items_center().child(
                view().flex_1().child(
                    text(label.clone())
                        .number_of_lines(2)
                        .tooltip(text(label.clone())),
                ),
            );
            if let Some((website, name)) = custom.clone() {
                let dest = if website {
                    routes.sites[&name].clone()
                } else {
                    routes.apps[&name].clone()
                };
                let key = name.clone();
                row = row
                    .child(action("编辑", ready, move || {
                        i.site.set(website);
                        i.process.set(key.clone());
                        i.target.set(dest.clone());
                    }))
                    .child(action("移除", ready, move || {
                        save(if website {
                            Operation::Site {
                                id,
                                host: name.clone(),
                                target: None,
                            }
                        } else {
                            Operation::Route {
                                id,
                                process: name.clone(),
                                target: None,
                            }
                        })
                    }));
            } else if let Some(r) = rule {
                if let Some(proc) = r.process() {
                    let name = proc.to_owned();
                    row = row.child(action("应用分流", ready, move || {
                        i.site.set(false);
                        i.process.set(name.clone());
                    }));
                } else if r.retarget("DIRECT").is_some() {
                    let rule = (*r).clone();
                    row = row.child(action("使用上方目标", ready, move || {
                        let dest = i.target.get_untracked().trim().to_owned();
                        if dest.is_empty() {
                            i.notice.set("请先选择或填写上方目标".into());
                            return;
                        }
                        i.notice.set(String::new());
                        save(Operation::Retarget {
                            id,
                            rule: rule.clone(),
                            target: Some(dest),
                        });
                    }));
                    if routes.target(r).is_some() {
                        let rule = (*r).clone();
                        row = row.child(action("恢复", ready, move || {
                            save(Operation::Retarget {
                                id,
                                rule: rule.clone(),
                                target: None,
                            })
                        }));
                    }
                }
            }
            list = list.child(view().h(px(1.)).bg(rgb(edge()))).child(row);
        }
        card(list.when(rows.is_empty(), |v| v.child(subtle("没有匹配的规则"))))
    }))
}
pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    let f = i.logs;
    let events = session::events();
    let levels = ["全部", "INFO", "WARN", "ERROR"];
    let tab = f.tab.get();
    view()
        .gap_3()
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(f.search("搜索本次运行的服务事件"))
                .child(f.tabs(&levels))
                .child(action("清空", true, session::clear)),
        )
        .child(dynamic(move || {
            let q = f.query.get().trim().to_lowercase();
            let rows: Vec<_> = events
                .iter()
                .filter(|(_, level, msg)| {
                    (tab == 0 || levels[tab] == *level) && msg.to_lowercase().contains(&q)
                })
                .collect();
            let mut list = view().gap_3().child(f.pager(rows.len()));
            for (time, level, msg) in &rows[f.range(rows.len())] {
                let t = time % 86400;
                list = list.child(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(subtle(format!(
                            "{:02}:{:02}:{:02} UTC",
                            t / 3600,
                            t / 60 % 60,
                            t % 60
                        )))
                        .child(text(*level).w(px(60.)).text_color(rgb(match *level {
                            "ERROR" => latency(0),
                            "WARN" => latency(350),
                            _ => accent(),
                        })))
                        .child(text(msg.clone()).flex_1()),
                );
            }
            card(list.when(rows.is_empty(), |v| v.child(subtle("暂无匹配的服务事件"))))
        }))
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
