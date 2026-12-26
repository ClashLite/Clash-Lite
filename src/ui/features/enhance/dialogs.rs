//! Clean v4 overlay dialogs rendered inside the single Subscription Extensions modal.

use super::list::kind_icon;
use super::state::{
    DisplayKind, EnhanceState, EnhanceView, Overlay, SCRIPT_TEMPLATES, active_chain_items, clipped,
    send, snapshot,
};
use crate::ui::components::{
    CHIP_RADIUS, CONTROL_RADIUS, MOTION_FAST, PRESSED_OPACITY, PRESSED_SCALE, TEXT_CAPTION,
    TEXT_SMALL, accent, danger_color, edge, fixed, group_rule, hover_fill, ink, muted, on_primary,
    primary_fill, surface, surface_alt, symbol, warn_color, weight_medium, weight_semibold,
};
use clashlite::features::enhance::i18n::tr;
use nsh_base::button;
use nsh_core::prelude::*;
use serde_json::{Value, json};

pub(super) fn overlay_layer(state: EnhanceState) -> impl IntoElement {
    dynamic(move || {
        let Some(ov) = state.overlay.get() else {
            return view().into_element();
        };
        let close = move || state.overlay.set(None);

        let (title, body, footer_actions) = match ov {
            Overlay::NewMenu { scope_global } => {
                let mut col = view().w_full().gap_1();
                for (dk, title, sub) in [
                    (
                        DisplayKind::Rule,
                        tr("enhance.v4.kind_rule"),
                        tr("enhance.v4.kind_rule_sub"),
                    ),
                    (
                        DisplayKind::Nodes,
                        tr("enhance.v4.kind_nodes"),
                        tr("enhance.v4.kind_nodes_sub"),
                    ),
                    (
                        DisplayKind::Config,
                        tr("enhance.v4.kind_config"),
                        tr("enhance.v4.kind_config_sub"),
                    ),
                    (
                        DisplayKind::Script,
                        tr("enhance.v4.kind_script"),
                        tr("enhance.v4.kind_script_sub"),
                    ),
                ] {
                    col = col.child(
                        button()
                            .on_press(move || state.open_new(dk, scope_global))
                            .w_full()
                            .p_3()
                            .rounded(px(CONTROL_RADIUS))
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(symbol(kind_icon(dk), 18., muted()))
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(2.))
                                    .child(
                                        text(title)
                                            .text_size(px(13.5))
                                            .font_weight(weight_medium())
                                            .text_color(ink()),
                                    )
                                    .child(
                                        text(sub).text_size(px(TEXT_CAPTION)).text_color(muted()),
                                    ),
                            ),
                    );
                }
                (
                    tr("enhance.v4.new_extension").to_owned(),
                    col.into_element(),
                    vec![],
                )
            }
            Overlay::Help(dk) => {
                let msg = match dk {
                    DisplayKind::Rule => tr("enhance.v4.kind_rule_sub"),
                    DisplayKind::Nodes => tr("enhance.v4.nodes_dyn_hint"),
                    DisplayKind::Config => tr("enhance.v4.config_hint_merge"),
                    DisplayKind::Script => tr("enhance.ui.worker_unavailable"),
                };
                (
                    tr("enhance.v4.help").to_owned(),
                    text(msg)
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .into_element(),
                    vec![],
                )
            }
            Overlay::TrustReview {
                item_id,
                name,
                scope_label,
                summary,
                digest,
                revoke,
            } => {
                let body = view()
                    .w_full()
                    .gap_2()
                    .child(
                        text(format!("{name}  ·  {scope_label}"))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium())
                            .text_color(ink()),
                    )
                    .child(
                        view()
                            .w_full()
                            .p_3()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(surface_alt())
                            .border_1()
                            .border_color(group_rule())
                            .child(
                                text(clipped(&summary, 1200))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(ink()),
                            ),
                    )
                    .child(
                        text(format!("SHA-256: {}", clipped(&digest, 40)))
                            .text_size(px(11.))
                            .text_color(muted()),
                    )
                    .child(
                        text(if revoke {
                            tr("enhance.v4.revoke_modal_note")
                        } else {
                            tr("enhance.v4.trust_modal_note")
                        })
                        .text_size(px(TEXT_CAPTION))
                        .text_color(if revoke {
                            warn_color()
                        } else {
                            muted()
                        }),
                    );
                let act = button()
                    .test_id("enhance-trust-confirm")
                    .on_press(move || {
                        if revoke {
                            send("trust", json!({"id": item_id, "trusted": false}), None);
                        } else {
                            send("trust", json!({"id": item_id, "trusted": true}), None);
                            send("set_enabled", json!({"id": item_id, "enabled": true}), None);
                        }
                        state.overlay.set(None);
                    })
                    .h(px(32.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(if revoke {
                        danger_color()
                    } else {
                        primary_fill()
                    })
                    .text_color(fixed(0xffffff))
                    .cursor_pointer()
                    .child(
                        text(if revoke {
                            tr("enhance.v4.revoke_action")
                        } else {
                            tr("enhance.v4.trust_and_enable")
                        })
                        .text_size(px(TEXT_SMALL))
                        .font_weight(weight_semibold()),
                    )
                    .into_element();
                (
                    if revoke {
                        tr("enhance.v4.revoke_modal_title").to_owned()
                    } else {
                        tr("enhance.v4.trust_modal_title").to_owned()
                    },
                    body.into_element(),
                    vec![act],
                )
            }
            Overlay::DeleteConfirm { item_id, name } => {
                let act = button()
                    .test_id("enhance-delete-confirm")
                    .on_press(move || {
                        send("delete", json!({"id": item_id}), None);
                        state.overlay.set(None);
                    })
                    .h(px(32.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(danger_color())
                    .text_color(fixed(0xffffff))
                    .cursor_pointer()
                    .child(
                        text(tr("enhance.ui.delete"))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_semibold()),
                    )
                    .into_element();
                (
                    tr("enhance.v4.delete_title").to_owned(),
                    text(tr("enhance.v4.delete_desc").replace("{name}", &name))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .into_element(),
                    vec![act],
                )
            }
            Overlay::DiscardConfirm => {
                let act = button()
                    .test_id("enhance-discard-confirm")
                    .on_press(move || {
                        state.overlay.set(None);
                        state.view.set(EnhanceView::List);
                    })
                    .h(px(32.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(danger_color())
                    .text_color(fixed(0xffffff))
                    .cursor_pointer()
                    .child(
                        text(tr("enhance.v4.discard_confirm"))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_semibold()),
                    )
                    .into_element();
                (
                    tr("enhance.v4.discard_title").to_owned(),
                    text(tr("enhance.v4.discard_desc"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .into_element(),
                    vec![act],
                )
            }
            Overlay::ExecOrder => {
                let snap = snapshot();
                let chain = active_chain_items(&snap, &state.selected_source.get());
                let mut col = view().w_full().gap_2();
                if chain.is_empty() {
                    col = col.child(
                        text(tr("enhance.v4.empty_group"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    );
                } else {
                    for (idx, it) in chain.iter().enumerate() {
                        col = col.child(
                            text(format!(
                                "{}  {}  ·  {}",
                                idx + 1,
                                it["name"].as_str().unwrap_or(""),
                                if it["scope"].as_str() == Some("global") {
                                    tr("enhance.v4.global_title")
                                } else {
                                    tr("enhance.v4.profile_title")
                                }
                            ))
                            .text_size(px(TEXT_SMALL))
                            .text_color(ink()),
                        );
                    }
                }
                (
                    tr("enhance.v4.exec_order").to_owned(),
                    col.into_element(),
                    vec![],
                )
            }
            Overlay::ManualJson => {
                let body = view()
                    .w_full()
                    .gap_2()
                    .child(
                        text(tr("enhance.ui.candidate_hint"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(
                        nsh_base::input()
                            .multiline(true)
                            .value(move || state.manual_json.get())
                            .on_change(move |v: &str| state.manual_json.set(v.to_owned()))
                            .w_full()
                            .h(px(150.))
                            .p_3()
                            .rounded(px(CONTROL_RADIUS))
                            .border_1()
                            .border_color(edge())
                            .bg(surface_alt())
                            .text_size(px(TEXT_SMALL)),
                    )
                    .when(!state.manual_msg.get().is_empty(), |v| {
                        v.child(
                            text(state.manual_msg.get())
                                .text_size(px(TEXT_CAPTION))
                                .text_color(warn_color()),
                        )
                    });
                let act = button()
                    .on_press(move || {
                        match serde_json::from_str::<Value>(&state.manual_json.get_untracked()) {
                            Ok(val) => {
                                let pid = val["profile_id"].as_str().map(str::to_owned);
                                if pid.is_none() {
                                    state
                                        .manual_msg
                                        .set(tr("enhance.ui.candidate_profile").to_owned());
                                    return;
                                }
                                state.manual_msg.set(String::new());
                                send("preview", json!({"candidate": val}), pid.as_deref());
                                state.overlay.set(None);
                                state.view.set(EnhanceView::Preview);
                            }
                            Err(err) => state.manual_msg.set(err.to_string()),
                        }
                    })
                    .h(px(32.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(primary_fill())
                    .text_color(on_primary())
                    .cursor_pointer()
                    .child(
                        text(tr("enhance.ui.run_preview"))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_semibold()),
                    )
                    .into_element();
                (
                    tr("enhance.v4.manual_json").to_owned(),
                    body.into_element(),
                    vec![act],
                )
            }
            Overlay::History { item_id, name } => {
                let snap = snapshot();
                let history: Vec<Value> = snap["items"]
                    .as_array()
                    .and_then(|arr| arr.iter().find(|it| it["id"].as_str() == Some(&item_id)))
                    .and_then(|it| it["history"].as_array())
                    .cloned()
                    .unwrap_or_default();
                let mut col = view().w_full().gap_2();
                if history.is_empty() {
                    col = col.child(
                        text(tr("enhance.v4.history_empty"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    );
                } else {
                    for (idx, h) in history.into_iter().enumerate() {
                        let id_r = item_id.clone();
                        col = col.child(
                            view()
                                .w_full()
                                .py_2()
                                .border_b_1()
                                .border_color(group_rule())
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    view()
                                        .flex_1()
                                        .child(
                                            text(format!(
                                                "rev {} · {}",
                                                h["rev"].as_u64().unwrap_or(0),
                                                h["name"].as_str().unwrap_or("")
                                            ))
                                            .text_size(px(TEXT_SMALL))
                                            .text_color(ink()),
                                        )
                                        .child(
                                            text(clipped(h["digest"].as_str().unwrap_or(""), 24))
                                                .text_size(px(11.))
                                                .text_color(muted()),
                                        ),
                                )
                                .child(
                                    button()
                                        .on_press(move || {
                                            send(
                                                "restore_version",
                                                json!({"id": id_r, "history_index": idx}),
                                                None,
                                            );
                                            state.overlay.set(None);
                                        })
                                        .px_2()
                                        .py_1()
                                        .rounded(px(CHIP_RADIUS))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover_fill()))
                                        .child(
                                            text(tr("enhance.v4.restore_draft"))
                                                .text_size(px(TEXT_CAPTION))
                                                .text_color(accent()),
                                        ),
                                ),
                        );
                    }
                }
                (
                    format!("{} · {name}", tr("enhance.v4.history")),
                    col.into_element(),
                    vec![],
                )
            }
            Overlay::RuleBatch => {
                let body = view()
                    .w_full()
                    .gap_2()
                    .child(
                        text(clashlite::i18n::t().custom.batch_hint)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(
                        nsh_base::input()
                            .multiline(true)
                            .value(move || state.rule_batch_text.get())
                            .on_change(move |v: &str| state.rule_batch_text.set(v.to_owned()))
                            .placeholder("DOMAIN-SUFFIX,example.com,DIRECT")
                            .w_full()
                            .h(px(150.))
                            .p_3()
                            .rounded(px(CONTROL_RADIUS))
                            .border_1()
                            .border_color(edge())
                            .bg(surface_alt())
                            .text_size(px(TEXT_SMALL)),
                    );
                let act = button()
                    .on_press(move || {
                        let raw = state.rule_batch_text.get_untracked();
                        let valid_lines: Vec<Value> = raw
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty() && !l.starts_with('#') && l.split(',').count() >= 3)
                            .map(|l| Value::String(l.to_owned()))
                            .collect();
                        if !valid_lines.is_empty() {
                            let src = state.selected_source.get_untracked();
                            let scope = if src.is_empty() { "global" } else { "profile" };
                            let pid = (!src.is_empty()).then(|| format!("native-{src}"));
                            send(
                                "save",
                                json!({"item": {
                                    "name": tr("enhance.v4.rule_batch_name").replace("{n}", &valid_lines.len().to_string()),
                                    "kind": "merge",
                                    "scope": scope,
                                    "profile_id": pid,
                                    "source": "manual",
                                    "format_version": 1,
                                    "definition": {"format": 1, "ops": [{"op": "prepend", "path": ["rules"], "value": valid_lines}]}
                                }}),
                                None,
                            );
                        }
                        state.overlay.set(None);
                    })
                    .h(px(32.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(primary_fill())
                    .text_color(on_primary())
                    .cursor_pointer()
                    .child(text(tr("enhance.v4.rule_batch_apply")).text_size(px(TEXT_SMALL)).font_weight(weight_semibold()))
                    .into_element();
                (
                    tr("enhance.v4.rule_batch_title").to_owned(),
                    body.into_element(),
                    vec![act],
                )
            }
            Overlay::ScriptLibrary => {
                let mut col = view().w_full().gap_2();
                col = col.child(
                    text(tr("enhance.v4.script_templates"))
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(weight_semibold())
                        .text_color(muted()),
                );
                for (title_key, code) in SCRIPT_TEMPLATES {
                    col = col.child(
                        button()
                            .on_press(move || {
                                let filled = code
                                    .replace("__WORD__", tr("enhance.v4.tpl_filter_expired_word"));
                                state.script_source.set(filled);
                                state.overlay.set(None);
                                state.view.set(EnhanceView::ScriptEditor);
                            })
                            .w_full()
                            .p_2()
                            .rounded(px(CONTROL_RADIUS))
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(
                                text(tr(title_key))
                                    .text_size(px(TEXT_SMALL))
                                    .text_color(ink()),
                            ),
                    );
                }
                col = col.child(view().h(px(1.)).bg(group_rule()).my_1());
                col = col.child(
                    text(tr("enhance.v4.script_url_hint"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                );
                (
                    tr("enhance.v4.script_library").to_owned(),
                    col.into_element(),
                    vec![],
                )
            }
            Overlay::ScriptDryRunConfirm => {
                let act = button()
                    .on_press(move || {
                        let code = state.script_source.get_untracked();
                        send(
                            "dry_run_script",
                            json!({"reviewed": true, "source": code}),
                            None,
                        );
                        state
                            .script_dry_run_msg
                            .set(tr("enhance.ui.status.running").to_owned());
                        state.overlay.set(None);
                    })
                    .h(px(32.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(primary_fill())
                    .text_color(on_primary())
                    .cursor_pointer()
                    .child(
                        text(tr("enhance.v4.script_run_once"))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_semibold()),
                    )
                    .into_element();
                (
                    tr("enhance.v4.script_review_title").to_owned(),
                    text(tr("enhance.v4.script_review_desc"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .into_element(),
                    vec![act],
                )
            }
            Overlay::PrecheckAll => {
                let snap = snapshot();
                let results = snap["last_precheck"]["results"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let mut col = view().w_full().gap_2();
                if results.is_empty() {
                    let sources = super::state::normal_sources();
                    if sources.is_empty() {
                        col = col.child(
                            text(tr("enhance.v4.source_global_only"))
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted()),
                        );
                    } else {
                        col = col.child(
                            text(tr("enhance.ui.status.running"))
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted()),
                        );
                    }
                } else {
                    for entry in results {
                        let name = entry["name"]
                            .as_str()
                            .or_else(|| entry["profile_id"].as_str())
                            .unwrap_or("—")
                            .to_owned();
                        let status = entry["status"].as_str().unwrap_or("skipped");
                        let (status_text, status_color) = match status {
                            "ok" => {
                                let a = entry["added"].as_u64().unwrap_or(0);
                                let c = entry["changed"].as_u64().unwrap_or(0);
                                let r = entry["removed"].as_u64().unwrap_or(0);
                                (format!("+{a} / ~{c} / -{r}"), crate::ui::components::mint())
                            }
                            "no_match" => (tr("enhance.v4.no_changes_title").to_owned(), muted()),
                            "failed" => (
                                entry["reason"].as_str().unwrap_or("failed").to_owned(),
                                danger_color(),
                            ),
                            _ => (tr("enhance.v4.precheck_skip").to_owned(), muted()),
                        };
                        col = col.child(
                            view()
                                .w_full()
                                .py_2()
                                .border_b_1()
                                .border_color(group_rule())
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    text(name)
                                        .text_size(px(TEXT_SMALL))
                                        .text_color(ink())
                                        .flex_1()
                                        .number_of_lines(1),
                                )
                                .child(
                                    text(status_text)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(status_color)
                                        .number_of_lines(1),
                                ),
                        );
                    }
                }
                let retry = button()
                    .test_id("enhance-precheck-retry")
                    .on_press(move || send("precheck_all_native", json!({}), None))
                    .h(px(32.))
                    .px_3()
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(edge())
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_fill()))
                    .child(
                        text(tr("enhance.ui.preview"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(ink()),
                    )
                    .into_element();
                (
                    tr("enhance.v4.precheck_all").to_owned(),
                    col.into_element(),
                    vec![retry],
                )
            }
            Overlay::PublishConfirm { name, digest, .. } => {
                let act = button()
                    .test_id("enhance-publish-confirm-btn")
                    .on_press(move || {
                        state.publishing.set(true);
                        send("activate", json!({"digest": digest}), None);
                        state.overlay.set(None);
                    })
                    .h(px(32.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(primary_fill())
                    .text_color(on_primary())
                    .cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(|s| s.opacity(0.92))
                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                    .child(
                        text(tr("enhance.v4.publish_switch"))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_semibold()),
                    )
                    .into_element();
                (
                    tr("enhance.v4.publish_modal_title").to_owned(),
                    text(tr("enhance.v4.publish_modal_desc").replace("{name}", &name))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .into_element(),
                    vec![act],
                )
            }
        };

        let mut footer = view()
            .w_full()
            .pt_3()
            .flex_row()
            .items_center()
            .justify_end()
            .gap_2()
            .child(
                button()
                    .on_press(close)
                    .h(px(32.))
                    .px_3()
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(edge())
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_fill()))
                    .child(
                        text(tr("enhance.v4.close"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(ink()),
                    ),
            );
        for act in footer_actions {
            footer = footer.child(act);
        }

        view()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000068))
            .items_center()
            .justify_center()
            .p_5()
            .child(
                view()
                    .w_full()
                    .max_w(px(480.))
                    .p_5()
                    .rounded(px(14.))
                    .bg(surface())
                    .border_1()
                    .border_color(edge())
                    .shadow_lg()
                    .gap_3()
                    .child(
                        text(title)
                            .text_size(px(16.))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .child(
                        scroll()
                            .w_full()
                            .max_h(px(300.))
                            .scrollbar(true)
                            .child(body),
                    )
                    .child(footer),
            )
            .into_element()
    })
}
