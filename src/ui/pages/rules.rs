use super::*;
mod smart;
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
    pub(super) fn edit_app(self, exe: &str) {
        self.manual_route.set(false);
        self.retarget.set(None);
        self.site.set(false);
        self.process.set(exe.to_owned());
        self.target.set(String::new());
        self.notice.set(String::new());
        self.route_open.set(true);
    }
    pub(super) fn edit_site(self, host: &str) {
        self.manual_route.set(false);
        self.retarget.set(None);
        self.site.set(true);
        self.process.set(host.to_owned());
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
        .py(px(6.))
        .items_center()
        .child(icons::mark(i, &exe, &app.shortcut, "", 20.))
        .child(
            text(format!("{}  {}", app.label, exe))
                .flex_1()
                .number_of_lines(2),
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
fn profile_page<'a>(
    rules: &'a [crate::routing::Rule],
    routes: &crate::routing::Routes,
    tab: usize,
    query: &str,
    aliases: &std::collections::HashMap<String, &String>,
    limit: usize,
) -> (Vec<&'a crate::routing::Rule>, usize) {
    if tab == 2 {
        return (Vec::new(), 0);
    }
    // Unfiltered counts come from the snapshot, including rows beyond this page.
    if query.is_empty() && tab != 3 {
        return (rules.iter().take(limit).collect(), rules.len());
    }
    let mut visible = Vec::new();
    let mut count = 0;
    for rule in rules {
        let dest = routes.target(rule);
        if tab == 3 && dest.is_none() {
            continue;
        }
        if !query.is_empty() {
            let label = format!(
                "{}  {}{}",
                rule.index,
                rule.line,
                dest.map_or(String::new(), |d| format!("  →  {d}"))
            );
            if !label.to_lowercase().contains(query)
                && !rule.process().is_some_and(|p| {
                    aliases
                        .get(&p.to_lowercase())
                        .is_some_and(|v| v.contains(query))
                })
            {
                continue;
            }
        }
        count += 1;
        if visible.len() < limit {
            visible.push(rule);
        }
    }
    (visible, count)
}

pub(in crate::ui) fn rules(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let f = i.rules;
    let mut out = view().gap_4();
    let Some(profile) = s.library.cards.iter().find(|v| v.active) else {
        return out.child(empty(page, t().rules.empty));
    };
    let id = profile.id;
    let missing = profile.missing_targets.clone();
    if !missing.is_empty() {
        let mut names = missing
            .iter()
            .take(5)
            .map(|name| {
                let mut chars = name.chars();
                let mut label: String = chars.by_ref().take(32).collect();
                if chars.next().is_some() {
                    label.push('…');
                }
                label
            })
            .collect::<Vec<_>>()
            .join(", ");
        if missing.len() > 5 {
            names.push_str(" …");
        }
        out = out.child(warning(format!(
            "{} {}",
            t().subscription.missing_targets,
            names
        )));
    }
    let ready = !s.library.busy;
    let shown = i.rules_view.get();
    let tabs = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(sliding_segmented(
            "rules-tabs",
            [(0, t().rules.title), (1, t().custom.rules_title)]
                .into_iter()
                .map(|(k, label)| {
                    SegmentSpec::new(label, k == shown, true, move || i.rules_view.set(k))
                })
                .collect(),
        ))
        .child(view().flex_1())
        .child(action(t().custom.sets_title, true, move || {
            i.rules_origin.set(shown);
            i.rules_view.set(2)
        }))
        .child(action(t().smart.title, true, move || {
            i.rules_origin.set(shown);
            i.rules_view.set(3)
        }));
    let back = || {
        action(t().studio.back, true, move || {
            i.rules_view.set(i.rules_origin.get())
        })
    };
    match shown {
        1 => {
            return view().gap_4().child(tabs).child(
                out.child(custom::match_tester_card(i, &profile.routes))
                    .child(custom::rules_card(i, ready)),
            );
        }
        2 => return out.child(back()).child(custom::sets_card(i, ready)),
        3 => return out.child(back()).child(smart::panel(i, profile, ready)),
        _ => {}
    }
    let site = i.site.get();
    let routes = profile.routes.clone();
    let r = &t().rules;
    let mut choices = vec![nsh_base::SelectItem::new("DIRECT", r.direct)];
    if i.route_open.get() {
        let mut seen = std::collections::HashSet::new();
        for (name, group) in session::route_targets().iter() {
            if seen.insert(name.clone()) {
                let t = crate::i18n::t();
                choices.push(nsh_base::SelectItem::new(name.clone(), name.clone()).group(
                    if *group {
                        t.targets.group
                    } else {
                        t.targets.node
                    },
                ));
            }
        }
        for g in &profile.routes.groups {
            if seen.insert(g.name.clone()) {
                choices.push(
                    nsh_base::SelectItem::new(g.name.clone(), g.name.clone())
                        .group(crate::i18n::t().targets.group),
                );
            }
        }
        for ch in &profile.routes.chains {
            if seen.insert(ch.name.clone()) {
                choices.push(
                    nsh_base::SelectItem::new(ch.name.clone(), ch.name.clone())
                        .group(crate::i18n::t().targets.node),
                );
            }
        }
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
    let wide = i.rules_wide.get();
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
    let count =
        routes.apps.len() + routes.sites.len() + routes.overrides.len() + routes.custom.len();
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
            r.summary(&profile.name, count, rules.items.len()),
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
                .w(px(150.))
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
                session::send(Message::ReadRules);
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
        .bg(surface())
        .border_1()
        .border_color(edge())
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
        let mut list = view();
        let catalog = i.catalog.get();
        let known: std::collections::HashSet<_> =
            routes.apps.keys().map(|name| name.to_lowercase()).collect();
        let paths: std::collections::HashMap<_, _> = catalog
            .iter()
            .map(|a| (a.exe.to_lowercase(), a.shortcut.as_str()))
            .collect();
        let aliases: std::collections::HashMap<_, _> = if q.is_empty() {
            std::collections::HashMap::new()
        } else {
            catalog
                .iter()
                .map(|a| (a.exe.to_lowercase(), &a.search))
                .collect()
        };
        let limit = (f.page.get() + 1) * 20;
        let mut rows = Vec::new();
        let mut total = 0;
        if matches!(tab, 0 | 3) {
            for (site, map) in [(false, &routes.apps), (true, &routes.sites)] {
                for (name, dest) in map {
                    if !q.is_empty() {
                        let kind = if site { r.kind_site } else { r.kind_app };
                        if !format!("{kind}   {name}  →  {dest}")
                            .to_lowercase()
                            .contains(&q)
                            && (site
                                || !aliases
                                    .get(&name.to_lowercase())
                                    .is_some_and(|v| v.contains(&q)))
                        {
                            continue;
                        }
                    }
                    total += 1;
                    if rows.len() < limit {
                        rows.push((None, Some((site, name.clone()))));
                    }
                }
            }
        }
        let (visible, count) =
            profile_page(&rules.items, &routes, tab, &q, &aliases, limit - rows.len());
        total += count;
        rows.extend(visible.into_iter().map(|rule| (Some(rule), None)));
        let apps: Vec<_> = catalog
            .iter()
            .filter(|a| {
                matches!(tab, 0 | 2) && a.search.contains(&q) && {
                    let exe = a.exe.to_lowercase();
                    !known.contains(&exe) && !rules.processes.contains(&exe)
                }
            })
            .collect();
        total += apps.len();
        for (rule, custom) in &rows {
            let key = custom.as_ref().map_or_else(
                || {
                    rule.map(|r| r.line.split(',').nth(1).unwrap_or_default().trim())
                        .unwrap_or_default()
                },
                |(_, k)| k.as_str(),
            );
            let exe = key.rsplit(['/', '\\']).next().unwrap_or(key);
            let path = if key != exe {
                key
            } else {
                paths.get(&exe.to_lowercase()).copied().unwrap_or_default()
            };
            let arrow = || symbol(ARROW_RIGHT, 14., muted());
            let name_text = |v: &str| {
                text(v.to_owned())
                    .number_of_lines(1)
                    .flex_shrink(1.)
                    .text_size(px(TEXT_SMALL))
            };
            let mut content = view()
                .flex_row()
                .flex_1()
                .min_w(px(0.))
                .items_center()
                .gap_2();
            if let Some((website, name)) = custom {
                let dest = if *website {
                    &routes.sites[name]
                } else {
                    &routes.apps[name]
                };
                content = content
                    .child(tag(
                        if *website { r.kind_site } else { r.kind_app },
                        muted(),
                    ))
                    .when(!website, |v| v.child(icons::mark(i, exe, path, "", 18.)))
                    .child(name_text(name))
                    .child(arrow())
                    .child(tag(
                        dest.clone(),
                        if missing.contains(dest) {
                            danger_color()
                        } else {
                            accent()
                        },
                    ));
            } else if let Some(rule) = rule {
                let parts: Vec<&str> = rule.line.split(',').map(str::trim).collect();
                let kind = parts.first().copied().unwrap_or_default();
                let catch_all = matches!(kind.to_ascii_uppercase().as_str(), "MATCH" | "FINAL");
                let value = if catch_all {
                    ""
                } else {
                    parts.get(1).copied().unwrap_or_default()
                };
                let changed = routes.target(rule);
                let dest = changed.map_or_else(|| rule_target(rule), str::to_owned);
                content = content
                    .child(
                        text(rule.index.to_string())
                            .w(px(24.))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(tag(kind, muted()))
                    .when(rule.process().is_some(), |v| {
                        v.child(icons::mark(i, exe, path, "", 18.))
                    })
                    .when(!value.is_empty(), |v| v.child(name_text(value)))
                    .child(arrow())
                    .child(tag(
                        dest.clone(),
                        if changed.is_some() && missing.contains(&dest) {
                            danger_color()
                        } else {
                            accent()
                        },
                    ))
                    .when(changed.is_some(), |v| v.child(tag(r.custom, warn_color())));
            }
            let mut row = view()
                .flex_row()
                .gap_2()
                .py(px(6.))
                .items_center()
                .child(content);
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
        if rules.items.is_empty() && rows.is_empty() && tab != 2 {
            return view();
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
        return view().gap_4().child(tabs).child(list);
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
    view().gap_4().child(tabs).child(
        view()
            .flex_row()
            .items_start()
            .gap_4()
            .child(list.flex_1())
            .child(view().w(px(340.)).child(side)),
    )
}

#[cfg(test)]
mod tests {
    use super::profile_page;
    use crate::routing::{Routes, Rule};
    use crate::session::RuleList;

    fn sample(index: usize, line: &str) -> Rule {
        Rule {
            scope: String::new(),
            index,
            line: line.into(),
            category: 0,
        }
    }

    #[test]
    fn pages_count_hidden_matches_and_respect_space_taken_by_custom_rows() {
        let rules: Vec<_> = (1..=10_000)
            .map(|n| sample(n, "DOMAIN,example.test,DIRECT"))
            .collect();
        let routes = Routes::default();
        for (tab, query, limit) in [
            (0, "", 17),
            (1, "", 40),
            (0, "example", 0),
            (1, "direct", 20),
        ] {
            let (rows, total) =
                profile_page(&rules, &routes, tab, query, &Default::default(), limit);
            assert_eq!(total, rules.len());
            assert!(rows.into_iter().eq(&rules[..limit]));
        }
    }

    #[test]
    fn process_index_and_filtered_pages_follow_the_snapshot() {
        let rules = RuleList::new(vec![
            sample(1, "PROCESS-NAME,App.exe,DIRECT"),
            sample(2, "MATCH,DIRECT"),
        ]);
        assert!(rules.processes.contains("app.exe"));
        assert_eq!(rules.processes.len(), 1);
        let mut routes = Routes::default();
        routes
            .overrides
            .push((rules.items[1].clone(), "Selected".into()));
        let alias = String::from("player");
        let aliases = [("app.exe".into(), &alias)].into();
        for (tab, query, expected) in [
            (0, "player", vec![1]),
            (1, "selected", vec![2]),
            (2, "", vec![]),
            (3, "", vec![2]),
            (3, "player", vec![]),
        ] {
            let (rows, total) = profile_page(&rules.items, &routes, tab, query, &aliases, 20);
            assert_eq!(total, expected.len());
            assert_eq!(rows.iter().map(|r| r.index).collect::<Vec<_>>(), expected);
        }
    }
}
