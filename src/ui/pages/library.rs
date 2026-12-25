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
use quota::{QuotaView, active_quota_section, compact_quota_strip, interval, remove_hint};
pub(in crate::ui) use quota::{age, profile_columns, usage_line};
pub(in crate::ui) use state::Editor;
use state::{paste_clipboard_link, paste_qr, pick, pick_qr, submit};

const ICON_REFRESH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M21 12A9 9 0 0 1 5.6 18.4L3 16M3 12A9 9 0 0 1 18.4 5.6L21 8M21 3V8H16M3 21V16H8" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const ICON_MORE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="1.6" fill="currentColor"/><circle cx="19" cy="12" r="1.6" fill="currentColor"/><circle cx="5" cy="12" r="1.6" fill="currentColor"/></svg>"#;

fn card_btn_chrome(active: bool) -> (AdaptiveColor, AdaptiveColor, AdaptiveColor) {
    if active {
        (surface(), selected_edge(), tone(0x233348, 0xf3f7fc))
    } else {
        (control(), edge(), hover_fill())
    }
}

fn card_action_button(
    active: bool,
    update: bool,
    enabled: bool,
    refreshing: Option<u64>,
    id: u64,
) -> nsh_base::ButtonElement {
    let (bg, border, hover) = card_btn_chrome(active);
    let spinning = update && refreshing == Some(id);
    let icon_only = update && !active;
    let fg = if icon_only && !spinning {
        muted()
    } else {
        accent()
    };
    let label = if update {
        t().common.update
    } else {
        t().common.switch
    };
    button()
        .h(px(28.))
        .when(icon_only, |b| b.w(px(28.)))
        .when(!icon_only, |b| b.px(px(10.)))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(border)
        .bg(bg)
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .accessibility_label(label)
        .disabled(!enabled)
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
            submit(if update {
                Operation::Update(id)
            } else {
                Operation::Select(id)
            })
        })
        .when(update, |b| {
            let size = if icon_only { 15. } else { 14. };
            b.child(
                svg(nsh_core::element::ImageSrc::svg_markup(ICON_REFRESH))
                    .w(px(size))
                    .h(px(size))
                    .text_color(fg)
                    .when(spinning, |s| {
                        s.test_id(&format!("library-spinner-{id}")).animate_spin()
                    }),
            )
        })
        .when(!icon_only, |b| {
            b.child(
                text(label)
                    .text_size(px(TEXT_SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg),
            )
        })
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
        let hover = hover_fill();
        let global_enhance = button()
            .on_press(move || {
                crate::ui::features::enhance::open(None);
                selected.set(Some(crate::ui::features::Tab::Enhance))
            })
            .px(px(10.))
            .h(px(BTN_H))
            .flex_row()
            .items_center()
            .gap(px(6.))
            .rounded(px(CONTROL_RADIUS))
            .text_color(muted())
            .text_size(px(TEXT_SMALL))
            .cursor_pointer()
            .transition()
            .duration(MOTION_FAST)
            .hover(move |s| s.bg(hover).text_color(ink()))
            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
            .child(
                svg(nsh_core::element::ImageSrc::svg_markup(SLIDERS))
                    .w(px(14.))
                    .h(px(14.)),
            )
            .child(text(t().studio.enhance_global).font_weight(FontWeight::MEDIUM));
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(global_enhance)
            .when(s.library.cards.len() >= 2, |v| {
                let open = e.merge_open.get();
                v.child(
                    compact(f.merge_title, ready, move || {
                        e.merge_open.set(!open);
                    })
                    .when(s.library.refreshing.is_some(), |b| b.opacity(1.)),
                )
            })
            .when(remote_count >= 2 && !batch_running, |v| {
                v.child(
                    compact(f.update_all, ready, move || submit(Operation::UpdateAll))
                        .when(s.library.refreshing.is_some(), |b| b.opacity(1.)),
                )
            })
            .when(batch_running, |v| {
                v.child(compact(f.batch_cancel, !s.library.cancelling, || {
                    session::send(Message::CancelUpdates)
                }))
                .when(s.library.cancelling, |v| {
                    v.child(subtle(f.batch_cancelling))
                })
            })
    })
}

pub(in crate::ui) fn files(
    i: Inputs,
    selected: Signal<Option<crate::ui::features::Tab>>,
) -> impl IntoElement {
    let s = session::status();
    let ready = !s.library.busy && s.phase != Phase::Starting;
    let e = i.files;
    let refreshing = s.library.refreshing;
    let url = i.url;
    let f = &t().files;
    let do_import = move || {
        if !ready {
            return;
        }
        let value = url.get_untracked().trim().to_owned();
        if value.is_empty() {
            e.notice.set(f.link_required.into());
            return;
        }
        e.notice.set(String::new());
        e.importing
            .set(Some((value.clone(), session::library_results())));
        let http = ["http://", "https://"].iter().any(|s| {
            value
                .get(..s.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(s))
        });
        submit(if http {
            Operation::Import(Source::Remote(value))
        } else {
            Operation::Paste(value)
        });
    };
    let hover = hover_fill();
    let primary_hover = tone(0x3695f8, 0x1266c7);
    let fill = primary_fill();
    let paste_button = button()
        .test_id("library-paste")
        .accessibility_label(f.paste)
        .tooltip(icon_tooltip(f.paste))
        .disabled(!ready)
        .w(px(24.))
        .h(px(24.))
        .rounded(px(CHIP_RADIUS))
        .items_center()
        .justify_center()
        .text_color(muted())
        .when(!ready && refreshing.is_none(), |b| {
            b.opacity(DISABLED_OPACITY)
        })
        .when(ready, move |b| {
            pressable(b).hover(move |s| s.bg(hover).text_color(ink()))
        })
        .on_press(move || paste_clipboard_link(i))
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(CLIPBOARD))
                .w(px(15.))
                .h(px(15.)),
        );
    let import_button = button()
        .test_id("library-import")
        .accessibility_label(f.import)
        .tooltip(icon_tooltip(f.import))
        .disabled(!ready)
        .w(px(36.))
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .items_center()
        .justify_center()
        .border_1()
        .border_color(fill)
        .bg(fill)
        .text_color(rgb(0xffffff))
        .when(!ready && refreshing.is_none(), |b| {
            b.opacity(DISABLED_OPACITY)
        })
        .when(ready, move |b| {
            pressable(b).hover(move |s| s.bg(primary_hover).border_color(primary_hover))
        })
        .on_press(do_import)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(DOWNLOAD))
                .w(px(16.))
                .h(px(16.)),
        );
    let new_menu = nsh_base::menu()
        .trigger(
            view()
                .test_id("library-new-menu")
                .accessible(true)
                .tooltip(icon_tooltip(f.new_menu))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .h(px(BTN_H))
                .px(px(10.))
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(edge())
                .bg(control())
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(hover))
                .child(symbol(PLUS, 15., ink()))
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(ARROW_DOWN))
                        .w(px(13.))
                        .h(px(13.))
                        .text_color(muted()),
                ),
        )
        .popup_style(|s| {
            s.bg(surface())
                .border_1()
                .border_color(edge())
                .rounded(px(CONTROL_RADIUS))
                .p_1()
                .min_w(px(164.))
                .shadow_lg()
        })
        .child(menu_item(f.local_file, ready, move || pick(i.owner, None)))
        .child(menu_item(f.qr_import, ready, move || pick_qr(i)))
        .child(menu_item(f.qr_clipboard, ready, move || paste_qr(i)))
        .child(menu_separator())
        .child(menu_item(t().studio.nodes, true, move || {
            crate::ui::features::nodes::open(None);
            selected.set(Some(crate::ui::features::Tab::Nodes))
        }));
    let link_input = view()
        .flex_1()
        .min_w(px(200.))
        .h(px(BTN_H))
        .pl(px(10.))
        .pr(px(4.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .flex_row()
        .items_center()
        .gap_2()
        .child(symbol(LINK, 15., muted()))
        .child(
            nsh_base::input()
                .test_id("library-url-input")
                .masked(true)
                .value(move || url.get())
                .on_change(move |v: &str| {
                    url.set(v.to_owned());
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
                .h(px(BTN_H - 2.))
                .bg(rgba(0)),
        )
        .child(dynamic(move || {
            view().when(!url.get().is_empty(), |v| {
                v.child(
                    button()
                        .test_id("library-clear")
                        .accessibility_label(t().common.clear)
                        .tooltip(icon_tooltip(t().common.clear))
                        .w(px(24.))
                        .h(px(24.))
                        .rounded(px(CHIP_RADIUS))
                        .items_center()
                        .justify_center()
                        .text_color(muted())
                        .when(true, move |b| {
                            pressable(b).hover(move |s| s.bg(hover).text_color(ink()))
                        })
                        .on_press(move || url.set(String::new()))
                        .child(
                            svg(nsh_core::element::ImageSrc::svg_markup(WIN_CLOSE))
                                .w(px(12.))
                                .h(px(12.)),
                        ),
                )
            })
        }))
        .child(paste_button);
    let out = view()
        .gap_4()
        .child(toolbar(
            view()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(link_input)
                        .child(import_button)
                        .child(new_menu),
                )
                .when(!e.notice.get().is_empty(), |v| {
                    v.child(warning(e.notice.get()))
                }),
        ))
        // The card removed last can be put back until the next change replaces content.
        .when_some(s.library.removed.clone(), |v, name| {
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
                        action(f.undo_remove, ready, move || submit(Operation::UndoRemove))
                            .test_id("library-undo-remove"),
                    )
                    .child(
                        action(t().common.close, true, move || {
                            session::send(Message::DismissRemoval)
                        })
                        .test_id("library-removed-dismiss"),
                    ),
            ))
        })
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
                                    .child(compact(f.batch_retry_failed, true, move || {
                                        submit(Operation::UpdateMany(retry.clone()))
                                    }))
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
                chips = chips.child(
                    button()
                        .px_3()
                        .py(px(5.))
                        .rounded(px(CHIP_RADIUS))
                        .bg(if picked { selected_fill() } else { control() })
                        .border_1()
                        .border_color(if picked { selected_edge() } else { edge() })
                        .when(ready, interactive)
                        .on_press(move || {
                            let mut next = e.merge_ids.get_untracked();
                            if let Some(pos) = next.iter().position(|x| *x == cid) {
                                next.remove(pos);
                            } else {
                                next.push(cid);
                            }
                            e.merge_ids.set(next);
                        })
                        .child(
                            text(label)
                                .text_size(px(TEXT_SMALL))
                                .when(picked, |t| t.text_color(accent())),
                        ),
                );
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
                            }))
                            .child(primary_action(
                                f.merge_action,
                                ready && selected_count >= 2,
                                do_merge,
                            )),
                    ),
            ))
        });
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
            .when_some(legacy(i), |v, card| v.child(view().pt_4().child(card)));
    }
    let open_document = e.loading.get() || e.hash.get().is_some();
    let total_cards = s.library.cards.len();
    let now = clashlite::subscriptions::now();
    let cols = i.profile_cols.get().clamp(1, 2);
    let mut card_els: Vec<AnyElement> = Vec::with_capacity(total_cards);
    for (card_idx, p) in s.library.cards.iter().enumerate() {
        let id = p.id;
        let name = p.name.clone();
        let remote = p.remote;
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
                if !active {
                    items.push(
                        menu_item(t().common.switch, ready, move || {
                            submit(Operation::Select(id))
                        })
                        .into_element(),
                    );
                }
                items.push(
                    menu_item(t().common.update, ready, move || {
                        submit(Operation::Update(id))
                    })
                    .into_element(),
                );
                items.push(
                    menu_item(f.manage_subscription, ready, move || e.manage(id)).into_element(),
                );
                let check_name = source_name.clone();
                items.push(
                    menu_item(f.check_title, true, move || {
                        e.check.open_card(id, &check_name);
                    })
                    .into_element(),
                );
                let hist_name = source_name.clone();
                items.push(
                    menu_item(f.history_title, true, move || {
                        e.history.open(id, &hist_name);
                    })
                    .into_element(),
                );
                items.push(menu_separator().into_element());
                if let Some(path) = ctx_local.clone() {
                    items.push(
                        menu_item(f.edit_file, ready, move || e.load(id, path.clone()))
                            .into_element(),
                    );
                }
                let enhance_source_item = enhance_source.clone();
                items.push(
                    menu_item(enhance_label, true, move || {
                        crate::ui::features::enhance::open(enhance_source_item.clone());
                        selected.set(Some(crate::ui::features::Tab::Enhance))
                    })
                    .into_element(),
                );
                let copy_name = source_name.clone();
                items.push(
                    menu_item(t().studio.copy_custom, ready, move || {
                        crate::ui::features::nodes::open(Some((id, copy_name.clone())));
                        selected.set(Some(crate::ui::features::Tab::Nodes))
                    })
                    .into_element(),
                );
                if total_cards > 1 {
                    items.push(menu_separator().into_element());
                    if card_idx > 0 {
                        items.push(
                            menu_item(f.pin_top, ready, move || {
                                submit(Operation::Reorder { id, to: 0 })
                            })
                            .into_element(),
                        );
                        items.push(
                            menu_item(f.move_up, ready, move || {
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
                            menu_item(f.move_down, ready, move || {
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
                    menu_item(t().common.remove, ready, move || e.confirm.set(Some(id)))
                        .into_element(),
                );
                items
            }
        };

        let quota = QuotaView::from_usage(p.usage, now);
        let show_origin = !p.origin.is_empty() && p.origin != p.name;
        let nodes_text = p.nodes.map_or_else(|| "YAML".into(), |n| f.nodes(n));
        let age_text = age(p.updated);
        let kind_label = if remote { f.remote } else { f.local };

        let mut source_parts = vec![kind_label.to_owned()];
        if show_origin {
            source_parts.push(p.origin.clone());
        }
        if has_patch {
            source_parts.push(f.patch_active.to_owned());
        }
        if let Some(m) = minutes {
            source_parts.push(f.auto_every(m));
        }

        let title_block = view()
            .flex_1()
            .min_w(px(0.))
            .gap(px(4.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .when(p.active, |v| v.child(status_dot(accent(), 8.)))
                    .child(
                        text(name.clone())
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(TEXT_TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .when(p.active, |v| {
                        v.child(
                            text(f.in_use)
                                .text_size(px(TEXT_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(accent()),
                        )
                        .child(text("·").text_size(px(TEXT_CAPTION)).text_color(muted()))
                    })
                    .child(
                        text(source_parts.join("  ·  "))
                            .number_of_lines(1)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    ),
            );
        let title_trigger = if !p.active {
            button()
                .flex_1()
                .min_w(px(0.))
                .disabled(!ready)
                .when(ready, |b| b.cursor_pointer())
                .on_press(move || submit(Operation::Select(id)))
                .child(title_block)
                .into_element()
        } else {
            title_block.into_element()
        };
        let (btn_bg, btn_border, btn_hover) = card_btn_chrome(p.active);
        let more_trigger = nsh_base::menu()
            .trigger(
                view()
                    .test_id(&format!("library-card-menu-{id}"))
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(btn_border)
                    .bg(btn_bg)
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(move |s| s.bg(btn_hover))
                    .child(
                        svg(nsh_core::element::ImageSrc::svg_markup(ICON_MORE))
                            .w(px(15.))
                            .h(px(15.))
                            .text_color(muted()),
                    ),
            )
            .popup_style(|s| {
                s.bg(surface())
                    .border_1()
                    .border_color(edge())
                    .rounded(px(CONTROL_RADIUS))
                    .p_1()
                    .min_w(px(176.))
                    .shadow_lg()
            })
            .children(build_card_menu_items());

        let header_row = view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(title_trigger)
            .when(!p.active, |v| {
                v.child(
                    card_action_button(false, false, ready, refreshing, id)
                        .test_id(&format!("library-switch-{id}")),
                )
            })
            .child(
                card_action_button(p.active, true, ready, refreshing, id)
                    .test_id(&format!("library-update-{id}")),
            )
            .child(more_trigger);

        let mut top_body = view().w_full().px(px(18.)).pt(px(16.)).child(header_row);
        if p.active && quota.has_details() {
            top_body = top_body.child(active_quota_section(&quota));
        } else if !p.active && quota.has_details() {
            top_body = top_body.child(compact_quota_strip(&quota));
        }
        let top_trigger = nsh_base::context_menu()
            .trigger(top_body)
            .popup_style(|s| {
                s.bg(surface())
                    .border_1()
                    .border_color(edge())
                    .rounded(px(CONTROL_RADIUS))
                    .p_1()
                    .min_w(px(176.))
                    .shadow_lg()
            })
            .children(build_card_menu_items());

        let footer_row = view()
            .px(px(18.))
            .min_h(px(46.))
            .py(px(8.))
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(
                text(nodes_text)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .child(text(age_text).text_size(px(TEXT_SMALL)).text_color(muted()))
            .child(view().flex_1())
            .child(
                button()
                    .test_id(&format!("library-manage-{id}"))
                    .disabled(!ready)
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(btn_border)
                    .bg(btn_bg)
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .when(!ready && refreshing.is_none(), |b| {
                        b.opacity(DISABLED_OPACITY)
                    })
                    .when(ready, move |b| {
                        pressable(b)
                            .hover(move |s| s.bg(btn_hover))
                            .transition()
                            .duration(MOTION_FAST)
                    })
                    .on_press(move || e.manage(id))
                    .child(
                        text(f.manage_subscription)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink()),
                    )
                    .child(symbol(ARROW_RIGHT, 13., muted())),
            );

        let card_el = view()
            .test_id(&format!("library-card-{id}"))
            .flex_1()
            .min_w(px(0.))
            .rounded(px(CARD_RADIUS))
            .border_1()
            .border_color(if p.active { selected_edge() } else { edge() })
            .bg(if p.active { selected_fill() } else { surface() })
            .child(top_trigger)
            .child(view().flex_1().min_h(px(12.)))
            .child(
                view().px(px(18.)).child(view().h(px(1.)).bg(if p.active {
                    selected_edge()
                } else {
                    edge()
                })),
            )
            .child(footer_row)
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
        let title_text = p.name.clone();
        Some(
            popup(
                view()
                    .gap_3()
                    .child(title(title_text))
                    .child(warning(f.remove_hint))
                    .child(subtle(impact))
                    .child(dialog_footer(vec![
                        action(t().common.cancel, true, move || e.confirm.set(None)).into_element(),
                        danger_action(f.confirm_remove, ready && allowed, move || {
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
                    button()
                        .w(px(32.))
                        .h(px(32.))
                        .rounded(px(CHIP_RADIUS))
                        .items_center()
                        .justify_center()
                        .when(true, interactive)
                        .on_press(move || e.reveal(id, i, copy))
                        .child(
                            svg(nsh_core::element::ImageSrc::svg_markup(shape))
                                .w(px(18.))
                                .h(px(18.))
                                .text_color(accent()),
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
                            .child(icon_btn(COPY, true))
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
                form = form.child(view().flex_row().child(action(
                    f.replace_file,
                    ready,
                    move || pick(i.owner, Some((id, pick_name.clone()))),
                )));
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
                        .child(subtle(if has_patch {
                            f.patch_active
                        } else {
                            f.patch_label
                        }))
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
                                    .on_change(move |v: &SharedString| e.patch.set(v.clone()))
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
            let save_btn = primary_action(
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
                        e.notice.set(t().subscription.interval_range.into());
                        return;
                    };
                    let link = e.link.get_untracked().trim().to_string();
                    if !link.is_empty() && Source::Remote(link.clone()).validate().is_err() {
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
                .child(view().flex_1())
                .child(action(t().common.cancel, true, move || e.close()))
                .child(save_btn);
            let modal_header = view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    view()
                        .gap(px(2.))
                        .child(title(p.name.clone()))
                        .child(subtle(kind_label)),
                );
            Some(
                modal_shell(
                    580.,
                    Some(if remote { 0.84 } else { 0.72 }),
                    true,
                    move || e.close(),
                    view()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.))
                        .gap_3()
                        .child(modal_header)
                        .child(divider())
                        .child(
                            scroll()
                                .flex_1()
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
            popup(
                view()
                    .gap_3()
                    .items_center()
                    .child(title(f.qr_share_title))
                    .child(
                        view()
                            .p_3()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(rgb(0xffffff))
                            .child(
                                canvas(nsh_core::svg::drawing(&svg_markup).unwrap_or_default())
                                    .w(px(220.))
                                    .h(px(220.)),
                            ),
                    )
                    .child(subtle(f.qr_share_hint))
                    .child(dialog_footer(vec![
                        primary_action(t().common.close, true, move || e.qr_svg.set(None))
                            .into_element(),
                    ])),
                move || e.qr_svg.set(None),
            )
            .into_element(),
        )
    } else {
        e.qr_confirm.get().map(|target_id| {
            popup(
                view()
                    .gap_3()
                    .child(title(f.qr_share_title))
                    .child(warning(f.qr_share_warning))
                    .child(dialog_footer(vec![
                        action(t().common.cancel, true, move || e.qr_confirm.set(None))
                            .into_element(),
                        primary_action(f.qr_share_confirm, true, move || {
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
        .when_some(legacy(i), |v, card| v.child(view().pt_4().child(card)))
}

#[test]
fn refresh_spinner_tracks_only_the_requested_card() {
    #[component]
    fn RefreshPreview() -> impl IntoElement {
        let busy = signal(Some(2_u64));
        view()
            .child(dynamic(move || {
                let id = busy.get();
                view()
                    .child(card_action_button(true, true, id.is_none(), id, 1))
                    .child(card_action_button(false, true, id.is_none(), id, 2).test_id("remote"))
            }))
            .child(action("next", true, move || busy.set(Some(1))))
            .child(action("done", true, move || busy.set(None)))
    }
    let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<RefreshPreview>());
    let mut app = nsh_testing::Headless::start(config).unwrap();
    let timeout = std::time::Duration::from_secs(2);
    app.wait_for("id:library-spinner-2").unwrap();
    assert!(app.press("id:remote").is_err());
    app.press("next").unwrap();
    app.wait_for("id:library-spinner-1").unwrap();
    app.wait_for_gone("id:library-spinner-2", timeout).unwrap();
    app.press("done").unwrap();
    app.wait_for_gone("id:library-spinner-1", timeout).unwrap();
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
