//! The user's own rules, rule sets, proxy groups and proxy chains. They live beside the profile
//! and are injected when the configuration is generated, so a subscription update never loses them.
use super::*;
mod chains;
pub(in crate::ui) use chains::chains_modal;
use clashlite::routing::{BEHAVIORS, Chain, Custom, FORMATS, GROUP_KINDS, Group, KINDS, RuleSet};

#[derive(Clone, Copy)]
pub(in crate::ui) struct CustomForm {
    kind: Signal<String>,
    value: Signal<String>,
    target: Signal<String>,
    set_name: Signal<String>,
    set_url: Signal<String>,
    behavior: Signal<String>,
    format: Signal<String>,
    /// `Some(None)` creates a group, `Some(Some(i))` edits the i-th one.
    group: Signal<Option<Option<usize>>>,
    group_name: Signal<String>,
    group_kind: Signal<String>,
    members: Signal<Vec<String>>,
    test_url: Signal<String>,
    interval: Signal<String>,
    chain_state: chains::ChainModalState,
    batch_open: Signal<bool>,
    batch_text: Signal<String>,
    match_query: Signal<String>,
    error: Signal<String>,
}
impl CustomForm {
    pub(in crate::ui) fn modal_open(self) -> bool {
        self.group.get().is_some() || self.chain_state.is_editor_open()
    }
    pub(in crate::ui) fn new() -> Self {
        Self {
            kind: signal(KINDS[0].into()),
            value: signal(String::new()),
            target: signal(String::new()),
            set_name: signal(String::new()),
            set_url: signal(String::new()),
            behavior: signal(BEHAVIORS[0].into()),
            format: signal(FORMATS[0].into()),
            group: signal(None),
            group_name: signal(String::new()),
            group_kind: signal(GROUP_KINDS[0].into()),
            members: signal(Vec::new()),
            test_url: signal(String::new()),
            interval: signal("300".into()),
            chain_state: chains::ChainModalState::new(),
            batch_open: signal(false),
            batch_text: signal(String::new()),
            match_query: signal(String::new()),
            error: signal(String::new()),
        }
    }
}

pub(super) struct Lists {
    pub(super) id: u64,
    pub(super) rules: Vec<Custom>,
    pub(super) rule_sets: Vec<RuleSet>,
    pub(super) groups: Vec<Group>,
    pub(super) chains: Vec<Chain>,
}
impl Lists {
    pub(super) fn active() -> Option<Self> {
        let s = session::status();
        let p = s.library.cards.iter().find(|v| v.active)?;
        Some(Self {
            id: p.id,
            rules: p.routes.custom.clone(),
            rule_sets: p.routes.rule_sets.clone(),
            groups: p.routes.groups.clone(),
            chains: p.routes.chains.clone(),
        })
    }
    pub(super) fn save(self) {
        session::send(Message::Subscription(Operation::Custom {
            id: self.id,
            rules: self.rules,
            rule_sets: self.rule_sets,
            groups: self.groups,
            chains: self.chains,
        }));
    }
}

fn choice(
    current: Signal<String>,
    items: impl IntoIterator<Item = (String, String)>,
    label: impl Fn(&str) -> String + 'static,
) -> nsh_base::SelectElement {
    dropdown(move || label(&current.get()))
        .items(
            items
                .into_iter()
                .map(|(value, title)| nsh_base::SelectItem::new(value, title))
                .collect::<Vec<_>>(),
        )
        .value(move || Some(SharedString::from(current.get())))
        .on_change(move |v: &Option<SharedString>| {
            current.set(v.as_deref().unwrap_or_default().to_owned())
        })
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
}

fn plain(list: &[&'static str]) -> Vec<(String, String)> {
    list.iter().map(|k| ((*k).into(), (*k).into())).collect()
}

/// Rule targets: built-in policies, then the running profile's groups and nodes.
fn targets() -> Vec<(String, String)> {
    let r = &t().rules;
    let mut out = vec![
        ("DIRECT".into(), r.direct.into()),
        ("REJECT".into(), t().custom.reject.into()),
    ];
    out.extend(
        session::route_targets()
            .iter()
            .map(|(name, _)| (name.clone(), name.clone())),
    );
    if let Some(l) = Lists::active() {
        for g in l.groups {
            if !out.iter().any(|(n, _)| *n == g.name) {
                out.push((g.name.clone(), g.name));
            }
        }
        for ch in l.chains {
            if !out.iter().any(|(n, _)| *n == ch.name) {
                out.push((ch.name.clone(), ch.name));
            }
        }
    }
    out
}

pub(in crate::ui) fn rules_card(i: Inputs, ready: bool) -> impl IntoElement {
    let c = i.custom;
    let ct = &t().custom;
    let Some(lists) = Lists::active() else {
        return view().into_element();
    };
    let total = lists.rules.len();
    let mut rows = view().gap_1();
    for (k, rule) in lists.rules.iter().enumerate() {
        let row_key = format!("rule:{k}");
        rows = rows.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .py_1()
                .px_2()
                .rounded(px(CONTROL_RADIUS))
                .bg({
                    let row_key = row_key.clone();
                    move || {
                        if i.feedback.is_added_row(&row_key) {
                            feedback::added_row_tint()
                        } else if i.feedback.is_highlighted_row(&row_key) {
                            feedback::highlight_row_tint()
                        } else {
                            rgba(0).into()
                        }
                    }
                })
                .transition_colors()
                .duration(220.)
                .child(
                    text(format!("{},{}  →  {}", rule.kind, rule.value, rule.target))
                        .flex_1()
                        .number_of_lines(2),
                )
                .child(compact(ct.chain_move_up, ready && k > 0, move || {
                    if let Some(mut l) = Lists::active()
                        && k > 0
                        && k < l.rules.len()
                    {
                        l.rules.swap(k - 1, k);
                        l.save();
                    }
                }))
                .child(compact(
                    ct.chain_move_down,
                    ready && k + 1 < total,
                    move || {
                        if let Some(mut l) = Lists::active()
                            && k + 1 < l.rules.len()
                        {
                            l.rules.swap(k, k + 1);
                            l.save();
                        }
                    },
                ))
                .child(compact(t().common.remove, ready, move || {
                    if let Some(mut l) = Lists::active() {
                        if k < l.rules.len() {
                            l.rules.remove(k);
                        }
                        l.save();
                    }
                })),
        );
    }
    let rule_value_shake = feedback::field_shake_motion(i.feedback, "custom-rule-value");
    let rule_form = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(choice(c.kind, plain(&KINDS), str::to_owned).w(px(196.)))
        .child(
            view()
                .min_w(px(180.))
                .flex_1()
                .relative()
                .bind_motion(&rule_value_shake)
                .flex_row()
                .child(field(c.value, ct.value)),
        )
        .child(
            choice(c.target, targets(), |v| {
                if v.is_empty() {
                    t().rules.choose_target.into()
                } else {
                    v.to_owned()
                }
            })
            .searchable(true)
            .w(px(180.)),
        )
        .child(primary_action(ct.add, ready, move || {
            let rule = Custom {
                kind: c.kind.get_untracked(),
                value: c.value.get_untracked().trim().to_owned(),
                target: c.target.get_untracked(),
            };
            if rule.value.is_empty() || rule.target.is_empty() {
                i.notify_field_warn("custom-rule-value", t().rules.missing_fields, true);
                c.error.set(t().rules.missing_fields.into());
                return;
            }
            let Some(mut l) = Lists::active() else {
                return;
            };
            if let Some(dup_idx) = l
                .rules
                .iter()
                .position(|r| r.kind == rule.kind && r.value.eq_ignore_ascii_case(&rule.value))
            {
                i.clear_field_warn("custom-rule-value");
                c.error.set(String::new());
                i.feedback.highlight_row(&format!("rule:{dup_idx}"));
                i.notify_warn(ct.rule_exists);
                return;
            }
            let new_idx = l.rules.len();
            i.clear_field_warn("custom-rule-value");
            c.error.set(String::new());
            c.value.set(String::new());
            l.rules.push(rule);
            l.save();
            i.feedback.flash_added_row(&format!("rule:{new_idx}"));
        }));
    let exported = clashlite::routing::export_custom_rules(&lists.rules);
    let has_rules = !lists.rules.is_empty();
    let batch_modal = c.batch_open.get().then(|| {
        popup(
            view()
                .gap_3()
                .child(title(ct.batch_title))
                .child(subtle(ct.batch_hint))
                .child(
                    nsh_base::input()
                        .value(move || c.batch_text.get())
                        .placeholder(ct.batch_placeholder)
                        .multiline(true)
                        .h(px(180.))
                        .on_change(move |v: &str| c.batch_text.set(v.to_owned()))
                        .px_3()
                        .py_2()
                        .rounded(px(CONTROL_RADIUS))
                        .border_1()
                        .border_color(edge())
                        .bg(control())
                        .text_color(ink())
                        .text_size(px(TEXT_SMALL)),
                )
                .when(!c.error.get().is_empty(), |v| {
                    v.child(warning(c.error.get()))
                })
                .child(dialog_footer(vec![
                    action(t().common.cancel, true, move || {
                        c.error.set(String::new());
                        c.batch_open.set(false);
                    })
                    .into_element(),
                    dark_primary_action(ct.batch_import, ready, move || {
                        let raw = c.batch_text.get_untracked();
                        match clashlite::routing::parse_custom_rules_batch(&raw) {
                            Ok(parsed) => {
                                let Some(mut l) = Lists::active() else {
                                    return;
                                };
                                l.rules.extend(parsed);
                                c.error.set(String::new());
                                c.batch_text.set(String::new());
                                c.batch_open.set(false);
                                l.save();
                            }
                            Err(clashlite::routing::BatchRulesError::Line(line)) => {
                                let msg = ct.batch_invalid_line(line);
                                i.notify_warn(&msg);
                                c.error.set(msg);
                            }
                            Err(clashlite::routing::BatchRulesError::Empty) => {
                                i.notify_warn(ct.batch_empty);
                                c.error.set(ct.batch_empty.into());
                            }
                        }
                    })
                    .into_element(),
                ])),
            move || c.batch_open.set(false),
        )
    });
    card(
        view()
            .gap_3()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(title(ct.rules_title))
                    .child(view().flex_1())
                    .child(compact(ct.batch_import, ready, move || {
                        c.error.set(String::new());
                        c.batch_open.set(true);
                    }))
                    .child(compact(ct.batch_export, has_rules, move || {
                        if exported.is_empty() {
                            i.notify_warn(t().custom.batch_none);
                            return;
                        }
                        let text = exported.clone();
                        run_task(i.owner, async move {
                            let res = nsh_core::element::set_clipboard_text(text).await;
                            if matches!(res, nsh_core::element::ClipboardWrite::Failed) {
                                i.notify_error(t().files.copy_failed);
                            } else {
                                i.feedback.mark_copied("custom-export");
                                i.notify_info(t().custom.batch_exported);
                            }
                        });
                    })),
            )
            .child(subtle(ct.rules_hint))
            .child(rule_form)
            .when(lists.rules.is_empty(), |v| v.child(subtle(ct.rules_empty)))
            .child(rows)
            .when(!c.error.get().is_empty() && !c.batch_open.get(), |v| {
                v.child(warning(c.error.get()))
            })
            .when_some(batch_modal, |v, m| v.child(m)),
    )
    .into_element()
}

/// Interactive rule match tester card for the Rules page.
pub(in crate::ui) fn match_tester_card(
    i: Inputs,
    routes: &clashlite::routing::Routes,
) -> impl IntoElement {
    let ct = &t().custom;
    let query = i.custom.match_query;
    let current = query.get();
    let profile_rules = session::rules();
    let hit = (!current.trim().is_empty())
        .then(|| clashlite::routing::match_rule(&current, routes, &profile_rules.items));
    card(
        view()
            .gap_2()
            .child(title(ct.match_title))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        view()
                            .flex_1()
                            .flex_row()
                            .child(field(query, ct.match_placeholder)),
                    )
                    .when(!current.is_empty(), |v| {
                        v.child(compact(t().common.clear, true, move || {
                            query.set(String::new())
                        }))
                    }),
            )
            .when_some(hit, |v, res| match res {
                Some(m) => {
                    let source = match m.source {
                        clashlite::routing::MatchSource::Site => ct.match_src_site,
                        clashlite::routing::MatchSource::Custom => ct.match_src_custom,
                        clashlite::routing::MatchSource::Profile => ct.match_src_profile,
                    };
                    v.child(
                        text(ct.match_result(source, &m.line, &m.target))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(crate::ui::components::weight_semibold()),
                    )
                    .when(m.saw_dynamic, |v| v.child(subtle(ct.match_dynamic_note)))
                }
                None => v.child(subtle(ct.match_empty)),
            }),
    )
    .into_element()
}

pub(in crate::ui) fn sets_card(i: Inputs, ready: bool) -> impl IntoElement {
    let c = i.custom;
    let ct = &t().custom;
    let Some(lists) = Lists::active() else {
        return view().into_element();
    };
    let mut sets = view().gap_1();
    for (k, set) in lists.rule_sets.iter().enumerate() {
        sets = sets.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .py_1()
                .child(
                    view()
                        .flex_1()
                        .child(text(set.name.clone()).number_of_lines(1))
                        .child(subtle(format!(
                            "{} · {} · {}",
                            set.behavior, set.format, set.url
                        ))),
                )
                .child(compact(t().common.remove, ready, move || {
                    if let Some(mut l) = Lists::active() {
                        if let Some(set) = l.rule_sets.get(k).cloned() {
                            l.rule_sets.remove(k);
                            // Rules that point at a removed set would fail validation.
                            l.rules
                                .retain(|r| !(r.kind == "RULE-SET" && r.value == set.name));
                        }
                        l.save();
                    }
                })),
        );
    }
    let set_form = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(
            view()
                .w(px(140.))
                .flex_row()
                .child(field(c.set_name, ct.set_name)),
        )
        .child(
            view()
                .min_w(px(220.))
                .flex_1()
                .flex_row()
                .child(field(c.set_url, ct.set_url)),
        )
        .child(choice(c.behavior, plain(&BEHAVIORS), str::to_owned).w(px(120.)))
        .child(choice(c.format, plain(&FORMATS), str::to_owned).w(px(96.)))
        .child(primary_action(ct.add, ready, move || {
            let set = RuleSet {
                name: c.set_name.get_untracked().trim().to_owned(),
                url: c.set_url.get_untracked().trim().to_owned(),
                behavior: c.behavior.get_untracked(),
                format: c.format.get_untracked(),
            };
            if set.name.is_empty() || set.url.is_empty() {
                c.error.set(t().rules.missing_fields.into());
                return;
            }
            let Some(mut l) = Lists::active() else {
                return;
            };
            c.error.set(String::new());
            c.set_name.set(String::new());
            c.set_url.set(String::new());
            l.rule_sets.push(set);
            l.save();
        }));
    card(
        view()
            .gap_3()
            .child(title(ct.sets_title))
            .child(subtle(ct.sets_hint))
            .child(set_form)
            .when(lists.rule_sets.is_empty(), |v| {
                v.child(subtle(ct.sets_empty))
            })
            .child(sets)
            .when(!c.error.get().is_empty(), |v| {
                v.child(warning(c.error.get()))
            }),
    )
    .into_element()
}

fn open_group(c: CustomForm, edit: Option<(usize, &Group)>) {
    let g = edit.map(|(_, g)| g);
    c.group_name
        .set(g.map(|g| g.name.clone()).unwrap_or_default());
    c.group_kind
        .set(g.map_or(GROUP_KINDS[0], |g| g.kind.as_str()).into());
    c.members
        .set(g.map(|g| g.members.clone()).unwrap_or_default());
    c.test_url.set(g.map(|g| g.url.clone()).unwrap_or_default());
    c.interval
        .set(g.map_or(300, |g| g.interval.max(30)).to_string());
    c.error.set(String::new());
    c.group.set(Some(edit.map(|(k, _)| k)));
}

pub(in crate::ui) fn new_group(i: Inputs, initial_member: Option<String>) {
    open_group(i.custom, None);
    if let Some(member) = initial_member {
        i.custom.members.set(vec![member]);
    }
}

pub(in crate::ui) fn edit_group(i: Inputs, name: &str) {
    if let Some(lists) = Lists::active()
        && let Some((k, g)) = lists
            .groups
            .iter()
            .enumerate()
            .find(|(_, g)| g.name == name)
    {
        open_group(i.custom, Some((k, g)));
    }
}

/// Names of the groups this device adds to the active profile. Reads the
/// shared status snapshot directly so hot paths (the proxy header and board
/// rebuild on every delay tick) clone only the names they actually use,
/// never the active profile's rules, rule sets, groups, and chains.
pub(in crate::ui) fn group_names() -> std::collections::HashSet<String> {
    session::status()
        .library
        .cards
        .iter()
        .find(|v| v.active)
        .map(|p| p.routes.groups.iter().map(|g| g.name.clone()).collect())
        .unwrap_or_default()
}

/// Number of custom groups on the active profile, without cloning them.
pub(in crate::ui) fn group_count() -> usize {
    session::status()
        .library
        .cards
        .iter()
        .find(|v| v.active)
        .map_or(0, |p| p.routes.groups.len())
}

pub(in crate::ui) fn groups_card(i: Inputs) -> impl IntoElement {
    let c = i.custom;
    let ct = &t().custom;
    let s = session::status();
    let ready = !s.library.busy;
    let Some(lists) = Lists::active() else {
        return view().into_element();
    };
    let mut body = view().gap_2().child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(title(ct.groups_title))
            .child(view().flex_1())
            .child(action(ct.new_group, ready, move || open_group(c, None))),
    );
    body = body.child(subtle(ct.groups_hint));
    for (k, g) in lists.groups.iter().enumerate() {
        let edit = g.clone();
        body = body.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .py_1()
                .child(
                    view()
                        .flex_1()
                        .child(text(g.name.clone()).number_of_lines(1))
                        .child(subtle(format!("{} · {}", g.kind, g.members.join(", ")))),
                )
                .child(compact(t().common.edit, ready, move || {
                    open_group(c, Some((k, &edit)))
                }))
                .child(compact(t().common.remove, ready, move || {
                    if let Some(mut l) = Lists::active() {
                        if let Some(g) = l.groups.get(k).cloned() {
                            l.groups.remove(k);
                            l.rules.retain(|r| r.target != g.name);
                            for other in &mut l.groups {
                                other.members.retain(|m| *m != g.name);
                            }
                            l.groups.retain(|g| !g.members.is_empty());
                            l.chains.retain(|ch| !ch.hops.contains(&g.name));
                        }
                        l.save();
                    }
                })),
        );
    }
    let editor = c
        .group
        .get()
        .map(|editing| popup(group_editor(c, editing, ready), move || c.group.set(None)));
    card(body.when_some(editor, |v, e| v.child(e))).into_element()
}

fn group_editor(c: CustomForm, editing: Option<usize>, ready: bool) -> impl IntoElement {
    let ct = &t().custom;
    let kind = c.group_kind.get();
    let current = c.group_name.get();
    let chosen = c.members.get();
    let mut names: Vec<String> = vec!["DIRECT".into(), "REJECT".into()];
    names.extend(session::route_targets().iter().map(|(n, _)| n.clone()));
    if let Some(l) = Lists::active() {
        names.extend(l.groups.into_iter().map(|g| g.name));
        names.extend(l.chains.into_iter().map(|ch| ch.name));
    }
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| *n != current && seen.insert(n.clone()));
    let mut chips = view().flex_row().flex_wrap().gap_2();
    for name in names {
        let on = chosen.contains(&name);
        let label = name.clone();
        chips = chips.child(segment_button(&label, on, true, move || {
            let mut m = c.members.get_untracked();
            match m.iter().position(|v| *v == name) {
                Some(k) => {
                    m.remove(k);
                }
                None => m.push(name.clone()),
            }
            c.members.set(m);
        }));
    }
    view()
        .gap_3()
        .child(title(if editing.is_some() {
            ct.edit_group
        } else {
            ct.new_group
        }))
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(field(c.group_name, ct.group_name))
                .child(choice(c.group_kind, plain(&GROUP_KINDS), str::to_owned).w(px(150.))),
        )
        .when(kind != "select", |v| {
            v.child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(field(c.test_url, ct.test_url))
                    .child(
                        view()
                            .w(px(110.))
                            .flex_row()
                            .child(field(c.interval, ct.interval)),
                    ),
            )
        })
        .child(subtle(ct.members(chosen.len())))
        .child(chips)
        .when(!c.error.get().is_empty(), |v| {
            v.child(warning(c.error.get()))
        })
        .child(dialog_footer(vec![
            action(t().common.cancel, true, move || c.group.set(None)).into_element(),
            dark_primary_action(t().rules.save, ready, move || {
                let group = Group {
                    name: c.group_name.get_untracked().trim().to_owned(),
                    kind: c.group_kind.get_untracked(),
                    members: c.members.get_untracked(),
                    url: c.test_url.get_untracked().trim().to_owned(),
                    interval: c.interval.get_untracked().trim().parse().unwrap_or(300),
                };
                if group.name.is_empty() || group.members.is_empty() {
                    c.error.set(t().rules.missing_fields.into());
                    return;
                }
                let Some(mut l) = Lists::active() else {
                    return;
                };
                match editing.filter(|k| *k < l.groups.len()) {
                    Some(k) => {
                        let old = std::mem::replace(&mut l.groups[k], group.clone());
                        if old.name != group.name {
                            for r in &mut l.rules {
                                if r.target == old.name {
                                    r.target.clone_from(&group.name);
                                }
                            }
                            for g in &mut l.groups {
                                for m in &mut g.members {
                                    if *m == old.name {
                                        m.clone_from(&group.name);
                                    }
                                }
                            }
                            for ch in &mut l.chains {
                                for hop in &mut ch.hops {
                                    if *hop == old.name {
                                        hop.clone_from(&group.name);
                                    }
                                }
                            }
                        }
                    }
                    None => l.groups.push(group),
                }
                c.group.set(None);
                l.save();
            })
            .into_element(),
        ]))
}

pub(in crate::ui) fn new_chain(i: Inputs) {
    i.custom.chain_state.open_new();
}

/// Names of the proxy chains this device adds to the active profile.
/// Zero-clone internals: see [`group_names`].
pub(in crate::ui) fn chain_names() -> std::collections::HashSet<String> {
    session::status()
        .library
        .cards
        .iter()
        .find(|v| v.active)
        .map(|p| p.routes.chains.iter().map(|ch| ch.name.clone()).collect())
        .unwrap_or_default()
}

/// Number of proxy chains on the active profile, without cloning them.
pub(in crate::ui) fn chain_count() -> usize {
    session::status()
        .library
        .cards
        .iter()
        .find(|v| v.active)
        .map_or(0, |p| p.routes.chains.len())
}

/// Returns `(concrete_nodes, group_names)` from the active snapshot and local definitions,
/// excluding built-in policies and generated chain nodes so later hops only pick dialable nodes.
pub(super) fn chain_candidates(
    snapshot: &clashlite::proxy::Snapshot,
    lists: &Lists,
    editing_name: &str,
) -> (Vec<String>, Vec<String>) {
    let mut group_set: std::collections::HashSet<String> =
        snapshot.groups.iter().map(|g| g.name.clone()).collect();
    for g in &lists.groups {
        group_set.insert(g.name.clone());
    }
    let chain_set: std::collections::HashSet<&str> =
        lists.chains.iter().map(|ch| ch.name.as_str()).collect();
    let is_generated_hop = |name: &str| {
        chain_set.contains(name)
            || lists
                .chains
                .iter()
                .any(|ch| name.starts_with(&format!("{} #", ch.name)))
    };
    let mut concrete = Vec::new();
    for name in snapshot.nodes.keys() {
        if matches!(
            name.as_str(),
            "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "REJECT-DROP"
        ) || group_set.contains(name)
            || is_generated_hop(name)
        {
            continue;
        }
        concrete.push(name.clone());
    }
    let mut groups: Vec<String> = snapshot
        .groups
        .iter()
        .map(|g| g.name.clone())
        .filter(|name| name != "GLOBAL")
        .collect();
    for g in &lists.groups {
        if !groups.contains(&g.name) {
            groups.push(g.name.clone());
        }
    }
    for ch in &lists.chains {
        if ch.name != editing_name && !groups.contains(&ch.name) {
            groups.push(ch.name.clone());
        }
    }
    (concrete, groups)
}
