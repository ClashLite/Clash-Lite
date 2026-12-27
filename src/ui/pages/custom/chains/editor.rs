use super::*;

// ---------------------------------------------------------------------------
// State 2: Route timeline editor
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
    let concrete_set: std::rc::Rc<HashSet<String>> =
        std::rc::Rc::new(concrete_nodes.iter().cloned().collect());
    let group_set: HashSet<String> = entry_groups.iter().cloned().collect();
    let group_refs: HashSet<&str> = group_set.iter().map(String::as_str).collect();
    let concrete_rc = std::rc::Rc::new(concrete_nodes);
    let groups_rc = std::rc::Rc::new(entry_groups);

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
        .gap_4()
        .child(
            text(ct.chain_name)
                .w(px(TIMELINE_COL_W + ROLE_COL_W))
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
                .child(
                    view()
                        .w_full()
                        .h(px(1.5))
                        .rounded(px(1.))
                        .bg(move || {
                            if name_has_err {
                                danger_color()
                            } else if state.name_focused.get() {
                                accent()
                            } else {
                                edge()
                            }
                        })
                        .transition_colors()
                        .duration(150.),
                ),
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

    // Timeline geometry: continuous vertical hairline from entry ring bottom to exit pin top.
    let transits_count = total_slots.saturating_sub(2);
    let can_add_transit = total_slots < MAX_CHAIN_HOPS && can_interact;
    let show_drag_handles = transits_count >= 2;
    let line_top = HOP_ROW_H * 0.5 + 6.;
    let line_bottom = (total_slots as f32 - 0.5) * HOP_ROW_H + ADD_ROW_H - 9.;
    let timeline_line = view()
        .absolute()
        .left(px(TIMELINE_COL_W * 0.5 - 0.5))
        .top(px(line_top))
        .w(px(1.))
        .h(px((line_bottom - line_top).max(0.)))
        .bg(edge())
        .pointer_events(PointerEvents::None);

    let mut hop_rows = view().relative().w_full();
    hop_rows = hop_rows.child(timeline_line);

    let drag_now = state.drag.get();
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

        let marker = if is_entry {
            view()
                .w(px(11.))
                .h(px(11.))
                .rounded(px(99.))
                .bg(surface())
                .border_2()
                .border_color(accent())
                .into_element()
        } else if is_exit {
            view()
                .w(px(16.))
                .h(px(16.))
                .items_center()
                .justify_center()
                .bg(surface())
                .child(symbol(MAP_PIN, 15., mint()))
                .into_element()
        } else {
            view()
                .w(px(7.))
                .h(px(7.))
                .rounded(px(99.))
                .bg(with_alpha(muted(), 190))
                .into_element()
        };

        let used_elsewhere: HashSet<String> = hops
            .iter()
            .enumerate()
            .filter(|(j, h)| *j != idx && !h.trim().is_empty())
            .map(|(_, h)| h.clone())
            .collect();

        let picker = hop_selector_popover(
            state,
            idx,
            hop_val.clone(),
            placeholder,
            is_entry,
            groups_rc.clone(),
            concrete_rc.clone(),
            snapshot,
            &group_refs,
            used_elsewhere,
            err_hop == Some(idx),
            can_interact,
        );

        let is_dragging_this = drag_now.is_some_and(|d| d.from == idx);
        let drag_offset_y = if is_transit {
            drag_now.map_or(0., |d| drag_sibling_offset(idx, d))
        } else {
            0.
        };

        // Right-side controls for transit rows: remove button (on hover/focus) + 6-dot handle.
        let trailing = if is_transit {
            let can_up = idx > 1 && can_interact;
            let can_down = idx + 2 < total_slots && can_interact;
            let active_row = state.active_hop_row;

            let remove_btn = button()
                .test_id(&format!("chain-hop-remove-{idx}"))
                .accessibility_label(ct.chain_remove_transit)
                .disabled(!can_interact)
                .on_press(move || {
                    animate_next(true);
                    let mut next = state.hops.get_untracked();
                    if idx > 0 && idx + 1 < next.len() && next.len() > 2 {
                        next.remove(idx);
                        state.hops.set(next);
                        state.confirm_discard.set(false);
                        state.error.set(String::new());
                        state.error_hop.set(None);
                        if state.open_picker.get_untracked() == Some(idx) {
                            state.open_picker.set(None);
                        }
                    }
                })
                .w(px(22.))
                .h(px(22.))
                .rounded(px(CHIP_RADIUS))
                .items_center()
                .justify_center()
                .text_color(muted())
                .cursor_pointer()
                .tooltip(setting_tip(ct.chain_remove_transit))
                .opacity(move || {
                    if active_row.get() == Some(idx) || is_dragging_this {
                        1_f32
                    } else {
                        0.48_f32
                    }
                })
                .transition()
                .duration(MOTION_FAST)
                .hover(|s| s.bg(danger_soft()).text_color(danger_color()).opacity(1.))
                .active(|s| s.opacity(PRESSED_OPACITY))
                .child(symbol(MINUS, 13., muted()));

            let drag_handle = show_drag_handles.then(|| {
                let mut handle_view = view()
                    .test_id(&format!("chain-hop-drag-{idx}"))
                    .w(px(22.))
                    .h(px(26.))
                    .rounded(px(CHIP_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(setting_tip(ct.chain_drag_hint))
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(GRIP_VERTICAL, 14., muted()));
                if can_interact {
                    handle_view = handle_view
                        .claim_touches(TouchClaim::on_start())
                        .keep_touches(true)
                        .on_responder_grant(move |_: &ResponderEvent| {
                            state.open_picker.set(None);
                            state.drag.set(Some(DragState {
                                from: idx,
                                target: idx,
                                delta_y: 0.,
                            }));
                        })
                        .on_responder_move(move |ev: &ResponderEvent| {
                            let len = state.hops.get_untracked().len();
                            let dy = ev.gesture.delta.y.0;
                            let target = compute_drag_target(idx, dy, len);
                            state.drag.set(Some(DragState {
                                from: idx,
                                target,
                                delta_y: dy,
                            }));
                        })
                        .on_responder_release(move |_: &ResponderEvent| {
                            if let Some(d) = state.drag.get_untracked()
                                && let Some(next) = reorder_transit_hops(
                                    &state.hops.get_untracked(),
                                    d.from,
                                    d.target,
                                )
                            {
                                animate_next(true);
                                state.hops.set(next);
                                state.confirm_discard.set(false);
                            }
                            state.drag.set(None);
                        })
                        .on_responder_terminate(move |_: &ResponderEvent| {
                            state.drag.set(None);
                        });
                }
                // Non-drag keyboard/click reorder menu on secondary action if needed.
                let _ = (can_up, can_down);
                handle_view
            });

            let concrete_up = concrete_set.clone();
            let concrete_down = concrete_set.clone();
            // Small non-drag move menu accessible for keyboard / mouse click users.
            let reorder_menu = show_drag_handles.then(|| {
                nsh_base::menu()
                    .align(nsh_core::overlay::Align::End)
                    .offset(px(4.))
                    .margin(px(8.))
                    .trigger(
                        view()
                            .test_id(&format!("chain-hop-move-menu-{idx}"))
                            .w(px(14.))
                            .h(px(22.))
                            .rounded(px(4.))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .opacity(move || {
                                if active_row.get() == Some(idx) {
                                    0.9_f32
                                } else {
                                    0_f32
                                }
                            })
                            .hover(|s| s.opacity(1.).bg(hover_fill()))
                            .child(symbol(MORE_HORIZONTAL, 11., muted())),
                    )
                    .popup_style(|s| menu_popup_style(s, 112., CONTROL_RADIUS, 4., true))
                    .popup_starting_style(|s| menu_starting_style(s, true))
                    .popup_ending_style(|s| menu_ending_style(s, true))
                    .children(vec![
                        menu_item(ct.chain_move_up, can_up, move || {
                            let cur = state.hops.get_untracked();
                            if can_swap_hops(&cur, idx, idx - 1, &concrete_up)
                                && let Some(next) = reorder_transit_hops(&cur, idx, idx - 1)
                            {
                                animate_next(true);
                                state.hops.set(next);
                            }
                        })
                        .into_element(),
                        menu_item(ct.chain_move_down, can_down, move || {
                            let cur = state.hops.get_untracked();
                            if can_swap_hops(&cur, idx, idx + 1, &concrete_down)
                                && let Some(next) = reorder_transit_hops(&cur, idx, idx + 1)
                            {
                                animate_next(true);
                                state.hops.set(next);
                            }
                        })
                        .into_element(),
                    ])
            });

            view()
                .w(px(TRAILING_COL_W))
                .flex_shrink(0.)
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(2.))
                .when_some(reorder_menu, |v, m| v.child(m))
                .child(remove_btn)
                .when_some(drag_handle, |v, h| v.child(h))
                .into_element()
        } else {
            view().w(px(TRAILING_COL_W)).flex_shrink(0.).into_element()
        };

        let row_view = view()
            .test_id(&format!("chain-hop-row-{idx}"))
            .w_full()
            .h(px(HOP_ROW_H))
            .flex_row()
            .items_center()
            .rounded(px(CONTROL_RADIUS))
            .translate_y(px(drag_offset_y))
            .when(is_dragging_this, |v| {
                v.bg(surface_alt()).scale(1.015).shadow_md()
            })
            .when(!is_dragging_this && drag_now.is_some(), |v| {
                v.transition().duration(160.).ease_out()
            })
            .child(
                view()
                    .w(px(TIMELINE_COL_W))
                    .flex_shrink(0.)
                    .items_center()
                    .justify_center()
                    .child(marker),
            )
            .child(
                text(role_label)
                    .w(px(ROLE_COL_W))
                    .flex_shrink(0.)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .child(view().flex_1().min_w(px(0.)).child(picker))
            .child(trailing);

        hop_rows = hop_rows.child(row_view);

        // Insert "+ 添加中转" right between the last transit row and the exit row.
        if idx + 2 == total_slots {
            let add_btn = button()
                .test_id("chain-add-transit-btn")
                .accessibility_label(ct.chain_add_transit)
                .disabled(!can_add_transit)
                .tooltip(icon_tooltip(if total_slots >= MAX_CHAIN_HOPS {
                    ct.chain_max_hops(MAX_CHAIN_HOPS)
                } else {
                    ct.chain_add_transit.to_owned()
                }))
                .on_press(move || {
                    animate_next(true);
                    let mut next = state.hops.get_untracked();
                    if next.len() < MAX_CHAIN_HOPS {
                        let insert_at = next.len() - 1;
                        next.insert(insert_at, String::new());
                        state.hops.set(next);
                        state.confirm_discard.set(false);
                        state.error.set(String::new());
                        state.error_hop.set(None);
                    }
                })
                .h(px(26.))
                .px_2()
                .ml(px(-8.))
                .rounded(px(CHIP_RADIUS))
                .flex_row()
                .items_center()
                .gap(px(5.))
                .text_color(if can_add_transit { accent() } else { muted() })
                .when(!can_add_transit, |b| b.opacity(DISABLED_OPACITY))
                .when(can_add_transit, |b| {
                    b.cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(hover_fill()))
                        .active(|s| s.opacity(PRESSED_OPACITY))
                })
                .child(symbol(
                    PLUS,
                    12.,
                    if can_add_transit { accent() } else { muted() },
                ))
                .child(
                    text(if total_slots >= MAX_CHAIN_HOPS {
                        ct.chain_max_hops(MAX_CHAIN_HOPS)
                    } else {
                        ct.chain_add_transit.to_owned()
                    })
                    .text_size(px(TEXT_SMALL))
                    .font_weight(weight_medium())
                    .number_of_lines(1),
                );

            hop_rows = hop_rows.child(
                view()
                    .w_full()
                    .h(px(ADD_ROW_H))
                    .flex_row()
                    .items_center()
                    .child(view().w(px(TIMELINE_COL_W + ROLE_COL_W)).flex_shrink(0.))
                    .child(add_btn),
            );
        }
    }

    let snapshot_save = snapshot.clone();
    let on_save = move || {
        if !can_interact {
            return;
        }
        let Some(mut l) = Lists::active() else {
            return;
        };
        let raw_name = state.name.get_untracked();
        let draft_hops = state.hops.get_untracked();
        match validate_chain_draft(&raw_name, &draft_hops, &l, editing, &snapshot_save) {
            Ok(chain) => {
                state.error.set(String::new());
                state.error_hop.set(None);
                state.confirm_discard.set(false);
                match editing.filter(|k| *k < l.chains.len()) {
                    Some(k) => {
                        let old = std::mem::replace(&mut l.chains[k], chain.clone());
                        if old.name != chain.name {
                            for r in &mut l.rules {
                                if r.target == old.name {
                                    r.target.clone_from(&chain.name);
                                }
                            }
                            for g in &mut l.groups {
                                for m in &mut g.members {
                                    if *m == old.name {
                                        m.clone_from(&chain.name);
                                    }
                                }
                            }
                            for other in &mut l.chains {
                                for hop in &mut other.hops {
                                    if *hop == old.name {
                                        hop.clone_from(&chain.name);
                                    }
                                }
                            }
                        }
                    }
                    None => l.chains.push(chain.clone()),
                }
                let status = session::status();
                state.pending_save.set(Some(PendingSave {
                    name: chain.name,
                    prev_result: status.library.result.clone(),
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
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.opacity(0.9))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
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
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(hover_fill()).text_color(ink()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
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
                            b.cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.opacity(0.92))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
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

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(240.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [10., 0.])
        });
    }
    view()
        .test_id("chains-editor-view")
        .key("chains-editor")
        .bind_motion(&enter)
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
