//! v4 Preview & Publish view (`preview.png`):
//! source picker, All/Added/Changed/Removed segmented filter, flat redacted
//! semantic diff table, collapsible technical details, full lifecycle states,
//! and explicit Confirm -> Publish & Switch flow.

use super::state::{
    EnhanceState, EnhanceView, Overlay, applied_belongs, clipped, diagnostic_text,
    draft_is_published, normal_sources, preview_belongs, preview_current, preview_target_profile,
    send, snapshot, source_name,
};
use crate::ui::components::{
    CHEVRON_LEFT, CHEVRON_RIGHT, CHIP_RADIUS, CONTROL_RADIUS, MOTION_FAST, PRESSED_OPACITY,
    PRESSED_SCALE, SHIELD_CHECK, TEXT_CAPTION, TEXT_SMALL, accent, action, danger_color, edge,
    group_rule, hover_fill, ink, mint, muted, on_primary, primary_fill, surface, surface_alt,
    symbol, warn_color, weight_medium, weight_semibold,
};
use clashlite::features::enhance::i18n::tr;
use nsh_base::button;
use nsh_core::prelude::*;
use serde_json::{Value, json};

fn category_label(cat: &str) -> &'static str {
    match cat {
        "rule" => tr("enhance.v4.kind_rule"),
        "node" => tr("enhance.v4.kind_nodes"),
        "group" => tr("enhance.v4.target_group"),
        _ => tr("enhance.v4.config_fields"),
    }
}

fn change_label(change: &str) -> (&'static str, i32) {
    match change {
        "added" => (tr("enhance.v4.preview_added"), 0),
        "removed" => (tr("enhance.v4.preview_removed"), 2),
        _ => (tr("enhance.v4.preview_changed"), 1),
    }
}

pub(super) fn preview_view(state: EnhanceState) -> impl IntoElement {
    let header = dynamic(move || {
        let sources = normal_sources();
        let cur = state.selected_source.get();
        let label = if cur.is_empty() {
            tr("enhance.ui.choose").to_owned()
        } else {
            source_name(&cur)
        };
        let items: Vec<nsh_base::SelectItem> = sources
            .into_iter()
            .map(|(id, name, _)| nsh_base::SelectItem::new(id, name))
            .collect();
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
                            .test_id("enhance-preview-back")
                            .on_press(move || state.view.set(EnhanceView::List))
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
                        text(tr("enhance.v4.preview_btn"))
                            .text_size(px(17.))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    ),
            )
            .child(
                crate::ui::components::dropdown(move || label.clone())
                    .items(items)
                    .value(move || {
                        let v = state.selected_source.get();
                        (!v.is_empty()).then(|| SharedString::from(v))
                    })
                    .on_change(move |v: &Option<SharedString>| {
                        if let Some(id) = v.as_deref() {
                            state.selected_source.set(id.to_owned());
                            state.publishing.set(false);
                            if let Ok(num) = id.parse::<u64>() {
                                send(
                                    "preview_native",
                                    json!({"id": num, "name": source_name(id)}),
                                    None,
                                );
                            }
                        }
                    })
                    .h(px(30.))
                    .min_w(px(140.))
                    .rounded(px(CONTROL_RADIUS)),
            )
    });

    let body = dynamic(move || {
        let snap = snapshot();
        let p = snap.get("preview").cloned().unwrap_or(Value::Null);
        let src = state.selected_source.get();
        let target = preview_target_profile(&src);
        let belongs = preview_belongs(&p, target.as_deref());
        let status = p["status"].as_str().unwrap_or("");
        let revision = snap["revision"].as_u64().unwrap_or(0);
        let is_current = belongs && preview_current(&p, revision);
        let compact = state.panel_width.get() < 600.;

        let entries: Vec<Value> = if belongs && status == "ready" {
            p["diff"]["entries"].as_array().cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        let added = entries
            .iter()
            .filter(|e| e["change"].as_str() == Some("added"))
            .count();
        let removed = entries
            .iter()
            .filter(|e| e["change"].as_str() == Some("removed"))
            .count();
        let changed = entries.len().saturating_sub(added + removed);
        let filter = state.preview_filter.get();

        let filtered: Vec<&Value> = entries
            .iter()
            .filter(|e| {
                if filter < 0 {
                    return true;
                }
                let (_, bucket) = change_label(e["change"].as_str().unwrap_or("changed"));
                bucket == filter
            })
            .collect();

        let mut col = view()
            .w_full()
            .px(if compact { px(16.) } else { px(26.) })
            .pt_4()
            .pb_4()
            .gap_3();

        // Filter segmented bar + Exec Order link.
        let seg_items = [
            (
                -1,
                format!("{} {}", tr("enhance.v4.preview_all"), entries.len()),
            ),
            (0, format!("{} {added}", tr("enhance.v4.preview_added"))),
            (1, format!("{} {changed}", tr("enhance.v4.preview_changed"))),
            (2, format!("{} {removed}", tr("enhance.v4.preview_removed"))),
        ];
        let mut seg = view()
            .flex_row()
            .items_center()
            .self_start()
            .p(px(2.))
            .rounded(px(9.))
            .border_1()
            .border_color(group_rule())
            .bg(surface_alt());
        for (val, label) in seg_items {
            let active = filter == val;
            seg = seg.child(
                button()
                    .test_id(&format!("enhance-preview-filter-{val}"))
                    .on_press(move || state.preview_filter.set(val))
                    .h(px(26.))
                    .px_3()
                    .rounded(px(6.))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .bg(if active { surface() } else { rgba(0).into() })
                    .cursor_pointer()
                    .child(
                        text(label)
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

        col = col.child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(seg)
                .child(
                    button()
                        .on_press(move || state.overlay.set(Some(Overlay::ExecOrder)))
                        .px_2()
                        .py_1()
                        .rounded(px(CHIP_RADIUS))
                        .cursor_pointer()
                        .hover(|s| s.bg(hover_fill()))
                        .child(
                            text(tr("enhance.v4.exec_order"))
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(weight_medium())
                                .text_color(accent()),
                        ),
                ),
        );

        // Status banners for running / cancelled / stale / failed.
        if matches!(status, "running" | "cancelling") {
            col = col.child(
                view()
                    .w_full()
                    .py_3()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(if status == "cancelling" {
                            tr("enhance.ui.status.cancelling")
                        } else {
                            tr("enhance.ui.status.running")
                        })
                        .text_size(px(TEXT_SMALL))
                        .text_color(accent()),
                    )
                    .child(action(tr("enhance.ui.cancel"), true, move || {
                        send("cancel", json!({}), None)
                    })),
            );
        } else if belongs && status == "ready" && !is_current {
            col = col.child(
                text(tr("enhance.ui.preview_outdated"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(warn_color()),
            );
        } else if belongs
            && status == "failed"
            && let Some(diags) = p["diagnostics"].as_array()
        {
            for d in diags {
                col = col.child(
                    text(diagnostic_text(d))
                        .text_size(px(TEXT_SMALL))
                        .text_color(danger_color()),
                );
            }
        }

        // Diff table header + rows (or clean empty state).
        if filtered.is_empty() {
            col = col.child(
                view()
                    .w_full()
                    .py_8()
                    .items_center()
                    .gap_1()
                    .child(
                        text(tr("enhance.v4.no_changes_title"))
                            .text_size(px(15.))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .child(
                        text(tr("enhance.v4.no_changes_desc"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            );
        } else {
            let mut table = view().w_full();
            table = table.child(
                view()
                    .w_full()
                    .py_2()
                    .border_b_1()
                    .border_color(group_rule())
                    .flex_row()
                    .gap_2()
                    .child(
                        text(tr("enhance.v4.col_type"))
                            .w(px(72.))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(
                        text(tr("enhance.v4.col_field"))
                            .w(px(130.))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(
                        text(tr("enhance.v4.col_content"))
                            .flex_1()
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    ),
            );
            for e in filtered {
                let change = e["change"].as_str().unwrap_or("changed");
                let (clabel, bucket) = change_label(change);
                let cat = e["category"].as_str().unwrap_or("config");
                let before = e["before"].as_str();
                let after = e["after"].as_str();
                let path = e["path"].as_str().unwrap_or("");
                let content = match (before, after) {
                    (Some(b), Some(a)) => format!("{b} → {a}"),
                    (None, Some(a)) => a.to_owned(),
                    (Some(b), None) => b.to_owned(),
                    (None, None) => path.to_owned(),
                };
                let color = match bucket {
                    0 => accent(),
                    2 => danger_color(),
                    _ => mint(),
                };
                table = table.child(
                    view()
                        .w_full()
                        .py_2()
                        .border_b_1()
                        .border_color(group_rule())
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(clabel)
                                .w(px(72.))
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .text_color(color),
                        )
                        .child(
                            text(category_label(cat))
                                .w(px(130.))
                                .text_size(px(TEXT_SMALL))
                                .text_color(ink())
                                .number_of_lines(1),
                        )
                        .child(
                            text(content)
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(TEXT_SMALL))
                                .text_color(ink())
                                .number_of_lines(2),
                        ),
                );
            }
            col = col.child(table);

            let diff = &p["diff"];
            if diff["truncated"].as_bool().unwrap_or(false) {
                let total = diff["added"].as_u64().unwrap_or(0)
                    + diff["removed"].as_u64().unwrap_or(0)
                    + diff["changed"].as_u64().unwrap_or(0);
                col = col.child(
                    text(tr("enhance.v4.truncated_note").replace("{total}", &total.to_string()))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                );
            }
            let structural = diff["structural_changes"].as_u64().unwrap_or(0);
            if structural > 0 {
                col = col.child(
                    text(
                        tr("enhance.v4.structural_note")
                            .replace("{count}", &structural.to_string()),
                    )
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                );
            }
        }

        // Collapsible technical details.
        let open_tech = state.tech_open.get();
        col = col.child(
            button()
                .test_id("enhance-tech-toggle")
                .on_press(move || state.tech_open.set(!state.tech_open.get_untracked()))
                .flex_row()
                .items_center()
                .gap_1()
                .py_1()
                .cursor_pointer()
                .child(symbol(CHEVRON_RIGHT, 14., muted()))
                .child(
                    text(tr("enhance.v4.tech_details"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        );
        if open_tech && belongs {
            let tech_text = format!(
                "job: {}\nbase_revision: {}\nchain_digest: {}\ntree_digest: {}\nentries: {}",
                p["job_id"].as_u64().unwrap_or(0),
                p["base_revision"].as_u64().unwrap_or(0),
                clipped(p["chain_digest"].as_str().unwrap_or("—"), 48),
                clipped(p["tree_digest"].as_str().unwrap_or("—"), 48),
                entries.len(),
            );
            col = col.child(
                view()
                    .w_full()
                    .p_3()
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(group_rule())
                    .bg(surface_alt())
                    .child(
                        text(tech_text)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    ),
            );
        }

        // Published / Confirmed status banner if already confirmed.
        let applied = snap.get("last_applied").cloned().unwrap_or(Value::Null);
        if applied_belongs(&applied, target.as_deref()) {
            let digest = applied["tree_digest"].as_str().unwrap_or("").to_owned();
            let pid = applied["enhanced"]["profile_id"].as_str().unwrap_or("");
            let draft_key = format!("enhanced:{pid}");
            let published = clashlite::session::status()
                .library
                .cards
                .iter()
                .any(|c| draft_is_published(&c.draft, &draft_key, &digest));
            col = col.child(
                view()
                    .w_full()
                    .p_3()
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(group_rule())
                    .bg(surface_alt())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        text(if published {
                            tr("enhance.ui.published_hint")
                        } else {
                            tr("enhance.ui.confirmed_hint")
                        })
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .flex_1(),
                    )
                    .when(!published, |v| {
                        let d_pub = digest.clone();
                        let s_name = source_name(&src);
                        let s_id = src.clone();
                        v.child(
                            button()
                                .test_id("enhance-open-publish-confirm")
                                .on_press(move || {
                                    state.overlay.set(Some(Overlay::PublishConfirm {
                                        profile_id: s_id.clone(),
                                        name: s_name.clone(),
                                        digest: d_pub.clone(),
                                    }))
                                })
                                .h(px(30.))
                                .px_3()
                                .rounded(px(CONTROL_RADIUS))
                                .bg(primary_fill())
                                .text_color(on_primary())
                                .cursor_pointer()
                                .child(
                                    text(tr("enhance.v4.publish_switch"))
                                        .text_size(px(TEXT_CAPTION))
                                        .font_weight(weight_semibold()),
                                ),
                        )
                    }),
            );
        }

        col.into_element()
    });

    let footer = dynamic(move || {
        let snap = snapshot();
        let p = snap.get("preview").cloned().unwrap_or(Value::Null);
        let src = state.selected_source.get();
        let target = preview_target_profile(&src);
        let belongs = preview_belongs(&p, target.as_deref());
        let status = p["status"].as_str().unwrap_or("");
        let revision = snap["revision"].as_u64().unwrap_or(0);
        let can_confirm = belongs
            && status == "ready"
            && preview_current(&p, revision)
            && !p["diff"]["entries"].as_array().is_none_or(Vec::is_empty);
        let compact = state.panel_width.get() < 600.;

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
                    .child(symbol(SHIELD_CHECK, 15., muted()))
                    .child(
                        text(tr("enhance.v4.preview_footer_note"))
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
                            .on_press(move || state.view.set(EnhanceView::List))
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
                                text(tr("enhance.v4.back_edit"))
                                    .text_size(px(TEXT_SMALL))
                                    .text_color(ink()),
                            ),
                    )
                    .child(
                        button()
                            .test_id("enhance-confirm-result")
                            .disabled(!can_confirm)
                            .on_press(move || {
                                send("confirm", json!({}), None);
                                let d = p["tree_digest"].as_str().unwrap_or("").to_owned();
                                let s_id = state.selected_source.get_untracked();
                                state.overlay.set(Some(Overlay::PublishConfirm {
                                    profile_id: s_id.clone(),
                                    name: source_name(&s_id),
                                    digest: d,
                                }));
                            })
                            .h(px(32.))
                            .px_4()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(primary_fill())
                            .text_color(on_primary())
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .when(!can_confirm, |b| b.opacity(0.45))
                            .when(can_confirm, |b| {
                                b.cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.opacity(0.92))
                                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            })
                            .child(
                                text(tr("enhance.v4.confirm_result"))
                                    .text_size(px(13.))
                                    .font_weight(weight_semibold()),
                            ),
                    ),
            )
    });

    view()
        .test_id("enhance-preview-view")
        .w_full()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .child(header)
        .child(
            scroll()
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .scrollbar(true)
                .child(body),
        )
        .child(footer)
}
