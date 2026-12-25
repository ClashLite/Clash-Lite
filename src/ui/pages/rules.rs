use super::*;
mod smart;
fn is_website(name: &str) -> bool {
    name == clashlite::routing::GITHUB
        || (!name.to_ascii_lowercase().ends_with(".exe")
            && clashlite::routing::domain(name).is_some())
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
fn app_name(app: &apps::Application) -> String {
    let label = app.label.trim();
    if label.is_empty()
        || label.eq_ignore_ascii_case(&app.exe)
        || app
            .exe
            .strip_suffix(".exe")
            .is_some_and(|stem| stem.eq_ignore_ascii_case(label))
    {
        app.exe.clone()
    } else {
        format!("{label}  {}", app.exe)
    }
}
fn app_mark(i: Inputs, exe: &str, path: &str) -> impl IntoElement {
    view()
        .w(px(20.))
        .h(px(20.))
        .flex_none()
        .items_center()
        .justify_center()
        .child(icons::mark(i, exe, path, "", 20.))
}
fn app_row(i: Inputs, app: &apps::Application) -> impl IntoElement {
    let exe = app.exe.clone();
    view()
        .flex_row()
        .gap_2()
        .py(px(6.))
        .items_center()
        .child(app_mark(i, &exe, &app.shortcut))
        .child(
            text(app_name(app))
                .min_w(px(0.))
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
// The catalog is independent of subscription rules. Only explicit assignments
// move an application out of the local picker.
fn local_apps(
    catalog: &[apps::Application],
    routes: &clashlite::routing::Routes,
    query: &str,
) -> Vec<usize> {
    let mut assigned: std::collections::HashSet<_> = routes
        .apps
        .keys()
        .map(|name| name.to_lowercase())
        .chain(
            routes
                .overrides
                .iter()
                .filter_map(|(rule, _)| rule.process().map(str::to_lowercase)),
        )
        .collect();
    catalog
        .iter()
        .enumerate()
        .filter_map(|(idx, app)| {
            (app.search.contains(query) && assigned.insert(app.exe.to_lowercase())).then_some(idx)
        })
        .collect()
}

fn matches_filter(filter: usize, assigned: bool, running: Option<bool>) -> bool {
    match filter {
        1 => assigned,
        2 => !assigned,
        3 => running == Some(true),
        4 => running == Some(false),
        _ => true,
    }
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
    let tabs = view().flex_row().child(sliding_segmented(
        "rules-tabs",
        [
            (0, t().rules.title),
            (1, t().custom.rules_title),
            (2, t().custom.sets_title),
            (3, t().smart.title),
        ]
        .into_iter()
        .map(|(k, label)| SegmentSpec::new(label, k == shown, true, move || i.rules_view.set(k)))
        .collect(),
    ));
    match shown {
        1 => {
            return view().gap_4().child(tabs).child(
                out.child(custom::match_tester_card(i, &profile.routes))
                    .child(custom::rules_card(i, ready)),
            );
        }
        2 => {
            return view()
                .gap_4()
                .child(tabs)
                .child(out.child(custom::sets_card(i, ready)));
        }
        3 => {
            return view()
                .gap_4()
                .child(tabs)
                .child(out.child(smart::panel(i, profile, ready)));
        }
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
                let t = clashlite::i18n::t();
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
                        .group(clashlite::i18n::t().targets.group),
                );
            }
        }
        for ch in &profile.routes.chains {
            if seen.insert(ch.name.clone()) {
                choices.push(
                    nsh_base::SelectItem::new(ch.name.clone(), ch.name.clone())
                        .group(clashlite::i18n::t().targets.node),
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
                    if !site && clashlite::routing::validate_process(&name).is_err() {
                        i.notice.set(r.invalid_process.into());
                        return;
                    }
                    if site && name != clashlite::routing::GITHUB {
                        let Some(host) = clashlite::routing::domain(&name) else {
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
        });
    let mut editor = Some(editor);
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
        );
    let labels = [
        t().common.all,
        r.assigned,
        r.unset,
        r.running,
        r.not_running,
    ];
    let filter = f.tab.get();
    let filters = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(f.search(r.search))
        .child(
            dropdown(move || labels[filter].to_owned())
                .items(
                    labels
                        .iter()
                        .map(|label| nsh_base::SelectItem::new(*label, *label))
                        .collect::<Vec<_>>(),
                )
                .value(Some(SharedString::from(labels[filter])))
                .w(px(124.))
                .on_change(move |v: &Option<SharedString>| {
                    if let Some(k) = labels.iter().position(|l| Some(*l) == v.as_deref()) {
                        f.page.set(0);
                        f.tab.set(k);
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
            s.phase == Phase::Running && s.mode != clashlite::proxy::ProxyMode::Rule,
            |v| {
                v.child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(warning(r.rule_mode_only))
                        .child(action(r.switch_rule_mode, ready, || {
                            session::send(Message::Proxy(clashlite::proxy::Request::Mode(
                                clashlite::proxy::ProxyMode::Rule,
                            )))
                        })),
                )
            },
        )
        .child(filters)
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
        let by_name: std::collections::HashMap<_, _> =
            catalog.iter().map(|a| (a.exe.to_lowercase(), a)).collect();
        let lookup = |name: &str| {
            let key = name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(name)
                .to_lowercase();
            by_name
                .get(&key)
                .or_else(|| by_name.get(&format!("{key}.exe")))
                .copied()
        };
        let limit = (f.page.get() + 1) * 20;
        let mut rows = Vec::new();
        for (site, map) in [(false, &routes.apps), (true, &routes.sites)] {
            for (name, dest) in map {
                let kind = if site { r.kind_site } else { r.kind_app };
                let app = if site { None } else { lookup(name) };
                if matches_filter(filter, true, app.map(|a| a.running))
                    && (q.is_empty()
                        || format!("{kind} {name} {dest}").to_lowercase().contains(&q)
                        || app.is_some_and(|a| a.search.contains(&q)))
                {
                    rows.push((site, name.as_str(), dest, None));
                }
            }
        }
        for (rule, dest) in &routes.overrides {
            let app = rule.process().and_then(lookup);
            if matches_filter(filter, true, app.map(|a| a.running))
                && (q.is_empty()
                    || format!("{} {dest}", rule.line).to_lowercase().contains(&q)
                    || app.is_some_and(|a| a.search.contains(&q)))
            {
                rows.push((false, rule.process().unwrap_or_default(), dest, Some(rule)));
            }
        }
        let mut apps = local_apps(&catalog, &routes, &q);
        apps.retain(|&idx| matches_filter(filter, false, Some(catalog[idx].running)));
        let total = apps.len();
        let list_empty = rows.is_empty();
        if !list_empty {
            list = list.child(subtle(r.assigned));
        }
        for (website, key, dest, rule) in rows {
            let exe = key.rsplit(['/', '\\']).next().unwrap_or(key);
            let path = if key != exe {
                key
            } else {
                lookup(exe).map_or("", |a| a.shortcut.as_str())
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
            if let Some(rule) = rule {
                let mut parts = rule.line.split(',').map(str::trim);
                let kind = parts.next().unwrap_or_default();
                content = content
                    .child(tag(kind, muted()))
                    .when(rule.process().is_some(), |v| {
                        v.child(app_mark(i, exe, path))
                    });
                if !matches!(kind.to_ascii_uppercase().as_str(), "MATCH" | "FINAL") {
                    content = content.child(name_text(parts.next().unwrap_or_default()));
                }
            } else {
                content = content
                    .child(tag(if website { r.kind_site } else { r.kind_app }, muted()))
                    .when(!website, |v| v.child(app_mark(i, exe, path)))
                    .child(name_text(key));
            }
            content = content.child(arrow()).child(tag(
                dest.clone(),
                if missing.contains(dest) {
                    danger_color()
                } else {
                    accent()
                },
            ));
            let mut row = view()
                .flex_row()
                .gap_2()
                .py(px(6.))
                .items_center()
                .child(content);
            let dest = dest.clone();
            if let Some(rule) = rule {
                let edit = rule.clone();
                let restore = rule.clone();
                row = row
                    .child(compact(r.retarget, ready, move || {
                        i.edit_app("");
                        i.target.set(dest.clone());
                        i.retarget.set(Some(edit.clone()));
                    }))
                    .child(compact(t().common.restore, ready, move || {
                        save(Operation::Retarget {
                            id,
                            rule: restore.clone(),
                            target: None,
                        })
                    }));
            } else {
                let name = key.to_owned();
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
            }
            list = list.child(divider()).child(row);
        }
        if total > 0 {
            list = list.child(view().py(px(8.)).child(subtle(r.local_apps)));
            // Share the catalog with virtual rows. Only the filtered order changes.
            apps.truncate(limit);
            let indices = std::rc::Rc::new(apps);
            let row_indices = indices.clone();
            let row_catalog = catalog.clone();
            list = list.child(
                nsh_core::element::list(indices.len(), move |at| {
                    let indices = row_indices.clone();
                    let catalog = row_catalog.clone();
                    dynamic(move || {
                        let Some(&idx) = indices.get(at.index()) else {
                            return view();
                        };
                        view().child(divider()).child(app_row(i, &catalog[idx]))
                    })
                })
                .key_at(move |idx| indices.get(idx).map(|&n| catalog[n].exe.clone()))
                .viewport(nsh_core::ListViewport::Parent)
                .estimated_item_size(px(45.))
                .w_full(),
            );
        }
        list.when(total == 0 && list_empty, |v| {
            v.child(
                view()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .py(px(12.))
                    .child(subtle(t().common.no_records)),
            )
        })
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
    use super::*;
    #[test]
    fn assignments_move_local_apps_and_removal_restores_them() {
        let app = |exe: &str| apps::Application {
            exe: exe.into(),
            label: exe.into(),
            search: exe.to_lowercase(),
            shortcut: String::new(),
            parents: vec![],
            running: false,
        };
        let catalog = [app("Player.exe"), app("player.exe"), app("Mail.exe")];
        assert_eq!(app_name(&catalog[0]), "Player.exe");
        let mut labeled = app("MiService.exe");
        labeled.label = "MiService".into();
        assert_eq!(app_name(&labeled), "MiService.exe");
        let mut routes = clashlite::routing::Routes::default();
        routes.sites.insert("example.org".into(), "DIRECT".into());
        assert_eq!(local_apps(&catalog, &routes, "").len(), 2);
        routes.apps.insert("PLAYER.EXE".into(), "DIRECT".into());
        assert_eq!(local_apps(&catalog, &routes, "").len(), 1);
        assert!(local_apps(&catalog, &routes, "play").is_empty());
        routes.apps.clear();
        assert_eq!(local_apps(&catalog, &routes, "play"), [0]);
    }
    #[test]
    fn filter_keeps_websites_out_of_process_states() {
        for (assigned, state, expected) in [
            (true, None, [true, true, false, false, false]),
            (true, Some(true), [true, true, false, true, false]),
            (false, Some(false), [true, false, true, false, true]),
        ] {
            assert_eq!(
                std::array::from_fn(|i| matches_filter(i, assigned, state)),
                expected
            );
        }
    }
}
