use super::*;

// ---------------------------------------------------------------------------
// State 3: Dual-pane Editor
// ---------------------------------------------------------------------------

pub(super) fn editor_view(
    i: Inputs,
    state: GroupModalState,
    lists: Lists,
    snapshot: Arc<clashlite::proxy::Snapshot>,
    editing: Option<usize>,
    ready: bool,
    close_outer: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let original_name = editing
        .and_then(|k| lists.groups.get(k))
        .map(|g| g.name.clone());
    let editing_name_cur = state.name.get_untracked();
    let candidates = Arc::new(build_candidates(
        &snapshot,
        &lists,
        &editing_name_cur,
        original_name.as_deref(),
    ));
    let candidate_map: Arc<HashMap<String, usize>> = Arc::new(
        candidates
            .iter()
            .enumerate()
            .map(|(idx, c)| (c.name.clone(), idx))
            .collect(),
    );
    let name_ref = element_ref();
    let name_shake = feedback::field_shake_motion(i.feedback, "group-name-field");

    let on_cancel = move || leave_editor(state, close_outer);

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [8., 0.])
        });
    }

    // Strategy dropdown (controlled `nsh_base::menu` with icons + descriptions + checkmark).
    let strategy_picker = strategy_dropdown(state, ready);

    let name_field_box = view()
        .flex_1()
        .min_w(px(0.))
        .gap(px(6.))
        .child(
            text(ct.group_name)
                .text_size(px(TEXT_SMALL))
                .font_weight(weight_medium())
                .text_color(ink()),
        )
        .child(
            view().w_full().bind_motion(&name_shake).child(
                nsh_base::input()
                    .test_id("group-name-input")
                    .element_ref(&name_ref)
                    .value(move || state.name.get())
                    .placeholder(ct.group_name_placeholder)
                    .disabled(!ready)
                    .on_change(move |v: &str| {
                        state.name.set(v.to_owned());
                        state.confirm_discard.set(false);
                        if state.error_field.get_untracked() == Some(ErrorField::Name) {
                            state.error.set(String::new());
                            state.error_field.set(None);
                            i.clear_field_warn("group-name-field");
                        }
                    })
                    .w_full()
                    .h(px(37.))
                    .px_3()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(move || {
                        if state.error_field.get() == Some(ErrorField::Name) {
                            warn_color()
                        } else {
                            edge()
                        }
                    })
                    .bg(control())
                    .text_color(ink())
                    .text_size(px(14.))
                    .focus(move |s| s.border_color(accent())),
            ),
        )
        .when_some(
            (state.error_field.get() == Some(ErrorField::Name) && !state.error.get().is_empty())
                .then(|| state.error.get()),
            |v, msg| {
                v.child(
                    text(msg)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
            },
        );

    let strategy_field_box = view()
        .w(move || -> nsh_core::element::Length {
            if state.panel_width.get() < 580. {
                relative(1.).into()
            } else {
                px(208.).into()
            }
        })
        .flex_shrink(0.)
        .gap(px(6.))
        .child(
            text(ct.group_strategy_label)
                .text_size(px(TEXT_SMALL))
                .font_weight(weight_medium())
                .text_color(ink()),
        )
        .child(strategy_picker);

    let top_fields = view()
        .w_full()
        .px(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(24.)
            }
        })
        .flex_wrap()
        .flex_row()
        .items_start()
        .gap(move || {
            if state.panel_width.get() < 580. {
                px(12.)
            } else {
                px(16.)
            }
        })
        .child(name_field_box)
        .child(strategy_field_box);

    // Dynamic strategy hint + collapsible "测速设置" toggle.
    let make_probe_toggle = move || {
        button()
            .test_id("group-probe-toggle")
            .on_press(move || state.probe_open.set(!state.probe_open.get_untracked()))
            .flex_row()
            .items_center()
            .gap(px(4.))
            .px_1()
            .py(px(2.))
            .rounded(px(CHIP_RADIUS))
            .text_color(accent())
            .cursor_pointer()
            .transition()
            .duration(MOTION_FAST)
            .hover(|s| s.bg(hover_fill()))
            .child(
                text(move || {
                    if state.probe_open.get() {
                        t().custom.group_probe_collapse
                    } else {
                        t().custom.group_probe_settings
                    }
                })
                .text_size(px(TEXT_CAPTION))
                .font_weight(weight_medium()),
            )
            .child(
                view()
                    .rotate(move || deg(if state.probe_open.get() { 180. } else { 0. }))
                    .transition()
                    .duration(180.)
                    .ease_out()
                    .child(chevron(true)),
            )
    };

    let hint_bar = view()
        .w_full()
        .px(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(24.)
            }
        })
        .pt_3()
        .pb_3()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .flex_1()
                .min_w(px(0.))
                .child(symbol(TOAST_INFO, 14., accent()))
                .child(
                    text(move || strategy_hint(&state.kind.get()))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .number_of_lines(2),
                ),
        )
        .child(when(
            move || state.kind.get() != "select",
            make_probe_toggle,
        ));

    let probe_drawer = when(
        move || state.kind.get() != "select" && state.probe_open.get(),
        move || {
            let enter = motion();
            if !reduce_motion() {
                enter.entering(
                    MotionSpec::new(KeyframeTiming::new(MOTION_EXPAND).easing(EASE_OUT_EXPO))
                        .values(MotionChannel::Opacity, [0., 1.])
                        .values(MotionChannel::TranslateY, [-4., 0.]),
                );
            }
            view()
                .test_id("group-probe-drawer")
                .w_full()
                .px(move || {
                    if state.panel_width.get() < 580. {
                        px(16.)
                    } else {
                        px(24.)
                    }
                })
                .pb_3()
                .flex_row()
                .items_start()
                .gap_4()
                .bind_motion(&enter)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(6.))
                        .child(
                            text(ct.group_test_url_label)
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(weight_medium())
                                .text_color(muted()),
                        )
                        .child(
                            nsh_base::input()
                                .test_id("group-test-url-input")
                                .value(move || state.test_url.get())
                                .placeholder(TEST_URL)
                                .disabled(!ready)
                                .on_change(move |v: &str| {
                                    state.test_url.set(v.to_owned());
                                    if state.error_field.get_untracked() == Some(ErrorField::Url) {
                                        state.error.set(String::new());
                                        state.error_field.set(None);
                                    }
                                })
                                .w_full()
                                .h(px(34.))
                                .px_3()
                                .rounded(px(CONTROL_RADIUS))
                                .border_1()
                                .border_color(move || {
                                    if state.error_field.get() == Some(ErrorField::Url) {
                                        warn_color()
                                    } else {
                                        edge()
                                    }
                                })
                                .bg(control())
                                .text_color(ink())
                                .text_size(px(TEXT_SMALL))
                                .focus(|s| s.border_color(accent())),
                        ),
                )
                .child(
                    view()
                        .w(px(140.))
                        .flex_shrink(0.)
                        .gap(px(6.))
                        .child(
                            text(ct.group_interval_label)
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(weight_medium())
                                .text_color(muted()),
                        )
                        .child(
                            nsh_base::input()
                                .test_id("group-interval-input")
                                .value(move || state.interval.get())
                                .placeholder("300")
                                .disabled(!ready)
                                .on_change(move |v: &str| {
                                    state.interval.set(v.to_owned());
                                    if state.error_field.get_untracked()
                                        == Some(ErrorField::Interval)
                                    {
                                        state.error.set(String::new());
                                        state.error_field.set(None);
                                    }
                                })
                                .w_full()
                                .h(px(34.))
                                .px_3()
                                .rounded(px(CONTROL_RADIUS))
                                .border_1()
                                .border_color(move || {
                                    if state.error_field.get() == Some(ErrorField::Interval) {
                                        warn_color()
                                    } else {
                                        edge()
                                    }
                                })
                                .bg(control())
                                .text_color(ink())
                                .text_size(px(TEXT_SMALL))
                                .focus(|s| s.border_color(accent())),
                        ),
                )
        },
    );

    let left_pane = available_pane(state, candidates.clone(), ready).into_element();
    let right_pane =
        selected_pane(state, candidates.clone(), candidate_map.clone(), ready).into_element();

    // Narrow single-pane switcher (`< 620px`).
    let mobile_switch = when(
        move || state.panel_width.get() < 620.,
        move || {
            view()
                .w_full()
                .px_4()
                .pb_2()
                .flex_row()
                .items_center()
                .justify_center()
                .child(
                    button()
                        .test_id("group-mobile-pane-toggle")
                        .on_press(move || {
                            state
                                .mobile_selected
                                .set(!state.mobile_selected.get_untracked())
                        })
                        .h(px(30.))
                        .px_3()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(selected_fill())
                        .text_color(accent())
                        .cursor_pointer()
                        .child(
                            text(move || {
                                if state.mobile_selected.get() {
                                    t().custom.group_mobile_available.to_owned()
                                } else {
                                    t().custom.group_mobile_selected(state.members.get().len())
                                }
                            })
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium()),
                        ),
                )
        },
    );

    let panes_area = view()
        .w_full()
        .h(move || {
            if state.kind.get() != "select" && state.probe_open.get() {
                px(300.)
            } else {
                px(384.)
            }
        })
        .min_h(px(210.))
        .flex_shrink(1.)
        .border_t_1()
        .border_b_1()
        .border_color(group_rule())
        .flex_row()
        .child(
            view()
                .flex_grow(move || {
                    if state.panel_width.get() < 620. {
                        if state.mobile_selected.get() {
                            0_f32
                        } else {
                            1_f32
                        }
                    } else {
                        56_f32
                    }
                })
                .basis(px(0.))
                .min_w(px(0.))
                .min_h(px(0.))
                .overflow_hidden()
                .opacity(move || {
                    if state.panel_width.get() < 620. && state.mobile_selected.get() {
                        0_f32
                    } else {
                        1_f32
                    }
                })
                .child(left_pane),
        )
        .child(
            view()
                .w(move || {
                    if state.panel_width.get() < 620. {
                        px(0.)
                    } else {
                        px(1.)
                    }
                })
                .h_full()
                .bg(group_rule()),
        )
        .child(
            view()
                .flex_grow(move || {
                    if state.panel_width.get() < 620. {
                        if state.mobile_selected.get() {
                            1_f32
                        } else {
                            0_f32
                        }
                    } else {
                        44_f32
                    }
                })
                .basis(px(0.))
                .min_w(px(0.))
                .min_h(px(0.))
                .overflow_hidden()
                .bg(surface_alt())
                .opacity(move || {
                    if state.panel_width.get() < 620. && !state.mobile_selected.get() {
                        0_f32
                    } else {
                        1_f32
                    }
                })
                .child(right_pane),
        );

    // Inline error for non-name fields (members/url/interval) shown gently above footer.
    let inline_error = when(
        move || !state.error.get().is_empty() && state.error_field.get() != Some(ErrorField::Name),
        move || {
            view()
                .px_6()
                .pt_2()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(symbol(TOAST_INFO, 13., warn_color()))
                .child(
                    text(move || state.error.get())
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
        },
    );

    let snapshot_save = snapshot.clone();
    let on_save = std::rc::Rc::new(move || {
        if !ready || state.pending_save.get_untracked().is_some() {
            return;
        }
        let Some(mut l) = Lists::active() else {
            return;
        };
        let raw_name = state.name.get_untracked();
        let kind = state.kind.get_untracked();
        let raw_members = state.members.get_untracked();
        let raw_url = state.test_url.get_untracked();
        let raw_interval = state.interval.get_untracked();
        match validate_group_draft(
            &raw_name,
            &kind,
            &raw_members,
            &raw_url,
            &raw_interval,
            &l,
            editing,
            &snapshot_save,
        ) {
            Ok(group) => {
                state.error.set(String::new());
                state.error_field.set(None);
                state.confirm_discard.set(false);
                i.clear_field_warn("group-name-field");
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
                    None => l.groups.push(group.clone()),
                }
                let status = session::status();
                state.pending_save.set(Some(PendingSave {
                    name: group.name,
                    prev_result: status.library.result.clone(),
                    saw_busy: false,
                }));
                l.save();
            }
            Err(err) => {
                let msg = err.message();
                state.error.set(msg.into());
                state.error_field.set(Some(err.field()));
                if err.field() == ErrorField::Name {
                    name_ref.focus();
                    i.notify_field_warn("group-name-field", msg, true);
                } else {
                    if matches!(err.field(), ErrorField::Url | ErrorField::Interval) {
                        state.probe_open.set(true);
                    }
                    i.notify_warn(msg);
                }
            }
        }
    });

    let footer = dynamic(move || {
        let confirm_discard = state.confirm_discard.get();
        let can_save = ready
            && state.pending_save.get().is_none()
            && !state.name.get().trim().is_empty()
            && !state.members.get().is_empty();
        let narrow = state.panel_width.get() < 540.;

        let on_save = on_save.clone();
        view()
            .w_full()
            .px(if narrow { px(16.) } else { px(24.) })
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
                        text(ct.group_unsaved_title)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium())
                            .text_color(warn_color()),
                    )
                    .into_element()
            } else if narrow {
                view().into_element()
            } else {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(symbol(LOCK, 13., muted()))
                    .child(
                        text(ct.group_local_only)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .into_element()
            })
            .child(if confirm_discard {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink(0.)
                    .child(action(ct.group_keep_editing, true, move || {
                        state.confirm_discard.set(false);
                    }))
                    .child(
                        button()
                            .test_id("group-discard-yes")
                            .on_press(move || {
                                state.confirm_discard.set(false);
                                if state.opened_to_editor.get_untracked() {
                                    request_close_modal(state, close_outer);
                                } else {
                                    state.return_to_list();
                                }
                            })
                            .h(px(34.))
                            .px_4()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(danger_color())
                            .text_color(fixed(0xffffff))
                            .cursor_pointer()
                            .transition()
                            .duration(MOTION_FAST)
                            .hover(|s| s.opacity(0.92))
                            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            .child(
                                text(ct.group_discard)
                                    .text_size(px(13.))
                                    .font_weight(weight_semibold()),
                            ),
                    )
                    .into_element()
            } else {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink(0.)
                    .child(
                        button()
                            .test_id("group-editor-cancel")
                            .on_press(on_cancel)
                            .h(px(34.))
                            .px_3()
                            .rounded(px(CONTROL_RADIUS))
                            .items_center()
                            .justify_center()
                            .text_color(ink())
                            .cursor_pointer()
                            .transition()
                            .duration(MOTION_FAST)
                            .hover(|s| s.bg(hover_fill()))
                            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            .child(
                                text(t().common.cancel)
                                    .text_size(px(13.))
                                    .font_weight(weight_medium()),
                            ),
                    )
                    .child(
                        button()
                            .test_id("group-editor-save")
                            .disabled(!can_save)
                            .on_press(move || on_save())
                            .h(px(34.))
                            .px_4()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(primary_fill())
                            .text_color(on_primary())
                            .items_center()
                            .justify_center()
                            .when(!can_save, |b| b.opacity(0.45))
                            .when(can_save, |b| {
                                b.cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.opacity(0.92))
                                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                            })
                            .child(
                                text(ct.group_save)
                                    .text_size(px(13.))
                                    .font_weight(weight_semibold()),
                            ),
                    )
                    .into_element()
            })
    });

    view()
        .test_id("groups-editor-view")
        .key("groups-editor")
        .w_full()
        .max_h(relative(1.))
        .flex_col()
        .bind_motion(&enter)
        .child(
            view()
                .w_full()
                .px(move || {
                    if state.panel_width.get() < 580. {
                        px(16.)
                    } else {
                        px(24.)
                    }
                })
                .pt_5()
                .pb_4()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(if editing.is_some() {
                        ct.edit_group
                    } else {
                        ct.new_group
                    })
                    .font_weight(weight_semibold())
                    .text_size(px(18.))
                    .text_color(ink()),
                )
                .child(close_btn(on_cancel)),
        )
        .child(top_fields)
        .child(hint_bar)
        .child(probe_drawer)
        .child(mobile_switch)
        .child(panes_area)
        .child(inline_error)
        .child(footer)
}

fn strategy_dropdown(state: GroupModalState, ready: bool) -> impl IntoElement {
    let open = state.strategy_open;
    let items = GROUP_KINDS
        .into_iter()
        .map(|k| {
            let icon = strategy_icon(k);
            let title = strategy_label(k);
            let desc = strategy_hint(k);
            let active = move || state.kind.get() == k;
            let hover = hover_fill();
            let sel_bg = selected_fill();
            button()
                .test_id(&format!("group-strategy-option-{k}"))
                .on_press(move || {
                    state.kind.set(k.into());
                    if k == "select" {
                        state.probe_open.set(false);
                    }
                    state.strategy_open.set(false);
                })
                .w_full()
                .px_2()
                .py_2()
                .rounded(px(CHIP_RADIUS))
                .flex_row()
                .items_center()
                .gap(px(9.))
                .bg(move || if active() { sel_bg } else { rgba(0).into() })
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(if active() { sel_bg } else { hover }))
                .child(
                    view()
                        .w(px(18.))
                        .items_center()
                        .justify_center()
                        .child(symbol(icon, 15., accent())),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(1.))
                        .child(
                            text(title)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .text_color(move || if active() { accent() } else { ink() })
                                .number_of_lines(1),
                        )
                        .child(
                            text(desc)
                                .text_size(px(11.))
                                .text_color(muted())
                                .number_of_lines(1),
                        ),
                )
                .child(when(active, || symbol(CHECK, 13., accent())))
                .into_element()
        })
        .collect::<Vec<_>>();

    let trigger = view()
        .test_id("group-strategy-trigger")
        .w_full()
        .h(px(37.))
        .px_3()
        .rounded(px(9.))
        .border_1()
        .border_color(move || if open.get() { accent() } else { edge() })
        .bg(control())
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .when(ready, |v| {
            v.cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(|s| s.bg(hover_fill()))
        })
        .when(!ready, |v| v.opacity(DISABLED_OPACITY))
        .child(
            text(move || strategy_label(&state.kind.get()))
                .text_size(px(14.))
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(
            view()
                .rotate(move || deg(if open.get() { 180. } else { 0. }))
                .transition()
                .duration(160.)
                .ease_out()
                .child(chevron(true)),
        );

    nsh_base::menu()
        .open(move || Some(open.get()))
        .on_open_change(move |ev: &nsh_base::MenuEvent| {
            if let nsh_base::MenuEvent::OpenChange(is_open, _) = ev {
                open.set(*is_open);
            }
        })
        .align(nsh_core::overlay::Align::End)
        .offset(px(4.))
        .margin(px(8.))
        .trigger(trigger)
        .popup_style(|s| menu_popup_style(s, 248., CONTROL_RADIUS + 2., 5., true))
        .popup_starting_style(|s| menu_starting_style(s, true))
        .popup_ending_style(|s| menu_ending_style(s, true))
        .children(items)
}
