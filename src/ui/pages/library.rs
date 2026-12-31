use super::*;
mod backup;
mod check;
mod editor;
mod history;
mod quota;
mod state;
pub(super) use backup::backup_controls;
use backup::legacy;
use check::Check;
use editor::{compare_lines, document};
use history::History;
use quota::{QuotaView, interval, quota_body, remove_hint};
pub(in crate::ui) use quota::{age, profile_columns, usage_line};
pub(in crate::ui) use state::Editor;
use state::{PendingCardOp, paste_clipboard_link, paste_qr, pick, pick_qr, submit};

fn card_update_button(
    enabled: bool,
    updating: bool,
    retry: bool,
    id: u64,
    card_name: &str,
    e: Editor,
) -> nsh_base::ButtonElement {
    let f = &t().files;
    let hover = hover_fill();
    let label = if updating {
        f.updating
    } else if retry {
        f.retry_update
    } else {
        f.update_subscription
    };
    button()
        .test_id(&format!("library-update-{id}"))
        .accessibility_label(format!("{label} {card_name}"))
        .disabled(!enabled)
        .flex_1()
        .min_w(px(0.))
        .h(px(TAP_H))
        .px(px(12.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(card_action_fill())
        .flex_row()
        .items_center()
        .justify_center()
        .when(!enabled && !updating, |b| b.opacity(DISABLED_OPACITY))
        .when(updating, |b| b.opacity(0.85))
        .when(enabled, move |b| {
            pressable(b)
                .hover(move |s| s.bg(hover))
                .transition()
                .duration(MOTION_FAST)
        })
        .on_press(move || {
            e.begin_card_op(PendingCardOp::Update, id);
            submit(Operation::Update(id));
        })
        .child(
            text(label)
                .number_of_lines(1)
                .text_size(px(TEXT_BODY))
                .font_weight(weight_medium())
                .text_color(ink()),
        )
}

fn card_use_button(
    enabled: bool,
    switching: bool,
    id: u64,
    card_name: &str,
    e: Editor,
) -> nsh_base::ButtonElement {
    let f = &t().files;
    let fill = primary_fill();
    let hover = primary_hover();
    let label = if switching { f.switching } else { f.switch_use };
    button()
        .test_id(&format!("library-switch-{id}"))
        .accessibility_label(format!("{label} {card_name}"))
        .disabled(!enabled)
        .flex_1()
        .min_w(px(0.))
        .h(px(TAP_H))
        .px(px(12.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(fill)
        .bg(fill)
        .flex_row()
        .items_center()
        .justify_center()
        .when(!enabled && !switching, |b| b.opacity(DISABLED_OPACITY))
        .when(switching, |b| b.opacity(0.85))
        .when(enabled, move |b| {
            pressable(b)
                .hover(move |s| s.bg(hover).border_color(hover))
                .transition()
                .duration(MOTION_FAST)
        })
        .on_press(move || {
            e.begin_card_op(PendingCardOp::Select, id);
            submit(Operation::Select(id));
        })
        .child(
            text(label)
                .number_of_lines(1)
                .text_size(px(TEXT_BODY))
                .font_weight(weight_medium())
                .text_color(on_primary()),
        )
}

fn card_active_status(id: u64) -> View {
    let f = &t().files;
    view()
        .test_id(&format!("library-card-active-{id}"))
        .flex_1()
        .min_w(px(0.))
        .h(px(TAP_H))
        .px(px(12.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgba(0))
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(f.in_use)
                .number_of_lines(1)
                .text_size(px(TEXT_BODY))
                .font_weight(weight_medium())
                .text_color(accent()),
        )
}

fn mobile_card_refresh_button(
    enabled: bool,
    refreshing: Option<u64>,
    id: u64,
    e: Editor,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let spinning = refreshing == Some(id);
    let fg = if spinning { accent() } else { muted() };
    button()
        .test_id(&format!("library-update-{id}"))
        .accessibility_label(t().common.update)
        .tooltip(icon_tooltip(t().common.update))
        .disabled(!enabled)
        .w(px(28.))
        .h(px(28.))
        .rounded(px(CONTROL_RADIUS))
        .items_center()
        .justify_center()
        .when(!enabled && refreshing.is_none(), |b| {
            b.opacity(DISABLED_OPACITY)
        })
        .when(enabled, move |b| {
            pressable(b)
                .hover(move |s| s.bg(hover))
                .transition()
                .duration(MOTION_FAST)
        })
        .on_press(move || {
            e.begin_card_op(PendingCardOp::Update, id);
            submit(Operation::Update(id));
        })
        .child(
            svg(cached_svg(REFRESH))
                .w(px(15.))
                .h(px(15.))
                .text_color(fg)
                .when(spinning, |s| s.animate_spin()),
        )
}

use nsh_base::editor::{
    Editor as CodeEditor, EditorApi, EditorCommand, EditorFoldRange, EditorPosition,
    EditorSelection,
};
pub(in crate::ui) fn header_controls(
    i: Inputs,
    rev: Signal<u64>,
    selected: Signal<Option<crate::ui::features::Tab>>,
) -> impl IntoElement {
    dynamic(move || {
        let _ = rev.get();
        let _ = i.locale_rev.get();
        let s = session::status();
        let ready = !s.library.busy && s.phase != Phase::Starting;
        let e = i.files;
        let f = &t().files;
        let remote_count = s.library.cards.iter().filter(|c| c.remote).count();
        let batch_running = s.library.busy && s.library.updates.is_some();
        let global_enhance =
            ghost_icon_action(t().studio.enhance_global, SLIDERS, true, move || {
                crate::ui::features::enhance::open(None);
                selected.set(Some(crate::ui::features::Tab::Enhance));
            });
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(4.))
            .items_center()
            .child(global_enhance)
            .when(s.library.cards.len() >= 2, |v| {
                let open = e.merge_open.get();
                v.child(ghost_icon_action(f.merge_title, LAYERS, ready, move || {
                    if open {
                        e.merge_ids.set(Vec::new());
                        e.merge_name.set(String::new());
                    }
                    e.merge_open.set(!open);
                }))
            })
            .when(remote_count >= 2 && !batch_running, |v| {
                v.child(view().pl(px(8.)).child(surface_icon_action(
                    f.update_all,
                    REFRESH,
                    ready,
                    move || submit(Operation::UpdateAll),
                )))
            })
            .when(batch_running, |v| {
                v.child(view().pl(px(8.)).child(surface_icon_action(
                    f.batch_cancel,
                    WIN_CLOSE,
                    !s.library.cancelling,
                    || session::send(Message::CancelUpdates),
                )))
                .when(s.library.cancelling, |v| {
                    v.child(view().pl(px(6.)).child(subtle(f.batch_cancelling)))
                })
            })
    })
}

#[cfg(any(target_os = "android", test))]
fn retry_picker(i: Inputs, ready: bool) -> Option<AnyElement> {
    use state::PickAction;
    picker_dialog(i.files, ready, move |action| match action {
        PickAction::Import => pick(i, None),
        PickAction::Image => pick_qr(i),
        PickAction::Replace(id) => {
            // Never replace a different card or reuse an outdated display name.
            if let Some(card) = session::status()
                .library
                .cards
                .iter()
                .find(|card| card.id == id && !card.remote)
                && i.files.id.get_untracked() == Some(id)
            {
                pick(i, Some((id, card.name.clone())));
            } else {
                i.notify_warn(t().files.picker_io);
            }
        }
    })
}

#[cfg(any(target_os = "android", test))]
fn picker_dialog(
    e: Editor,
    ready: bool,
    retry: impl Fn(state::PickAction) + Copy + 'static,
) -> Option<AnyElement> {
    let (target, reason) = e.pick_failure.get()?;
    let close = move || e.pick_failure.set(None);
    let f = &t().files;
    let title = match target {
        state::PickAction::Import => f.local_file,
        state::PickAction::Replace(_) => f.replace_file,
        state::PickAction::Image => f.qr_import,
    };
    Some(
        popup_sized(
            420.,
            view()
                .gap_3()
                .child(dialog_title(title, close))
                .child(warning(reason))
                .child(dialog_footer(vec![
                    action(t().common.cancel, true, close).into_element(),
                    primary_action(f.pick_again, ready, move || {
                        if e.pick_failure
                            .get_untracked()
                            .is_some_and(|(id, _)| id == target)
                        {
                            close();
                            retry(target);
                        }
                    })
                    .test_id("library-pick-again")
                    .into_element(),
                ])),
            close,
        )
        .into_element(),
    )
}

pub(in crate::ui) fn files(
    i: Inputs,
    selected: Signal<Option<crate::ui::features::Tab>>,
) -> impl IntoElement {
    files_layout(i, selected, cfg!(target_os = "android"))
}

pub(in crate::ui) fn files_layout(
    i: Inputs,
    selected: Signal<Option<crate::ui::features::Tab>>,
    mobile: bool,
) -> impl IntoElement {
    let s = session::status();
    let ready = !s.library.busy && s.phase != Phase::Starting;
    let e = i.files;
    let refreshing = s.library.refreshing;
    let url = i.url;
    let url_ref = element_ref();
    let f = &t().files;
    let do_import = move || {
        if !ready {
            return;
        }
        let value = url.get_untracked().trim().to_owned();
        if value.is_empty() {
            url_ref.focus();
            i.notify_field_warn("library-url", f.link_required, true);
            return;
        }
        let op = match clashlite::subscriptions::import_text(&value) {
            Ok(op) => op,
            Err(message) => {
                url_ref.focus();
                i.notify_field_warn("library-url", message, true);
                return;
            }
        };
        i.clear_field_warn("library-url");
        e.notice.set(String::new());
        e.importing.set(Some((value, session::library_results())));
        submit(op);
    };
    let hover = hover_fill();
    let paste_button = icon_button(
        CLIPBOARD,
        28.,
        15.,
        ready,
        false,
        false,
        f.paste,
        move || paste_clipboard_link(i),
    )
    .test_id("library-paste")
    .tooltip(icon_tooltip(f.paste));
    let import_button = button()
        .test_id("library-import")
        .accessibility_label(f.add_subscription)
        .disabled(!ready)
        .h_full()
        .px(px(12.))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .bg(rgba(0))
        .text_color(ink())
        .when(!ready, |b| b.opacity(DISABLED_OPACITY))
        .when(ready, move |b| pressable(b).hover(move |s| s.bg(hover)))
        .on_press(do_import)
        .child(symbol(PLUS, 15., ink()))
        .child(
            text(f.add_subscription)
                .number_of_lines(1)
                .text_size(px(TEXT_BODY))
                .font_weight(weight_medium())
                .text_color(ink()),
        );
    let new_menu = nsh_base::menu()
        .align(nsh_core::overlay::Align::End)
        .offset(px(4.))
        .margin(px(8.))
        .trigger(
            view()
                .test_id("library-new-menu")
                .accessible(true)
                .tooltip(icon_tooltip(f.more_import_methods))
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(34.))
                .h(px(TAP_H - 2.))
                .rounded(px(CONTROL_RADIUS))
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(hover))
                .child(
                    svg(cached_svg(ARROW_DOWN))
                        .w(px(14.))
                        .h(px(14.))
                        .text_color(muted()),
                ),
        )
        .popup_style(|s| menu_popup_style(s, 168., CONTROL_RADIUS, 4., true))
        .popup_starting_style(|s| menu_starting_style(s, true))
        .popup_ending_style(|s| menu_ending_style(s, true))
        .child(menu_item_icon(
            Some(DOWNLOAD),
            f.local_file,
            ready,
            move || pick(i, None),
        ))
        .child(menu_item_icon(
            Some(SELECT_CURSOR),
            f.qr_import,
            ready,
            move || pick_qr(i),
        ))
        .child(menu_item_icon(
            Some(CLIPBOARD),
            f.qr_clipboard,
            ready,
            move || paste_qr(i),
        ))
        .child(menu_separator())
        .child(menu_item_icon(
            Some(PLUS),
            t().studio.nodes,
            true,
            move || {
                crate::ui::features::nodes::open(None);
                selected.set(Some(crate::ui::features::Tab::Nodes))
            },
        ));
    let split_add = view()
        .h(px(TAP_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(surface())
        .flex_row()
        .items_center()
        .child(import_button)
        .child(view().w(px(1.)).h(px(16.)).bg(edge()))
        .child(new_menu);
    let url_shake = feedback::field_shake_motion(i.feedback, "library-url");
    let link_input = view()
        .relative()
        .flex_1()
        .min_w(px(if mobile { 0. } else { 160. }))
        .bind_motion(&url_shake)
        .child(dynamic(move || {
            let warned = i.feedback.is_field_warn("library-url");
            view().when(warned, |v| {
                v.absolute()
                    .top(px(-2.))
                    .bottom(px(-2.))
                    .left(px(-2.))
                    .right(px(-2.))
                    .rounded(px(CONTROL_RADIUS + 2.))
                    .bg(feedback::warn_ring_halo())
                    .pointer_events(PointerEvents::None)
            })
        }))
        .child(
            view()
                .w_full()
                .h(px(TAP_H))
                .pl(px(12.))
                .pr(px(4.))
                .rounded(px(CONTROL_RADIUS))
                .border(move || {
                    px(if i.feedback.is_field_warn("library-url") {
                        1.3
                    } else {
                        1.
                    })
                })
                .border_color(move || {
                    if i.feedback.is_field_warn("library-url") {
                        feedback::warn_ring_border()
                    } else {
                        edge()
                    }
                })
                .bg(surface())
                .flex_row()
                .items_center()
                .gap_2()
                .child(symbol(LINK, 15., muted()))
                .child(
                    crate::ui::components::themed_input()
                        .test_id("library-url-input")
                        .element_ref(&url_ref)
                        .masked(!mobile)
                        .value(move || url.get())
                        .on_change(move |v: &str| {
                            url.set(v.to_owned());
                            if !v.trim().is_empty() {
                                i.clear_field_warn("library-url");
                            }
                            if !e.notice.get_untracked().is_empty() {
                                e.notice.set(String::new());
                            }
                        })
                        .on_key_press(move |k: &str| {
                            if k == "Enter" {
                                do_import();
                            }
                        })
                        .placeholder(f.paste_link)
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(TAP_H - 2.))
                        .bg(rgba(0)),
                )
                .child(dynamic(move || {
                    view().when(!url.get().is_empty(), |v| {
                        v.child(
                            icon_button(
                                WIN_CLOSE,
                                26.,
                                12.,
                                true,
                                false,
                                false,
                                t().common.clear,
                                move || url.set(String::new()),
                            )
                            .test_id("library-clear")
                            .tooltip(icon_tooltip(t().common.clear)),
                        )
                    })
                }))
                .child(paste_button),
        );
    let out = view()
        .gap_4()
        .child(toolbar(
            view().gap_3().child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(link_input)
                    .child(split_add),
            ),
        ))
        // The card removed last can be put back until the next change replaces content.
        .when_some(
            s.library.removed.clone().zip(s.library.removal_ticket),
            |v, (name, ticket)| {
                v.child(card(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .test_id("library-removed")
                        .child(text(f.removed_line(&name)))
                        .child(subtle(f.removed_hint))
                        .child(view().flex_1())
                        .child(
                            action(f.undo_remove, ready, move || {
                                submit(Operation::UndoRemove(ticket))
                            })
                            .test_id("library-undo-remove"),
                        )
                        .child(
                            action(t().common.close, ready, move || {
                                session::send(Message::DismissRemoval(ticket))
                            })
                            .test_id("library-removed-dismiss"),
                        ),
                ))
            },
        )
        // Every item of the last batch stays listed here until the next operation.
        .when_some(
            s.library.updates.as_ref().filter(|_| !s.library.busy),
            |v, batch| {
                let name = |id: &u64| {
                    s.library
                        .cards
                        .iter()
                        .find(|c| c.id == *id)
                        .map_or(String::new(), |c| c.name.clone())
                };
                let failed: Vec<(u64, String, String)> = batch
                    .failed
                    .iter()
                    .map(|(id, reason)| (*id, name(id), reason.clone()))
                    .collect();
                let retry: Vec<u64> = failed.iter().map(|(id, _, _)| *id).collect();
                v.when(!failed.is_empty() || !batch.cancelled.is_empty(), |v| {
                    v.child(card(
                        view()
                            .flex_col()
                            .gap_2()
                            .child(subtle(batch.summary()))
                            .when(!failed.is_empty(), |v| {
                                v.child(subtle(f.batch_failed_title))
                                    .children(failed.into_iter().map(|(_, name, reason)| {
                                        view().flex_col().child(text(name)).child(warning(reason))
                                    }))
                                    .child(
                                        view()
                                            .relative()
                                            .flex_row()
                                            .child(dynamic(move || {
                                                let ring = feedback::control_ring_color(
                                                    false,
                                                    i.feedback.is_emphasized("library-batch-retry"),
                                                );
                                                view().when(
                                                    i.feedback.is_emphasized("library-batch-retry"),
                                                    |r| {
                                                        r.absolute()
                                                            .top(px(-2.))
                                                            .bottom(px(-2.))
                                                            .left(px(-2.))
                                                            .right(px(-2.))
                                                            .rounded(px(CONTROL_RADIUS + 2.))
                                                            .bg(ring)
                                                            .pointer_events(PointerEvents::None)
                                                    },
                                                )
                                            }))
                                            .child(compact(
                                                f.batch_retry_failed,
                                                true,
                                                move || {
                                                    submit(Operation::UpdateMany(retry.clone()))
                                                },
                                            )),
                                    )
                            }),
                    ))
                })
            },
        )
        .when(e.merge_open.get() && s.library.cards.len() >= 2, |v| {
            let selected = e.merge_ids.get();
            let selected_count = selected.len();
            let mut chips = view().flex_row().flex_wrap().gap_2();
            for c in &s.library.cards {
                let cid = c.id;
                let picked = selected.contains(&cid);
                let label = c.name.clone();
                chips = chips.child(filter_chip(label, picked, ready, move || {
                    let mut next = e.merge_ids.get_untracked();
                    if let Some(pos) = next.iter().position(|x| *x == cid) {
                        next.remove(pos);
                    } else {
                        next.push(cid);
                    }
                    e.merge_ids.set(next);
                }));
            }
            let do_merge = move || {
                let ids = e.merge_ids.get_untracked();
                if !ready || ids.len() < 2 {
                    return;
                }
                let name = e.merge_name.get_untracked();
                e.merge_open.set(false);
                e.merge_ids.set(Vec::new());
                e.merge_name.set(String::new());
                submit(Operation::Merge { name, ids });
            };
            v.child(card(
                view()
                    .gap_3()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(title(f.merge_title))
                            .child(subtle(f.merge_selected(selected_count))),
                    )
                    .child(chips)
                    .when(selected_count >= 2, |v| v.child(subtle(f.merge_duplicates)))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .flex_row()
                                    .child(field_submit(e.merge_name, f.merge_name, do_merge)),
                            )
                            .child(action(t().common.cancel, true, move || {
                                e.merge_open.set(false);
                                e.merge_ids.set(Vec::new());
                                e.merge_name.set(String::new());
                            }))
                            .child(primary_action(
                                f.merge_action,
                                ready && selected_count >= 2,
                                do_merge,
                            )),
                    ),
            ))
        });
    #[cfg(any(target_os = "android", test))]
    let retry = retry_picker(i, ready);
    #[cfg(not(any(target_os = "android", test)))]
    let retry = None::<AnyElement>;
    if s.library.cards.is_empty() {
        return out
            .child(
                view()
                    .test_id("library-empty")
                    .w_full()
                    .py(px(64.))
                    .gap_3()
                    .items_center()
                    .justify_center()
                    .child(
                        svg(nsh_core::element::ImageSrc::svg_markup(EMPTY_SUBSCRIPTIONS))
                            .w(px(44.))
                            .h(px(44.))
                            .text_color(muted()),
                    )
                    .child(text(f.empty).text_size(px(TEXT_BODY)).text_color(muted())),
            )
            .when_some(legacy(i), |v, card| v.child(view().pt_4().child(card)))
            .when_some(retry, |v, dialog| v.child(dialog));
    }
    let open_document = e.loading.get() || e.hash.get().is_some();
    let total_cards = s.library.cards.len();
    let now = clashlite::subscriptions::now();
    let cols = if total_cards == 1 {
        1
    } else {
        i.profile_cols.get().clamp(1, 2)
    };
    let mut card_els: Vec<AnyElement> = Vec::with_capacity(total_cards);
    for (card_idx, p) in s.library.cards.iter().enumerate() {
        let id = p.id;
        let name = p.name.clone();
        let minutes = p.interval;
        let has_patch = p.routes.patch.is_some();
        let source_name = p.name.clone();
        let applied = p
            .draft
            .as_ref()
            .is_some_and(|(key, _)| key.starts_with("enhanced:"));
        // An applied copy points back to its original source for the
        // next preview. Ordinary cards, active or not, address themselves.
        let enhance_source = if applied {
            p.draft
                .as_ref()
                .and_then(|(key, _)| key.strip_prefix("enhanced:"))
                .map(|profile| profile.strip_prefix("native-").unwrap_or(profile))
                .and_then(|source| source.parse::<u64>().ok())
                .and_then(|source| {
                    s.library.cards.iter().find(|c| {
                        c.id == source
                            && !c
                                .draft
                                .as_ref()
                                .is_some_and(|(key, _)| key.starts_with("enhanced:"))
                    })
                })
                .map(|c| (c.id.to_string(), c.name.clone()))
        } else {
            Some((id.to_string(), source_name.clone()))
        };
        let enhance_label = if applied {
            clashlite::features::enhance::i18n::tr("enhance.ui.open_applied")
        } else {
            t().studio.enhance
        };
        let ctx_local = p.local.clone();
        let build_card_menu_items = {
            let enhance_source = enhance_source.clone();
            let source_name = source_name.clone();
            let ctx_local = ctx_local.clone();
            let active = p.active;
            move || -> Vec<AnyElement> {
                let mut items = Vec::new();
                if !active && !mobile {
                    items.push(
                        menu_item_icon(Some(SORT), t().common.switch, ready, move || {
                            e.begin_card_op(PendingCardOp::Select, id);
                            submit(Operation::Select(id));
                        })
                        .into_element(),
                    );
                }
                items.push(
                    menu_item_icon(Some(REFRESH), t().common.update, ready, move || {
                        e.begin_card_op(PendingCardOp::Update, id);
                        submit(Operation::Update(id));
                    })
                    .into_element(),
                );
                items.push(
                    menu_item_icon(Some(SLIDERS), f.manage_subscription, ready, move || {
                        e.manage(id)
                    })
                    .into_element(),
                );
                let check_name = source_name.clone();
                items.push(
                    menu_item_icon(Some(CHECK), f.check_title, true, move || {
                        e.check.open_card(id, &check_name);
                    })
                    .into_element(),
                );
                let hist_name = source_name.clone();
                items.push(
                    menu_item_icon(Some(CALENDAR), f.history_title, true, move || {
                        e.history.open(id, &hist_name);
                    })
                    .into_element(),
                );
                items.push(menu_separator().into_element());
                if let Some(path) = ctx_local.clone() {
                    items.push(
                        menu_item_icon(Some(CLIPBOARD), f.edit_file, ready, move || {
                            e.load(i, id, path.clone())
                        })
                        .into_element(),
                    );
                }
                let enhance_source_item = enhance_source.clone();
                items.push(
                    menu_item_icon(Some(LAYERS), enhance_label, true, move || {
                        crate::ui::features::enhance::open(enhance_source_item.clone());
                        selected.set(Some(crate::ui::features::Tab::Enhance))
                    })
                    .into_element(),
                );
                let copy_name = source_name.clone();
                items.push(
                    menu_item_icon(Some(COPY), t().studio.copy_custom, ready, move || {
                        crate::ui::features::nodes::open(Some((id, copy_name.clone())));
                        selected.set(Some(crate::ui::features::Tab::Nodes))
                    })
                    .into_element(),
                );
                if total_cards > 1 {
                    items.push(menu_separator().into_element());
                    if card_idx > 0 {
                        items.push(
                            menu_item_icon(Some(PIN), f.pin_top, ready, move || {
                                submit(Operation::Reorder { id, to: 0 })
                            })
                            .into_element(),
                        );
                        items.push(
                            menu_item_icon(None, f.move_up, ready, move || {
                                submit(Operation::Reorder {
                                    id,
                                    to: card_idx - 1,
                                })
                            })
                            .into_element(),
                        );
                    }
                    if card_idx + 1 < total_cards {
                        items.push(
                            menu_item_icon(None, f.move_down, ready, move || {
                                submit(Operation::Reorder {
                                    id,
                                    to: card_idx + 1,
                                })
                            })
                            .into_element(),
                        );
                    }
                }
                items.push(menu_separator().into_element());
                items.push(
                    menu_item_icon(Some(TOAST_ERROR), t().common.remove, ready, move || {
                        e.confirm.set(Some(id))
                    })
                    .into_element(),
                );
                items
            }
        };

        let quota = QuotaView::from_usage(p.usage, now);
        let nodes = if p.active && p.nodes == Some(0) {
            session::providers().and_then(|sources| {
                sources
                    .iter()
                    .filter(|source| source.kind == clashlite::proxy::ProviderKind::Proxy)
                    .map(|source| source.count)
                    .reduce(usize::saturating_add)
            })
        } else {
            p.nodes.filter(|n| *n > 0)
        };
        let nodes_text = nodes.map_or_else(String::new, |n| f.nodes(n));
        let age_text = age(p.updated);
        let pending = e.pending_op.get();
        let card_errors = e.card_errors.get();
        let card_error = card_errors.get(&id).cloned();
        let is_updating = s.library.busy
            && (refreshing == Some(id)
                || matches!(pending, Some((PendingCardOp::Update, pid, _)) if pid == id));
        let is_switching =
            s.library.busy && matches!(pending, Some((PendingCardOp::Select, pid, _)) if pid == id);
        let retry_update = card_error.as_ref().is_some_and(|err| !err.is_switch);

        let mut meta_parts = Vec::new();
        if !nodes_text.is_empty() {
            meta_parts.push(nodes_text);
        }
        if card_error.is_none() && !age_text.is_empty() {
            meta_parts.push(age_text.clone());
        }
        if has_patch {
            meta_parts.push(f.patch_active.to_owned());
        }

        let title_color = if p.active { accent() } else { ink() };
        let title_hover = accent();
        let switch = mobile && !p.active;
        let card_label = if switch {
            t().common.switch
        } else {
            f.manage_subscription
        };
        let open_card = move || {
            if switch {
                e.begin_card_op(PendingCardOp::Select, id);
                submit(Operation::Select(id));
            } else {
                e.manage(id);
            }
        };
        let expiring_soon = p
            .usage
            .and_then(|u| u.expire)
            .is_some_and(|ts| ts > now && ts.saturating_sub(now) <= 7 * 86_400);
        let title_trigger = button()
            .when(mobile, |b| b.overflow_hidden())
            .test_id(&format!("library-card-title-{id}"))
            .accessibility_label(format!("{name} · {}", card_label))
            .tooltip(icon_tooltip(name.clone()))
            .flex_1()
            .min_w(px(0.))
            .disabled(!ready)
            .when(ready, move |b| {
                b.cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(move |s| s.text_color(title_hover))
            })
            .on_press(open_card)
            .flex_row()
            .items_center()
            .child(
                text(name.clone())
                    .min_w(px(0.))
                    .text_size(px(TEXT_CARD_TITLE))
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_color(title_color)
                    .number_of_lines(1),
            );

        let menu_hover = hover_fill();
        let more_trigger = nsh_base::menu()
            .align(nsh_core::overlay::Align::End)
            .offset(px(4.))
            .margin(px(8.))
            .trigger(
                view()
                    .test_id(&format!("library-card-menu-{id}"))
                    .accessible(true)
                    .px(px(8.))
                    .py(px(4.))
                    .mr(px(-8.))
                    .rounded(px(CONTROL_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(move |s| s.bg(menu_hover))
                    .child(
                        text(f.more)
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_medium())
                            .text_color(muted()),
                    ),
            )
            .popup_style(|s| menu_popup_style(s, 176., CONTROL_RADIUS, 4., true))
            .popup_starting_style(|s| menu_starting_style(s, true))
            .popup_ending_style(|s| menu_ending_style(s, true))
            .children(build_card_menu_items());

        let header_row = view()
            .when(mobile, |v| v.pointer_events(PointerEvents::BoxNone))
            .w_full()
            .flex_row()
            .items_start()
            .justify_between()
            .gap_3()
            .child(title_trigger)
            .when(mobile, |v| {
                v.child(mobile_card_refresh_button(ready, refreshing, id, e))
            })
            .child(more_trigger);

        let meta_row = view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .when(!meta_parts.is_empty(), |v| {
                v.child(
                    text(meta_parts.join(" · "))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                )
            })
            .when_some(card_error, |v, err| {
                let short = if err.is_switch {
                    f.switch_failed_short
                } else {
                    f.update_failed_short
                };
                let tip = if age_text.is_empty() {
                    err.message
                } else {
                    format!("{} ({age_text})", err.message)
                };
                v.when(!meta_parts.is_empty(), |v| {
                    v.child(text("·").text_size(px(TEXT_SMALL)).text_color(muted()))
                })
                .child(
                    view()
                        .test_id(&format!("library-card-error-{id}"))
                        .tooltip(icon_tooltip(tip))
                        .child(
                            text(short)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .text_color(danger_color())
                                .number_of_lines(1),
                        ),
                )
            });

        let body_trigger = button()
            .test_id(&format!("library-card-body-{id}"))
            .accessibility_label(card_label)
            .w_full()
            .flex_1()
            .flex_col()
            .items_start()
            .justify_between()
            .pt(px(4.))
            .pb(px(20.))
            .gap(px(16.))
            .disabled(!ready)
            .when(ready, |b| b.cursor_pointer())
            .on_press(open_card)
            .child(meta_row)
            .child(quota_body(
                &quota,
                p.active,
                minutes,
                p.remote,
                expiring_soon,
            ));

        let actions_row = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap_3()
            .child(card_update_button(
                ready,
                is_updating,
                retry_update,
                id,
                &name,
                e,
            ))
            .child(if p.active {
                card_active_status(id).into_element()
            } else {
                card_use_button(ready, is_switching, id, &name, e).into_element()
            });

        let card_inner = view()
            .when(mobile, |v| v.pointer_events(PointerEvents::BoxNone))
            .w_full()
            .flex_1()
            .p_4()
            .flex_col()
            .child(header_row)
            .child(body_trigger)
            .when(!mobile, |v| v.child(actions_row));

        let card_border = if p.active { active_card_edge() } else { edge() };
        let row_key = format!("lib:{id}");
        let card_el = nsh_base::context_menu()
            .margin(px(8.))
            .trigger(
                view()
                    .test_id(&format!("library-card-{id}"))
                    .flex_1()
                    .min_w(px(0.))
                    .rounded(px(CARD_RADIUS))
                    .border_1()
                    .border_color(card_border)
                    .bg({
                        let row_key = row_key.clone();
                        move || {
                            if i.feedback.is_added_row(&row_key) {
                                feedback::added_row_tint()
                            } else if i.feedback.is_highlighted_row(&row_key) {
                                feedback::highlight_row_tint()
                            } else {
                                surface()
                            }
                        }
                    })
                    .transition_colors()
                    .duration(220.)
                    // A sibling behind the controls catches taps in the padding and gaps
                    // without bubbling refresh or menu presses into a profile switch.
                    .when(mobile, |v| {
                        v.child(
                            button()
                                .test_id(&format!("library-card-padding-{id}"))
                                .absolute()
                                .top(px(0.))
                                .bottom(px(0.))
                                .left(px(0.))
                                .right(px(0.))
                                .accessibility_label(card_label)
                                .disabled(!ready)
                                .on_press(open_card),
                        )
                    })
                    .child(card_inner),
            )
            .popup_style(|s| menu_popup_style(s, 176., CONTROL_RADIUS, 4., false))
            .popup_starting_style(|s| menu_starting_style(s, false))
            .popup_ending_style(|s| menu_ending_style(s, false))
            .children(build_card_menu_items())
            .into_element();
        card_els.push(card_el);
    }
    let mut grid = view().w_full().gap_3();
    let mut iter = card_els.into_iter();
    while iter.len() > 0 {
        let mut row = view().w_full().flex_row().gap_3().items_stretch();
        let mut placed = 0;
        for card_el in iter.by_ref().take(cols) {
            row = row.child(card_el);
            placed += 1;
        }
        for _ in placed..cols {
            row = row.child(view().flex_1().min_w(px(0.)));
        }
        grid = grid.child(row);
    }

    // Confirmation modal for removing a subscription card.
    let remove_modal = e.confirm.get().and_then(|target_id| {
        let p = s.library.cards.iter().find(|c| c.id == target_id)?;
        let (impact, allowed) = remove_hint(
            p,
            &s.library.cards,
            s.phase == Phase::Running && s.network.active(),
        );
        let title_text = f.remove_title(&p.name);
        Some(
            popup_sized(
                440.,
                view()
                    .gap_3()
                    .child(dialog_title(title_text, move || e.confirm.set(None)))
                    .child(
                        view()
                            .gap_1()
                            .child(if allowed {
                                text(impact).text_size(px(TEXT_SMALL)).into_element()
                            } else {
                                warning(impact).into_element()
                            })
                            .child(subtle(f.remove_hint)),
                    )
                    .child(dialog_footer(vec![
                        action(t().common.cancel, true, move || e.confirm.set(None)).into_element(),
                        danger_action(f.remove_action, ready && allowed, move || {
                            e.close();
                            submit(Operation::Remove(target_id));
                        })
                        .test_id("library-remove-confirm")
                        .into_element(),
                    ])),
                move || e.confirm.set(None),
            )
            .into_element(),
        )
    });

    // Dedicated modal for managing subscription metadata, filters, and YAML patch.
    let manage_modal = e
        .id
        .get()
        .filter(|_| e.confirm.get().is_none() && e.hash.get().is_none() && !e.loading.get())
        .and_then(|target_id| {
            let p = s.library.cards.iter().find(|c| c.id == target_id)?;
            let id = p.id;
            let name = p.name.clone();
            let remote = p.remote;
            let has_patch = p.routes.patch.is_some();
            let kind_label = if remote { f.remote } else { f.local };
            let mut form = view()
                .gap_3()
                .child(view().flex_row().child(field(e.name, f.name)));
            if remote {
                let visible = e.revealed.get();
                let icon_btn = |shape: &'static str, copy: bool| {
                    icon_button(
                        shape,
                        32.,
                        18.,
                        true,
                        false,
                        false,
                        String::new(),
                        move || e.reveal(id, i, copy),
                    )
                };
                form = form
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                text(visible.clone().unwrap_or_else(|| f.hidden_link.into()))
                                    .flex_1()
                                    .text_size(px(TEXT_CAPTION)),
                            )
                            .child(icon_btn(
                                if visible.is_some() { EYE_OFF } else { EYE },
                                false,
                            ))
                            .child(
                                nsh_base::button()
                                    .accessibility_label(t().common.copy)
                                    .w(px(32.))
                                    .h(px(32.))
                                    .rounded(px(CONTROL_RADIUS))
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover({
                                        let hover = hover_fill();
                                        move |s| s.bg(hover)
                                    })
                                    .on_press(move || e.reveal(id, i, true))
                                    .child(dynamic(move || {
                                        feedback::copy_glyph(
                                            COPY,
                                            18.,
                                            muted(),
                                            i.feedback.is_copied("library-link"),
                                        )
                                    })),
                            )
                            .child(compact(f.qr_share, ready, move || {
                                e.qr_svg.set(None);
                                e.qr_confirm.set(Some(id));
                            })),
                    )
                    .child(view().flex_row().child(masked_field(e.link, f.new_link)))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(subtle(f.keep_link_hint))
                            .child(
                                compact(f.save_local_copy, ready && !e.saving.get(), move || {
                                    e.saving.set(true);
                                    let base: String = name.chars().take(56).collect();
                                    submit(Operation::SaveLocalCopy {
                                        id,
                                        name: f.local_copy_name(&base),
                                    });
                                })
                                .test_id("library-save-local-copy"),
                            ),
                    )
                    .child(view().flex_row().child(switch(
                        f.auto_update,
                        e.auto.get(),
                        ready,
                        move || e.auto.set(!e.auto.get_untracked()),
                    )))
                    .when(e.auto.get(), |v| {
                        v.child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(subtle(f.every))
                                .child(field(e.interval, "60"))
                                .child(subtle(f.minutes_update)),
                        )
                    })
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(subtle(f.fetch_via))
                            .child(sliding_segmented(
                                "library-fetch-via",
                                [
                                    (clashlite::subscriptions::FetchVia::Auto, f.fetch_auto),
                                    (clashlite::subscriptions::FetchVia::Direct, f.fetch_direct),
                                    (clashlite::subscriptions::FetchVia::Proxy, f.fetch_proxy),
                                ]
                                .into_iter()
                                .map(|(mode, label)| {
                                    SegmentSpec::new(label, e.via.get() == mode, ready, move || {
                                        e.via.set(mode)
                                    })
                                })
                                .collect(),
                            )),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(field(e.user_agent, f.user_agent_placeholder)),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(subtle(f.timeout_label))
                            .child(field(e.timeout, "25"))
                            .child(subtle(f.timeout_unit)),
                    );
            } else {
                let pick_name = name.clone();
                form = form.when(mobile, |v| v.child(subtle(f.local_copy))).child(
                    view()
                        .flex_row()
                        .child(action(f.replace_file, ready, move || {
                            pick(i, Some((id, pick_name.clone())))
                        })),
                );
            }
            let patch_open = e.patch_open.get();
            form = form
                .child(view().flex_row().child(field(e.include, f.filter_include)))
                .child(view().flex_row().child(field(e.exclude, f.filter_exclude)))
                .child(view().flex_row().child(field(e.rename, f.filter_rename)))
                .child(divider())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            view()
                                .when(mobile, |v| v.flex_1().min_w(px(0.)))
                                .child(subtle(if has_patch {
                                    f.patch_active
                                } else {
                                    f.patch_label
                                })),
                        )
                        .child(compact(
                            if patch_open {
                                f.patch_hide
                            } else {
                                f.patch_edit
                            },
                            true,
                            move || e.patch_open.set(!patch_open),
                        )),
                )
                .when(patch_open, |v| v.child(subtle(f.patch_order)))
                .when(patch_open, |v| {
                    v.child(
                        view()
                            .h(px(140.))
                            .rounded(px(CONTROL_RADIUS))
                            .border_1()
                            .border_color(edge())
                            .overflow_hidden()
                            .bg(control())
                            .child(
                                nsh_base::editor()
                                    .accessibility_label(f.patch_label)
                                    .language("yaml")
                                    .tab_size(2u32)
                                    .line_numbers(true)
                                    .default_value(e.patch.get_untracked())
                                    .on_change(move |v: &nsh_base::editor::EditorChange| {
                                        e.patch.set(v.value.clone())
                                    })
                                    .size_full(),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .child(compact(f.patch_save, ready && !e.saving.get(), move || {
                                let text = e.patch.get_untracked().to_string();
                                e.saving.set(true);
                                submit(Operation::Patch {
                                    id,
                                    patch: (!text.trim().is_empty()).then_some(text),
                                });
                            }))
                            .when(has_patch, |v| {
                                v.child(compact(
                                    f.patch_clear,
                                    ready && !e.saving.get(),
                                    move || {
                                        e.patch.set(SharedString::from(""));
                                        e.saving.set(true);
                                        submit(Operation::Patch { id, patch: None });
                                    },
                                ))
                            }),
                    )
                });
            let save_btn = dark_primary_action(
                t().common.save,
                ready && !e.loading.get() && !e.saving.get(),
                move || {
                    let value = if remote && e.auto.get_untracked() {
                        e.interval.get_untracked()
                    } else {
                        String::new()
                    };
                    let Some(minutes) = interval(&value)
                        .ok()
                        .filter(|v| !(remote && e.auto.get_untracked() && v.is_none()))
                    else {
                        i.notify_warn(t().subscription.interval_range);
                        e.notice.set(t().subscription.interval_range.into());
                        return;
                    };
                    let link = e.link.get_untracked().trim().to_string();
                    if !link.is_empty() && Source::Remote(link.clone()).validate().is_err() {
                        i.notify_warn(t().subscription.invalid_link);
                        e.notice.set(t().subscription.invalid_link.into());
                        return;
                    }
                    let transform = clashlite::routing::NodeTransform {
                        include: clashlite::routing::NodeTransform::parse_keywords(
                            &e.include.get_untracked(),
                        ),
                        exclude: clashlite::routing::NodeTransform::parse_keywords(
                            &e.exclude.get_untracked(),
                        ),
                        rename: clashlite::routing::NodeTransform::parse_renames(
                            &e.rename.get_untracked(),
                        ),
                    };
                    let user_agent = if remote {
                        let raw = e.user_agent.get_untracked();
                        match clashlite::subscriptions::sanitize_user_agent(Some(raw)) {
                            Ok(ua) => ua,
                            Err(err) => {
                                i.notify_warn(err);
                                e.notice.set(err.into());
                                return;
                            }
                        }
                    } else {
                        None
                    };
                    let timeout_secs = if remote {
                        let raw = e.timeout.get_untracked();
                        let trimmed = raw.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            match trimmed
                                .parse::<u32>()
                                .ok()
                                .and_then(|n| {
                                    clashlite::subscriptions::sanitize_timeout(Some(n)).ok()
                                })
                                .flatten()
                            {
                                Some(n) => Some(n),
                                None => {
                                    i.notify_warn(t().subscription.invalid_timeout);
                                    e.notice.set(t().subscription.invalid_timeout.into());
                                    return;
                                }
                            }
                        }
                    } else {
                        None
                    };
                    e.saving.set(true);
                    submit(Operation::Edit {
                        id,
                        name: e.name.get_untracked().trim().to_string(),
                        interval: minutes,
                        via: if remote {
                            e.via.get_untracked()
                        } else {
                            clashlite::subscriptions::FetchVia::Auto
                        },
                        user_agent,
                        timeout_secs,
                        transform: Some(transform),
                        source: (!link.is_empty()).then_some(Source::Remote(link)),
                    });
                    e.notice.set(String::new());
                },
            );
            let footer = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .pt_2()
                .child(danger_action(t().common.remove, ready, move || {
                    e.confirm.set(Some(id))
                }))
                .child(compact(f.check_title, true, move || {
                    let name = e.name.get_untracked();
                    e.check.open_card(id, &name);
                }))
                .child(
                    compact(f.history_title, true, move || {
                        e.history.open(id, &e.name.get_untracked());
                    })
                    .test_id("history-open"),
                )
                .child(view().flex_1());
            let cancel_btn = action(t().common.cancel, true, move || e.close());
            let footer = if mobile {
                view().gap_2().child(footer).child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(cancel_btn)
                        .child(save_btn),
                )
            } else {
                footer.child(cancel_btn).child(save_btn)
            };
            let modal_header = view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    view()
                        .gap(px(2.))
                        .when(mobile, |v| v.flex_1().min_w(px(0.)))
                        .child(title(p.name.clone()))
                        .child(subtle(kind_label)),
                )
                .when(mobile, |v| v.child(modal_close(move || e.close())));
            Some(
                modal_shell(
                    580.,
                    if mobile {
                        None
                    } else {
                        Some(if remote { 0.84 } else { 0.72 })
                    },
                    true,
                    move || e.close(),
                    view()
                        .flex_col()
                        .when(mobile, |v| v.flex_shrink(1.))
                        .when(!mobile, |v| v.flex_1())
                        .min_h(px(0.))
                        .gap_3()
                        .child(modal_header)
                        .child(divider())
                        .child(
                            scroll()
                                .when(mobile, |v| v.flex_shrink(1.))
                                .when(!mobile, |v| v.flex_1())
                                .min_h(px(0.))
                                .w_full()
                                .scrollbar(true)
                                .child(form.test_id("library-manage-form").pr_2()),
                        )
                        .when(!e.notice.get().is_empty(), |v| {
                            v.child(warning(e.notice.get()))
                        })
                        .child(divider())
                        .child(footer),
                )
                .into_element(),
            )
        });
    let qr_modal = if let Some(svg_markup) = e.qr_svg.get() {
        Some(
            popup_sized(
                380.,
                view()
                    .gap_3()
                    .child(modal_header_close(f.qr_share_title, move || {
                        e.qr_svg.set(None)
                    }))
                    .child(
                        view().items_center().child(
                            view()
                                .p_3()
                                .rounded(px(CONTROL_RADIUS))
                                .bg(rgb(0xffffff))
                                .child(
                                    canvas(nsh_core::svg::drawing(&svg_markup).unwrap_or_default())
                                        .w(px(220.))
                                        .h(px(220.)),
                                ),
                        ),
                    )
                    .child(subtle(f.qr_share_hint)),
                move || e.qr_svg.set(None),
            )
            .into_element(),
        )
    } else {
        e.qr_confirm.get().map(|target_id| {
            popup_sized(
                420.,
                view()
                    .gap_3()
                    .child(dialog_title(f.qr_share_title, move || {
                        e.qr_confirm.set(None)
                    }))
                    .child(warning(f.qr_share_warning))
                    .child(dialog_footer(vec![
                        action(t().common.cancel, true, move || e.qr_confirm.set(None))
                            .into_element(),
                        dark_primary_action(f.qr_share_confirm, true, move || {
                            e.qr_confirm.set(None);
                            let (tx, rx) = async_channel::bounded(1);
                            session::send(Message::ReadLink(target_id, tx));
                            run_task(i.owner, async move {
                                match rx.recv().await.ok().flatten() {
                                    Some(url) => match clashlite::qr::encode_svg(&url) {
                                        Ok(svg) => e.qr_svg.set(Some(svg)),
                                        Err(err) => i.notify(err),
                                    },
                                    None => i.notify(t().files.link_unreadable),
                                }
                            });
                        })
                        .into_element(),
                    ])),
                move || e.qr_confirm.set(None),
            )
            .into_element()
        })
    };
    out.child(grid)
        .when_some(manage_modal, |v, m| v.child(m))
        .when_some(remove_modal, |v, m| v.child(m))
        .when_some(qr_modal, |v, m| v.child(m))
        .when_some(e.check.modal(i, selected), |v, m| v.child(m))
        .when_some(e.history.modal(ready), |v, m| v.child(m))
        .when(open_document, |v| v.child(document(e, ready)))
        .when_some(retry, |v, dialog| v.child(dialog))
        .when_some(legacy(i), |v, card| v.child(view().pt_4().child(card)))
}

#[test]
fn android_picker_retry_keeps_action_and_cancel_does_not_retry() {
    use state::PickAction;
    #[component]
    fn RetryPreview() -> impl IntoElement {
        let editor = Editor::new();
        let invoked = signal(None);
        let mut root = view().size_full();
        for (label, target, reason) in [
            ("import", PickAction::Import, t().files.picker_large),
            (
                "replace",
                PickAction::Replace(9),
                t().files.picker_extension,
            ),
            ("image", PickAction::Image, t().files.picker_timeout),
        ] {
            root = root.child(
                action(label, true, move || {
                    editor.pick_failure.set(Some((target, reason.into())));
                })
                .test_id(&format!("fail-{label}")),
            );
        }
        root.child(dynamic(move || {
            view()
                .child(text(format!("invoked-{:?}", invoked.get())))
                .when_some(
                    picker_dialog(editor, true, move |target| invoked.set(Some(target))),
                    |v, dialog| v.child(dialog),
                )
        }))
    }
    let _guard = crate::ui::tests::preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<RetryPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_environment("Android", |env| env.os = nsh_core::platform::Os::Android)
        .unwrap();
    app.set_viewport(nsh_core::Size::new(px(320.), px(640.)))
        .unwrap();
    app.press("id:fail-replace").unwrap();
    app.wait_for(t().files.picker_extension).unwrap();
    app.back().unwrap();
    app.wait_for("invoked-None").unwrap();
    for (kind, result) in [
        ("import", "Import"),
        ("replace", "Replace(9)"),
        ("image", "Image"),
    ] {
        app.press(&format!("id:fail-{kind}")).unwrap();
        let id = "id:library-pick-again";
        app.wait_for(id).unwrap();
        let layout = app.screen().layout(id).unwrap().unwrap();
        assert!(!layout.clipped && layout.bounds.origin.x.0 + layout.bounds.size.width.0 <= 320.);
        app.press(id).unwrap();
        app.wait_for(&format!("invoked-Some({result})")).unwrap();
    }
}

#[test]
fn card_update_button_tracks_only_the_requested_card() {
    #[component]
    fn RefreshPreview() -> impl IntoElement {
        let busy = signal(Some(2_u64));
        let e = Editor::new();
        view()
            .child(dynamic(move || {
                let id = busy.get();
                view()
                    .flex_row()
                    .gap_2()
                    .child(card_update_button(
                        id.is_none(),
                        id == Some(1),
                        false,
                        1,
                        "A",
                        e,
                    ))
                    .child(
                        card_update_button(id.is_none(), id == Some(2), false, 2, "B", e)
                            .test_id("remote"),
                    )
            }))
            .child(action("next", true, move || busy.set(Some(1))))
            .child(action("done", true, move || busy.set(None)))
    }
    let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<RefreshPreview>());
    let mut app = nsh_testing::Headless::start(config).unwrap();
    let f = &t().files;
    app.wait_for(f.updating).unwrap();
    assert!(app.press("id:remote").is_err());
    app.press("next").unwrap();
    app.wait_for(f.updating).unwrap();
    app.press("done").unwrap();
    app.wait_for(f.update_subscription).unwrap();
    app.wait_for("id:remote").unwrap();
}

#[test]
fn manage_reloads_profile_options_and_escape_dismisses_qr_first() {
    use clashlite::subscriptions::{Card, FetchVia};
    #[component]
    fn ManagePreview() -> impl IntoElement {
        let mut card = Card {
            id: 11,
            name: "demo".into(),
            draft: None,
            missing_targets: Vec::new(),
            origin: "example.invalid".into(),
            local: None,
            active: false,
            updated: 0,
            remote: true,
            nodes: None,
            usage: None,
            routes: Default::default(),
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
        };
        let other = card.clone();
        card.id = 12;
        card.via = FetchVia::Direct;
        card.routes.transform.include = vec!["HK".into()];
        card.routes.transform.exclude = vec!["expired".into()];
        card.routes.transform.rename = vec![("old".into(), "new".into())];
        card.routes.patch = Some("ipv6: true".into());
        let e = Editor::new();
        e.manage_card(&card);
        assert_eq!(e.via.get_untracked(), FetchVia::Direct);
        assert_eq!(e.include.get_untracked(), "HK");
        assert_eq!(e.exclude.get_untracked(), "expired");
        assert!(e.rename.get_untracked().contains("new"));
        assert_eq!(e.patch.get_untracked().as_str(), "ipv6: true");
        e.qr_confirm.set(Some(12));
        e.dismiss();
        assert!(e.qr_confirm.get_untracked().is_none());
        assert_eq!(e.id.get_untracked(), Some(12));
        e.manage_card(&other);
        assert_eq!(e.via.get_untracked(), FetchVia::Auto);
        assert!(e.include.get_untracked().is_empty());
        assert!(e.exclude.get_untracked().is_empty());
        assert!(e.rename.get_untracked().is_empty());
        assert!(e.patch.get_untracked().is_empty());
        text("managed")
    }
    let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ManagePreview>());
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("managed").unwrap();
}

#[test]
fn profile_grid_tracks_content_width() {
    assert_eq!(
        [300, 639, 640, 965, 966].map(profile_columns),
        [1, 1, 2, 2, 3]
    );
}
#[test]
fn quota_view_classifies_full_near_limit_expired_and_limited() {
    use clashlite::subscriptions::Usage;
    let now = 1_700_000_000;
    let normal = QuotaView::from_usage(
        Some(Usage {
            upload: 20,
            download: 40,
            total: 100,
            expire: Some(now + 86400 * 10),
        }),
        now,
    );
    assert_eq!(normal.percent, 60);
    assert_eq!(normal.remain, 40);
    assert!(!normal.near_limit);
    assert!(!normal.expired);
    assert!(normal.has_details());

    let near = QuotaView::from_usage(
        Some(Usage {
            upload: 10,
            download: 82,
            total: 100,
            expire: Some(now - 86400),
        }),
        now,
    );
    assert_eq!(near.percent, 92);
    assert!(near.near_limit);
    assert!(near.expired);

    let expiry_only = QuotaView::from_usage(
        Some(Usage {
            upload: 0,
            download: 0,
            total: 0,
            expire: Some(now + 86400),
        }),
        now,
    );
    assert_eq!(expiry_only.total, 0);
    assert!(expiry_only.expiry_date.is_some());
    assert!(expiry_only.has_details());

    let empty = QuotaView::from_usage(None, now);
    assert!(!empty.has_details());
}

#[test]
fn usage_and_expiry_text() {
    use clashlite::subscriptions::Usage;
    let u = Usage {
        upload: 512 * 1048576,
        download: 512 * 1048576,
        total: 10 * 1073741824,
        expire: Some(1798761600),
    };
    let f = &t().files;
    assert_eq!(
        usage_line(&u, 1798761599),
        format!(
            "{}  ·  {}",
            f.usage("1.00 GiB", "10.00 GiB"),
            f.expires("2027-01-01")
        )
    );
    assert!(usage_line(&u, 1798761600).ends_with(&f.expired("2027-01-01")));
    assert_eq!(usage_line(&Usage::default(), 0), "");
}
#[test]
fn interval_bounds() {
    assert_eq!(interval(" "), Ok(None));
    assert_eq!(interval("60"), Ok(Some(60)));
    assert!(interval("0").is_err());
    assert!(interval("10081").is_err());
}

#[test]
fn removal_hint_names_the_consequence_and_the_last_card_rule() {
    use clashlite::subscriptions::{Card, FetchVia};
    let f = &t().files;
    let mut a = Card {
        id: 1,
        name: "alpha".into(),
        draft: None,
        missing_targets: Vec::new(),
        origin: "example.invalid".into(),
        local: None,
        active: true,
        updated: 0,
        remote: true,
        nodes: None,
        usage: None,
        routes: Default::default(),
        interval: None,
        via: FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
    };
    let mut b = a.clone();
    b.id = 2;
    b.name = "beta".into();
    b.active = false;
    let cards = vec![a.clone(), b.clone()];
    assert_eq!(
        remove_hint(&a, &cards, true),
        (f.remove_replaces_active("beta"), true)
    );
    assert_eq!(
        remove_hint(&b, &cards, true),
        (f.remove_keeps_active.into(), true)
    );
    // An enabled card that is not the first one is still replaced by the first left.
    assert_eq!(
        remove_hint(&a, &[b.clone(), a.clone()], false).0,
        f.remove_replaces_active("beta")
    );
    a.active = false;
    assert_eq!(
        remove_hint(&a, &[a.clone()], false),
        (f.remove_last_stopped.into(), true)
    );
    assert_eq!(
        remove_hint(&a, &[a.clone()], true),
        (f.remove_last_running.into(), false)
    );
}

#[test]
fn an_import_clears_only_its_own_text_and_only_after_its_own_answer() {
    #[component]
    fn ImportPreview() -> impl IntoElement {
        let e = Editor::new();
        let url = signal("https://example.invalid/a".to_owned());
        let mut status = clashlite::service::Status::default();
        // An answer that was already there when the text was sent changes nothing.
        e.importing
            .set(Some(("https://example.invalid/a".into(), 3)));
        status.library.result = Some(Ok("saved".into()));
        e.complete(url, &status, 3);
        assert!(e.importing.get_untracked().is_some());
        assert_eq!(url.get_untracked(), "https://example.invalid/a");
        // A failed import keeps its text for correcting.
        status.library.result = Some(Err("invalid".into()));
        e.complete(url, &status, 4);
        assert!(e.importing.get_untracked().is_none());
        assert_eq!(url.get_untracked(), "https://example.invalid/a");
        // The answer to text that was replaced meanwhile leaves the newer text alone.
        e.importing
            .set(Some(("https://example.invalid/a".into(), 4)));
        url.set("https://example.invalid/b".into());
        status.library.result = Some(Ok("saved".into()));
        e.complete(url, &status, 5);
        assert_eq!(url.get_untracked(), "https://example.invalid/b");
        // The answer to the text still in the field clears it.
        e.importing
            .set(Some(("https://example.invalid/b".into(), 5)));
        e.complete(url, &status, 6);
        assert_eq!(url.get_untracked(), "");
        text("imported")
    }
    let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ImportPreview>());
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("imported").unwrap();
}
