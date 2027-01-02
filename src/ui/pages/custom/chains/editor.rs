use super::*;

// ---------------------------------------------------------------------------
// State 2: Simple dropdown chain editor (Plan A: entry -> [transit...] -> exit)
// ---------------------------------------------------------------------------

pub(super) fn editor_view(
    i: Inputs,
    state: ChainModalState,
    lists: Lists,
    snapshot: &clashlite::proxy::Snapshot,
    editing: Option<usize>,
    ready: bool,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let heading = if editing.is_some() {
        ct.edit_chain
    } else {
        ct.new_chain
    };
    let editing_old_name = editing
        .and_then(|k| lists.chains.get(k))
        .map(|ch| ch.name.as_str())
        .unwrap_or("");
    let (concrete_nodes, entry_groups) = chain_candidates(snapshot, &lists, editing_old_name);

    let name_ref = element_ref();
    let name_shake = feedback::field_shake_motion(i.feedback, "chain-name-field");
    let saving = state.pending_save.get().is_some();
    let can_interact = ready && !saving;

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_6()
        .pt_5()
        .pb_3()
        .child(
            text(heading)
                .font_weight(weight_semibold())
                .text_size(px(17.))
                .text_color(ink()),
        )
        .child(close_btn(on_close));

    let err_text = state.error.get();
    let err_hop = state.error_hop.get();
    let name_has_err = !err_text.is_empty() && err_hop.is_none();

    let name_row = view()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            text(ct.chain_name)
                .w(px(64.))
                .flex_shrink(0.)
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .bind_motion(&name_shake)
                .child(
                    nsh_base::input()
                        .test_id("chain-name-input")
                        .element_ref(&name_ref)
                        .value(move || state.name.get())
                        .placeholder(ct.chain_name_placeholder)
                        .on_focus(move || state.name_focused.set(true))
                        .on_blur(move || state.name_focused.set(false))
                        .on_change(move |v: &str| {
                            state.name.set(v.to_owned());
                            state.confirm_discard.set(false);
                            if state.error_hop.get_untracked().is_none()
                                && !state.error.get_untracked().is_empty()
                            {
                                state.error.set(String::new());
                            }
                            i.clear_field_warn("chain-name-field");
                        })
                        .w_full()
                        .h(px(30.))
                        .px_0()
                        .text_size(px(14.))
                        .text_color(ink()),
                )
                .child(view().w_full().h(px(1.5)).rounded(px(1.)).bg(move || {
                    if name_has_err {
                        danger_color()
                    } else if state.name_focused.get() {
                        accent()
                    } else {
                        edge()
                    }
                })),
        );

    let hops = state.hops.get();
    let total_slots = hops.len();
    let filled_count = hops.iter().filter(|h| !h.trim().is_empty()).count();
    let ratio_label = ct.chain_hops_ratio(filled_count, MAX_CHAIN_HOPS);

    let order_header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .pt_2()
        .child(
            text(ct.chain_order_label)
                .text_size(px(TEXT_SMALL))
                .font_weight(weight_semibold())
                .text_color(ink()),
        )
        .child(
            text(ratio_label)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted())
                .tabular_nums(),
        );

    let can_add_transit = total_slots < MAX_CHAIN_HOPS && can_interact;
    let transits_count = total_slots.saturating_sub(2);
    let mut hop_rows = view().flex_col().gap_1().w_full();

    for (idx, hop_val) in hops.iter().enumerate() {
        let is_entry = idx == 0;
        let is_exit = idx + 1 == total_slots;
        let is_transit = !is_entry && !is_exit;

        let role_label = if is_entry {
            ct.chain_role_entry
        } else if is_exit {
            ct.chain_role_exit
        } else {
            ct.chain_role_transit
        };
        let placeholder = if is_entry {
            ct.chain_pick_entry
        } else if is_exit {
            ct.chain_pick_exit
        } else {
            ct.chain_pick_transit
        };

        let used_elsewhere: HashSet<&str> = hops
            .iter()
            .enumerate()
            .filter(|(j, h)| *j != idx && !h.trim().is_empty())
            .map(|(_, h)| h.as_str())
            .collect();

        let mut items: Vec<nsh_base::SelectItem> = Vec::new();
        if is_entry {
            for g in &entry_groups {
                if !used_elsewhere.contains(g.as_str()) || g == hop_val {
                    items.push(nsh_base::SelectItem::new(g.clone(), g.clone()));
                }
            }
        }
        for n in &concrete_nodes {
            if !used_elsewhere.contains(n.as_str()) || n == hop_val {
                items.push(nsh_base::SelectItem::new(n.clone(), n.clone()));
            }
        }
        if !hop_val.is_empty() && !items.iter().any(|it| it.value.as_ref() == hop_val.as_str()) {
            items.insert(
                0,
                nsh_base::SelectItem::new(hop_val.clone(), hop_val.clone()),
            );
        }

        let selected_val = hop_val.clone();
        let display_label = if selected_val.is_empty() {
            placeholder.to_owned()
        } else {
            selected_val.clone()
        };
        let has_err = err_hop == Some(idx);

        let picker = dropdown(move || display_label.clone())
            .items(items)
            .value(move || {
                let current = state.hops.get().get(idx).cloned().unwrap_or_default();
                (!current.is_empty()).then(|| SharedString::from(current))
            })
            .disabled(!can_interact)
            .on_change(move |v: &Option<SharedString>| {
                let next_val = v.as_deref().unwrap_or_default().to_owned();
                state.hops.update(|list| {
                    if let Some(slot) = list.get_mut(idx) {
                        *slot = next_val;
                    }
                });
                state.confirm_discard.set(false);
                if state.error_hop.get_untracked() == Some(idx) {
                    state.error.set(String::new());
                    state.error_hop.set(None);
                }
            })
            .flex_1()
            .min_w(px(0.))
            .h(px(BTN_H))
            .rounded(px(CONTROL_RADIUS))
            .when(has_err, |s| s.border_color(danger_color()));

        let mut row = view()
            .test_id(format!("chain-hop-row-{idx}").as_str())
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .child(
                text(format!("{} · {role_label}", idx + 1))
                    .w(px(64.))
                    .flex_shrink(0.)
                    .text_size(px(TEXT_SMALL))
                    .text_color(if has_err { danger_color() } else { muted() })
                    .tabular_nums(),
            )
            .child(picker);

        if is_transit {
            let can_up = can_interact && transits_count >= 2 && idx > 1;
            let can_down = can_interact && transits_count >= 2 && idx + 2 < total_slots;
            let mut controls = view().flex_row().items_center().gap_1().flex_shrink(0.);
            if transits_count >= 2 {
                controls = controls
                    .child(compact("↑", can_up, move || {
                        state.hops.update(|list| {
                            if idx > 1 && idx < list.len().saturating_sub(1) {
                                list.swap(idx, idx - 1);
                            }
                        });
                        state.confirm_discard.set(false);
                    }))
                    .child(compact("↓", can_down, move || {
                        state.hops.update(|list| {
                            if idx >= 1 && idx + 2 < list.len() {
                                list.swap(idx, idx + 1);
                            }
                        });
                        state.confirm_discard.set(false);
                    }));
            }
            controls = controls.child(
                button()
                    .test_id(format!("chain-hop-remove-{idx}").as_str())
                    .accessibility_label(t().common.remove)
                    .disabled(!can_interact)
                    .on_press(move || {
                        state.hops.update(|list| {
                            if list.len() > 2 && idx >= 1 && idx + 1 < list.len() {
                                list.remove(idx);
                            }
                        });
                        state.confirm_discard.set(false);
                        state.error.set(String::new());
                        state.error_hop.set(None);
                    })
                    .w(px(26.))
                    .h(px(26.))
                    .items_center()
                    .justify_center()
                    .rounded(px(CONTROL_RADIUS))
                    .text_color(muted())
                    .when(can_interact, |b| {
                        b.cursor_pointer()
                            .hover(|s| s.bg(hover_fill()).text_color(danger_color()))
                    })
                    .child(symbol(MINUS, 13., muted())),
            );
            row = row.child(controls);
        }

        hop_rows = hop_rows.child(row);
        if !is_exit {
            hop_rows = hop_rows.child(
                text("↓")
                    .pl(px(72.))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }
    }

    if total_slots < MAX_CHAIN_HOPS {
        hop_rows = hop_rows.child(
            view().pt_1().pl(px(72.)).child(
                button()
                    .test_id("chain-add-transit-btn")
                    .accessibility_label(ct.chain_add_transit)
                    .disabled(!can_add_transit)
                    .on_press(move || {
                        state.hops.update(|list| {
                            if list.len() < MAX_CHAIN_HOPS {
                                let insert_at = list.len().saturating_sub(1);
                                list.insert(insert_at, String::new());
                            }
                        });
                        state.confirm_discard.set(false);
                    })
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(CONTROL_RADIUS))
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .text_color(accent())
                    .when(!can_add_transit, |b| b.opacity(DISABLED_OPACITY))
                    .when(can_add_transit, |b| {
                        b.cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                    })
                    .child(symbol(PLUS, 13., accent()))
                    .child(
                        text(ct.chain_add_transit)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium()),
                    ),
            ),
        );
    }

    let snap_for_save = snapshot.clone();
    let on_save = move || {
        let Some(mut l) = Lists::active() else {
            return;
        };
        let raw_name = state.name.get_untracked();
        let draft_hops = state.hops.get_untracked();
        match validate_chain_draft(&raw_name, &draft_hops, &l, editing, &snap_for_save) {
            Ok(chain) => {
                let saved_name = chain.name.clone();
                if let Some(k) = editing {
                    if let Some(slot) = l.chains.get_mut(k) {
                        *slot = chain;
                    } else {
                        l.chains.push(chain);
                    }
                } else {
                    l.chains.push(chain);
                }
                state.error.set(String::new());
                state.error_hop.set(None);
                state.confirm_discard.set(false);
                state.pending_save.set(Some(PendingSave {
                    name: saved_name,
                    prev_result: session::status().library.result.clone(),
                    saw_busy: false,
                }));
                l.save();
            }
            Err(err) => {
                let msg = err.message();
                state.error.set(msg.clone());
                state.error_hop.set(err.hop_index());
                if err.is_name_error() {
                    name_ref.focus();
                    i.notify_field_warn("chain-name-field", &msg, true);
                } else {
                    i.notify_warn(&msg);
                }
            }
        }
    };

    let confirm_discard = state.confirm_discard.get();
    let footer = view()
        .border_t_1()
        .border_color(group_rule())
        .px_6()
        .py_3()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(if confirm_discard {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(ct.chain_unsaved_title)
                        .text_size(px(TEXT_SMALL))
                        .text_color(warn_color())
                        .font_weight(weight_medium()),
                )
                .into_element()
        } else {
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .tooltip(setting_tip(ct.chain_local_only_tip))
                .child(symbol(LOCK, 13., muted()))
                .child(
                    text(ct.chain_local_only)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .into_element()
        })
        .child(if confirm_discard {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(action(ct.chain_keep_editing, true, move || {
                    state.confirm_discard.set(false);
                }))
                .child(
                    button()
                        .test_id("chain-discard-confirm-btn")
                        .on_press(move || {
                            if state.opened_to_editor.get_untracked() {
                                state.reset_transient();
                                state.view.set(ChainView::List);
                                on_close();
                            } else {
                                state.return_to_list();
                            }
                        })
                        .h(px(BTN_H))
                        .px_3()
                        .items_center()
                        .justify_center()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(danger_color())
                        .text_color(fixed(0xffffff))
                        .cursor_pointer()
                        .child(
                            text(ct.chain_discard)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium()),
                        ),
                )
                .into_element()
        } else {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    button()
                        .test_id("chain-cancel-btn")
                        .disabled(saving)
                        .on_press(move || {
                            if state.is_dirty() {
                                state.confirm_discard.set(true);
                            } else if state.opened_to_editor.get_untracked() {
                                state.reset_transient();
                                state.view.set(ChainView::List);
                                on_close();
                            } else {
                                state.return_to_list();
                            }
                        })
                        .h(px(BTN_H))
                        .px_3()
                        .items_center()
                        .justify_center()
                        .rounded(px(CONTROL_RADIUS))
                        .text_color(muted())
                        .when(!saving, |b| {
                            b.cursor_pointer()
                                .hover(|s| s.bg(hover_fill()).text_color(ink()))
                        })
                        .child(
                            text(t().common.cancel)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium()),
                        ),
                )
                .child(
                    button()
                        .test_id("chain-save-btn")
                        .disabled(!can_interact)
                        .on_press(on_save)
                        .h(px(BTN_H))
                        .px(px(16.))
                        .items_center()
                        .justify_center()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(primary_fill())
                        .text_color(fixed(0xffffff))
                        .when(!can_interact, |b| b.opacity(DISABLED_OPACITY))
                        .when(can_interact, |b| {
                            b.cursor_pointer().hover(|s| s.opacity(0.92))
                        })
                        .child(
                            text(if saving {
                                ct.chain_saving
                            } else {
                                ct.chain_save
                            })
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium())
                            .number_of_lines(1),
                        ),
                )
                .into_element()
        });

    view()
        .test_id("chains-editor-view")
        .key("chains-editor")
        .child(header)
        .child(
            scroll().w_full().max_h(px(360.)).scrollbar(true).child(
                view()
                    .px_6()
                    .pb_4()
                    .gap_3()
                    .child(name_row)
                    .child(order_header)
                    .child(hop_rows)
                    .when(!err_text.is_empty(), |v| {
                        v.child(
                            text(err_text)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(danger_color()),
                        )
                    }),
            ),
        )
        .child(footer)
}
