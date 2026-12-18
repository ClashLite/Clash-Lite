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
    let running = session::status().phase == Phase::Running;
    let paused = signal(session::PAUSED.load(std::sync::atomic::Ordering::Relaxed));
    let width = i.layout.get();
    let wide = width >= 1010;
    let process_width = if width < 670 { 100. } else { 138. };
    let metric_width = if wide { 88. } else { 82. };
    let total_label = signal(String::new());
    let closing_all = signal(false);
    let upload_color = upload_tint();
    let tools = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(dynamic(move || {
            status_badge(total_label.get(), accent(), false)
        }))
        .child(f.search("搜索进程、域名或 IP"))
        .child(dynamic(move || {
            let current = paused.get();
            compact(
                if current {
                    "继续刷新"
                } else {
                    "暂停刷新"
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
                    .child(compact("取消", true, move || closing_all.set(false)))
                    .child(danger_action("确认全部断开", running, move || {
                        closing_all.set(false);
                        session::send(Message::CloseConnections(None));
                    }))
            } else {
                view().child(compact("全部断开", running, move || {
                    closing_all.set(true)
                }))
            }
        }))
        .when(width >= 620, |v| {
            v.child(dynamic(move || {
                let rate = i.link_rate.get();
                let speed = |v: Option<u64>| v.map_or("—".into(), |n| format!("{}/s", bytes(n)));
                view()
                    .flex_row()
                    .gap_2()
                    .text_size(px(13.))
                    .child(status_badge(
                        format!("↓ {}", speed(rate.as_ref().map(|r| r.down))),
                        accent(),
                        false,
                    ))
                    .child(status_badge(
                        format!("↑ {}", speed(rate.as_ref().map(|r| r.up))),
                        upload_color,
                        false,
                    ))
            }))
        });
    let table_ref = element_ref();
    view().flex_1().gap_3().child(tools).child(dynamic(move || {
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
            .bg(rgb(surface_alt()))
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
            )
            .child(view().w(px(24.)));
        let table = view()
            .flex_1()
            .border_1()
            .border_color(rgb(edge()))
            .rounded(px(20.))
            .bg(rgb(surface()))
            .overflow_hidden()
            .child(head);
        let message = dynamic(move || {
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
                    message = message
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .p_4()
                        .child(subtle(reason.to_string()));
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
                    let proc = flow.process.clone();
                    let context = proc.clone();
                    let open = move || {
                        if !context.is_empty() {
                            i.edit_app(&context);
                            navigate(page, Page::Rules);
                        }
                    };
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
                                    if flow.chain == "DIRECT" {
                                        accent()
                                    } else {
                                        ink()
                                    },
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
                                .child(
                                    number(speed(flow.upload_rate)).text_color(rgb(upload_color)),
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
                            .rounded(px(6.))
                            .hover(|v| v.bg(rgb(tone(0x3a2a30, 0xfde8ea))))
                            .accessibility_label("断开此连接")
                            .disabled(id.is_empty())
                            .on_press(move || {
                                session::send(Message::CloseConnections(Some(id.clone())))
                            })
                            .child(text("✕").text_size(px(12.)).text_color(rgb(muted()))),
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
fn is_website(name: &str) -> bool {
    name == crate::routing::GITHUB
        || (!name.to_ascii_lowercase().ends_with(".exe") && crate::routing::domain(name).is_some())
}
fn rule_target(rule: &crate::routing::Rule) -> String {
    let mut parts = rule.line.split(',').map(str::trim);
    let index = if matches!(
        parts
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase()
            .as_str(),
        "MATCH" | "FINAL"
    ) {
        0
    } else {
        1
    };
    parts.nth(index).unwrap_or_default().to_owned()
}
impl Inputs {
    fn edit_app(self, exe: &str) {
        self.manual_route.set(false);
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
        .py_1()
        .items_center()
        .child(icons::mark(i, &exe, &app.shortcut, "", 20.))
        .child(
            text(format!("{}  {}", app.label, exe))
                .flex_1()
                .number_of_lines(1),
        )
        .child(status_badge(
            if app.running {
                "运行中"
            } else {
                "已安装"
            }
            .into(),
            if app.running { accent() } else { muted() },
            app.running,
        ))
        .child(compact("设置分流", true, move || {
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
    let mut choices = vec![nsh_base::SelectItem::new("DIRECT", "直连 · DIRECT")];
    if i.route_open.get() {
        choices.extend(
            session::route_targets()
                .into_iter()
                .map(|(name, kind)| nsh_base::SelectItem::new(name.clone(), name).group(kind)),
        );
    }
    let targets = dropdown(move || match i.target.get().as_str() {
        "" => "选择分流目标".into(),
        "DIRECT" => "直连 · DIRECT".into(),
        name => name.to_owned(),
    })
    .items(choices)
    .searchable(true)
    .placeholder("选择分流目标")
    .search_placeholder("搜索代理组或节点")
    .accessibility_label("分流目标")
    .flex_1()
    .h(px(BTN_H))
    .rounded(px(CONTROL_RADIUS))
    .value(move || {
        let target = i.target.get();
        (!target.is_empty()).then(|| SharedString::from(target))
    })
    .on_change(move |v: &Option<SharedString>| {
        i.target.set(v.as_deref().unwrap_or_default().to_string())
    });
    let editing = i.retarget.get();
    let mut parents = view().flex_row().items_center().flex_wrap().gap_2();
    if i.route_open.get()
        && editing.is_none()
        && !site
        && let Some(app) = i
            .catalog
            .get()
            .iter()
            .find(|a| a.exe.eq_ignore_ascii_case(&i.process.get()))
        && !app.parents.is_empty()
    {
        parents = parents.child(subtle("改为设置父进程（按名称匹配）"));
        for parent in &app.parents {
            let exe = parent.clone();
            parents = parents.child(action(parent, ready, move || i.edit_app(&exe)));
        }
    }
    let editor = view()
        .gap_3()
        .when_some(editing.clone(), |v, rule| {
            v.child(title("指定规则目标")).child(subtle(rule.line))
        })
        .when(editing.is_none(), |v| v.child(title("分流设置")))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .when(editing.is_none(), |v| {
                    v.child(field(
                        i.process,
                        if i.manual_route.get() {
                            "进程名或网站域名"
                        } else if site {
                            "网站域名"
                        } else {
                            "进程名"
                        },
                    ))
                })
                .child(targets)
                .child(primary_action("保存分流", ready, move || {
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
                    let site = if i.manual_route.get_untracked() {
                        is_website(&name)
                    } else {
                        site
                    };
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
        .child(parents)
        .child(subtle(if s.phase == Phase::Running {
            "应用规则优先于网站和订阅规则。修改后会自动重启内核，已有连接可能短暂中断。"
        } else {
            "应用规则优先于网站和订阅规则。保存后将在下次启动时生效。"
        }))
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
            add_button(ready, move || {
                let q = f.query.get_untracked();
                i.edit_app(q.trim());
                i.manual_route.set(true);
            })
            .test_id("add-route")
            .accessibility_label("添加分流"),
        )
        .child(view().flex_1())
        .child(status_badge(
            format!("{}  ·  自定义 {count} / 订阅 {}", profile.name, rules.len()),
            muted(),
            false,
        ));
    let filters = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(f.search("搜索进程、规则或输入网站域名"))
        .child(
            dropdown(move || labels[tab].to_owned())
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
        .child(compact(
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
        ))
        .child(compact("选择程序", ready, move || {
            run_task(i.owner, async move {
                if let Ok(Some(path)) = file_dialog().title("选择应用程序").open_file().await
                    && let Some(name) = path.file_name().and_then(|s| s.to_str())
                {
                    i.edit_app(name);
                }
            });
        }));
    out = out
        .p_5()
        .rounded(px(20.))
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .gap_3()
        .child(header)
        .when(s.phase == Phase::Running && s.mode != "rule", |v| {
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
                .py_1()
                .items_center()
                .child(text("✓").text_color(rgb(accent())).text_size(px(14.)))
                .child(icons::mark(
                    i,
                    if is_site { "" } else { exe },
                    if is_site { "" } else { path },
                    if is_site { key } else { "" },
                    20.,
                ))
                .child(
                    view()
                        .flex_1()
                        .child(text(label.clone()).number_of_lines(2)),
                );
            if let Some((website, name)) = custom.clone() {
                let dest = if website {
                    routes.sites[&name].clone()
                } else {
                    routes.apps[&name].clone()
                };
                let key = name.clone();
                row = row
                    .child(compact("编辑", ready, move || {
                        i.edit_app(&key);
                        i.site.set(website);
                        i.target.set(dest.clone());
                    }))
                    .child(compact("移除", ready, move || {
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
                    let dest = routes
                        .apps
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(|| rule_target(r));
                    row = row.child(compact("应用分流", ready, move || {
                        i.edit_app(&name);
                        i.target.set(dest.clone());
                    }));
                } else if r.retarget("DIRECT").is_some() {
                    let rule = (*r).clone();
                    let dest = routes
                        .target(r)
                        .map(str::to_owned)
                        .unwrap_or_else(|| rule_target(r));
                    row = row.child(compact("指定目标", ready, move || {
                        i.edit_app("");
                        i.target.set(dest.clone());
                        i.retarget.set(Some(rule.clone()));
                    }));
                    if routes.target(r).is_some() {
                        let rule = (*r).clone();
                        row = row.child(compact("恢复", ready, move || {
                            save(Operation::Retarget {
                                id,
                                rule: rule.clone(),
                                target: None,
                            })
                        }));
                    }
                }
            }
            list = list.child(divider()).child(row);
        }
        for app in apps.into_iter().take(limit.saturating_sub(rows.len())) {
            list = list.child(divider()).child(app_row(i, app));
        }
        list.when(total == 0, |v| v.child(subtle("暂无匹配记录")))
            .when(total > limit, |v| {
                v.child(
                    view()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(subtle(format!("显示 {limit} / {total} 条")))
                        .child(compact("显示更多", true, move || {
                            f.page.set(f.page.get_untracked() + 1)
                        })),
                )
            })
    }))
}
const LOG_PAGE: usize = 200;
pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    let f = i.logs;
    let core = i.log_core.get();
    let levels: &[&str] = if core {
        &["全部", "DEBUG", "INFO", "WARN", "ERROR"]
    } else {
        &["全部", "INFO", "WARN", "ERROR"]
    };
    let tab = f.tab.get().min(levels.len() - 1);
    let q = f.query.get().trim().to_lowercase();
    let source = segmented_bar(
        [("应用事件", false), ("内核日志", true)]
            .into_iter()
            .map(|(label, value)| {
                segment_button(label, core == value, true, move || {
                    i.log_core.set(value);
                    f.tab.set(0);
                    f.page.set(0);
                })
                .into_element()
            })
            .collect(),
    );
    let mut rows = view().gap_3().child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(source)
            .child(f.tabs(levels))
            .child(f.search("搜索日志"))
            .child(view().flex_1())
            .child(compact("清空", true, session::clear)),
    );
    let entries: Vec<(&'static str, String)> = if core {
        let s = session::status();
        let chosen = s.prefs.core_log;
        let picker = segmented_bar(
            crate::logs::Level::ALL
                .into_iter()
                .map(|level| {
                    segment_button(level.label(), level == chosen, true, move || {
                        session::send(Message::Set(crate::preferences::Change::CoreLog(level)))
                    })
                    .into_element()
                })
                .collect(),
        );
        rows = rows.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(subtle("记录级别"))
                .child(picker)
                .child(subtle(if s.phase != Phase::Running {
                    "服务启动后开始记录，最多保留 1000 条。"
                } else if chosen == crate::logs::Level::Off {
                    "已关闭内核日志。"
                } else {
                    "实时读取内核日志，最多保留 1000 条，不写入磁盘。"
                })),
        );
        session::core_logs()
            .into_iter()
            .map(|e| (e.level.badge(), e.text))
            .collect()
    } else {
        rows = rows.child(subtle("本次面板会话 · 应用日志"));
        session::events()
            .into_iter()
            .map(|(_, level, msg)| (level, msg))
            .collect()
    };
    let matching: Vec<_> = entries
        .into_iter()
        .filter(|(level, msg)| {
            (tab == 0 || levels[tab] == *level) && (q.is_empty() || msg.to_lowercase().contains(&q))
        })
        .collect();
    let total = matching.len();
    let limit = LOG_PAGE * (f.page.get() + 1);
    let mut found = false;
    for (level, msg) in matching.into_iter().take(limit) {
        found = true;
        let level_color = match level {
            "ERROR" => danger_color(),
            "WARN" => warn_color(),
            "DEBUG" => muted(),
            _ => accent(),
        };
        rows = rows.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .py_1()
                .child(status_badge(level.to_owned(), level_color, false))
                .child(text(msg).flex_1()),
        );
    }
    card(
        rows.when(!found, |v| v.child(subtle("暂无匹配记录")))
            .when(total > limit, |v| {
                v.child(
                    view()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(subtle(format!("显示 {limit} / {total} 条")))
                        .child(compact("显示更多", true, move || {
                            f.page.set(f.page.get_untracked() + 1)
                        })),
                )
            }),
    )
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
