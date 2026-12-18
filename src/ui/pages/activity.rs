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
        }))
        .when(width >= 620, |v| {
            v.child(dynamic(move || {
                let rate = i.link_rate.get();
                let speed = |v: Option<u64>| v.map_or("—".into(), |n| format!("{}/s", bytes(n)));
                view()
                    .flex_row()
                    .gap_2()
                    .text_size(px(TEXT_SMALL))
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
    view()
        .flex_1()
        .gap_4()
        .child(toolbar(tools))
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
                    t().links.total(total)
                } else {
                    t().links.matching(flows.len(), total)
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
                        i.sort.set(next_sort((order, desc), k));
                        table_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                    })
                    .child(
                        text(format!("{name}{arrow}"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(rgb(if k == order { accent() } else { muted() })),
                    )
            };
            let l = &t().links;
            let mut head = view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .bg(rgb(surface_alt()))
                .h(px(if wide { 36. } else { 44. }))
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
                .child(
                    view()
                        .child(header(3, l.down_speed))
                        .when(!wide, |v| v.child(header(1, l.download))),
                )
                .child(
                    view()
                        .child(header(4, l.up_speed))
                        .when(!wide, |v| v.child(header(2, l.upload))),
                )
                .child(view().w(px(24.)));
            let table = view()
                .flex_1()
                .border_1()
                .border_color(rgb(edge()))
                .rounded(px(CARD_RADIUS))
                .bg(rgb(surface()))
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
                            .hover(|v| v.bg(rgb(hover_fill())))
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
                            .child(view().flex_1().child(cell(&flow.host)).when(!wide, |v| {
                                v.child(cell(&flow.network).text_color(rgb(muted())))
                            }))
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
                                    .child(
                                        number(speed(flow.download_rate)).text_color(rgb(accent())),
                                    )
                                    .when(!wide, |v| v.child(number(bytes(flow.down)))),
                            )
                            .child(
                                view()
                                    .child(
                                        number(speed(flow.upload_rate))
                                            .text_color(rgb(upload_color)),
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
                                .hover(|v| v.bg(rgb(danger_soft())))
                                .accessibility_label(t().links.close)
                                .disabled(id.is_empty())
                                .on_press(move || {
                                    session::send(Message::CloseConnections(Some(id.clone())))
                                })
                                .child(
                                    text("✕")
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(rgb(muted())),
                                ),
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
                t().rules.running
            } else {
                t().rules.installed
            }
            .into(),
            if app.running { accent() } else { muted() },
            app.running,
        ))
        .child(compact(t().rules.set_route, true, move || {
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
        return out.child(empty(page, t().rules.empty));
    };
    let id = profile.id;
    let ready = !s.library.busy;
    let site = i.site.get();
    let routes = profile.routes.clone();
    let r = &t().rules;
    let mut choices = vec![nsh_base::SelectItem::new("DIRECT", r.direct)];
    if i.route_open.get() {
        choices.extend(session::route_targets().into_iter().map(|(name, group)| {
            let t = crate::i18n::t();
            nsh_base::SelectItem::new(name.clone(), name).group(if group {
                t.targets.group
            } else {
                t.targets.node
            })
        }));
    }
    let targets = dropdown(move || match i.target.get().as_str() {
        "" => r.choose_target.into(),
        "DIRECT" => r.direct.into(),
        name => name.to_owned(),
    })
    .items(choices)
    .searchable(true)
    .placeholder(r.choose_target)
    .search_placeholder(r.search_targets)
    .accessibility_label(r.target)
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
    let wide = i.layout.get() >= 980;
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
        parents = parents.child(subtle(r.parents));
        for parent in &app.parents {
            let exe = parent.clone();
            parents = parents.child(action(parent, ready, move || i.edit_app(&exe)));
        }
    }
    let editor = view()
        .gap_3()
        .when_some(editing.clone(), |v, rule| {
            v.child(title(r.retarget_title)).child(subtle(rule.line))
        })
        .when(editing.is_none(), |v| v.child(title(r.editor_title)))
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .when(editing.is_none(), |v| {
                    v.child(field(
                        i.process,
                        if i.manual_route.get() {
                            r.process_or_site
                        } else if site {
                            r.site
                        } else {
                            r.process
                        },
                    ))
                })
                .child(targets)
                .child(primary_action(r.save, ready, move || {
                    let mut name = i.process.get_untracked().trim().to_string();
                    let target = i.target.get_untracked().trim().to_string();
                    if let Some(rule) = i.retarget.get_untracked() {
                        if rule.retarget(&target).is_none() || target.is_empty() {
                            i.notice.set(r.invalid_target.into());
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
                        i.notice.set(r.missing_fields.into());
                        return;
                    }
                    let site = if i.manual_route.get_untracked() {
                        is_website(&name)
                    } else {
                        site
                    };
                    if !site && crate::routing::validate_process(&name).is_err() {
                        i.notice.set(r.invalid_process.into());
                        return;
                    }
                    if site && name != crate::routing::GITHUB {
                        let Some(host) = crate::routing::domain(&name) else {
                            i.notice.set(r.invalid_domain.into());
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
            r.hint_running
        } else {
            r.hint_idle
        }))
        .when(!i.notice.get().is_empty(), |v| {
            v.child(warning(i.notice.get()))
        })
        .child(library::feedback());
    let mut editor = Some(editor);
    let rules = session::rules();
    let tab = f.tab.get();
    let labels = [t().common.all, r.from_profile, r.unset, r.custom];
    let count = routes.apps.len() + routes.sites.len() + routes.overrides.len();
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(title(r.title))
        .child(
            add_button(ready, move || {
                let q = f.query.get_untracked();
                i.edit_app(q.trim());
                i.manual_route.set(true);
            })
            .test_id("add-route")
            .accessibility_label(r.add),
        )
        .child(view().flex_1())
        .child(status_badge(
            r.summary(&profile.name, count, rules.len()),
            muted(),
            false,
        ));
    let filters = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(f.search(r.search))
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
                t().common.loading
            } else {
                t().common.refresh
            },
            !i.scanning.get(),
            move || {
                i.scan_apps();
                refresh(Page::Rules);
            },
        ))
        .child(compact(r.pick_app, ready, move || {
            run_task(i.owner, async move {
                if let Ok(Some(path)) = file_dialog().title(r.pick_app_title).open_file().await
                    && let Some(name) = path.file_name().and_then(|s| s.to_str())
                {
                    i.edit_app(name);
                }
            });
        }));
    out = out
        .p_5()
        .rounded(px(CARD_RADIUS))
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .gap_3()
        .child(header)
        .when(
            s.phase == Phase::Running && s.mode != crate::proxy::ProxyMode::Rule,
            |v| {
                v.child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(warning(r.rule_mode_only))
                        .child(action(r.switch_rule_mode, ready, || {
                            session::send(Message::Proxy(crate::proxy::Request::Mode(
                                crate::proxy::ProxyMode::Rule,
                            )))
                        })),
                )
            },
        )
        .child(filters)
        .child(library::feedback())
        .when_some(session::error(), |v, e| v.child(warning(e)))
        .when(!wide && i.route_open.get(), |v| {
            v.child(popup(editor.take().unwrap_or_else(view), move || {
                i.route_open.set(false)
            }))
        });
    let list = out.child(dynamic(move || {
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
                    if site { r.kind_site } else { r.kind_app },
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
                .child(text("✓").text_color(rgb(accent())).text_size(px(TEXT_BODY)))
                .child(icons::mark(
                    i,
                    if is_site { "" } else { exe },
                    if is_site { "" } else { path },
                    "",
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
                    .child(compact(t().common.edit, ready, move || {
                        i.edit_app(&key);
                        i.site.set(website);
                        i.target.set(dest.clone());
                    }))
                    .child(compact(t().common.remove, ready, move || {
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
                    row = row.child(compact(t().rules.apply, ready, move || {
                        i.edit_app(&name);
                        i.target.set(dest.clone());
                    }));
                } else if r.retarget("DIRECT").is_some() {
                    let rule = (*r).clone();
                    let dest = routes
                        .target(r)
                        .map(str::to_owned)
                        .unwrap_or_else(|| rule_target(r));
                    row = row.child(compact(t().rules.retarget, ready, move || {
                        i.edit_app("");
                        i.target.set(dest.clone());
                        i.retarget.set(Some(rule.clone()));
                    }));
                    if routes.target(r).is_some() {
                        let rule = (*r).clone();
                        row = row.child(compact(t().common.restore, ready, move || {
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
        list.when(total == 0, |v| v.child(subtle(t().common.no_records)))
            .when(total > limit, |v| {
                v.child(
                    view()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(subtle(t().common.showing(limit, total)))
                        .child(compact(t().common.show_more, true, move || {
                            f.page.set(f.page.get_untracked() + 1)
                        })),
                )
            })
    }));
    if !wide {
        return list;
    }
    // Wide windows edit beside the list instead of covering it with a dialog.
    let side = if i.route_open.get() {
        card(
            editor
                .unwrap_or_else(view)
                .child(compact(t().common.cancel, true, move || {
                    i.route_open.set(false)
                })),
        )
    } else {
        card(
            view()
                .gap_3()
                .child(title(r.editor_title))
                .child(subtle(if s.phase == Phase::Running {
                    r.hint_running
                } else {
                    r.hint_idle
                }))
                .child(primary_action(r.add, ready, move || {
                    let q = f.query.get_untracked();
                    i.edit_app(q.trim());
                    i.manual_route.set(true);
                })),
        )
    };
    view()
        .flex_row()
        .items_start()
        .gap_4()
        .child(list.flex_1())
        .child(view().w(px(340.)).child(side))
}
const LOG_PAGE: usize = 200;
pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    let f = i.logs;
    let core = i.log_core.get();
    let all = t().common.all;
    let levels: &[&str] = if core {
        &[all, "DEBUG", "INFO", "WARN", "ERROR"]
    } else {
        &[all, "INFO", "WARN", "ERROR"]
    };
    let tab = f.tab.get().min(levels.len() - 1);
    let q = f.query.get().trim().to_lowercase();
    let source = segmented_bar(
        [(t().logs.app_events, false), (t().logs.core_logs, true)]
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
    let mut controls = view().gap_3().child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(source)
            .child(f.tabs(levels))
            .child(f.search(t().logs.search))
            .child(view().flex_1())
            .child(compact(t().logs.clear, true, session::clear)),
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
        controls = controls.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(subtle(t().logs.record_level))
                .child(picker)
                .child(subtle(if s.phase != Phase::Running {
                    t().logs.not_running
                } else if chosen == crate::logs::Level::Off {
                    t().logs.off
                } else {
                    t().logs.live
                })),
        );
        session::core_logs()
            .into_iter()
            .map(|e| (e.level.badge(), e.text))
            .collect()
    } else {
        controls = controls.child(subtle(t().logs.session));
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
    let mut rows = view().p_5().gap_3();
    let mut found = false;
    for (level, msg) in matching.into_iter().take(limit) {
        if found {
            rows = rows.child(divider());
        }
        found = true;
        let level_color = match level {
            "ERROR" => danger_color(),
            "WARN" => warn_color(),
            "DEBUG" => muted(),
            _ => accent(),
        };
        rows = rows.child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .py_1()
                .child(status_badge(level.to_owned(), level_color, false))
                .child(text(msg).flex_1()),
        );
    }
    let list = rows
        .when(!found, |v| v.child(subtle(t().common.no_records)))
        .when(total > limit, |v| {
            v.child(
                view()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .child(subtle(t().common.showing(limit, total)))
                    .child(compact(t().common.show_more, true, move || {
                        f.page.set(f.page.get_untracked() + 1)
                    })),
            )
        });
    view().flex_1().gap_4().child(toolbar(controls)).child(
        view()
            .flex_1()
            .rounded(px(CARD_RADIUS))
            .bg(rgb(surface()))
            .border_1()
            .border_color(rgb(edge()))
            .overflow_hidden()
            .child(scroll().flex_1().child(list)),
    )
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
