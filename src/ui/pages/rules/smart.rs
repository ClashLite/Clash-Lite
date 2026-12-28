use super::*;
use clashlite::smart::{Preset, Settings};

fn option(
    label: &'static str,
    checked: bool,
    enabled: bool,
    change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    nsh_base::checkbox()
        .checked(checked)
        .disabled(!enabled)
        .accessibility_label(label)
        .on_change(move |value: &bool| change(*value))
        .flex_row()
        .items_center()
        .gap_2()
        .py_2()
        .when(enabled, |v| v.cursor_pointer())
        .indicator_style(move |s| {
            s.size(px(16.))
                .rounded(px(4.))
                .border_1()
                .border_color(if checked { accent() } else { muted() })
                .bg(if checked { accent() } else { control() })
                .items_center()
                .justify_center()
        })
        .indicator(
            text(if checked { "✓" } else { "" })
                .text_size(px(TEXT_CAPTION))
                .text_color(surface()),
        )
        .child(text(label))
}

pub(super) fn panel(
    i: Inputs,
    profile: &clashlite::subscriptions::Card,
    ready: bool,
) -> impl IntoElement {
    let tr = &t().smart;
    let id = profile.id;
    let active = profile.routes.smart.as_ref();
    let app_rules = clashlite::smart::APP_RULES_SUPPORTED;
    let saved = active.map(|a| {
        let mut settings = a.settings.clone();
        settings.apps &= app_rules;
        settings
    });
    let draft = i.smart_draft;
    let current = draft
        .get()
        .filter(|(key, _)| *key == id)
        .map_or_else(|| saved.clone(), |(_, value)| value);
    let changed = saved != current;
    let selected = current.as_ref().map(|s| s.preset);
    let choices = [
        (None, tr.original, tr.off),
        (Some(Preset::Mainland), tr.mainland, tr.cn_hint),
        (Some(Preset::Overseas), tr.overseas, tr.abroad_hint),
    ];
    let modes = sliding_segmented(
        "smart-rules-modes",
        choices
            .into_iter()
            .map(|(mode, label, _)| {
                let current = current.clone();
                SegmentSpec::new(label, selected == mode, ready, move || {
                    if mode != selected {
                        let settings = mode.map(|preset| Settings {
                            preset,
                            target: String::new(),
                            dns: current.as_ref().is_some_and(|s| s.dns),
                            auto: current.as_ref().is_none_or(|s| s.auto),
                            apps: app_rules && current.as_ref().is_none_or(|s| s.apps),
                            prefer: current.as_ref().is_none_or(|s| s.prefer),
                        });
                        draft.set(Some((id, settings)));
                    }
                })
            })
            .collect(),
    );
    let mut body = view()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(title(tr.title))
                .child(
                    text(profile.name.clone())
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .flex_1()
                        .number_of_lines(1),
                ),
        )
        .child(view().flex_row().child(modes))
        .child(subtle(choices.iter().find(|c| c.0 == selected).unwrap().2));
    let mut valid = true;
    if let Some(settings) = current.clone() {
        let mut targets = session::route_targets().as_ref().clone();
        for g in &profile.routes.groups {
            if !targets.iter().any(|(name, _)| *name == g.name) {
                targets.push((g.name.clone(), true));
            }
        }
        for ch in &profile.routes.chains {
            if !targets.iter().any(|(name, _)| *name == ch.name) {
                targets.push((ch.name.clone(), false));
            }
        }
        targets.retain(|(name, _)| {
            !matches!(name.as_str(), "DIRECT" | "REJECT" | "PASS" | "REJECT-DROP")
        });
        let selected = targets.iter().find(|(name, _)| *name == settings.target);
        valid = selected.is_some();
        let hint = match selected {
            Some((_, true)) => tr.follow,
            Some((_, false)) => tr.fixed,
            None if settings.target.is_empty() => tr.missing,
            None => tr.unavailable,
        };
        let items = targets
            .into_iter()
            .map(|(name, group)| {
                nsh_base::SelectItem::new(name.clone(), name).group(if group {
                    t().targets.group
                } else {
                    t().targets.node
                })
            })
            .collect::<Vec<_>>();
        let target = settings.target.clone();
        let value = (!target.is_empty()).then(|| SharedString::from(target.clone()));
        let select = dropdown(move || {
            if target.is_empty() {
                t().rules.choose_target.into()
            } else {
                target.clone()
            }
        })
        .items(items)
        .searchable(true)
        .search_placeholder(t().rules.search_targets)
        .accessibility_label(tr.target)
        .value(value)
        .w(px(240.))
        .h(px(BTN_H))
        .disabled(!ready)
        .on_change({
            let settings = settings.clone();
            move |name: &Option<SharedString>| {
                if let Some(name) = name {
                    draft.set(Some((
                        id,
                        Some(Settings {
                            target: name.to_string(),
                            ..settings.clone()
                        }),
                    )));
                }
            }
        });
        let state = session::status();
        let dns_override = state.dns.custom || state.prefs.secure_dns;
        body = body
            .child(divider())
            .child(setting_row(tr.target, Some(hint.into()), select))
            .child(divider())
            .child(
                view()
                    .gap_1()
                    .child(option(
                        tr.apps,
                        app_rules && settings.apps,
                        ready && app_rules,
                        {
                            let settings = settings.clone();
                            move |apps| {
                                draft.set(Some((
                                    id,
                                    Some(Settings {
                                        apps,
                                        ..settings.clone()
                                    }),
                                )))
                            }
                        },
                    ))
                    .child(subtle(if app_rules {
                        tr.apps_hint
                    } else {
                        tr.apps_unavailable
                    })),
            )
            .child(divider())
            .child(
                view()
                    .gap_1()
                    .child(option(tr.prefer, settings.prefer, ready, {
                        let settings = settings.clone();
                        move |prefer| {
                            draft.set(Some((
                                id,
                                Some(Settings {
                                    prefer,
                                    ..settings.clone()
                                }),
                            )))
                        }
                    }))
                    .child(subtle(if settings.prefer {
                        tr.prefer_hint
                    } else {
                        tr.priority
                    })),
            )
            .child(divider())
            .child(
                view()
                    .gap_1()
                    .child(option(tr.dns, settings.dns, ready, {
                        let settings = settings.clone();
                        move |dns| {
                            draft.set(Some((
                                id,
                                Some(Settings {
                                    dns,
                                    ..settings.clone()
                                }),
                            )))
                        }
                    }))
                    .child(subtle(if dns_override {
                        tr.dns_override
                    } else {
                        tr.dns_hint
                    })),
            )
            .child(divider())
            .child(
                view()
                    .gap_1()
                    .child(option(tr.auto, settings.auto, ready, move |auto| {
                        draft.set(Some((
                            id,
                            Some(Settings {
                                auto,
                                ..settings.clone()
                            }),
                        )))
                    }))
                    .child(subtle(tr.auto_hint)),
            );
    }
    let mut footer = view().flex_row().flex_wrap().items_center().gap_2();
    if changed {
        footer = footer
            .child(action(t().common.cancel, ready, move || draft.set(None)))
            .child(primary_action(tr.apply, ready && valid, move || {
                save(Operation::Smart {
                    id,
                    settings: current.clone(),
                });
                draft.set(None);
            }));
    } else if let Some(active) = active {
        let source = if active.revision.is_empty()
            && (!app_rules || !active.settings.apps || active.app_revision.is_empty())
        {
            tr.builtin
        } else {
            tr.cached
        };
        footer = footer
            .child(subtle(source))
            .when(active.checked > 0, |v| {
                let (y, m, d) = clashlite::logs::civil((active.checked / 86400) as i64);
                v.child(subtle(tr.last_check(format!("{y}-{m:02}-{d:02} UTC"))))
            })
            .child(view().flex_1())
            .child(compact(tr.update, ready, move || {
                save(Operation::RefreshSmart(id))
            }));
    }
    if changed || active.is_some() {
        body = body.child(footer);
    }
    card(body)
}
