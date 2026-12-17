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
    let paused = session::PAUSED.load(std::sync::atomic::Ordering::Relaxed);
    let width = i.layout.get();
    let wide = width >= 1010;
    let process_width = if width < 670 { 100. } else { 138. };
    let metric_width = if wide { 88. } else { 82. };
    let total_label = signal(String::new());
    let mint = tone(0x53d9c1, 0x007865);
    let tools = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(
            text(move || total_label.get())
                .font_weight(FontWeight::BOLD)
                .text_size(px(15.)),
        )
        .child(f.search("搜索进程、域名或 IP"))
        .child(
            action(
                if paused {
                    "继续刷新"
                } else {
                    "暂停刷新"
                },
                running,
                move || {
                    session::PAUSED.store(!paused, std::sync::atomic::Ordering::Relaxed);
                    if paused {
                        refresh(Page::Links)
                    }
                    session::poke();
                },
            )
            .h(px(32.))
            .px_3(),
        )
        .when(width >= 620, |v| {
            v.child(dynamic(move || {
                let _ = i.flow_rev.get();
                let rate = session::status().rate;
                let speed = |v: Option<u64>| v.map_or("—".into(), |n| format!("{}/s", bytes(n)));
                view()
                    .flex_row()
                    .gap_2()
                    .text_size(px(13.))
                    .child(
                        text(format!("↓ {}", speed(rate.as_ref().map(|r| r.down))))
                            .text_color(rgb(accent())),
                    )
                    .child(
                        text(format!("↑ {}", speed(rate.as_ref().map(|r| r.up))))
                            .text_color(rgb(mint)),
                    )
            }))
        });
    let table_ref = element_ref();
    view().flex_1().gap_3().child(tools).child(dynamic(move || {
        let q = f.query.get().trim().to_lowercase();
        let (order, desc) = i.sort.get();
        let data = signal_with(
            (Vec::<Flow>::new(), None::<String>, 0usize),
            nsh_core::element::reactive::SignalEquals::Never,
        );
        let filter = q.clone();
        effect(move || {
            let _ = i.flow_rev.get();
            let q = &filter;
            let (mut flows, error) = session::flows();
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
            total_label.set(if q.is_empty() {
                format!("活动连接   {total}")
            } else {
                format!("匹配   {} / {total}", flows.len())
            });
            data.set((flows, error, total));
        });
        let header = |k: usize, name: &'static str| {
            let arrow = if k != order {
                ""
            } else if desc {
                " ↓"
            } else {
                " ↑"
            };
            button()
                .cursor_pointer()
                .w(px(metric_width))
                .items_end()
                .h(px(20.))
                .on_press(move || {
                    i.sort.set((k, order != k || !desc));
                    table_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                })
                .child(
                    text(format!("{name}{arrow}"))
                        .text_size(px(12.))
                        .text_color(rgb(if k == order { accent() } else { muted() })),
                )
        };
        let mut head = view()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(if wide { 36. } else { 44. }))
            .child(view().w(px(process_width)).child(subtle("进程")))
            .child(view().flex_1().child(subtle("目标主机")))
            .child(
                view()
                    .flex_1()
                    .child(subtle(if wide { "链路" } else { "链路 / 规则" })),
            );
        if wide {
            head = head
                .child(view().flex_1().child(subtle("规则")))
                .child(header(1, "下载量"))
                .child(header(2, "上传量"));
        }
        head = head
            .child(
                view()
                    .child(header(3, "下载速度"))
                    .when(!wide, |v| v.child(header(1, "下载量"))),
            )
            .child(
                view()
                    .child(header(4, "上传速度"))
                    .when(!wide, |v| v.child(header(2, "上传量"))),
            );
        let mut table = view()
            .flex_1()
            .p_2()
            .border_1()
            .border_color(rgb(edge()))
            .rounded(px(24.))
            .bg(rgb(surface()))
            .overflow_hidden()
            .child(head);
        table = table.child(dynamic(move || {
            data.with(|(flows, error, total)| {
                let mut message = view();
                if !running || flows.is_empty() {
                    let reason = if !running {
                        "启动服务后可查看经过 Clash Lite 的连接。"
                    } else if let Some(e) = error.as_deref() {
                        e
                    } else if *total > 0 {
                        "没有匹配的连接"
                    } else {
                        "暂无活动连接"
                    };
                    message = message.child(view().p_4().child(subtle(reason.to_string())));
                }
                message
            })
        }));
        let count = move || data.with(|d| d.0.len());
        if running {
            let rows = nsh_core::element::list(count, move |at| {
                dynamic(move || {
                    let Some(flow) = data.with(|d| d.0.get(at.index()).cloned()) else {
                        return view();
                    };
                    let proc = flow.process.clone();
                    let context = proc.clone();
                    let open = move || {
                        if !context.is_empty() {
                            i.edit_app(&context);
                            navigate(page, Page::Rules);
                        }
                    };
                    let details = format!(
                        "{}  →  {}  {}\n链路  {}\n规则  {}\n下载 {} · 上传 {}\n{}",
                        proc,
                        flow.host,
                        flow.ip,
                        flow.chain,
                        flow.rule,
                        bytes(flow.down),
                        bytes(flow.up),
                        if proc.is_empty() {
                            "当前连接无法设置应用分流"
                        } else {
                            "右键设置应用分流"
                        }
                    );
                    let cell = |s: &str| text(s.to_string()).number_of_lines(1).text_size(px(12.));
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
                        .hover(|v| v.bg(rgb(tone(0x252b39, 0xeef4ff))))
                        .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| open())
                        .tooltip(text(details))
                        .child(
                            button()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .w(px(process_width))
                                .on_press(on_click)
                                .when(!proc.is_empty(), |v| v.cursor_pointer())
                                .child(icons::mark(i, &proc, &flow.path, "", 19.))
                                .child(cell(if proc.is_empty() { "—" } else { &proc }).flex_1()),
                        )
                        .child(
                            view()
                                .flex_1()
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_1()
                                        .items_center()
                                        .when_some(site_icons::lookup(&flow.host), |v, src| {
                                            v.child(
                                                view()
                                                    .rounded(px(4.))
                                                    .bg(rgb(0xffffff))
                                                    .p(px(2.))
                                                    .child(image(src).w(px(13.)).h(px(13.))),
                                            )
                                        })
                                        .child(cell(&flow.host).flex_1()),
                                )
                                .when(!wide, |v| {
                                    v.child(cell(&flow.network).text_color(rgb(muted())))
                                }),
                        )
                        .child(
                            view()
                                .flex_1()
                                .child(cell(&flow.chain).text_color(rgb(
                                    if flow.chain == "DIRECT" { mint } else { ink() },
                                )))
                                .when(!wide, |v| {
                                    v.child(cell(&flow.rule).text_color(rgb(muted())))
                                }),
                        );
                    if wide {
                        row = row
                            .child(view().flex_1().child(cell(&flow.rule)))
                            .child(number(bytes(flow.down)))
                            .child(number(bytes(flow.up)));
                    }
                    row = row
                        .child(
                            view()
                                .child(number(speed(flow.download_rate)).text_color(rgb(accent())))
                                .when(!wide, |v| v.child(number(bytes(flow.down)))),
                        )
                        .child(
                            view()
                                .child(number(speed(flow.upload_rate)).text_color(rgb(mint)))
                                .when(!wide, |v| v.child(number(bytes(flow.up)))),
                        );
                    view().child(view().h(px(1.)).bg(rgb(edge()))).child(row)
                })
            })
            .element_ref(&table_ref)
            .scrollbar(true)
            .w_full()
            .flex_1();
            table = table.child(rows);
        }
        table
    }))
}
impl Inputs {
    fn edit_app(self, exe: &str) {
        self.retarget.set(None);
        self.site.set(false);
        self.process.set(exe.to_owned());
        self.target.set(String::new());
        self.notice.set(String::new());
        self.route_open.set(true);
    }
}
fn app_row(i: Inputs, app: &apps::Application) -> impl IntoElement {
    let exe = app.exe.clone();
    view()
        .flex_row()
        .gap_2()
        .items_center()
        .child(icons::mark(i, &exe, &app.shortcut, "", 20.))
        .child(
            text(format!("{}  {}", app.label, exe))
                .flex_1()
                .number_of_lines(1),
        )
        .child(subtle(if app.running {
            "运行中"
        } else {
            "已安装"
        }))
        .child(action("设置分流", true, move || {
            i.edit_app(&exe);
            i.site.set(false);
            i.target.set(String::new());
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
    let mut choices = vec![
        nsh_base::SelectItem::new("DIRECT", "直连 · DIRECT"),
        nsh_base::SelectItem::new("REJECT", "拒绝 · REJECT"),
    ];
    if let Some(data) = session::groups() {
        for (name, node) in data.nodes {
            if !matches!(name.as_str(), "GLOBAL" | "DIRECT" | "REJECT") {
                choices.push(nsh_base::SelectItem::new(name.clone(), name).group(node.kind));
            }
        }
    }
    let targets = nsh_base::select()
        .items(choices)
        .searchable(true)
        .placeholder("搜索节点或代理组")
        .value(move || {
            let target = i.target.get();
            (!target.is_empty()).then(|| SharedString::from(target))
        })
        .on_change(move |v: &Option<SharedString>| {
            i.target.set(v.as_deref().unwrap_or_default().to_string())
        });
    let editing = i.retarget.get();
    let editor = view()
        .gap_3()
        .when_some(editing.clone(), |v, rule| {
            v.child(title("指定规则目标")).child(subtle(rule.line))
        })
        .when(editing.is_none(), |v| {
            v.child(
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
        })
        .child(
            view()
                .flex_row()
                .gap_2()
                .flex_wrap()
                .when(editing.is_none(), |v| {
                    v.child(field(
                        i.process,
                        if site {
                            "域名，例如 github.com"
                        } else {
                            "进程名，例如 Code.exe"
                        },
                    ))
                })
                .child(field(i.target, "DIRECT、节点或代理组名称"))
                .child(action("保存分流", ready, move || {
                    let mut name = i.process.get_untracked().trim().to_string();
                    let target = i.target.get_untracked().trim().to_string();
                    if let Some(rule) = i.retarget.get_untracked() {
                        if rule.retarget(&target).is_none() || target.is_empty() {
                            i.notice.set("请选择有效目标".into());
                            return;
                        }
                        save(Operation::Retarget {
                            id,
                            rule,
                            target: Some(target),
                        });
                        i.route_open.set(false);
                        i.retarget.set(None);
                        return;
                    }
                    if name.is_empty() || target.is_empty() {
                        i.notice.set("请填写分流对象和目标".into());
                        return;
                    }
                    if !site && crate::routing::validate_process(&name).is_err() {
                        i.notice.set("请填写有效的进程文件名".into());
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
                    i.route_open.set(false);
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
        .child(subtle(
            "应用规则优先于网站规则，网站规则优先于订阅。保存后会重启运行中的代理。",
        ))
        .when(site, |v| {
            v.child(subtle(
                "GitHub 预设包含主站、Release 下载、静态资源及 ghcr.io。",
            ))
        })
        .when(!i.notice.get().is_empty(), |v| {
            v.child(warning(i.notice.get()))
        })
        .child(library::feedback());
    let rules = session::rules();
    let tab = f.tab.get();
    let labels = ["全部", "订阅已有", "未设置", "自定义"];
    let count = routes.apps.len() + routes.sites.len() + routes.overrides.len();
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(title("应用与网站分流"))
        .child(
            action("＋", ready, move || {
                let q = f.query.get_untracked();
                i.edit_app(q.trim());
                i.site.set(
                    !q.trim().is_empty()
                        && !q.to_ascii_lowercase().ends_with(".exe")
                        && crate::routing::domain(&q).is_some(),
                );
            })
            .accessibility_label("添加分流")
            .h(px(28.))
            .px_2(),
        )
        .child(view().flex_1())
        .child(
            text(format!(
                "{}   ·   自定义 {count}   /   订阅 {}",
                profile.name,
                rules.len()
            ))
            .number_of_lines(1)
            .text_color(rgb(muted()))
            .text_size(px(12.)),
        );
    let filters = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(f.search("搜索进程、规则或输入网站域名"))
        .child(
            nsh_base::select()
                .items(
                    labels
                        .iter()
                        .map(|label| nsh_base::SelectItem::new(*label, *label))
                        .collect::<Vec<_>>(),
                )
                .value(Some(SharedString::from(labels[tab])))
                .w(px(118.))
                .on_change(move |v: &Option<SharedString>| {
                    if let Some(k) = labels.iter().position(|l| Some(*l) == v.as_deref()) {
                        f.tab.set(k);
                        f.page.set(0);
                    }
                }),
        )
        .child(
            action(
                if i.scanning.get() {
                    "读取中…"
                } else {
                    "刷新"
                },
                !i.scanning.get(),
                move || {
                    i.scan_apps();
                    refresh(Page::Rules);
                },
            )
            .h(px(34.))
            .px_3(),
        )
        .child(
            action("选择程序", ready, move || {
                run_task(i.owner, async move {
                    if let Ok(Some(path)) = file_dialog().title("选择应用程序").open_file().await
                        && let Some(name) = path.file_name().and_then(|s| s.to_str())
                    {
                        i.edit_app(name);
                    }
                });
            })
            .h(px(34.))
            .px_3(),
        );
    out = out
        .p_4()
        .rounded(px(22.))
        .bg(rgb(surface()))
        .gap_3()
        .child(header)
        .when(s.phase == "running" && s.mode != "rule", |v| {
            v.child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(warning("分流仅在规则模式下生效"))
                    .child(action("切换到规则模式", ready, || {
                        session::send(Message::Proxy(crate::proxy::Request::Mode("rule".into())))
                    })),
            )
        })
        .child(filters)
        .child(library::feedback())
        .when_some(session::error(), |v, e| v.child(warning(e)))
        .when(i.route_open.get(), |v| {
            v.child(popup(editor, move || i.route_open.set(false)))
        });
    out.child(dynamic(move || {
        let q = f.query.get().trim().to_lowercase();
        let mut list = view().gap_2();
        let catalog = i.catalog.get();
        let known: std::collections::HashSet<_> = rules
            .iter()
            .filter_map(|r| r.process())
            .chain(routes.apps.keys().map(String::as_str))
            .map(str::to_lowercase)
            .collect();
        let paths: std::collections::HashMap<_, _> = catalog
            .iter()
            .map(|a| (a.exe.to_lowercase(), a.shortcut.as_str()))
            .collect();
        let aliases: std::collections::HashMap<_, _> = catalog
            .iter()
            .map(|a| (a.exe.to_lowercase(), &a.search))
            .collect();
        let mut rows = Vec::new();
        for (site, map) in [(false, &routes.apps), (true, &routes.sites)] {
            for (name, dest) in map {
                let label = format!(
                    "{}   {}  →  {dest}",
                    if site { "网站" } else { "应用" },
                    name
                );
                if matches!(tab, 0 | 3)
                    && (label.to_lowercase().contains(&q)
                        || (!site
                            && aliases
                                .get(&name.to_lowercase())
                                .is_some_and(|v| v.contains(&q))))
                {
                    rows.push((label, None, Some((site, name.clone()))));
                }
            }
        }
        for rule in &rules {
            let dest = routes.target(rule);
            if tab == 2 || (tab == 3 && dest.is_none()) {
                continue;
            }
            let label = format!(
                "{}  {}{}",
                rule.index,
                rule.line,
                dest.map_or(String::new(), |d| format!("  →  {d}"))
            );
            if label.to_lowercase().contains(&q)
                || rule.process().is_some_and(|p| {
                    aliases
                        .get(&p.to_lowercase())
                        .is_some_and(|v| v.contains(&q))
                })
            {
                rows.push((label, Some(rule), None));
            }
        }
        let apps: Vec<_> = catalog
            .iter()
            .filter(|a| {
                matches!(tab, 0 | 2)
                    && a.search.contains(&q)
                    && !known.contains(&a.exe.to_lowercase())
            })
            .collect();
        let total = rows.len() + apps.len();
        let limit = (f.page.get() + 1) * 20;
        for (label, rule, custom) in rows.iter().take(limit) {
            let (is_site, key) = custom
                .as_ref()
                .map(|(site, k)| (*site, k.as_str()))
                .unwrap_or_else(|| {
                    let key = rule
                        .map(|r| r.line.split(',').nth(1).unwrap_or_default().trim())
                        .unwrap_or_default();
                    (!key.to_ascii_lowercase().ends_with(".exe"), key)
                });
            let exe = key.rsplit(['/', '\\']).next().unwrap_or(key);
            let path = if key != exe {
                key
            } else {
                paths.get(&exe.to_lowercase()).copied().unwrap_or_default()
            };
            let mut row = view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(
                    text("✓")
                        .text_color(rgb(tone(0x49dbbc, 0x008571)))
                        .text_size(px(14.)),
                )
                .child(icons::mark(
                    i,
                    if is_site { "" } else { exe },
                    if is_site { "" } else { path },
                    if is_site { key } else { "" },
                    20.,
                ))
                .child(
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
                        i.retarget.set(None);
                        i.route_open.set(true);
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
                        i.edit_app(&name);
                    }));
                } else if r.retarget("DIRECT").is_some() {
                    let rule = (*r).clone();
                    row = row.child(action("指定目标", ready, move || {
                        i.edit_app("");
                        i.retarget.set(Some(rule.clone()));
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
        for app in apps.into_iter().take(limit.saturating_sub(rows.len())) {
            list = list
                .child(view().h(px(1.)).bg(rgb(edge())))
                .child(app_row(i, app));
        }
        list.when(total == 0, |v| v.child(subtle("暂无匹配记录")))
            .when(total > limit, |v| {
                v.child(
                    view()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(subtle(format!("显示 {limit} / {total} 条")))
                        .child(
                            action("显示更多", true, move || {
                                f.page.set(f.page.get_untracked() + 1)
                            })
                            .h(px(32.)),
                        ),
                )
            })
    }))
}
pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    let f = i.logs;
    let levels = ["全部", "INFO", "WARN", "ERROR"];
    let tab = f.tab.get();
    let mut rows = view()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(f.tabs(&levels))
                .child(view().flex_1())
                .child(
                    action("清空", true, session::clear)
                        .h(px(32.))
                        .rounded(px(12.)),
                ),
        )
        .child(subtle("本次面板会话 · 应用日志"));
    let mut found = false;
    for (_, level, msg) in session::events()
        .into_iter()
        .filter(|(_, level, _)| tab == 0 || levels[tab] == *level)
    {
        found = true;
        rows = rows.child(view().h(px(1.)).bg(rgb(edge()))).child(
            view()
                .flex_row()
                .items_center()
                .child(
                    text(level)
                        .text_size(px(13.))
                        .font_weight(FontWeight::BOLD)
                        .w(px(60.))
                        .text_color(rgb(match level {
                            "ERROR" => latency(0),
                            "WARN" => 0xdb9221,
                            _ => accent(),
                        })),
                )
                .child(text(msg).flex_1()),
        );
    }
    card(rows.when(!found, |v| v.child(subtle("暂无匹配记录"))))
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
