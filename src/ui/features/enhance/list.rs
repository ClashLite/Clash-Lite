//! v4 Subscription Extensions list view (`home.png`):
//! single source selector, 2×2 compact empty state, `01 全局扩展` / `02 订阅专属`
//! grouped flat rows with intra-group drag reordering, trust state, switches,
//! row action menus, and fixed 60px header/footer.

use super::state::{
    DisplayKind, EnhanceState, EnhanceView, Overlay, active_chain_items, item_brief,
    normal_sources, send, snapshot, source_name,
};
use crate::ui::components::{
    ARROW_LEFT_RIGHT, CHIP_RADIUS, CODE, CONTROL_RADIUS, DISABLED_OPACITY, EYE, GRIP_VERTICAL,
    LAYERS, MORE_HORIZONTAL, MOTION_FAST, PLUS, PRESSED_OPACITY, PRESSED_SCALE, SHIELD_CHECK,
    SPLIT, TEXT_CAPTION, TEXT_SMALL, UNDO, WIN_CLOSE, accent, edge, fixed, group_rule, hover_fill,
    ink, menu_ending_style, menu_item, menu_popup_style, menu_separator, menu_starting_style,
    muted, on_primary, primary_fill, setting_tip, surface, symbol, warn_color, weight_medium,
    weight_semibold,
};
use clashlite::features::enhance::i18n::tr;
use nsh_base::button;
use nsh_core::prelude::*;
use serde_json::{Value, json};

pub(super) fn kind_icon(kind: DisplayKind) -> &'static str {
    match kind {
        DisplayKind::Rule => SPLIT,
        DisplayKind::Nodes => ARROW_LEFT_RIGHT,
        DisplayKind::Config => LAYERS,
        DisplayKind::Script => CODE,
    }
}

pub(super) fn list_view(
    state: EnhanceState,
    open_files: impl Fn() + Copy + 'static,
    close_outer: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let header = dynamic(move || {
        let snap = snapshot();
        let can_undo = snap["can_undo"].as_bool().unwrap_or(false);
        let total = snap["items"].as_array().map_or(0, Vec::len);
        let compact = state.panel_width.get() < 600.;

        let more_menu = nsh_base::menu()
            .align(nsh_core::overlay::Align::End)
            .offset(px(4.))
            .margin(px(8.))
            .trigger(
                view()
                    .test_id("enhance-more-menu")
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(CONTROL_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(setting_tip(tr("enhance.v4.more_tools")))
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(MORE_HORIZONTAL, 16., muted())),
            )
            .popup_style(|s| menu_popup_style(s, 188., CONTROL_RADIUS, 4., true))
            .popup_starting_style(|s| menu_starting_style(s, true))
            .popup_ending_style(|s| menu_ending_style(s, true))
            .children(vec![
                menu_item(tr("enhance.v4.exec_order"), true, move || {
                    state.overlay.set(Some(Overlay::ExecOrder));
                })
                .into_element(),
                menu_item(tr("enhance.v4.manual_json"), true, move || {
                    state.overlay.set(Some(Overlay::ManualJson));
                })
                .into_element(),
                menu_item(tr("enhance.v4.precheck_all"), true, move || {
                    send("precheck_all_native", json!({}), None);
                    state.overlay.set(Some(Overlay::PrecheckAll));
                })
                .into_element(),
                menu_item(tr("enhance.v4.script_library"), true, move || {
                    state.overlay.set(Some(Overlay::ScriptLibrary));
                })
                .into_element(),
                menu_item(tr("enhance.v4.rule_batch_btn"), true, move || {
                    state.overlay.set(Some(Overlay::RuleBatch));
                })
                .into_element(),
            ]);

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
            .gap_2()
            .child(
                text(tr("enhance.v4.title"))
                    .text_size(px(if compact { 15. } else { 17. }))
                    .font_weight(weight_semibold())
                    .text_color(ink())
                    .number_of_lines(1),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        button()
                            .test_id("enhance-undo-btn")
                            .disabled(!can_undo)
                            .on_press(move || send("undo", json!({}), None))
                            .h(px(30.))
                            .px_2()
                            .rounded(px(CONTROL_RADIUS))
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .text_color(muted())
                            .when(!can_undo, |b| b.opacity(0.38))
                            .when(can_undo, |b| {
                                b.cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.bg(hover_fill()).text_color(ink()))
                                    .active(|s| s.opacity(PRESSED_OPACITY))
                            })
                            .child(symbol(UNDO, 14., muted()))
                            .when(!compact, |b| {
                                b.child(
                                    text(tr("enhance.v4.undo"))
                                        .text_size(px(TEXT_SMALL))
                                        .font_weight(weight_medium()),
                                )
                            }),
                    )
                    .child(more_menu)
                    .when(total > 0, |v| {
                        v.child(
                            button()
                                .test_id("enhance-new-btn")
                                .disabled(total >= 64)
                                .on_press(move || {
                                    state.overlay.set(Some(Overlay::NewMenu {
                                        scope_global: false,
                                    }))
                                })
                                .h(px(30.))
                                .px_3()
                                .rounded(px(CONTROL_RADIUS))
                                .border_1()
                                .border_color(edge())
                                .bg(surface())
                                .flex_row()
                                .items_center()
                                .gap(px(5.))
                                .text_color(ink())
                                .when(total >= 64, |b| b.opacity(DISABLED_OPACITY))
                                .when(total < 64, |b| {
                                    b.cursor_pointer()
                                        .transition()
                                        .duration(MOTION_FAST)
                                        .hover(|s| s.bg(hover_fill()))
                                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                })
                                .child(symbol(PLUS, 13., ink()))
                                .child(
                                    text(tr("enhance.v4.new_extension"))
                                        .text_size(px(TEXT_SMALL))
                                        .font_weight(weight_medium())
                                        .number_of_lines(1),
                                ),
                        )
                    })
                    .child(
                        button()
                            .test_id("enhance-close-btn")
                            .accessibility_label(tr("enhance.v4.close"))
                            .on_press(close_outer)
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(px(CONTROL_RADIUS))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(symbol(WIN_CLOSE, 14., muted())),
                    ),
            )
    });

    let body = dynamic(move || {
        let snap = snapshot();
        let all_items = snap["items"].as_array().cloned().unwrap_or_default();
        let sources = normal_sources();
        let src = state.selected_source.get();
        let src_valid = src.is_empty() || sources.iter().any(|(id, _, _)| id == &src);
        let target_pid = if src.is_empty() {
            String::new()
        } else {
            format!("native-{src}")
        };
        let compact = state.panel_width.get() < 600.;

        let mut col = view()
            .w_full()
            .px(if compact { px(16.) } else { px(26.) })
            .pt_4()
            .pb_4()
            .gap_3();

        // Storage corruption / recovery or worker unavailable notice.
        if !snap["storage"]["ok"].as_bool().unwrap_or(true) {
            let code = snap["storage"]["error"].as_str().unwrap_or("");
            let local = tr(code);
            let msg = if local.is_empty() {
                code.to_owned()
            } else {
                local.to_owned()
            };
            col = col.child(
                view()
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(warn_color())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        text(msg)
                            .text_size(px(TEXT_SMALL))
                            .text_color(warn_color())
                            .flex_1(),
                    )
                    .child(
                        button()
                            .on_press(move || send("recover", json!({"confirm": true}), None))
                            .h(px(28.))
                            .px_3()
                            .rounded(px(CHIP_RADIUS))
                            .border_1()
                            .border_color(warn_color())
                            .text_color(warn_color())
                            .cursor_pointer()
                            .child(text(tr("enhance.ui.recover")).text_size(px(TEXT_CAPTION))),
                    ),
            );
        }
        if !snap["worker_available"].as_bool().unwrap_or(true) {
            col = col.child(
                text(tr("enhance.ui.worker_unavailable"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color()),
            );
        }

        // Single source selector toolbar (`预览来源` + `count / 64 · hint`).
        let source_picker = source_dropdown(state, &sources);
        col = col.child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .pb_1()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(tr("enhance.v4.preview_source"))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(source_picker),
                )
                .child(
                    text(if compact {
                        format!("{} / 64", all_items.len())
                    } else {
                        format!("{} / 64  {}", all_items.len(), tr("enhance.v4.order_hint"))
                    })
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                ),
        );

        if sources.is_empty() {
            col = col.child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(tr("enhance.v4.source_global_only"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(warn_color()),
                    )
                    .child(
                        button()
                            .on_press(open_files)
                            .px_2()
                            .py_1()
                            .rounded(px(CHIP_RADIUS))
                            .text_color(accent())
                            .cursor_pointer()
                            .child(
                                text(clashlite::i18n::t().studio.open_files)
                                    .text_size(px(TEXT_CAPTION)),
                            ),
                    ),
            );
        } else if !src_valid {
            col = col.child(
                text(tr("enhance.ui.preview_source_missing"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color()),
            );
        }

        if all_items.is_empty() {
            // Empty state matching v4 prototype: centered monochrome Layers + 2×2 compact cards.
            let entries = [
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
            ];
            let mut row1 = view().w_full().flex_row().gap(px(10.));
            let mut row2 = view().w_full().flex_row().gap(px(10.));
            for (idx, (dk, title, sub)) in entries.into_iter().enumerate() {
                let no_sources = sources.is_empty();
                let card_btn = button()
                    .test_id(&format!("enhance-empty-card-{idx}"))
                    .flex_1()
                    .min_w(px(0.))
                    .p_4()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(group_rule())
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(|s| s.bg(hover_fill()).border_color(accent()))
                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                    .on_press(move || state.open_new(dk, no_sources))
                    .child(symbol(kind_icon(dk), 20., muted()))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                text(title)
                                    .text_size(px(13.5))
                                    .font_weight(weight_semibold())
                                    .text_color(ink())
                                    .number_of_lines(1),
                            )
                            .child(
                                text(sub)
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted())
                                    .number_of_lines(1),
                            ),
                    )
                    .child(symbol(PLUS, 14., muted()));
                if idx < 2 {
                    row1 = row1.child(card_btn);
                } else {
                    row2 = row2.child(card_btn);
                }
            }
            col = col.child(
                view()
                    .w_full()
                    .pt_6()
                    .pb_3()
                    .items_center()
                    .gap_2()
                    .child(symbol(LAYERS, 30., muted()))
                    .child(
                        text(tr("enhance.v4.empty_title"))
                            .text_size(px(17.))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .child(
                        text(tr("enhance.v4.empty_desc"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            );
            col = col.child(view().w_full().pt_2().gap(px(10.)).child(row1).child(row2));
            return col.into_element();
        }

        let global_items: Vec<Value> = all_items
            .iter()
            .filter(|it| it["scope"].as_str() == Some("global"))
            .cloned()
            .collect();
        let profile_items: Vec<Value> = all_items
            .iter()
            .filter(|it| {
                it["scope"].as_str() == Some("profile")
                    && !target_pid.is_empty()
                    && it["profile_id"].as_str() == Some(target_pid.as_str())
            })
            .cloned()
            .collect();
        let can_add = all_items.len() < 64;

        col = col.child(group_section(
            state,
            tr("enhance.v4.global_title"),
            tr("enhance.v4.global_sub").to_owned(),
            global_items,
            true,
            can_add,
            compact,
        ));
        let profile_sub = if src.is_empty() {
            tr("enhance.ui.choose").to_owned()
        } else {
            tr("enhance.v4.profile_sub").replace("{name}", &source_name(&src))
        };
        col = col.child(group_section(
            state,
            tr("enhance.v4.profile_title"),
            profile_sub,
            profile_items,
            false,
            can_add && !src.is_empty(),
            compact,
        ));
        col.into_element()
    });

    let footer = dynamic(move || {
        let snap = snapshot();
        let total = snap["items"].as_array().map_or(0, Vec::len);
        let active_count = active_chain_items(&snap, &state.selected_source.get()).len();
        let compact = state.panel_width.get() < 600.;
        let footer_text = if compact {
            tr("enhance.v4.footer_active").replace("{count}", &active_count.to_string())
        } else {
            format!(
                "{} · {}",
                tr("enhance.v4.footer_active").replace("{count}", &active_count.to_string()),
                tr("enhance.v4.footer_trust_note")
            )
        };
        let can_preview = total > 0 && !state.selected_source.get().is_empty();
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
                        text(footer_text)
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
                            .test_id("enhance-preview-btn")
                            .disabled(!can_preview)
                            .on_press(move || {
                                let src = state.selected_source.get_untracked();
                                state.preview_filter.set(-1);
                                state.view.set(EnhanceView::Preview);
                                if let Ok(num) = src.parse::<u64>() {
                                    send(
                                        "preview_native",
                                        json!({"id": num, "name": source_name(&src)}),
                                        None,
                                    );
                                }
                            })
                            .h(px(32.))
                            .px_4()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(primary_fill())
                            .text_color(on_primary())
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .when(!can_preview, |b| b.opacity(0.45))
                            .when(can_preview, |b| {
                                b.cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.opacity(0.92))
                                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            })
                            .child(symbol(EYE, 14., on_primary()))
                            .child(
                                text(tr("enhance.v4.preview_btn"))
                                    .text_size(px(13.))
                                    .font_weight(weight_semibold())
                                    .number_of_lines(1),
                            ),
                    ),
            )
    });

    view()
        .test_id("enhance-list-view")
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

fn source_dropdown(state: EnhanceState, sources: &[(String, String, bool)]) -> impl IntoElement {
    let cur_id = state.selected_source.get();
    let label = if cur_id.is_empty() {
        tr("enhance.ui.choose").to_owned()
    } else {
        source_name(&cur_id)
    };
    let items: Vec<nsh_base::SelectItem> = sources
        .iter()
        .map(|(id, name, _)| nsh_base::SelectItem::new(id.clone(), name.clone()))
        .collect();
    crate::ui::components::dropdown(move || label.clone())
        .test_id("enhance-source-select")
        .items(items)
        .value(move || {
            let v = state.selected_source.get();
            (!v.is_empty()).then(|| SharedString::from(v))
        })
        .on_change(move |v: &Option<SharedString>| {
            if let Some(id) = v.as_deref() {
                state.selected_source.set(id.to_owned());
                state.publishing.set(false);
            }
        })
        .h(px(30.))
        .min_w(px(136.))
        .rounded(px(CONTROL_RADIUS))
}

fn group_section(
    state: EnhanceState,
    heading: &'static str,
    subtitle: String,
    items: Vec<Value>,
    scope_global: bool,
    can_add: bool,
    compact: bool,
) -> impl IntoElement {
    let header = view()
        .w_full()
        .pt_2()
        .pb_2()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(9.))
                .child(
                    text(heading)
                        .text_size(px(14.))
                        .font_weight(weight_semibold())
                        .text_color(ink()),
                )
                .child(
                    text(subtitle)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        )
        .child(
            button()
                .test_id(if scope_global {
                    "enhance-add-global"
                } else {
                    "enhance-add-profile"
                })
                .disabled(!can_add)
                .on_press(move || {
                    state.overlay.set(Some(Overlay::NewMenu { scope_global }));
                })
                .px_2()
                .py_1()
                .rounded(px(CHIP_RADIUS))
                .flex_row()
                .items_center()
                .gap(px(4.))
                .text_color(if can_add { accent() } else { muted() })
                .when(!can_add, |b| b.opacity(DISABLED_OPACITY))
                .when(can_add, |b| {
                    b.cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(hover_fill()))
                })
                .child(symbol(PLUS, 13., if can_add { accent() } else { muted() }))
                .child(
                    text(tr("enhance.v4.add"))
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(weight_medium()),
                ),
        );

    let mut list_col = view().w_full().border_b_1().border_color(group_rule());
    if items.is_empty() {
        list_col = list_col.child(
            view()
                .w_full()
                .py_3()
                .border_t_1()
                .border_color(group_rule())
                .child(
                    text(tr("enhance.v4.empty_group"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        );
    } else {
        let len = items.len();
        for (idx, item) in items.into_iter().enumerate() {
            list_col = list_col.child(extension_row(state, item, idx > 0, idx + 1 < len, compact));
        }
    }

    view().w_full().pt_1().child(header).child(list_col)
}

fn extension_row(
    state: EnhanceState,
    item: Value,
    can_up: bool,
    can_down: bool,
    compact: bool,
) -> impl IntoElement {
    let id = item["id"].as_str().unwrap_or("").to_owned();
    let name = item["name"].as_str().unwrap_or("").to_owned();
    let dk = DisplayKind::of_item(&item);
    let brief = item_brief(&item);
    let trusted = item["trusted"].as_bool().unwrap_or(false);
    let enabled = item["enabled"].as_bool().unwrap_or(false);
    let digest = item["digest"].as_str().unwrap_or("").to_owned();
    let scope_label = if item["scope"].as_str() == Some("global") {
        tr("enhance.v4.scope_global").to_owned()
    } else {
        let pid = item["profile_id"].as_str().unwrap_or("");
        source_name(pid.strip_prefix("native-").unwrap_or(pid))
    };

    let item_for_edit = item.clone();
    let id_trust = id.clone();
    let name_trust = name.clone();
    let scope_trust = scope_label.clone();
    let digest_trust = digest.clone();
    let summary_trust = if dk == DisplayKind::Script {
        item["definition"]["source"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    } else {
        serde_json::to_string_pretty(&item["definition"]).unwrap_or_default()
    };

    let id_switch = id.clone();
    let name_switch = name.clone();
    let scope_switch = scope_label.clone();
    let digest_switch = digest.clone();
    let summary_switch = summary_trust.clone();

    let id_up = id.clone();
    let id_down = id.clone();
    let id_dup = id.clone();
    let id_hist = id.clone();
    let name_hist = name.clone();
    let id_del = id.clone();
    let name_del = name.clone();
    let id_drag = id.clone();
    let id_over = id.clone();
    let id_hover = id.clone();
    let scope_hover = (
        item["scope"].as_str().unwrap_or("global").to_owned(),
        item["profile_id"].as_str().unwrap_or("").to_owned(),
    );

    let is_over = move || state.drag_over_id.get().as_deref() == Some(id_over.as_str());

    // Compact native toggle switch.
    let switch = button()
        .test_id(&format!("enhance-switch-{id}"))
        .accessibility_label(name.clone())
        .on_press(move || {
            if trusted {
                send(
                    "set_enabled",
                    json!({"id": id_switch, "enabled": !enabled}),
                    None,
                );
            } else {
                state.overlay.set(Some(Overlay::TrustReview {
                    item_id: id_switch.clone(),
                    name: name_switch.clone(),
                    scope_label: scope_switch.clone(),
                    summary: summary_switch.clone(),
                    digest: digest_switch.clone(),
                    revoke: false,
                }));
            }
        })
        .w(px(34.))
        .h(px(20.))
        .rounded(px(999.))
        .px(px(2.))
        .flex_row()
        .items_center()
        .bg(if enabled { primary_fill() } else { edge() })
        .cursor_pointer()
        .transition_colors()
        .duration(150.)
        .child(
            view()
                .w(px(16.))
                .h(px(16.))
                .rounded(px(999.))
                .bg(fixed(0xffffff))
                .translate_x(px(if enabled { 14. } else { 0. }))
                .transition()
                .duration(150.)
                .ease_out(),
        );

    let row_menu = nsh_base::menu()
        .align(nsh_core::overlay::Align::End)
        .offset(px(4.))
        .margin(px(8.))
        .trigger(
            view()
                .test_id(&format!("enhance-row-menu-{id}"))
                .w(px(26.))
                .h(px(26.))
                .rounded(px(CHIP_RADIUS))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(hover_fill()))
                .child(symbol(MORE_HORIZONTAL, 15., muted())),
        )
        .popup_style(|s| menu_popup_style(s, 168., CONTROL_RADIUS, 4., true))
        .popup_starting_style(|s| menu_starting_style(s, true))
        .popup_ending_style(|s| menu_ending_style(s, true))
        .children(vec![
            menu_item(tr("enhance.ui.move_up"), can_up, move || {
                send("move", json!({"id": id_up, "direction": "up"}), None);
            })
            .into_element(),
            menu_item(tr("enhance.ui.move_down"), can_down, move || {
                send("move", json!({"id": id_down, "direction": "down"}), None);
            })
            .into_element(),
            menu_item(tr("enhance.v4.duplicate_draft"), true, move || {
                send("duplicate", json!({"id": id_dup}), None);
            })
            .into_element(),
            menu_item(tr("enhance.v4.history"), true, move || {
                state.overlay.set(Some(Overlay::History {
                    item_id: id_hist.clone(),
                    name: name_hist.clone(),
                }));
            })
            .into_element(),
            menu_separator().into_element(),
            menu_item(tr("enhance.ui.delete"), true, move || {
                state.overlay.set(Some(Overlay::DeleteConfirm {
                    item_id: id_del.clone(),
                    name: name_del.clone(),
                }));
            })
            .into_element(),
        ]);

    // Intra-group drag grip.
    let grip = view()
        .w(px(18.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tooltip(setting_tip(tr("enhance.v4.order_hint")))
        .claim_touches(TouchClaim::on_start())
        .keep_touches(true)
        .on_responder_grant(move |_: &ResponderEvent| {
            state.drag_id.set(Some(id_drag.clone()));
            state.drag_over_id.set(Some(id_drag.clone()));
        })
        .on_responder_release(move |_: &ResponderEvent| {
            if let (Some(from), Some(to)) = (
                state.drag_id.get_untracked(),
                state.drag_over_id.get_untracked(),
            ) && from != to
            {
                send("move", json!({"id": from, "target_id": to}), None);
            }
            state.drag_id.set(None);
            state.drag_over_id.set(None);
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            state.drag_id.set(None);
            state.drag_over_id.set(None);
        })
        .child(symbol(GRIP_VERTICAL, 14., muted()));

    view()
        .test_id(&format!("enhance-row-{id}"))
        .w_full()
        .min_h(px(54.))
        .py_2()
        .px_1()
        .border_t_1()
        .border_color(move || if is_over() { accent() } else { group_rule() })
        .flex_row()
        .items_center()
        .gap(if compact { px(6.) } else { px(12.) })
        .transition_colors()
        .duration(120.)
        .hover(|s| s.bg(hover_fill()))
        .on_mouse_enter(move |_: &MouseEvent| {
            let Some(from_id) = state.drag_id.get_untracked() else {
                return;
            };
            let snap = snapshot();
            let same_scope = snap["items"]
                .as_array()
                .and_then(|arr| arr.iter().find(|it| it["id"].as_str() == Some(&from_id)))
                .is_some_and(|it| {
                    it["scope"].as_str().unwrap_or("global") == scope_hover.0
                        && it["profile_id"].as_str().unwrap_or("") == scope_hover.1
                });
            if same_scope {
                state.drag_over_id.set(Some(id_hover.clone()));
            }
        })
        .child(grip)
        .when(!compact, |v| v.child(symbol(kind_icon(dk), 18., muted())))
        .child(
            button()
                .flex_1()
                .min_w(px(0.))
                .flex_col()
                .items_start()
                .gap(px(2.))
                .cursor_pointer()
                .on_press(move || state.open_edit_item(&item_for_edit))
                .child(
                    text(name)
                        .text_size(px(13.5))
                        .font_weight(weight_semibold())
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .child(
                    text(format!("{}  ·  {brief}", dk.label()))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .number_of_lines(1),
                ),
        )
        .child(
            button()
                .test_id(&format!("enhance-trust-{id}"))
                .on_press(move || {
                    state.overlay.set(Some(Overlay::TrustReview {
                        item_id: id_trust.clone(),
                        name: name_trust.clone(),
                        scope_label: scope_trust.clone(),
                        summary: summary_trust.clone(),
                        digest: digest_trust.clone(),
                        revoke: trusted,
                    }));
                })
                .px_2()
                .py_1()
                .rounded(px(CHIP_RADIUS))
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(|s| s.bg(hover_fill()))
                .child(
                    text(if trusted {
                        tr("enhance.v4.trusted")
                    } else {
                        tr("enhance.v4.review_trust")
                    })
                    .text_size(px(TEXT_CAPTION))
                    .font_weight(weight_medium())
                    .text_color(if trusted { muted() } else { warn_color() }),
                ),
        )
        .child(switch)
        .child(row_menu)
}
