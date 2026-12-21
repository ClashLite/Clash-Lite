//! The user's own rules, rule sets and proxy groups. They live beside the profile and are
//! injected when the configuration is generated, so a subscription update never loses them.
use super::*;
use crate::routing::{BEHAVIORS, Custom, FORMATS, GROUP_KINDS, Group, KINDS, RuleSet};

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
    error: Signal<String>,
}
impl CustomForm {
    pub(in crate::ui) fn modal_open(self) -> bool {
        self.group.get().is_some()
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
            error: signal(String::new()),
        }
    }
}

struct Lists {
    id: u64,
    rules: Vec<Custom>,
    rule_sets: Vec<RuleSet>,
    groups: Vec<Group>,
}
impl Lists {
    fn active() -> Option<Self> {
        let s = session::status();
        let p = s.library.cards.iter().find(|v| v.active)?;
        Some(Self {
            id: p.id,
            rules: p.routes.custom.clone(),
            rule_sets: p.routes.rule_sets.clone(),
            groups: p.routes.groups.clone(),
        })
    }
    fn save(self) {
        session::send(Message::Subscription(Operation::Custom {
            id: self.id,
            rules: self.rules,
            rule_sets: self.rule_sets,
            groups: self.groups,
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
    }
    out
}

pub(in crate::ui) fn rules_card(i: Inputs, ready: bool) -> impl IntoElement {
    let c = i.custom;
    let ct = &t().custom;
    let Some(lists) = Lists::active() else {
        return view().into_element();
    };
    let mut rows = view().gap_1();
    for (k, rule) in lists.rules.iter().enumerate() {
        rows = rows.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .py_1()
                .child(
                    text(format!("{},{}  →  {}", rule.kind, rule.value, rule.target))
                        .flex_1()
                        .number_of_lines(2),
                )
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
                c.error.set(t().rules.missing_fields.into());
                return;
            }
            let Some(mut l) = Lists::active() else {
                return;
            };
            c.error.set(String::new());
            c.value.set(String::new());
            l.rules.push(rule);
            l.save();
        }));
    card(
        view()
            .gap_3()
            .child(title(ct.rules_title))
            .child(subtle(ct.rules_hint))
            .child(rule_form)
            .when(lists.rules.is_empty(), |v| v.child(subtle(ct.rules_empty)))
            .child(rows)
            .when(!c.error.get().is_empty(), |v| {
                v.child(warning(c.error.get()))
            })
            .child(library::feedback()),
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
            })
            .child(library::feedback()),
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

/// Names of the groups this device adds to the active profile.
pub(in crate::ui) fn group_names() -> std::collections::HashSet<String> {
    Lists::active()
        .map(|l| l.groups.into_iter().map(|g| g.name).collect())
        .unwrap_or_default()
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
            primary_action(t().rules.save, ready, move || {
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
