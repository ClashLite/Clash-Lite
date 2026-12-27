use super::*;

// ---------------------------------------------------------------------------
// Inline searchable hop selector popover
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn hop_selector_popover(
    state: ChainModalState,
    slot_idx: usize,
    current_val: String,
    placeholder: &'static str,
    allow_groups: bool,
    groups: std::rc::Rc<Vec<String>>,
    concrete: std::rc::Rc<Vec<String>>,
    snapshot: &clashlite::proxy::Snapshot,
    group_set: &HashSet<&str>,
    used_elsewhere: HashSet<String>,
    has_error: bool,
    enabled: bool,
) -> impl IntoElement {
    let ct = &t().custom;
    let open_picker = state.open_picker;
    let picker_query = state.picker_query;
    let picker_hi = state.picker_hi;
    let picker_avail = state.picker_avail;
    let is_open_here = move || open_picker.get() == Some(slot_idx);
    let search_ref = element_ref();
    let snap_arc = Arc::new(snapshot.clone());

    let is_group_val = !current_val.is_empty() && group_set.contains(current_val.as_str());
    let trigger_content = if current_val.is_empty() {
        view()
            .flex_1()
            .min_w(px(0.))
            .child(
                text(placeholder)
                    .text_size(px(TEXT_BODY_OR_SMALL))
                    .text_color(muted())
                    .number_of_lines(1),
            )
            .into_element()
    } else {
        let swap = motion();
        if !reduce_motion() {
            swap.entering(
                MotionSpec::new(KeyframeTiming::new(MOTION_CONTROL).easing(Easing::EaseOut))
                    .values(MotionChannel::Opacity, [0.4, 1.]),
            );
        }
        view()
            .flex_1()
            .min_w(px(0.))
            .flex_row()
            .items_center()
            .gap(px(8.))
            .bind_motion(&swap)
            .child(hop_badge_icon(&current_val, snapshot, group_set))
            .child(
                text(current_val.clone())
                    .text_size(px(TEXT_BODY_OR_SMALL))
                    .font_weight(weight_medium())
                    .text_color(ink())
                    .number_of_lines(1)
                    .flex_shrink(1.),
            )
            .when(is_group_val, |v| {
                v.child(
                    text("│")
                        .text_size(px(TEXT_CAPTION))
                        .text_color(edge())
                        .flex_shrink(0.),
                )
                .child(
                    text(ct.chain_group_kind)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .flex_shrink(0.),
                )
            })
            .into_element()
    };

    let trigger = button()
        .test_id(&format!("chain-hop-trigger-{slot_idx}"))
        .accessibility_label(if current_val.is_empty() {
            placeholder.to_owned()
        } else {
            current_val.clone()
        })
        .disabled(!enabled)
        .w_full()
        .h(px(36.))
        .px(px(6.))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(|s| s.bg(hover_fill()))
        .child(trigger_content)
        .child(
            view()
                .flex_shrink(0.)
                .transition()
                .duration(MOTION_MENU_IN)
                .ease_out()
                .rotate(move || {
                    Radians(if is_open_here() {
                        std::f32::consts::PI
                    } else {
                        0.
                    })
                })
                .child(symbol(
                    crate::ui::components::ARROW_DOWN,
                    13.,
                    if has_error { danger_color() } else { muted() },
                )),
        );

    let line_color = if has_error { danger_color() } else { edge() };

    let trigger_wrapped = view().w_full().child(trigger).child(
        view()
            .w_full()
            .h(px(1.))
            .bg(move || if is_open_here() { accent() } else { line_color })
            .transition_colors()
            .duration(150.),
    );

    fn build_flat(
        q: &str,
        allow_groups: bool,
        groups_r: &[String],
        concrete_r: &[String],
        snap: &clashlite::proxy::Snapshot,
        used: &HashSet<String>,
    ) -> Vec<String> {
        let ql = q.trim().to_lowercase();
        let mut out = Vec::new();
        if allow_groups {
            for g in groups_r {
                if !used.contains(g) && candidate_matches_query(g, None, &ql) {
                    out.push(g.clone());
                }
            }
        }
        for n in concrete_r {
            let proto = snap.nodes.get(n).map(|m| m.kind.as_str());
            if !used.contains(n) && candidate_matches_query(n, proto, &ql) {
                out.push(n.clone());
            }
        }
        out
    }

    // Keyboard navigation while this selector popover is open.
    let groups_k = groups.clone();
    let concrete_k = concrete.clone();
    let snap_k = snap_arc.clone();
    let used_k = used_elsewhere.clone();
    effect(move || {
        if open_picker.get() != Some(slot_idx) {
            return;
        }
        let g_d = groups_k.clone();
        let c_d = concrete_k.clone();
        let s_d = snap_k.clone();
        let u_d = used_k.clone();
        on_key_with(
            "down",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat = build_flat(
                    &picker_query.get_untracked(),
                    allow_groups,
                    &g_d,
                    &c_d,
                    &s_d,
                    &u_d,
                );
                if !flat.is_empty() {
                    let next = match picker_hi.get_untracked() {
                        Some(cur) => (cur + 1) % flat.len(),
                        None => 0,
                    };
                    picker_hi.set(Some(next));
                }
            },
        );

        let g_u = groups_k.clone();
        let c_u = concrete_k.clone();
        let s_u = snap_k.clone();
        let u_u = used_k.clone();
        on_key_with(
            "up",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat = build_flat(
                    &picker_query.get_untracked(),
                    allow_groups,
                    &g_u,
                    &c_u,
                    &s_u,
                    &u_u,
                );
                if !flat.is_empty() {
                    let next = match picker_hi.get_untracked() {
                        Some(0) | None => flat.len() - 1,
                        Some(cur) => cur - 1,
                    };
                    picker_hi.set(Some(next));
                }
            },
        );

        let g_e = groups_k.clone();
        let c_e = concrete_k.clone();
        let s_e = snap_k.clone();
        let u_e = used_k.clone();
        on_key_with(
            "enter",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat = build_flat(
                    &picker_query.get_untracked(),
                    allow_groups,
                    &g_e,
                    &c_e,
                    &s_e,
                    &u_e,
                );
                if let Some(pick) = picker_hi
                    .get_untracked()
                    .and_then(|idx| flat.get(idx))
                    .or_else(|| flat.first())
                {
                    let mut next = state.hops.get_untracked();
                    if slot_idx < next.len() {
                        next[slot_idx] = pick.clone();
                        state.hops.set(next);
                        state.confirm_discard.set(false);
                        if state.error_hop.get_untracked() == Some(slot_idx) {
                            state.error.set(String::new());
                            state.error_hop.set(None);
                        }
                    }
                    open_picker.set(None);
                    picker_query.set(String::new());
                    picker_hi.set(None);
                }
            },
        );
    });

    let search_placeholder = if allow_groups {
        ct.chain_search_nodes
    } else {
        ct.chain_search_concrete
    };
    let no_match_label = ct.chain_no_match;
    let group_header = ct.chain_group_kind;
    let node_header = t().targets.node;
    let used_label = ct.chain_pick_used;

    nsh_base::popover()
        .open(move || Some(open_picker.get() == Some(slot_idx)))
        .on_open_change(move |ev: &nsh_base::PopoverEvent| {
            if let nsh_base::PopoverEvent::OpenChange(open, _) = *ev {
                if open {
                    open_picker.set(Some(slot_idx));
                } else if open_picker.get_untracked() == Some(slot_idx) {
                    open_picker.set(None);
                    picker_query.set(String::new());
                    picker_hi.set(None);
                }
            }
        })
        .on_open(move || {
            picker_hi.set(None);
            search_ref.focus();
        })
        .on_position(move |ev: &nsh_base::PopoverEvent| {
            if let nsh_base::PopoverEvent::Position(_, _, available) = *ev {
                let prev = picker_avail.get_untracked();
                let next = (available.width.0, available.height.0);
                if (next.0 - prev.0).abs() >= 8. || (next.1 - prev.1).abs() >= 8. {
                    picker_avail.set(next);
                }
            }
        })
        .placement(nsh_core::overlay::Placement::Bottom)
        .align(nsh_core::overlay::Align::Start)
        .offset(px(4.))
        .margin(px(8.))
        .close_on_escape(true)
        .close_on_press_outside(true)
        .popup_style(|s| menu_popup_style(s, SELECTOR_POPOVER_MIN_W, CARD_RADIUS, 10., false))
        .popup_starting_style(|s| menu_starting_style(s, false))
        .popup_ending_style(|s| menu_ending_style(s, false))
        .trigger(trigger_wrapped)
        .child(dynamic(move || {
            let (avail_w, avail_h) = picker_avail.get();
            let pop_w = if avail_w > 0. {
                (avail_w - 24.).clamp(SELECTOR_POPOVER_MIN_W, SELECTOR_POPOVER_MAX_W)
            } else {
                340.
            };
            let list_h = if avail_h > 0. {
                (avail_h - 68.).clamp(120., SELECTOR_LIST_MAX_H)
            } else {
                SELECTOR_LIST_MAX_H
            };
            let q = picker_query.get();
            let ql = q.trim().to_lowercase();
            let hi = picker_hi.get();

            let search_bar = view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .h(px(BTN_H))
                .px(px(10.))
                .rounded(px(CONTROL_RADIUS))
                .bg(control())
                .border_1()
                .border_color(edge())
                .child(symbol(SEARCH, 13., muted()))
                .child(
                    nsh_base::input()
                        .test_id(&format!("chain-hop-search-{slot_idx}"))
                        .element_ref(&search_ref)
                        .value(move || picker_query.get())
                        .placeholder(search_placeholder)
                        .on_change(move |s: &str| {
                            picker_query.set(s.to_owned());
                            picker_hi.set(if s.trim().is_empty() { None } else { Some(0) });
                        })
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(BTN_H))
                        .text_size(px(TEXT_SMALL))
                        .text_color(ink()),
                )
                .when(!q.is_empty(), |v| {
                    v.child(
                        button()
                            .accessibility_label(t().common.clear)
                            .on_press(move || {
                                picker_query.set(String::new());
                                picker_hi.set(None);
                                search_ref.focus();
                            })
                            .w(px(18.))
                            .h(px(18.))
                            .rounded(px(4.))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(symbol(WIN_CLOSE, 11., muted())),
                    )
                });

            let matched_groups: Vec<&String> = if allow_groups {
                groups
                    .iter()
                    .filter(|g| candidate_matches_query(g, None, &ql))
                    .collect()
            } else {
                Vec::new()
            };
            let matched_nodes: Vec<&String> = concrete
                .iter()
                .filter(|n| {
                    let proto = snap_arc.nodes.get(*n).map(|m| m.kind.as_str());
                    candidate_matches_query(n, proto, &ql)
                })
                .collect();

            let mut list_body = view().gap(px(2.));
            let mut selectable_idx = 0usize;
            if matched_groups.is_empty() && matched_nodes.is_empty() {
                list_body = list_body.child(
                    view().py(px(24.)).items_center().justify_center().child(
                        text(no_match_label)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
                );
            } else {
                if !matched_groups.is_empty() {
                    list_body = list_body.child(
                        text(group_header)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .px(px(8.))
                            .pt(px(4.))
                            .pb(px(2.)),
                    );
                    for g in &matched_groups {
                        let is_sel = current_val == **g;
                        let is_used = used_elsewhere.contains(*g);
                        let is_hi = !is_used && hi == Some(selectable_idx);
                        if !is_used {
                            selectable_idx += 1;
                        }
                        let pick_val = (*g).clone();
                        list_body = list_body.child(selector_item_row(
                            state, slot_idx, pick_val, true, None, None, is_sel, is_used, is_hi,
                            used_label,
                        ));
                    }
                }
                if !matched_nodes.is_empty() {
                    if !matched_groups.is_empty() {
                        list_body =
                            list_body.child(view().my(px(4.)).h(px(1.)).w_full().bg(group_rule()));
                    }
                    list_body = list_body.child(
                        text(node_header)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .px(px(8.))
                            .pt(px(4.))
                            .pb(px(2.)),
                    );
                    for n in &matched_nodes {
                        let meta = snap_arc.nodes.get(*n);
                        let proto = meta
                            .map(|m| m.kind.as_str())
                            .filter(|p| !p.is_empty() && *p != "—");
                        let ms = meta.and_then(|m| m.delay);
                        let is_sel = current_val == **n;
                        let is_used = used_elsewhere.contains(*n);
                        let is_hi = !is_used && hi == Some(selectable_idx);
                        if !is_used {
                            selectable_idx += 1;
                        }
                        let pick_val = (*n).clone();
                        list_body = list_body.child(selector_item_row(
                            state,
                            slot_idx,
                            pick_val,
                            false,
                            proto.map(str::to_owned),
                            ms,
                            is_sel,
                            is_used,
                            is_hi,
                            used_label,
                        ));
                    }
                }
            }

            view()
                .test_id(&format!("chain-hop-popover-{slot_idx}"))
                .w(px(pop_w - 20.))
                .gap(px(8.))
                .child(search_bar)
                .child(
                    scroll()
                        .w_full()
                        .max_h(px(list_h))
                        .scrollbar(true)
                        .child(list_body),
                )
        }))
}

const TEXT_BODY_OR_SMALL: f32 = 13.25;

#[allow(clippy::too_many_arguments)]
fn selector_item_row(
    state: ChainModalState,
    slot_idx: usize,
    name: String,
    is_group: bool,
    proto: Option<String>,
    delay_ms: Option<u64>,
    selected: bool,
    disabled_used: bool,
    highlighted: bool,
    used_label: &'static str,
) -> impl IntoElement {
    let icon = if is_group {
        view()
            .w(px(16.))
            .h(px(16.))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(symbol(LAYERS, 14., muted()))
            .into_element()
    } else {
        let code = node_region(&name, proto.as_deref()).unwrap_or_default();
        flag_badge(&code).into_element()
    };

    let hover = hover_fill();
    let sel_bg = selected_fill();
    let sel_edge = selected_edge();
    let tip_name = name.clone();
    let pick_name = name.clone();

    button()
        .test_id(&format!("chain-hop-option-{slot_idx}-{name}"))
        .disabled(disabled_used)
        .on_press(move || {
            let mut next = state.hops.get_untracked();
            if slot_idx < next.len() {
                next[slot_idx] = pick_name.clone();
                state.hops.set(next);
                state.confirm_discard.set(false);
                if state.error_hop.get_untracked() == Some(slot_idx) {
                    state.error.set(String::new());
                    state.error_hop.set(None);
                }
            }
            state.open_picker.set(None);
            state.picker_query.set(String::new());
            state.picker_hi.set(None);
        })
        .w_full()
        .h(px(32.))
        .px(px(8.))
        .rounded(px(CHIP_RADIUS))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .tooltip(icon_tooltip(tip_name))
        .bg(if selected {
            sel_bg
        } else if highlighted {
            hover
        } else {
            nsh_core::prelude::rgba(0).into()
        })
        .when(highlighted && !selected, |b| {
            b.border_1().border_color(sel_edge)
        })
        .when(disabled_used, |b| b.opacity(0.45))
        .when(!disabled_used, |b| {
            b.cursor_pointer()
                .transition_colors()
                .duration(MOTION_TAP)
                .hover(move |s| if !selected { s.bg(hover) } else { s })
        })
        .child(icon)
        .child(
            text(name)
                .flex_1()
                .min_w(px(0.))
                .text_size(px(TEXT_SMALL))
                .font_weight(if selected {
                    weight_medium()
                } else {
                    nsh_core::element::FontWeight::NORMAL
                })
                .text_color(if selected { accent() } else { ink() })
                .number_of_lines(1),
        )
        .when_some(proto, |v, p| {
            v.child(
                text(p)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted())
                    .flex_shrink(0.),
            )
        })
        .when_some(delay_ms.filter(|_| !disabled_used), |v, ms| {
            v.child(if ms > 0 {
                text(format!("{ms}ms"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(latency(ms))
                    .tabular_nums()
                    .flex_shrink(0.)
            } else {
                text("—")
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color())
                    .flex_shrink(0.)
            })
        })
        .when(disabled_used, |v| {
            v.child(
                text(used_label)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted())
                    .flex_shrink(0.),
            )
        })
        .when(selected && !disabled_used, |v| {
            v.child(symbol(crate::ui::components::CHECK, 13., accent()))
        })
}
