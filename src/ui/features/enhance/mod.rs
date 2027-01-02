//! Minimalist Subscription Extensions panel (Plan A: YAML Merge + JS Script).
//!
//! Single-layer `812×576` native dialog with two clean surfaces:
//! 1. List view: target subscription selector, compact empty state with YAML/JS
//!    quick-create cards, and flat grouped rows with instant toggle, reorder,
//!    edit, and inline delete confirmation.
//! 2. Code editor view: native `nsh_base::editor()` with YAML / JavaScript
//!    syntax highlighting, line numbers, live error bar, instant JS dry-run,
//!    and one-click save (auto-trusting user-authored edits).

mod state;

use crate::ui::components::{
    BTN_H, CHEVRON_LEFT, CHIP_RADIUS, CODE, CONTROL_RADIUS, LAYERS, PLUS, SegmentSpec,
    TEXT_CAPTION, TEXT_SMALL, TEXT_TITLE, WIN_CLOSE, accent, action, card, compact, control,
    danger_action, danger_color, divider, dropdown, edge, field, group_rule, hover_fill, ink,
    muted, primary_action, sliding_segmented, status_badge, surface, surface_alt, symbol,
    toggle_track, warn_color, weight_medium, weight_semibold,
};
use clashlite::features::enhance::i18n::tr;
use clashlite::i18n::t;
use nsh_base::button;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use state::{
    EditKind, EnhanceState, EnhanceView, normal_sources, preview_target_profile, send, snapshot,
    source_name,
};

pub(crate) use state::open;

/// Handles Escape inside the Enhance modal: closes editor back to list first.
pub(super) fn handle_escape() -> bool {
    let Some(st) = state::current_active_state() else {
        return false;
    };
    if st.view.get_untracked() == EnhanceView::Editor {
        st.view.set(EnhanceView::List);
        return true;
    }
    if st.pending_delete_id.get_untracked().is_some() {
        st.pending_delete_id.set(None);
        return true;
    }
    false
}

/// Renders the minimalist Subscription Extensions modal surface.
pub(crate) fn panel(close: impl Fn() + Copy + 'static) -> AnyElement {
    state::arm_polling();
    let opened_source = state::take_open_source();
    let st = EnhanceState::new(opened_source);
    state::register_active_state(st);

    let active_view = dynamic(move || match st.view.get() {
        EnhanceView::List => list_view(st, close).into_element(),
        EnhanceView::Editor => editor_view(st).into_element(),
    });

    view()
        .test_id("enhance-v4-panel")
        .relative()
        .w_full()
        .max_w(px(812.))
        .h(relative(0.84))
        .min_h(px(420.))
        .max_h(px(620.))
        .rounded(px(15.))
        .border_1()
        .border_color(edge())
        .bg(surface())
        .text_color(ink())
        .shadow_lg()
        .overflow_hidden()
        .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
            let w = bounds.size.width.0;
            if w > 0. && (w - st.panel_width.get_untracked()).abs() > 2. {
                st.panel_width.set(w);
            }
        })
        .flex_col()
        .child(active_view)
        .into_element()
}

// ---------------------------------------------------------------------------
// 1. List View
// ---------------------------------------------------------------------------

fn list_view(st: EnhanceState, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    let header = dynamic(move || {
        let snap = snapshot();
        let count = snap["items"].as_array().map_or(0, Vec::len);
        let compact_w = st.panel_width.get() < 560.;

        view()
            .w_full()
            .h(px(56.))
            .flex_shrink(0.)
            .px_5()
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
                        text(t().studio.enhance_global)
                            .text_size(px(TEXT_TITLE))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .when(count > 0, |v| {
                        v.child(status_badge(count.to_string(), muted(), false))
                    }),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .when(!compact_w && count > 0, |v| {
                        v.child(action(tr("enhance.ui.new_merge"), true, move || {
                            st.open_new(EditKind::Merge)
                        }))
                        .child(action(
                            tr("enhance.ui.new_script"),
                            true,
                            move || st.open_new(EditKind::Script),
                        ))
                    })
                    .child(
                        button()
                            .test_id("enhance-close-btn")
                            .accessibility_label(tr("enhance.v4.close"))
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(px(CONTROL_RADIUS))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .on_press(close)
                            .child(symbol(WIN_CLOSE, 14., muted())),
                    ),
            )
            .into_element()
    });

    let body = dynamic(move || {
        let snap = snapshot();
        let items = snap["items"].as_array().cloned().unwrap_or_default();
        let sources = normal_sources();
        let selected_src = st.selected_source_id.get();
        let selected_profile = preview_target_profile(&selected_src);

        let mut col = view().w_full().flex_col().gap_3().px_5().py_4();

        // Compact target-subscription selector bar
        if !sources.is_empty() {
            let dd_items: Vec<nsh_base::SelectItem> = sources
                .iter()
                .map(|(id, name)| nsh_base::SelectItem::new(id.clone(), name.clone()))
                .collect();
            let current_name = source_name(&selected_src);
            let enabled_for_source = items
                .iter()
                .filter(|it| {
                    it["enabled"].as_bool() == Some(true)
                        && (it["scope"].as_str() != Some("profile")
                            || it["profile_id"].as_str() == selected_profile.as_deref())
                })
                .count();

            col = col.child(
                view()
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(group_rule())
                    .bg(surface_alt())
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
                                text(tr("enhance.ui.choose"))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted()),
                            )
                            .child(
                                dropdown(move || current_name.clone())
                                    .items(dd_items)
                                    .value(move || {
                                        Some(SharedString::from(st.selected_source_id.get()))
                                    })
                                    .on_change(move |v: &Option<SharedString>| {
                                        if let Some(id) = v.as_deref() {
                                            st.selected_source_id.set(id.to_owned());
                                        }
                                    })
                                    .h(px(BTN_H))
                                    .min_w(px(180.))
                                    .rounded(px(CONTROL_RADIUS)),
                            ),
                    )
                    .child(status_badge(
                        format!("{enabled_for_source} {}", tr("enhance.ui.enabled")),
                        if enabled_for_source > 0 {
                            accent()
                        } else {
                            muted()
                        },
                        enabled_for_source > 0,
                    )),
            );
        }

        if items.is_empty() {
            col = col.child(empty_state(st));
        } else {
            let mut global_items = Vec::new();
            let mut profile_items = Vec::new();
            for item in &items {
                if item["scope"].as_str() == Some("profile") {
                    profile_items.push(item.clone());
                } else {
                    global_items.push(item.clone());
                }
            }
            if !global_items.is_empty() {
                col = col.child(group_section(
                    st,
                    tr("enhance.ui.scope.global"),
                    &global_items,
                ));
            }
            if !profile_items.is_empty() {
                col = col.child(group_section(
                    st,
                    tr("enhance.ui.scope.profile"),
                    &profile_items,
                ));
            }
        }

        col.into_element()
    });

    let footer = dynamic(move || {
        let snap = snapshot();
        let busy = matches!(
            snap["preview"]["status"].as_str(),
            Some("running" | "cancelling")
        ) || st.pending_apply.get();
        let selected_src = st.selected_source_id.get();
        let has_target = !selected_src.is_empty();
        let items = snap["items"].as_array();
        let has_items = items.is_some_and(|a| !a.is_empty());
        let msg = st.status_msg.get();
        let is_err = st.status_is_error.get();

        let hint_text = if !msg.is_empty() {
            msg
        } else {
            tr("enhance.v4.preview_footer_note").to_owned()
        };

        view()
            .w_full()
            .h(px(54.))
            .flex_shrink(0.)
            .px_5()
            .border_t_1()
            .border_color(group_rule())
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                text(hint_text)
                    .flex_1()
                    .text_size(px(TEXT_CAPTION))
                    .text_color(if is_err { danger_color() } else { muted() })
                    .number_of_lines(1),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .when(has_items && has_target, |v| {
                        v.child(primary_action(
                            if busy {
                                tr("enhance.ui.status.running")
                            } else {
                                tr("enhance.v4.publish_switch")
                            },
                            !busy,
                            move || {
                                let target =
                                    preview_target_profile(&st.selected_source_id.get_untracked());
                                st.status_msg.set(String::new());
                                st.status_is_error.set(false);
                                st.pending_apply.set(true);
                                send("preview_native", json!({}), target.as_deref());
                            },
                        ))
                    })
                    .child(action(tr("enhance.v4.close"), true, close)),
            )
            .into_element()
    });

    view()
        .test_id("enhance-list-view")
        .flex_1()
        .flex_col()
        .min_h(px(0.))
        .child(header)
        .child(scroll().flex_1().scrollbar(true).child(body))
        .child(footer)
}

fn empty_state(st: EnhanceState) -> AnyElement {
    let quick_card = |test_id: &'static str,
                      icon: &'static str,
                      tint: AdaptiveColor,
                      title: &'static str,
                      desc: &'static str,
                      kind: EditKind| {
        button()
            .test_id(test_id)
            .flex_1()
            .min_w(px(220.))
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(group_rule())
            .bg(surface_alt())
            .cursor_pointer()
            .hover(|s| s.bg(hover_fill()))
            .on_press(move || st.open_new(kind))
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                view()
                                    .w(px(34.))
                                    .h(px(34.))
                                    .rounded(px(9.))
                                    .bg(control())
                                    .border_1()
                                    .border_color(group_rule())
                                    .items_center()
                                    .justify_center()
                                    .child(symbol(icon, 17., tint)),
                            )
                            .child(symbol(PLUS, 15., muted())),
                    )
                    .child(
                        text(title)
                            .text_size(px(14.))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .child(
                        text(desc)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .number_of_lines(2),
                    ),
            )
            .into_element()
    };

    view()
        .w_full()
        .py_6()
        .flex_col()
        .items_center()
        .gap_4()
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .w_full()
                .gap_3()
                .child(quick_card(
                    "enhance-empty-card-0",
                    LAYERS,
                    accent(),
                    tr("enhance.ui.new_merge"),
                    "prepend-rules / dns / tun",
                    EditKind::Merge,
                ))
                .child(quick_card(
                    "enhance-empty-card-1",
                    CODE,
                    warn_color(),
                    tr("enhance.ui.new_script"),
                    "function main(config) { return config; }",
                    EditKind::Script,
                )),
        )
        .into_element()
}

fn group_section(st: EnhanceState, title: &'static str, items: &[Value]) -> AnyElement {
    let mut rows = view().w_full().flex_col().gap_2();
    let total = items.len();
    for (idx, item) in items.iter().enumerate() {
        rows = rows.child(item_row(st, item, idx, total));
    }
    view()
        .w_full()
        .flex_col()
        .gap_2()
        .child(
            text(title)
                .text_size(px(TEXT_CAPTION))
                .font_weight(weight_semibold())
                .text_color(muted()),
        )
        .child(rows)
        .into_element()
}

fn item_row(st: EnhanceState, item: &Value, idx: usize, total: usize) -> AnyElement {
    let id = item["id"].as_str().unwrap_or_default().to_owned();
    let name = item["name"].as_str().unwrap_or_default().to_owned();
    let is_script = item["kind"].as_str() == Some("script");
    let enabled = item["enabled"].as_bool() == Some(true);
    let trusted = item["trusted"].as_bool() == Some(true);
    let digest = item["digest"].as_str().unwrap_or_default().to_owned();
    let scope_note = if item["scope"].as_str() == Some("profile") {
        let pid = item["profile_id"].as_str().unwrap_or_default();
        source_name(pid)
    } else {
        tr("enhance.ui.scope.global").to_owned()
    };

    let confirming_delete = st.pending_delete_id.get().as_deref() == Some(id.as_str());
    let badge_label = if is_script { "JS" } else { "YAML" };
    let badge_color = if is_script { warn_color() } else { accent() };

    let toggle_id = id.clone();
    let toggle_digest = digest.clone();
    let up_id = id.clone();
    let down_id = id.clone();
    let del_id = id.clone();
    let del_confirm_id = id.clone();
    let edit_item = item.clone();

    let controls = if confirming_delete {
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(danger_action(tr("enhance.ui.delete"), true, move || {
                st.pending_delete_id.set(None);
                send("delete", json!({"id": del_confirm_id}), None);
            }))
            .child(compact(t().common.cancel, true, move || {
                st.pending_delete_id.set(None);
            }))
            .into_element()
    } else {
        view()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                button()
                    .on_press(move || {
                        if !enabled && !trusted && !toggle_digest.is_empty() {
                            send(
                                "trust",
                                json!({"id": toggle_id, "digest": toggle_digest, "trusted": true}),
                                None,
                            );
                        }
                        send(
                            "set_enabled",
                            json!({"id": toggle_id, "enabled": !enabled}),
                            None,
                        );
                    })
                    .cursor_pointer()
                    .child(toggle_track(enabled)),
            )
            .child(compact("↑", idx > 0, move || {
                send("move", json!({"id": up_id, "direction": "up"}), None);
            }))
            .child(compact("↓", idx + 1 < total, move || {
                send("move", json!({"id": down_id, "direction": "down"}), None);
            }))
            .child(compact(tr("enhance.ui.edit"), true, move || {
                st.open_edit(&edit_item);
            }))
            .child(compact(tr("enhance.ui.delete"), true, move || {
                st.pending_delete_id.set(Some(del_id.clone()));
            }))
            .into_element()
    };

    card(
        view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(status_badge(badge_label.to_owned(), badge_color, false))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                text(name)
                                    .text_size(px(13.5))
                                    .font_weight(weight_semibold())
                                    .text_color(ink())
                                    .number_of_lines(1),
                            )
                            .child(
                                text(scope_note)
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted())
                                    .number_of_lines(1),
                            ),
                    ),
            )
            .child(controls),
    )
    .into_element()
}

// ---------------------------------------------------------------------------
// 2. Minimal Code Editor View (YAML Merge + JS Script)
// ---------------------------------------------------------------------------

fn editor_view(st: EnhanceState) -> impl IntoElement {
    let kind = st.edit_kind.get_untracked();
    let is_script = kind == EditKind::Script;
    let is_editing = st.edit_id.get_untracked().is_some();

    let on_save = move || {
        let name = st.edit_name.get_untracked().trim().to_owned();
        if name.is_empty() {
            st.draft_error.set(tr("enhance.ui.need_name").to_owned());
            return;
        }
        let source = st.edit_source.get_untracked();
        let def = if is_script {
            if source.trim().is_empty() {
                st.draft_error
                    .set(tr("enhance.script.source_missing").to_owned());
                return;
            }
            json!({"format": 1, "source": source})
        } else {
            match serde_yaml::from_str::<Value>(&source) {
                Ok(v) if v.is_object() => v,
                Ok(_) => {
                    st.draft_error
                        .set(tr("enhance.ui.definition_invalid").to_owned());
                    return;
                }
                Err(err) => {
                    st.draft_error.set(err.to_string());
                    return;
                }
            }
        };

        let is_global = st.edit_scope_global.get_untracked();
        let profile_id = if is_global {
            None
        } else {
            preview_target_profile(&st.selected_source_id.get_untracked())
        };
        let mut payload = json!({
            "name": name,
            "kind": kind.as_str(),
            "scope": if is_global { "global" } else { "profile" },
            "definition": def,
            "format_version": 1,
            "trust": true,
            "enabled": true,
        });
        if let Some(id) = st.edit_id.get_untracked() {
            payload["id"] = Value::String(id);
        }
        if let Some(pid) = profile_id.as_deref() {
            payload["profile_id"] = Value::String(pid.to_owned());
        }
        send("save", payload, profile_id.as_deref());
        st.status_is_error.set(false);
        st.status_msg.set(tr("enhance.ui.last_ok").to_owned());
        st.view.set(EnhanceView::List);
    };

    let header = view()
        .w_full()
        .h(px(56.))
        .flex_shrink(0.)
        .px_5()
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
                        .w(px(30.))
                        .h(px(30.))
                        .rounded(px(CONTROL_RADIUS))
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(hover_fill()))
                        .on_press(move || st.view.set(EnhanceView::List))
                        .child(symbol(CHEVRON_LEFT, 16., ink())),
                )
                .child(
                    text(if is_editing {
                        tr("enhance.ui.editor")
                    } else if is_script {
                        tr("enhance.ui.new_script")
                    } else {
                        tr("enhance.ui.new_merge")
                    })
                    .text_size(px(TEXT_TITLE))
                    .font_weight(weight_semibold())
                    .text_color(ink()),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .when(is_script, |v| {
                    v.child(action(tr("enhance.v4.script_dry_run"), true, move || {
                        let target = preview_target_profile(&st.selected_source_id.get_untracked());
                        send(
                            "dry_run_script",
                            json!({"source": st.edit_source.get_untracked()}),
                            target.as_deref(),
                        );
                    }))
                })
                .child(primary_action(tr("enhance.ui.save"), true, on_save)),
        );

    let meta_row = dynamic(move || {
        let has_source = !st.selected_source_id.get().is_empty();
        let is_global = st.edit_scope_global.get();
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap_3()
            .child(
                view()
                    .flex_1()
                    .min_w(px(180.))
                    .child(field(st.edit_name, tr("enhance.ui.name_placeholder"))),
            )
            .when(has_source, |v| {
                v.child(sliding_segmented(
                    "enhance-scope",
                    vec![
                        SegmentSpec::new(
                            tr("enhance.ui.scope.global"),
                            is_global,
                            true,
                            move || st.edit_scope_global.set(true),
                        ),
                        SegmentSpec::new(
                            tr("enhance.ui.scope.profile"),
                            !is_global,
                            true,
                            move || st.edit_scope_global.set(false),
                        ),
                    ],
                ))
            })
            .into_element()
    });

    let code_area = dynamic(move || {
        let expanded = st.edit_expanded.get();
        let editor_h = if expanded { 340. } else { 270. };
        let (line, col) = st.edit_cursor.get();
        let err_now = st.draft_error.get();

        let status_text = if !err_now.is_empty() {
            err_now.clone()
        } else if is_script {
            let dry = snapshot()["last_dry_run"].clone();
            if dry.is_object() {
                if dry["ok"].as_bool() == Some(true) {
                    format!(
                        "{}ms · +{} / ~{} / -{}",
                        dry["duration_ms"].as_u64().unwrap_or(0),
                        dry["added"].as_u64().unwrap_or(0),
                        dry["changed"].as_u64().unwrap_or(0),
                        dry["removed"].as_u64().unwrap_or(0),
                    )
                } else {
                    dry["error"]
                        .as_str()
                        .unwrap_or(tr("enhance.ui.status.failed"))
                        .to_owned()
                }
            } else {
                tr("enhance.v4.script_sandbox").to_owned()
            }
        } else {
            "YAML · prepend-rules / append-rules / dns / tun".to_owned()
        };

        let status_is_err = !err_now.is_empty()
            || (is_script && snapshot()["last_dry_run"]["ok"].as_bool() == Some(false));

        let diag_marks: Vec<nsh_base::editor::EditorDiagnostic> = if !err_now.is_empty() {
            let mut m = nsh_base::editor::EditorDiagnostic::default();
            m.message = err_now.into();
            m.severity = nsh_base::editor::EditorDiagnosticSeverity::Error;
            m.range = nsh_base::editor::EditorRange::new(
                nsh_base::editor::EditorPosition::new(0, 0),
                nsh_base::editor::EditorPosition::new(0, 1),
            );
            vec![m]
        } else {
            Vec::new()
        };

        view()
            .w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(group_rule())
            .bg(surface_alt())
            .overflow_hidden()
            .flex_col()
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
                            .gap_2()
                            .child(symbol(if is_script { CODE } else { LAYERS }, 14., muted()))
                            .child(
                                text(if is_script {
                                    "main.js"
                                } else {
                                    "override.yaml"
                                })
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(weight_medium())
                                .text_color(ink()),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .child(
                                button()
                                    .on_press(move || {
                                        st.edit_expanded.set(!st.edit_expanded.get_untracked())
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
                            .child(
                                text(if is_script { "JavaScript" } else { "YAML" })
                                    .text_size(px(11.5))
                                    .text_color(muted()),
                            ),
                    ),
            )
            .child(
                view().w_full().h(px(editor_h)).child(
                    nsh_base::editor()
                        .test_id("enhance-editor")
                        .accessibility_label(if is_script {
                            tr("enhance.ui.kind.script")
                        } else {
                            tr("enhance.ui.kind.merge")
                        })
                        .language(if is_script { "javascript" } else { "yaml" })
                        .tab_size(2u32)
                        .line_numbers(true)
                        .folding(true)
                        .indent_guides(true)
                        .diagnostics(move || diag_marks.clone())
                        .default_value(st.edit_source.get_untracked())
                        .on_change(move |v: &nsh_base::editor::EditorChange| {
                            st.edit_source.set(v.value.to_string());
                            st.draft_error.set(String::new());
                        })
                        .on_selection_change(move |all: &Vec<nsh_base::editor::EditorSelection>| {
                            if let Some(sel) = all.last() {
                                st.edit_cursor.set((sel.head.line + 1, sel.head.column + 1));
                            }
                        })
                        .size_full(),
                ),
            )
            .child(
                view()
                    .w_full()
                    .min_h(px(32.))
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(group_rule())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(status_text)
                            .flex_1()
                            .text_size(px(TEXT_SMALL))
                            .text_color(if status_is_err {
                                danger_color()
                            } else {
                                muted()
                            })
                            .number_of_lines(1),
                    )
                    .child(
                        text(format!(
                            "{}  ·  UTF-8",
                            tr("enhance.v4.script_cursor")
                                .replace("{line}", &line.to_string())
                                .replace("{col}", &col.to_string())
                        ))
                        .text_size(px(11.))
                        .text_color(muted()),
                    ),
            )
            .into_element()
    });

    view()
        .test_id(if is_script {
            "enhance-script-editor"
        } else {
            "enhance-merge-editor"
        })
        .flex_1()
        .flex_col()
        .min_h(px(0.))
        .child(header)
        .child(
            scroll().flex_1().scrollbar(true).child(
                view()
                    .w_full()
                    .flex_col()
                    .gap_3()
                    .px_5()
                    .py_4()
                    .child(meta_row)
                    .child(code_area),
            ),
        )
        .child(divider())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicked_source_crosses_panel_handoff_once() {
        open(Some(("7".into(), "Work".into())));
        assert_eq!(state::take_open_source(), Some(("7".into(), "Work".into())));
        assert_eq!(state::take_open_source(), None);
    }

    #[test]
    fn idle_snapshot_never_polls_and_busy_polls_at_80ms() {
        assert_eq!(state::poll_delay(&json!({})), None);
        assert_eq!(
            state::poll_delay(&json!({"preview": {"status": "ready"}})),
            None
        );
        assert_eq!(
            state::poll_delay(&json!({"preview": {"status": "running"}})),
            Some(state::POLL_INTERVAL)
        );
    }
}
