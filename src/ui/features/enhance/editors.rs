//! All four v4 editors (`rules.png`, `nodes.png`, `config.png`, `script.png`,
//! `light.png`, `narrow.png`): single-layer settings-style split sections
//! (~23% monochrome icon+title column, right controls, hairline dividers),
//! fixed 60px header/footer, draft save vs explicit Review & Enable flow.

use super::state::{
    DisplayKind, EnhanceState, Overlay, RULE_TYPES, build_rule_definition, format_path_json,
    normal_sources, parse_path_text, rule_line, rule_type_label, send, source_groups_list,
    source_name, source_nodes_list, source_rules_list, suggest_rule_name,
};
use crate::ui::components::{
    ALIGN_LEFT, ARROW_LEFT_RIGHT, CHECK, CHEVRON_LEFT, CHIP_RADIUS, CODE, CONTROL_RADIUS, EYE,
    LAYERS, MOTION_FAST, PENCIL, PRESSED_OPACITY, PRESSED_SCALE, SEARCH, SHIELD_CHECK, SPLIT,
    TEXT_CAPTION, TEXT_SMALL, accent, danger_color, edge, fixed, group_rule, hover_fill, ink,
    muted, on_primary, primary_fill, selected_fill, surface, surface_alt, symbol, warn_color,
    weight_medium, weight_semibold,
};
use clashlite::features::enhance::i18n::tr;
use nsh_base::button;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::collections::HashSet;

// ---------------------------------------------------------------------------
// Shared v4 editor chrome
// ---------------------------------------------------------------------------

fn editor_header(state: EnhanceState, dk: DisplayKind, title: &'static str) -> impl IntoElement {
    let compact = state.panel_width.get() < 600.;
    view()
        .w_full()
        .h(px(if compact { 52. } else { 60. }))
        .flex_shrink(0.)
        .px(if compact { px(16.) } else { px(24.) })
        .border_b_1()
        .border_color(group_rule())
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    button()
                        .test_id("enhance-editor-back")
                        .on_press(move || state.request_back())
                        .w(px(28.))
                        .h(px(28.))
                        .ml(px(-6.))
                        .rounded(px(CONTROL_RADIUS))
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(hover_fill()))
                        .child(symbol(CHEVRON_LEFT, 18., ink())),
                )
                .child(
                    text(title)
                        .text_size(px(if compact { 15. } else { 17. }))
                        .font_weight(weight_semibold())
                        .text_color(ink())
                        .number_of_lines(1),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .when(dk == DisplayKind::Rule, |v| {
                    v.child(
                        button()
                            .on_press(move || state.overlay.set(Some(Overlay::RuleBatch)))
                            .px_2()
                            .py_1()
                            .rounded(px(CHIP_RADIUS))
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(
                                text(tr("enhance.v4.rule_batch_btn"))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted()),
                            ),
                    )
                })
                .when(dk == DisplayKind::Script, |v| {
                    v.child(
                        button()
                            .on_press(move || state.overlay.set(Some(Overlay::ScriptLibrary)))
                            .px_2()
                            .py_1()
                            .rounded(px(CHIP_RADIUS))
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(
                                text(tr("enhance.v4.script_library"))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted()),
                            ),
                    )
                })
                .child(
                    button()
                        .on_press(move || state.overlay.set(Some(Overlay::Help(dk))))
                        .px_2()
                        .py_1()
                        .rounded(px(CHIP_RADIUS))
                        .cursor_pointer()
                        .hover(|s| s.bg(hover_fill()))
                        .child(
                            text(tr("enhance.v4.help"))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        ),
                ),
        )
}

fn editor_footer(
    state: EnhanceState,
    status_text: impl Fn() -> String + 'static,
    on_save: impl Fn(bool) + Clone + 'static,
) -> impl IntoElement {
    let on_draft = on_save.clone();
    let on_trust = on_save;
    dynamic(move || {
        let compact = state.panel_width.get() < 600.;
        let on_draft = on_draft.clone();
        let on_trust = on_trust.clone();
        view()
            .w_full()
            .h(px(if compact { 52. } else { 60. }))
            .flex_shrink(0.)
            .px(if compact { px(16.) } else { px(24.) })
            .border_t_1()
            .border_color(group_rule())
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(7.))
                    .min_w(px(0.))
                    .flex_1()
                    .child(symbol(SHIELD_CHECK, 15., muted()))
                    .child(
                        text(status_text())
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .number_of_lines(1),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink(0.)
                    .child(
                        button()
                            .test_id("enhance-editor-cancel")
                            .on_press(move || state.request_back())
                            .h(px(32.))
                            .px_3()
                            .rounded(px(CONTROL_RADIUS))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(
                                text(tr("enhance.v4.cancel"))
                                    .text_size(px(TEXT_SMALL))
                                    .text_color(muted()),
                            ),
                    )
                    .child(
                        button()
                            .test_id("enhance-save-draft")
                            .on_press(move || on_draft(false))
                            .h(px(32.))
                            .px_3()
                            .rounded(px(CONTROL_RADIUS))
                            .border_1()
                            .border_color(edge())
                            .bg(surface())
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .transition()
                            .duration(MOTION_FAST)
                            .hover(|s| s.bg(hover_fill()))
                            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            .child(
                                text(tr("enhance.v4.save_draft"))
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(weight_medium())
                                    .text_color(ink()),
                            ),
                    )
                    .child(
                        button()
                            .test_id("enhance-check-enable")
                            .on_press(move || on_trust(true))
                            .h(px(32.))
                            .px_4()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(primary_fill())
                            .text_color(on_primary())
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .transition()
                            .duration(MOTION_FAST)
                            .hover(|s| s.opacity(0.92))
                            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            .child(
                                text(tr("enhance.v4.check_enable"))
                                    .text_size(px(13.))
                                    .font_weight(weight_semibold()),
                            ),
                    ),
            )
    })
}

fn split_row(
    compact: bool,
    first: bool,
    icon: &'static str,
    label: &'static str,
    right: impl IntoElement,
) -> impl IntoElement {
    let left = view()
        .flex_row()
        .items_center()
        .gap(px(9.))
        .h(px(if compact { 24. } else { 32. }))
        .when(!compact, |v| v.w(px(152.)).flex_shrink(0.))
        .child(symbol(icon, 16., muted()))
        .child(
            text(label)
                .text_size(px(14.))
                .font_weight(weight_semibold())
                .text_color(ink())
                .number_of_lines(1),
        );
    view()
        .w_full()
        .py(if compact { px(9.) } else { px(16.) })
        .when(!first, |v| v.border_t_1().border_color(group_rule()))
        .when(compact, |v| v.flex_col().gap(px(6.)))
        .when(!compact, |v| v.flex_row().items_start().gap(px(14.)))
        .child(left)
        .child(view().flex_1().min_w(px(0.)).child(right))
}

fn scope_dropdown(state: EnhanceState) -> impl IntoElement {
    let sources = normal_sources();
    let cur = if state.draft_scope.get() == "global" {
        "global".to_owned()
    } else {
        state.draft_profile.get()
    };
    let label = if cur == "global" {
        tr("enhance.v4.scope_global").to_owned()
    } else {
        source_name(&cur)
    };
    let mut items = vec![nsh_base::SelectItem::new(
        "global".to_owned(),
        tr("enhance.v4.scope_global").to_owned(),
    )];
    for (id, name, _) in sources {
        items.push(nsh_base::SelectItem::new(id, name));
    }
    crate::ui::components::dropdown(move || label.clone())
        .items(items)
        .value(move || Some(SharedString::from(cur.clone())))
        .on_change(move |v: &Option<SharedString>| {
            let Some(chosen) = v.as_deref() else {
                return;
            };
            if chosen == "global" {
                state.draft_scope.set("global".into());
                state.draft_profile.set(String::new());
            } else {
                state.draft_scope.set("profile".into());
                state.draft_profile.set(chosen.to_owned());
            }
        })
        .h(px(32.))
        .min_w(px(126.))
        .rounded(px(CONTROL_RADIUS))
}

fn basic_info_section(state: EnhanceState, compact: bool, inline_scope: bool) -> impl IntoElement {
    let name_input = nsh_base::input()
        .test_id("enhance-name-input")
        .value(move || state.draft_name.get())
        .on_change(move |v: &str| {
            state.draft_name.set(v.to_owned());
            state.draft_name_touched.set(true);
            state.draft_error.set(String::new());
        })
        .placeholder(tr("enhance.ui.name_placeholder"))
        .flex_1()
        .min_w(px(0.))
        .h(px(33.))
        .px_3()
        .rounded(px(8.))
        .border_1()
        .border_color(edge())
        .bg(surface_alt())
        .text_color(ink())
        .text_size(px(13.5))
        .focus(|s| s.border_color(accent()));

    let right = if inline_scope || compact {
        view()
            .w_full()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap(px(12.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(180.))
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        text(tr("enhance.v4.name"))
                            .text_size(px(13.))
                            .text_color(ink())
                            .flex_shrink(0.),
                    )
                    .child(name_input),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .flex_shrink(0.)
                    .child(
                        text(tr("enhance.v4.apply_to"))
                            .text_size(px(13.))
                            .text_color(ink()),
                    )
                    .child(scope_dropdown(state)),
            )
            .into_element()
    } else {
        view()
            .w_full()
            .gap(px(12.))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        text(tr("enhance.v4.name"))
                            .text_size(px(13.))
                            .text_color(ink())
                            .w(px(48.))
                            .flex_shrink(0.),
                    )
                    .child(name_input),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        text(tr("enhance.v4.apply_to"))
                            .text_size(px(13.))
                            .text_color(ink()),
                    )
                    .child(scope_dropdown(state)),
            )
            .into_element()
    };

    split_row(compact, true, PENCIL, tr("enhance.v4.basic_info"), right)
}

fn commit_item(
    state: EnhanceState,
    kind: &str,
    definition: Value,
    summary_text: String,
    trust_after: bool,
) {
    let name = state.draft_name.get_untracked().trim().to_owned();
    if name.is_empty() {
        state.draft_error.set(tr("enhance.ui.need_name").to_owned());
        return;
    }
    let scope = state.draft_scope.get_untracked();
    let profile_id = if scope == "profile" {
        let p = state.draft_profile.get_untracked();
        if p.is_empty() {
            state.draft_error.set(tr("enhance.ui.choose").to_owned());
            return;
        }
        Some(format!("native-{p}"))
    } else {
        None
    };
    let editing_id = state.editing_id.get_untracked();
    let payload = json!({"item": {
        "id": editing_id,
        "name": name,
        "kind": kind,
        "scope": scope,
        "profile_id": profile_id,
        "source": "manual",
        "format_version": 1,
        "definition": definition,
    }});
    state.draft_error.set(String::new());
    send("save", payload, None);

    let snap = clashlite::features::enhance::snapshot();
    let saved_item = snap["items"]
        .as_array()
        .and_then(|arr| {
            if !editing_id.is_empty() {
                arr.iter().find(|it| it["id"].as_str() == Some(&editing_id))
            } else {
                arr.iter()
                    .rev()
                    .find(|it| it["name"].as_str() == Some(&name))
            }
        })
        .cloned();
    if let Some(err) = snap["last_event"]
        .as_object()
        .filter(|ev| ev.get("ok").and_then(Value::as_bool) == Some(false))
        .and_then(|ev| ev.get("diagnostics"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    {
        state.draft_error.set(super::state::diagnostic_text(err));
        return;
    }
    if trust_after && let Some(item) = saved_item {
        let id = item["id"].as_str().unwrap_or("").to_owned();
        let digest = item["digest"].as_str().unwrap_or("").to_owned();
        let scope_label = if scope == "global" {
            tr("enhance.v4.scope_global").to_owned()
        } else {
            source_name(&state.draft_profile.get_untracked())
        };
        state.view.set(super::state::EnhanceView::List);
        state.overlay.set(Some(Overlay::TrustReview {
            item_id: id,
            name,
            scope_label,
            summary: summary_text,
            digest,
            revoke: false,
        }));
    } else {
        state.view.set(super::state::EnhanceView::List);
    }
}

fn error_line(state: EnhanceState) -> impl IntoElement {
    when(
        move || !state.draft_error.get().is_empty(),
        move || {
            text(move || state.draft_error.get())
                .text_size(px(TEXT_CAPTION))
                .text_color(warn_color())
                .pt_2()
        },
    )
}

// ---------------------------------------------------------------------------
// 1. Routing Rule Editor (`rules.png` / `narrow.png`)
// ---------------------------------------------------------------------------

pub(super) fn rule_editor(state: EnhanceState) -> impl IntoElement {
    let title = if state.editing_id.get_untracked().is_empty() {
        tr("enhance.v4.rule_new")
    } else {
        tr("enhance.v4.rule_edit")
    };
    let on_save = move |trust: bool| {
        let rt = state.rule_type.get_untracked();
        let val = state.rule_value.get_untracked().trim().to_owned();
        let pos = state.rule_pos.get_untracked();
        if pos != "delete" && val.is_empty() {
            state.draft_error.set(tr("enhance.ui.need_name").to_owned());
            return;
        }
        let target = match state.rule_target_kind.get_untracked().as_str() {
            "reject" => "REJECT".to_owned(),
            "group" => {
                let g = state.rule_target_group.get_untracked();
                if g.is_empty() { "PROXY".to_owned() } else { g }
            }
            _ => "DIRECT".to_owned(),
        };
        let nr = state.rule_no_resolve.get_untracked();
        let def = build_rule_definition(&rt, &val, &target, nr, &pos);
        let preview = rule_line(&rt, &val, &target, nr);
        commit_item(state, "merge", def, preview, trust);
    };

    let body = dynamic(move || {
        let compact = state.panel_width.get() < 600.;
        let rt = state.rule_type.get();
        let rv = state.rule_value.get();
        let tk = state.rule_target_kind.get();
        let tg = state.rule_target_group.get();
        let pos = state.rule_pos.get();
        let nr = state.rule_no_resolve.get();
        let src = if state.draft_scope.get() == "profile" {
            state.draft_profile.get()
        } else {
            state.selected_source.get()
        };
        let groups = source_groups_list(&src);
        let (existing_rules, has_fallback) = source_rules_list(&src);

        let target_str: String = match tk.as_str() {
            "reject" => "REJECT".to_owned(),
            "group" => {
                if tg.is_empty() {
                    groups
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "PROXY".to_owned())
                } else {
                    tg.clone()
                }
            }
            _ => "DIRECT".to_owned(),
        };
        let target_for_dropdown = target_str.clone();
        let type_items: Vec<nsh_base::SelectItem> = RULE_TYPES
            .iter()
            .map(|&t| nsh_base::SelectItem::new(t.to_owned(), rule_type_label(t).to_owned()))
            .collect();
        let hint = match rt.as_str() {
            "DOMAIN-SUFFIX" => tr("enhance.v4.rule_hint_suffix")
                .replace("{val}", if rv.is_empty() { "example.com" } else { &rv }),
            "DOMAIN" => tr("enhance.v4.rule_hint_domain").to_owned(),
            "DOMAIN-KEYWORD" => tr("enhance.v4.rule_hint_keyword").to_owned(),
            "IP-CIDR" | "IP-CIDR6" => tr("enhance.v4.rule_hint_cidr").to_owned(),
            "PROCESS-NAME" => tr("enhance.v4.rule_hint_process").to_owned(),
            _ => tr("enhance.v4.rule_hint_geo").to_owned(),
        };

        let match_right = view()
            .w_full()
            .gap(px(8.))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        crate::ui::components::dropdown(move || rule_type_label(&rt).to_owned())
                            .items(type_items)
                            .value(move || Some(SharedString::from(state.rule_type.get())))
                            .on_change(move |v: &Option<SharedString>| {
                                if let Some(t) = v.as_deref() {
                                    state.rule_type.set(t.to_owned());
                                }
                            })
                            .h(px(33.))
                            .w(px(124.))
                            .rounded(px(8.)),
                    )
                    .child(
                        nsh_base::input()
                            .test_id("enhance-rule-value-input")
                            .value(move || state.rule_value.get())
                            .on_change(move |v: &str| {
                                state.rule_value.set(v.to_owned());
                                if !state.draft_name_touched.get_untracked() {
                                    let suggested = suggest_rule_name(
                                        &state.rule_type.get_untracked(),
                                        v,
                                        &state.rule_target_kind.get_untracked(),
                                    );
                                    state.draft_name.set(suggested);
                                }
                                state.draft_error.set(String::new());
                            })
                            .placeholder("office.example")
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(33.))
                            .px_3()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(edge())
                            .bg(surface_alt())
                            .text_color(ink())
                            .text_size(px(13.5))
                            .focus(|s| s.border_color(accent())),
                    ),
            )
            .child(text(hint).text_size(px(TEXT_CAPTION)).text_color(muted()))
            .when(
                matches!(
                    state.rule_type.get().as_str(),
                    "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET"
                ),
                |v| {
                    v.child(
                        button()
                            .on_press(move || {
                                state
                                    .rule_no_resolve
                                    .set(!state.rule_no_resolve.get_untracked())
                            })
                            .flex_row()
                            .items_center()
                            .gap(px(7.))
                            .cursor_pointer()
                            .child(
                                view()
                                    .w(px(15.))
                                    .h(px(15.))
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(if nr { primary_fill() } else { edge() })
                                    .bg(if nr { primary_fill() } else { rgba(0).into() })
                                    .items_center()
                                    .justify_center()
                                    .when(nr, |b| b.child(symbol(CHECK, 10., fixed(0xffffff)))),
                            )
                            .child(
                                text(tr("enhance.v4.no_resolve"))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted()),
                            ),
                    )
                },
            );

        // Target segmented control + group picker + position dropdown.
        let mut target_seg = view()
            .flex_row()
            .items_center()
            .self_start()
            .p(px(2.))
            .rounded(px(9.))
            .border_1()
            .border_color(group_rule())
            .bg(surface_alt());
        for (k, lbl) in [
            ("direct", tr("enhance.v4.target_direct")),
            ("group", tr("enhance.v4.target_group")),
            ("reject", tr("enhance.v4.target_reject")),
        ] {
            let active = tk == k;
            target_seg = target_seg.child(
                button()
                    .test_id(&format!("enhance-rule-target-{k}"))
                    .on_press(move || {
                        state.rule_target_kind.set(k.to_owned());
                        if !state.draft_name_touched.get_untracked() {
                            let s = suggest_rule_name(
                                &state.rule_type.get_untracked(),
                                &state.rule_value.get_untracked(),
                                k,
                            );
                            state.draft_name.set(s);
                        }
                    })
                    .h(px(26.))
                    .px_3()
                    .rounded(px(6.))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .bg(if active { surface() } else { rgba(0).into() })
                    .cursor_pointer()
                    .child(
                        text(lbl)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(if active {
                                weight_semibold()
                            } else {
                                weight_medium()
                            })
                            .text_color(if active { ink() } else { muted() }),
                    ),
            );
        }

        let pos_items = vec![
            nsh_base::SelectItem::new("top".to_owned(), tr("enhance.v4.pos_top").to_owned()),
            nsh_base::SelectItem::new("bottom".to_owned(), tr("enhance.v4.pos_bottom").to_owned()),
            nsh_base::SelectItem::new("delete".to_owned(), tr("enhance.v4.pos_delete").to_owned()),
        ];
        let pos_label = match pos.as_str() {
            "bottom" => tr("enhance.v4.pos_bottom"),
            "delete" => tr("enhance.v4.pos_delete"),
            _ => tr("enhance.v4.pos_top"),
        };
        let dup_found = !rv.trim().is_empty()
            && existing_rules.iter().any(|r| {
                r.to_ascii_lowercase().starts_with(&format!(
                    "{},{}",
                    state.rule_type.get().to_ascii_lowercase(),
                    rv.trim().to_ascii_lowercase()
                ))
            });
        let missing_group =
            tk == "group" && !groups.is_empty() && !groups.iter().any(|g| g == &target_str);

        let route_right = view()
            .w_full()
            .gap(px(12.))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(tr("enhance.v4.target"))
                            .text_size(px(13.))
                            .text_color(ink()),
                    )
                    .child(target_seg),
            )
            .when(tk == "group", |v| {
                let g_items: Vec<nsh_base::SelectItem> = groups
                    .iter()
                    .map(|g| nsh_base::SelectItem::new(g.clone(), g.clone()))
                    .collect();
                v.child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(
                            crate::ui::components::dropdown(move || target_for_dropdown.clone())
                                .items(g_items)
                                .value(move || {
                                    Some(SharedString::from(state.rule_target_group.get()))
                                })
                                .on_change(move |v: &Option<SharedString>| {
                                    if let Some(g) = v.as_deref() {
                                        state.rule_target_group.set(g.to_owned());
                                    }
                                })
                                .h(px(31.))
                                .min_w(px(150.))
                                .rounded(px(8.)),
                        ),
                )
            })
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(tr("enhance.v4.rule_pos"))
                            .text_size(px(13.))
                            .text_color(ink()),
                    )
                    .child(
                        crate::ui::components::dropdown(move || pos_label.to_owned())
                            .items(pos_items)
                            .value(move || Some(SharedString::from(state.rule_pos.get())))
                            .on_change(move |v: &Option<SharedString>| {
                                if let Some(p) = v.as_deref() {
                                    state.rule_pos.set(p.to_owned());
                                }
                            })
                            .h(px(31.))
                            .min_w(px(124.))
                            .rounded(px(8.)),
                    ),
            )
            .when(pos == "bottom" && has_fallback, |v| {
                v.child(
                    text(tr("enhance.v4.rule_fallback_warn"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
            })
            .when(dup_found, |v| {
                v.child(
                    text(tr("enhance.v4.rule_dup_warn"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
            })
            .when(missing_group, |v| {
                v.child(
                    text(tr("enhance.v4.rule_missing_target"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
            });

        let preview_row = view()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap(px(4.))
            .child(
                text(format!("{},", state.rule_type.get()))
                    .text_size(px(12.5))
                    .font_weight(weight_semibold())
                    .text_color(ink()),
            )
            .child(
                text(format!(
                    "{},",
                    if rv.trim().is_empty() {
                        "…"
                    } else {
                        rv.trim()
                    }
                ))
                .text_size(px(12.5))
                .text_color(muted()),
            )
            .child(
                text(if nr {
                    format!("{target_str}, no-resolve")
                } else {
                    target_str.to_owned()
                })
                .text_size(px(12.5))
                .font_weight(weight_medium())
                .text_color(accent()),
            );

        view()
            .w_full()
            .px(if compact { px(16.) } else { px(26.) })
            .pb_4()
            .child(basic_info_section(state, compact, compact))
            .child(split_row(
                compact,
                false,
                SEARCH,
                tr("enhance.v4.match_cond"),
                match_right,
            ))
            .child(split_row(
                compact,
                false,
                SPLIT,
                tr("enhance.v4.route_way"),
                route_right,
            ))
            .child(split_row(
                compact,
                false,
                ALIGN_LEFT,
                tr("enhance.v4.rule_preview"),
                preview_row,
            ))
            .child(error_line(state))
            .into_element()
    });

    view()
        .test_id("enhance-rule-editor")
        .w_full()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .child(editor_header(state, DisplayKind::Rule, title))
        .child(
            scroll()
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .scrollbar(true)
                .child(body),
        )
        .child(editor_footer(
            state,
            || tr("enhance.v4.save_hint").to_owned(),
            on_save,
        ))
}

// ---------------------------------------------------------------------------
// 2. Node Management Editor (`nodes.png` / `light.png`)
// ---------------------------------------------------------------------------

pub(super) fn nodes_editor(state: EnhanceState) -> impl IntoElement {
    let matched_and_pairs = move || -> Vec<(String, String)> {
        let mode = state.nodes_mode.get();
        let src = if state.draft_scope.get() == "profile" {
            state.draft_profile.get()
        } else {
            state.selected_source.get()
        };
        let nodes = source_nodes_list(&src);
        let search = state.nodes_search.get().trim().to_lowercase();
        let filtered: Vec<String> = nodes
            .into_iter()
            .filter(|n| search.is_empty() || n.to_lowercase().contains(&search))
            .collect();
        if mode == "dynamic" {
            let inc: Vec<String> = state
                .nodes_dyn_include
                .get()
                .split(',')
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            let exc: Vec<String> = state
                .nodes_dyn_exclude
                .get()
                .split(',')
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            let pat = state.nodes_dyn_pattern.get();
            let rep = state.nodes_dyn_rep.get();
            return filtered
                .into_iter()
                .filter(|n| {
                    let l = n.to_lowercase();
                    (inc.is_empty() || inc.iter().any(|k| l.contains(k)))
                        && !exc.iter().any(|k| l.contains(k))
                })
                .map(|n| {
                    let next = if pat.trim().is_empty() {
                        n.clone()
                    } else {
                        clashlite::features::enhance::dynamic_replace_preview(&n, pat.trim(), &rep)
                            .unwrap_or_else(|| n.clone())
                    };
                    (n, next)
                })
                .collect();
        }
        let find = state.nodes_find.get();
        let rep = state.nodes_replace.get();
        if find.is_empty() {
            return filtered.into_iter().map(|n| (n.clone(), n)).collect();
        }
        filtered
            .into_iter()
            .filter(|n| {
                if mode == "exact" {
                    n == &find
                } else {
                    n.contains(&find)
                }
            })
            .map(|n| {
                let next = if mode == "remove" {
                    String::new()
                } else if mode == "exact" {
                    rep.clone()
                } else {
                    n.replace(&find, &rep)
                };
                (n, next)
            })
            .collect()
    };

    let on_save = move |trust: bool| {
        let mode = state.nodes_mode.get_untracked();
        if mode == "dynamic" {
            let inc: Vec<Value> = state
                .nodes_dyn_include
                .get_untracked()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_owned()))
                .collect();
            let exc: Vec<Value> = state
                .nodes_dyn_exclude
                .get_untracked()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_owned()))
                .collect();
            let pat = state.nodes_dyn_pattern.get_untracked().trim().to_owned();
            let rep = state.nodes_dyn_rep.get_untracked();
            let def = json!({
                "format": 1,
                "op": "dynamic",
                "include": inc,
                "exclude": exc,
                "pattern": pat,
                "replacement": rep,
                "action": "rename",
            });
            commit_item(state, "nodes", def, format!("{pat} → {rep}"), trust);
            return;
        }
        let pairs = matched_and_pairs();
        let excl = state.nodes_excluded.get_untracked();
        let active: Vec<(String, String)> = pairs
            .into_iter()
            .filter(|(old, _)| !excl.contains(old))
            .collect();
        if active.is_empty() {
            state
                .draft_error
                .set(tr("enhance.v4.nodes_none_selected").to_owned());
            return;
        }
        if mode == "remove" {
            let names: Vec<Value> = active
                .iter()
                .map(|(o, _)| Value::String(o.clone()))
                .collect();
            let def = json!({"format": 1, "op": "delete", "names": names});
            let summary = active
                .iter()
                .map(|(o, _)| o.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            commit_item(state, "nodes", def, summary, trust);
        } else {
            let mut map = serde_json::Map::new();
            let mut seen_new = HashSet::new();
            for (o, n) in &active {
                if n.trim().is_empty() || n.contains(',') || !seen_new.insert(n.clone()) {
                    state
                        .draft_error
                        .set(tr("enhance.v4.nodes_invalid_new").to_owned());
                    return;
                }
                map.insert(o.clone(), Value::String(n.clone()));
            }
            let summary = active
                .iter()
                .map(|(o, n)| format!("{o} → {n}"))
                .collect::<Vec<_>>()
                .join("\n");
            let def = json!({"format": 1, "op": "rename", "rename": map});
            commit_item(state, "nodes", def, summary, trust);
        }
    };

    let body = dynamic(move || {
        let compact = state.panel_width.get() < 600.;
        let mode = state.nodes_mode.get();
        let pairs = matched_and_pairs();
        let excl = state.nodes_excluded.get();
        let selected_count = pairs.iter().filter(|(o, _)| !excl.contains(o)).count();
        let all_checked = !pairs.is_empty() && selected_count == pairs.len();
        let partial = selected_count > 0 && selected_count < pairs.len();

        let mut seg = view()
            .flex_row()
            .items_center()
            .self_start()
            .p(px(2.))
            .rounded(px(9.))
            .border_1()
            .border_color(group_rule())
            .bg(surface_alt());
        for (m, lbl) in [
            ("replace", tr("enhance.v4.nodes_mode_replace")),
            ("exact", tr("enhance.v4.nodes_mode_exact")),
            ("remove", tr("enhance.v4.nodes_mode_remove")),
            ("dynamic", tr("enhance.v4.nodes_mode_dynamic")),
        ] {
            let active = mode == m;
            seg = seg.child(
                button()
                    .test_id(&format!("enhance-nodes-mode-{m}"))
                    .on_press(move || {
                        state.nodes_mode.set(m.to_owned());
                        state.draft_error.set(String::new());
                    })
                    .h(px(26.))
                    .px_3()
                    .rounded(px(6.))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(if active { group_rule() } else { rgba(0).into() })
                    .bg(if active {
                        selected_fill()
                    } else {
                        rgba(0).into()
                    })
                    .cursor_pointer()
                    .child(
                        text(lbl)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(if active {
                                weight_semibold()
                            } else {
                                weight_medium()
                            })
                            .text_color(if active { accent() } else { muted() }),
                    ),
            );
        }

        let edit_right = if mode == "dynamic" {
            view()
                .w_full()
                .gap(px(10.))
                .child(view().w_full().flex_row().child(seg))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .gap_2()
                        .child(
                            nsh_base::input()
                                .value(move || state.nodes_dyn_include.get())
                                .on_change(move |v: &str| state.nodes_dyn_include.set(v.to_owned()))
                                .placeholder(tr("enhance.v4.nodes_dyn_include"))
                                .flex_1()
                                .h(px(33.))
                                .px_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(edge())
                                .bg(surface_alt())
                                .text_color(ink())
                                .text_size(px(13.)),
                        )
                        .child(
                            nsh_base::input()
                                .value(move || state.nodes_dyn_exclude.get())
                                .on_change(move |v: &str| state.nodes_dyn_exclude.set(v.to_owned()))
                                .placeholder(tr("enhance.v4.nodes_dyn_exclude"))
                                .flex_1()
                                .h(px(33.))
                                .px_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(edge())
                                .bg(surface_alt())
                                .text_color(ink())
                                .text_size(px(13.)),
                        ),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            nsh_base::input()
                                .value(move || state.nodes_dyn_pattern.get())
                                .on_change(move |v: &str| state.nodes_dyn_pattern.set(v.to_owned()))
                                .placeholder(tr("enhance.v4.nodes_dyn_pattern"))
                                .flex_1()
                                .h(px(33.))
                                .px_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(edge())
                                .bg(surface_alt())
                                .text_color(ink())
                                .text_size(px(13.)),
                        )
                        .child(
                            text("→")
                                .text_size(px(13.))
                                .text_color(muted())
                                .flex_shrink(0.),
                        )
                        .child(
                            nsh_base::input()
                                .value(move || state.nodes_dyn_rep.get())
                                .on_change(move |v: &str| state.nodes_dyn_rep.set(v.to_owned()))
                                .placeholder(tr("enhance.v4.nodes_dyn_rep"))
                                .flex_1()
                                .h(px(33.))
                                .px_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(edge())
                                .bg(surface_alt())
                                .text_color(ink())
                                .text_size(px(13.)),
                        ),
                )
                .child(
                    text(tr("enhance.v4.nodes_dyn_hint"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .into_element()
        } else {
            view()
                .w_full()
                .gap(px(10.))
                .child(view().w_full().flex_row().child(seg))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            nsh_base::input()
                                .test_id("enhance-nodes-find")
                                .value(move || state.nodes_find.get())
                                .on_change(move |v: &str| {
                                    state.nodes_find.set(v.to_owned());
                                    state.draft_error.set(String::new());
                                })
                                .placeholder(tr("enhance.v4.nodes_find"))
                                .flex_1()
                                .min_w(px(0.))
                                .h(px(33.))
                                .px_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(edge())
                                .bg(surface_alt())
                                .text_color(ink())
                                .text_size(px(13.5)),
                        )
                        .when(mode != "remove", |v| {
                            v.child(
                                text("→")
                                    .text_size(px(13.))
                                    .text_color(muted())
                                    .flex_shrink(0.),
                            )
                            .child(
                                nsh_base::input()
                                    .test_id("enhance-nodes-replace")
                                    .value(move || state.nodes_replace.get())
                                    .on_change(move |v: &str| {
                                        state.nodes_replace.set(v.to_owned());
                                        state.draft_error.set(String::new());
                                    })
                                    .placeholder(tr("enhance.v4.nodes_replace"))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h(px(33.))
                                    .px_3()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(edge())
                                    .bg(surface_alt())
                                    .text_color(ink())
                                    .text_size(px(13.5)),
                            )
                        }),
                )
                .into_element()
        };

        // Preview table with master checkbox (checked / indeterminate / unchecked).
        let all_keys: Vec<String> = pairs.iter().map(|(o, _)| o.clone()).collect();
        let mut preview_col = view().w_full();
        preview_col = preview_col.child(
            view()
                .w_full()
                .h(px(30.))
                .border_b_1()
                .border_color(group_rule())
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(
                    button()
                        .test_id("enhance-nodes-select-all")
                        .on_press(move || {
                            if all_checked {
                                state.nodes_excluded.set(all_keys.iter().cloned().collect());
                            } else {
                                state.nodes_excluded.set(HashSet::new());
                            }
                        })
                        .w(px(16.))
                        .h(px(16.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(if all_checked || partial {
                            primary_fill()
                        } else {
                            edge()
                        })
                        .bg(if all_checked || partial {
                            primary_fill()
                        } else {
                            rgba(0).into()
                        })
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(if all_checked {
                            symbol(CHECK, 10., fixed(0xffffff)).into_element()
                        } else if partial {
                            view()
                                .w(px(8.))
                                .h(px(2.))
                                .rounded(px(1.))
                                .bg(fixed(0xffffff))
                                .into_element()
                        } else {
                            view().into_element()
                        }),
                )
                .child(
                    text(tr("enhance.v4.nodes_old_col"))
                        .flex_1()
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .child(view().w(px(24.)))
                .child(
                    text(if mode == "remove" {
                        tr("enhance.v4.nodes_action_col")
                    } else {
                        tr("enhance.v4.nodes_new_col")
                    })
                    .flex_1()
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                ),
        );

        if pairs.is_empty() {
            preview_col = preview_col.child(
                view().py_4().child(
                    text(tr("enhance.v4.nodes_none_match"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted()),
                ),
            );
        } else {
            for (old, new_name) in pairs.into_iter().take(40) {
                let checked = !excl.contains(&old);
                let toggle_key = old.clone();
                preview_col = preview_col.child(
                    view()
                        .w_full()
                        .min_h(px(34.))
                        .py(px(5.))
                        .border_b_1()
                        .border_color(group_rule())
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            button()
                                .on_press(move || {
                                    let mut next = state.nodes_excluded.get_untracked();
                                    if !next.remove(&toggle_key) {
                                        next.insert(toggle_key.clone());
                                    }
                                    state.nodes_excluded.set(next);
                                })
                                .w(px(16.))
                                .h(px(16.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(if checked { primary_fill() } else { edge() })
                                .bg(if checked {
                                    primary_fill()
                                } else {
                                    rgba(0).into()
                                })
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .when(checked, |b| b.child(symbol(CHECK, 10., fixed(0xffffff)))),
                        )
                        .child(
                            text(old)
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(13.))
                                .text_color(if checked { ink() } else { muted() })
                                .number_of_lines(1),
                        )
                        .child(
                            view().w(px(24.)).items_center().child(
                                text("→")
                                    .text_size(px(12.5))
                                    .text_color(muted())
                                    .flex_shrink(0.),
                            ),
                        )
                        .child(
                            text(if !checked {
                                tr("enhance.v4.nodes_keep").to_owned()
                            } else if mode == "remove" {
                                tr("enhance.v4.nodes_remove_tag").to_owned()
                            } else {
                                new_name
                            })
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(13.))
                            .font_weight(if checked {
                                weight_medium()
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if !checked {
                                muted()
                            } else if mode == "remove" {
                                danger_color()
                            } else {
                                accent()
                            })
                            .number_of_lines(1),
                        ),
                );
            }
        }

        view()
            .w_full()
            .px(if compact { px(16.) } else { px(26.) })
            .pb_4()
            .child(basic_info_section(state, compact, compact))
            .child(split_row(
                compact,
                false,
                ARROW_LEFT_RIGHT,
                tr("enhance.v4.nodes_edit_way"),
                edit_right,
            ))
            .child(split_row(
                compact,
                false,
                EYE,
                tr("enhance.v4.nodes_effect_preview"),
                preview_col,
            ))
            .child(error_line(state))
            .into_element()
    });

    view()
        .test_id("enhance-nodes-editor")
        .w_full()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .child(editor_header(
            state,
            DisplayKind::Nodes,
            tr("enhance.v4.kind_nodes"),
        ))
        .child(
            scroll()
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .scrollbar(true)
                .child(body),
        )
        .child(editor_footer(
            state,
            move || {
                let pairs = matched_and_pairs();
                let excl = state.nodes_excluded.get();
                let sel = pairs.iter().filter(|(o, _)| !excl.contains(o)).count();
                tr("enhance.v4.nodes_selected_count")
                    .replace("{sel}", &sel.to_string())
                    .replace("{total}", &pairs.len().to_string())
            },
            on_save,
        ))
}

// ---------------------------------------------------------------------------
// 3. Config Override Editor (`config.png`)
// ---------------------------------------------------------------------------

pub(super) fn config_editor(state: EnhanceState) -> impl IntoElement {
    let build_def = move || -> Result<Value, String> {
        if !state.cfg_visual.get_untracked() {
            return serde_json::from_str(&state.cfg_raw_json.get_untracked())
                .map_err(|e| e.to_string());
        }
        let op = state.cfg_op.get_untracked();
        let path_arr = parse_path_text(&state.cfg_path.get_untracked())?;
        let mut obj = serde_json::Map::new();
        obj.insert("op".into(), Value::String(op.clone()));
        obj.insert("path".into(), Value::Array(path_arr));
        if op != "delete" {
            let raw_val = state.cfg_value.get_untracked();
            let val = match state.cfg_val_type.get_untracked().as_str() {
                "number" => Value::Number(
                    raw_val
                        .trim()
                        .parse::<serde_json::Number>()
                        .map_err(|e| e.to_string())?,
                ),
                "bool" => Value::Bool(raw_val.trim().eq_ignore_ascii_case("true")),
                "json" => serde_json::from_str(&raw_val).map_err(|e| e.to_string())?,
                _ => Value::String(raw_val),
            };
            obj.insert("value".into(), val);
        }
        let mut ops = vec![Value::Object(obj)];
        ops.extend(state.cfg_ops_extra.get_untracked());
        Ok(json!({"format": 1, "ops": ops}))
    };

    let on_save = move |trust: bool| match build_def() {
        Ok(def) => {
            let summary = serde_json::to_string_pretty(&def).unwrap_or_default();
            commit_item(state, "merge", def, summary, trust);
        }
        Err(err) => state.draft_error.set(err),
    };

    let body = dynamic(move || {
        let compact = state.panel_width.get() < 600.;
        let visual = state.cfg_visual.get();
        let op = state.cfg_op.get();
        let path = state.cfg_path.get();
        let val = state.cfg_value.get();

        let op_items = vec![
            ("replace", tr("enhance.v4.config_op_replace")),
            ("merge", tr("enhance.v4.config_op_merge")),
            ("delete", tr("enhance.v4.config_op_delete")),
            ("prepend", tr("enhance.v4.config_op_prepend")),
            ("append", tr("enhance.v4.config_op_append")),
        ]
        .into_iter()
        .map(|(k, l)| nsh_base::SelectItem::new(k.to_owned(), l.to_owned()))
        .collect::<Vec<_>>();
        let op_label = match op.as_str() {
            "merge" => tr("enhance.v4.config_op_merge"),
            "delete" => tr("enhance.v4.config_op_delete"),
            "prepend" => tr("enhance.v4.config_op_prepend"),
            "append" => tr("enhance.v4.config_op_append"),
            _ => tr("enhance.v4.config_op_replace"),
        };
        let hint = match op.as_str() {
            "merge" => tr("enhance.v4.config_hint_merge"),
            "delete" => tr("enhance.v4.config_hint_delete"),
            "prepend" => tr("enhance.v4.config_hint_prepend"),
            "append" => tr("enhance.v4.config_hint_append"),
            _ => tr("enhance.v4.config_hint_replace"),
        };

        let fields_right = if visual {
            view()
                .w_full()
                .gap(px(12.))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text(tr("enhance.v4.config_op"))
                                .text_size(px(13.))
                                .text_color(ink()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    button()
                                        .on_press(move || {
                                            if let Ok(def) = build_def() {
                                                state.cfg_raw_json.set(
                                                    serde_json::to_string_pretty(&def)
                                                        .unwrap_or_default(),
                                                );
                                            }
                                            state.cfg_visual.set(false);
                                        })
                                        .px_2()
                                        .py_1()
                                        .rounded(px(CHIP_RADIUS))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover_fill()))
                                        .child(
                                            text(tr("enhance.v4.config_mode_json"))
                                                .text_size(px(TEXT_CAPTION))
                                                .text_color(accent()),
                                        ),
                                )
                                .child(
                                    crate::ui::components::dropdown(move || op_label.to_owned())
                                        .items(op_items)
                                        .value(move || Some(SharedString::from(state.cfg_op.get())))
                                        .on_change(move |v: &Option<SharedString>| {
                                            if let Some(o) = v.as_deref() {
                                                state.cfg_op.set(o.to_owned());
                                            }
                                        })
                                        .h(px(32.))
                                        .min_w(px(96.))
                                        .rounded(px(8.)),
                                ),
                        ),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            text(tr("enhance.v4.config_path"))
                                .w(px(40.))
                                .text_size(px(13.))
                                .text_color(ink()),
                        )
                        .child(
                            nsh_base::input()
                                .test_id("enhance-config-path")
                                .value(move || state.cfg_path.get())
                                .on_change(move |v: &str| state.cfg_path.set(v.to_owned()))
                                .placeholder("log-level")
                                .flex_1()
                                .h(px(33.))
                                .px_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(edge())
                                .bg(surface_alt())
                                .text_color(ink())
                                .text_size(px(13.5)),
                        ),
                )
                .when(op != "delete", |v| {
                    v.child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                text(tr("enhance.v4.config_value"))
                                    .w(px(40.))
                                    .text_size(px(13.))
                                    .text_color(ink()),
                            )
                            .child(
                                nsh_base::input()
                                    .test_id("enhance-config-value")
                                    .value(move || state.cfg_value.get())
                                    .on_change(move |v: &str| state.cfg_value.set(v.to_owned()))
                                    .placeholder("info")
                                    .flex_1()
                                    .h(px(33.))
                                    .px_3()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(edge())
                                    .bg(surface_alt())
                                    .text_color(ink())
                                    .text_size(px(13.5)),
                            ),
                    )
                })
                .child(text(hint).text_size(px(TEXT_CAPTION)).text_color(muted()))
                .into_element()
        } else {
            view()
                .w_full()
                .gap_2()
                .child(
                    view().flex_row().justify_end().child(
                        button()
                            .on_press(move || {
                                if let Ok(def) = serde_json::from_str::<Value>(
                                    &state.cfg_raw_json.get_untracked(),
                                ) && let Some(first) =
                                    def["ops"].as_array().and_then(|a| a.first())
                                {
                                    state
                                        .cfg_op
                                        .set(first["op"].as_str().unwrap_or("replace").to_owned());
                                    state.cfg_path.set(format_path_json(&first["path"]));
                                    if let Some(v) = first.get("value") {
                                        state.cfg_value.set(
                                            v.as_str()
                                                .map(str::to_owned)
                                                .unwrap_or_else(|| v.to_string()),
                                        );
                                    }
                                    state.cfg_ops_extra.set(
                                        def["ops"]
                                            .as_array()
                                            .map(|a| a[1..].to_vec())
                                            .unwrap_or_default(),
                                    );
                                    state.cfg_visual.set(true);
                                }
                            })
                            .px_2()
                            .py_1()
                            .rounded(px(CHIP_RADIUS))
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(
                                text(tr("enhance.v4.config_mode_visual"))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(accent()),
                            ),
                    ),
                )
                .child(
                    nsh_base::input()
                        .multiline(true)
                        .value(move || state.cfg_raw_json.get())
                        .on_change(move |v: &str| state.cfg_raw_json.set(v.to_owned()))
                        .w_full()
                        .h(px(160.))
                        .p_3()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(edge())
                        .bg(surface_alt())
                        .text_size(px(TEXT_SMALL)),
                )
                .into_element()
        };

        let preview = view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(
                text(op.clone())
                    .text_size(px(12.5))
                    .font_weight(weight_semibold())
                    .text_color(ink()),
            )
            .child(
                text(format!("/{path}"))
                    .text_size(px(12.5))
                    .text_color(muted()),
            )
            .when(op != "delete", |v| {
                v.child(text("→").text_size(px(12.5)).text_color(muted()))
                    .child(
                        text(val)
                            .text_size(px(12.5))
                            .font_weight(weight_medium())
                            .text_color(accent()),
                    )
            });

        view()
            .w_full()
            .px(if compact { px(16.) } else { px(26.) })
            .pb_4()
            .child(basic_info_section(state, compact, compact))
            .child(split_row(
                compact,
                false,
                LAYERS,
                tr("enhance.v4.config_fields"),
                fields_right,
            ))
            .child(split_row(
                compact,
                false,
                ALIGN_LEFT,
                tr("enhance.v4.config_preview"),
                preview,
            ))
            .child(error_line(state))
            .into_element()
    });

    view()
        .test_id("enhance-config-editor")
        .w_full()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .child(editor_header(
            state,
            DisplayKind::Config,
            tr("enhance.v4.kind_config"),
        ))
        .child(
            scroll()
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .scrollbar(true)
                .child(body),
        )
        .child(editor_footer(
            state,
            || tr("enhance.v4.save_hint").to_owned(),
            on_save,
        ))
}

// ---------------------------------------------------------------------------
// 4. Script Editor (`script.png`) using native `nsh_base::Editor`
// ---------------------------------------------------------------------------

pub(super) fn script_editor(state: EnhanceState) -> impl IntoElement {
    let on_save = move |trust: bool| {
        let code = state.script_source.get_untracked();
        let def = json!({"format": 1, "source": code});
        commit_item(state, "script", def, code, trust);
    };

    let body = dynamic(move || {
        let compact = state.panel_width.get() < 600.;
        let expanded = state.script_expanded.get();
        let editor_h = if expanded { 332. } else { 252. };
        let (line, col) = state.script_cursor.get();
        let dry_msg = state.script_dry_run_msg.get();

        let dry_run = super::state::snapshot()["last_dry_run"].clone();
        let dry_bar_text = if !dry_msg.is_empty() && dry_run.is_null() {
            dry_msg
        } else if dry_run.is_object() {
            if dry_run["ok"].as_bool() == Some(true) {
                let ms = dry_run["duration_ms"].as_u64().unwrap_or(0);
                let a = dry_run["added"].as_u64().unwrap_or(0);
                let c = dry_run["changed"].as_u64().unwrap_or(0);
                let r = dry_run["removed"].as_u64().unwrap_or(0);
                format!("{ms}ms  ·  +{a} / ~{c} / -{r}")
            } else {
                dry_run["error"]
                    .as_str()
                    .unwrap_or(tr("enhance.ui.status.failed"))
                    .to_owned()
            }
        } else {
            tr("enhance.v4.script_sandbox").to_owned()
        };
        let dry_bar_color = if dry_run.is_object() && dry_run["ok"].as_bool() == Some(false) {
            danger_color()
        } else {
            muted()
        };
        let draft_err_now = state.draft_error.get();
        let diag_marks: Vec<nsh_base::editor::EditorDiagnostic> = if !draft_err_now.is_empty() {
            let mut m = nsh_base::editor::EditorDiagnostic::default();
            m.message = draft_err_now.into();
            m.severity = nsh_base::editor::EditorDiagnosticSeverity::Error;
            m.range = nsh_base::editor::EditorRange::new(
                nsh_base::editor::EditorPosition::new(0, 0),
                nsh_base::editor::EditorPosition::new(0, 1),
            );
            vec![m]
        } else {
            Vec::new()
        };

        let code_box = view()
            .w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(group_rule())
            .bg(surface_alt())
            .overflow_hidden()
            .child(
                view()
                    .w_full()
                    .h(px(34.))
                    .px_3()
                    .border_b_1()
                    .border_color(group_rule())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(7.))
                            .child(symbol(CODE, 14., muted()))
                            .child(
                                text("main.js")
                                    .text_size(px(TEXT_CAPTION))
                                    .font_weight(weight_medium())
                                    .text_color(ink()),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                button()
                                    .test_id("enhance-script-dry-run")
                                    .on_press(move || {
                                        state.overlay.set(Some(Overlay::ScriptDryRunConfirm))
                                    })
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(CHIP_RADIUS))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover_fill()))
                                    .child(
                                        text(tr("enhance.v4.script_dry_run"))
                                            .text_size(px(11.5))
                                            .text_color(accent()),
                                    ),
                            )
                            .child(
                                button()
                                    .on_press(move || {
                                        state
                                            .script_expanded
                                            .set(!state.script_expanded.get_untracked())
                                    })
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(CHIP_RADIUS))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover_fill()))
                                    .child(
                                        text(if expanded {
                                            tr("enhance.v4.script_shrink")
                                        } else {
                                            tr("enhance.v4.script_expand")
                                        })
                                        .text_size(px(11.5))
                                        .text_color(muted()),
                                    ),
                            )
                            .child(text("JavaScript").text_size(px(11.5)).text_color(muted())),
                    ),
            )
            .child(
                view().w_full().h(px(editor_h)).child(
                    nsh_base::editor()
                        .test_id("enhance-editor")
                        .accessibility_label(tr("enhance.v4.kind_script"))
                        .language("javascript")
                        .tab_size(2u32)
                        .line_numbers(true)
                        .folding(true)
                        .indent_guides(true)
                        .diagnostics(move || diag_marks.clone())
                        .default_value(state.script_source.get_untracked())
                        .on_change(move |v: &nsh_base::editor::EditorChange| {
                            state.script_source.set(v.value.to_string());
                            state.draft_error.set(String::new());
                        })
                        .on_selection_change(move |all: &Vec<nsh_base::editor::EditorSelection>| {
                            if let Some(sel) = all.last() {
                                let body = state.script_source.get_untracked();
                                let row = sel.head.line + 1;
                                let mut off = sel.head.column as usize;
                                let ln = body
                                    .split('\n')
                                    .nth(sel.head.line as usize)
                                    .unwrap_or_default();
                                let col = ln
                                    .chars()
                                    .take_while(|ch| {
                                        if off < ch.len_utf16() {
                                            return false;
                                        }
                                        off -= ch.len_utf16();
                                        true
                                    })
                                    .count() as u32
                                    + 1;
                                state.script_cursor.set((row, col));
                            }
                        })
                        .size_full(),
                ),
            )
            .child(
                view()
                    .w_full()
                    .min_h(px(34.))
                    .flex_shrink(0.)
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(group_rule())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(dry_bar_text)
                            .text_size(px(11.5))
                            .text_color(dry_bar_color)
                            .number_of_lines(1),
                    )
                    .child(
                        text(format!(
                            "{}    UTF-8",
                            tr("enhance.v4.script_cursor")
                                .replace("{line}", &line.to_string())
                                .replace("{col}", &col.to_string())
                        ))
                        .text_size(px(11.5))
                        .text_color(muted()),
                    ),
            );

        view()
            .w_full()
            .px(if compact { px(16.) } else { px(26.) })
            .pb_3()
            .child(basic_info_section(state, compact, true))
            .child(view().pt_1().child(code_box))
            .child(error_line(state))
            .into_element()
    });

    view()
        .test_id("enhance-script-editor")
        .w_full()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .child(editor_header(
            state,
            DisplayKind::Script,
            tr("enhance.v4.kind_script"),
        ))
        .child(
            scroll()
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .scrollbar(true)
                .child(body),
        )
        .child(editor_footer(
            state,
            || tr("enhance.v4.save_hint").to_owned(),
            on_save,
        ))
}
