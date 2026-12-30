//! Lean native Migration & WebDAV panel wired directly to live `Files` and `backup::Bundle`.
use crate::ui::components::*;
use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::features::migration::locale::{tr, tr_static};
use clashlite::service::Message;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::future::Future;

struct NativeUi {
    remote: Signal<bool>,
    source_path: Signal<String>,
    include_prefs: Signal<bool>,
    include_dns: Signal<bool>,
    include_links: Signal<bool>,
    excluded_candidates: Signal<Vec<String>>,
    active_candidate: Signal<Option<String>>,
    loaded_fingerprint: RefCell<String>,
    dv_endpoint: Signal<String>,
    dv_user: Signal<String>,
    dv_password: Signal<String>,
    dv_remote: Signal<String>,
    dv_keep: Signal<String>,
    dv_loaded: Signal<bool>,
    dv_saved_rev: Cell<u64>,
    confirm_apply: Signal<bool>,
    confirm_undo: Signal<bool>,
    confirm_discard: Signal<bool>,
    confirm_remove: Signal<bool>,
    confirm_restore: Signal<String>,
    seq: Cell<u64>,
}

thread_local! {
    static UI: RefCell<Option<NativeUi>> = const { RefCell::new(None) };
}

fn with_ui<R>(f: impl FnOnce(&NativeUi) -> R) -> R {
    UI.with(|cell| {
        if cell.borrow().is_none() {
            let created = Owner::detached().run(|| NativeUi {
                remote: signal(false),
                source_path: signal(String::new()),
                include_prefs: signal(true),
                include_dns: signal(true),
                include_links: signal(false),
                excluded_candidates: signal(Vec::new()),
                active_candidate: signal(None),
                loaded_fingerprint: RefCell::new(String::new()),
                dv_endpoint: signal(String::new()),
                dv_user: signal(String::new()),
                dv_password: signal(String::new()),
                dv_remote: signal("clash-lite".to_owned()),
                dv_keep: signal("10".to_owned()),
                dv_loaded: signal(false),
                dv_saved_rev: Cell::new(0),
                confirm_apply: signal(false),
                confirm_undo: signal(false),
                confirm_discard: signal(false),
                confirm_remove: signal(false),
                confirm_restore: signal(String::new()),
                seq: Cell::new(0),
            });
            *cell.borrow_mut() = Some(created);
        }
        f(cell.borrow().as_ref().expect("migration native ui"))
    })
}

fn send(rev: u64, action_name: &str, payload: Value) {
    let seq = with_ui(|ui| {
        let next = ui.seq.get().wrapping_add(1);
        ui.seq.set(next);
        next
    });
    let env = RequestEnvelope::new(format!("migration-ui-{rev}-{seq}"), None, rev);
    clashlite::session::send(Message::Feature(FeatureCommand::new(
        "migration",
        action_name,
        env,
        payload,
    )));
}

fn run_dialog(fut: impl Future<Output = ()> + 'static) {
    Owner::detached().run(move || {
        spawn(fut);
    });
}

fn heading_text(s: impl Into<String>) -> AnyElement {
    text(s.into())
        .font_weight(crate::ui::components::weight_semibold())
        .text_size(px(TEXT_TITLE))
        .into_element()
}

fn label(s: impl Into<String>) -> AnyElement {
    text(s.into())
        .text_size(px(TEXT_CAPTION))
        .text_color(muted())
        .into_element()
}

pub(crate) fn panel(warn: impl Fn(&str) + Copy + 'static) -> AnyElement {
    panel_for(cfg!(target_os = "android"), warn)
}

fn panel_for(files_only: bool, warn: impl Fn(&str) + Copy + 'static) -> AnyElement {
    dynamic(move || content(with_ui(|ui| ui.remote), files_only, warn)).into_element()
}

fn picked(
    result: Result<Option<std::path::PathBuf>, String>,
    warn: impl FnOnce(&str),
    scan: impl FnOnce(String),
) {
    match result {
        Ok(Some(path)) => scan(path.to_string_lossy().into_owned()),
        Ok(None) => {}
        Err(reason) => warn(&reason),
    }
}

fn content(
    remote: Signal<bool>,
    files_only: bool,
    warn: impl Fn(&str) + Copy + 'static,
) -> AnyElement {
    let snap = clashlite::features::migration::snapshot();
    let rev = snap["revision"].as_u64().unwrap_or(0);
    let busy = snap["busy"].as_bool().unwrap_or(false) || clashlite::session::status().library.busy;

    if let Some(d) = snap["webdav"].as_object() {
        with_ui(|ui| {
            if !ui.dv_loaded.get_untracked() {
                ui.dv_endpoint.set(
                    d.get("endpoint")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                );
                ui.dv_user.set(
                    d.get("username")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                );
                ui.dv_remote.set(
                    d.get("remote")
                        .and_then(Value::as_str)
                        .unwrap_or("clash-lite")
                        .to_owned(),
                );
                ui.dv_keep.set(
                    d.get("keep")
                        .and_then(Value::as_u64)
                        .unwrap_or(10)
                        .to_string(),
                );
                ui.dv_loaded.set(true);
            }
        });
    }
    // A failed save keeps the revision unchanged, so the password draft stays
    // available for correction. Only a confirmed persisted save clears it.
    let saved_rev = snap["webdav_saved_rev"].as_u64().unwrap_or(0);
    with_ui(|ui| {
        if saved_rev > ui.dv_saved_rev.get() {
            ui.dv_saved_rev.set(saved_rev);
            ui.dv_password.set(String::new());
            ui.confirm_remove.set(false);
            ui.confirm_restore.set(String::new());
        }
    });

    let mut root = view().flex_col().gap_4().w_full().child(sliding_segmented(
        "migration-tabs",
        vec![
            SegmentSpec::new(tr_static("ui.heading"), !remote.get(), true, move || {
                remote.set(false)
            }),
            SegmentSpec::new(
                tr_static("ui.webdav_title"),
                remote.get(),
                true,
                move || remote.set(true),
            ),
        ],
    ));

    // Feedback banner (notice / error)
    if let Some(err) = snap["error"].as_str().filter(|s| !s.is_empty()) {
        root = root.child(card(
            view().child(
                text(err.to_owned())
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color()),
            ),
        ));
    } else if let Some(msg) = snap["notice"].as_str().filter(|s| !s.is_empty()) {
        root = root.child(card(view().child(label(msg))));
    }

    // 1. Source import (Verge Rev / FlClash / Clash Lite backup / YAML / ZIP -> live Files + Catalog)
    if !remote.get() {
        let (src_sig, prefs_sig, dns_sig, confirm_sig, excluded_sig, active_sig) = with_ui(|ui| {
            (
                ui.source_path,
                ui.include_prefs,
                ui.include_dns,
                ui.confirm_apply,
                ui.excluded_candidates,
                ui.active_candidate,
            )
        });
        let source_fp = snap["source"]["fingerprint"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        with_ui(|ui| {
            let mut last = ui.loaded_fingerprint.borrow_mut();
            if *last != source_fp {
                *last = source_fp.clone();
                ui.excluded_candidates.set(Vec::new());
                ui.active_candidate.set(None);
                ui.confirm_apply.set(false);
            }
        });
        let scan = move |path: String| {
            src_sig.set(path.clone());
            confirm_sig.set(false);
            send(rev, "scan", json!({"path": path}));
        };
        let mut imp = view()
            .flex_col()
            .gap_3()
            .child(label(tr(if files_only {
                "ui.file_intro"
            } else {
                "ui.intro"
            })))
            .when(!files_only, |v| {
                v.child(field(src_sig, tr_static("ui.path_hint")))
            })
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(primary_action(&tr("ui.pick_source"), !busy, move || {
                        run_dialog(async move {
                            picked(crate::ui::platform_io::open_file(None).await, warn, scan);
                        });
                    }))
                    .when(!files_only, |v| {
                        v.child(action(&tr("ui.pick_source_folder"), !busy, move || {
                            run_dialog(async move {
                                picked(crate::ui::platform_io::open_folder(None).await, warn, scan);
                            });
                        }))
                        .child(dynamic(move || {
                            action(
                                &tr("ui.load"),
                                !busy && !src_sig.get().trim().is_empty(),
                                move || {
                                    confirm_sig.set(false);
                                    send(
                                        rev,
                                        "scan",
                                        json!({"path": src_sig.get_untracked().trim()}),
                                    );
                                },
                            )
                        }))
                    })
                    .child(action(&tr("ui.clear_plan"), !busy, move || {
                        src_sig.set(String::new());
                        confirm_sig.set(false);
                        send(rev, "clear", json!({}));
                    })),
            );

        if let Some(head) = snap["source"].as_object() {
            let fmt = head.get("format").and_then(Value::as_str).unwrap_or("");
            let valid_count = snap["valid_count"].as_u64().unwrap_or(0);
            let invalid_count = snap["invalid_count"].as_u64().unwrap_or(0);
            imp = imp.child(label(format!("{fmt} · +{valid_count} / !{invalid_count}")));
            let excluded = excluded_sig.get();
            let chosen_active = active_sig.get();
            let mut valid_stables: Vec<String> = Vec::new();
            let mut selected_stables: Vec<String> = Vec::new();
            let mut source_active_count = 0usize;
            if let Some(list) = snap["profiles"].as_array() {
                for item in list {
                    let ok = item["valid"].as_bool().unwrap_or(false);
                    if !ok {
                        continue;
                    }
                    let stable = item["stable"].as_str().unwrap_or("").to_owned();
                    valid_stables.push(stable.clone());
                    let is_excluded = excluded.iter().any(|e| e == &stable);
                    if !is_excluded {
                        selected_stables.push(stable);
                        if item["active"].as_bool().unwrap_or(false) {
                            source_active_count += 1;
                        }
                    }
                }
                for item in list.iter().take(20) {
                    let name = item["name"].as_str().unwrap_or("");
                    let stable = item["stable"].as_str().unwrap_or("").to_owned();
                    let ok = item["valid"].as_bool().unwrap_or(false);
                    let src_active = item["active"].as_bool().unwrap_or(false);
                    if !ok {
                        imp = imp.child(label(format!("[SKIP] {name}")));
                        continue;
                    }
                    let included = !excluded.iter().any(|e| e == &stable);
                    let is_active = match chosen_active.as_deref() {
                        Some("") => false,
                        Some(c) => included && c == stable,
                        None => included && src_active,
                    };
                    let stable_toggle = stable.clone();
                    let stable_active = stable.clone();
                    let row = view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(compact(
                            &if included {
                                tr("ui.include_item")
                            } else {
                                tr("ui.skip_item")
                            },
                            !busy,
                            move || {
                                confirm_sig.set(false);
                                let mut next = excluded_sig.get_untracked();
                                if let Some(pos) = next.iter().position(|e| e == &stable_toggle) {
                                    next.remove(pos);
                                } else {
                                    next.push(stable_toggle.clone());
                                    if active_sig.get_untracked().as_deref()
                                        == Some(stable_toggle.as_str())
                                    {
                                        active_sig.set(Some(String::new()));
                                    }
                                }
                                excluded_sig.set(next);
                            },
                        ))
                        .child(label(if is_active {
                            format!("{name} · {}", tr("ui.active_tag"))
                        } else {
                            name.to_owned()
                        }))
                        .when(
                            included && (source_active_count > 1 || chosen_active.is_some()),
                            |v| {
                                v.child(compact(
                                    &if is_active {
                                        tr("ui.active_tag")
                                    } else {
                                        tr("ui.select_active")
                                    },
                                    !busy && !is_active,
                                    move || {
                                        confirm_sig.set(false);
                                        active_sig.set(Some(stable_active.clone()));
                                    },
                                ))
                            },
                        );
                    imp = imp.child(row);
                }
            }
            if source_active_count > 1 || chosen_active.is_some() {
                let none_selected = chosen_active.as_deref() == Some("");
                imp = imp.child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .when(source_active_count > 1 && chosen_active.is_none(), |v| {
                            v.child(
                                text(tr("diag.multiple_active"))
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(warn_color()),
                            )
                        })
                        .child(compact(
                            &tr("ui.active_none"),
                            !busy && !none_selected,
                            move || {
                                confirm_sig.set(false);
                                active_sig.set(Some(String::new()));
                            },
                        )),
                );
            }
            let selected_param: Option<Vec<String>> = if excluded.is_empty() {
                None
            } else {
                let mut sorted = selected_stables.clone();
                sorted.sort();
                sorted.dedup();
                Some(sorted)
            };
            let active_param = chosen_active.clone();
            if snap["has_prefs"].as_bool().unwrap_or(false) {
                imp = imp.child(setting_switch(
                    tr_static("item.prefs"),
                    prefs_sig.get(),
                    !busy,
                    move || {
                        confirm_sig.set(false);
                        prefs_sig.set(!prefs_sig.get_untracked());
                    },
                ));
            }
            if snap["has_dns"].as_bool().unwrap_or(false) {
                imp = imp.child(setting_switch(
                    tr_static("item.dns"),
                    dns_sig.get(),
                    !busy,
                    move || {
                        confirm_sig.set(false);
                        dns_sig.set(!dns_sig.get_untracked());
                    },
                ));
            }
            let matches_source =
                snap["source_path"].as_str() == Some(src_sig.get_untracked().as_str());
            let selected_for_preview = selected_param.clone();
            let active_for_preview = active_param.clone();
            imp = imp.child(primary_action(
                &tr("ui.preview"),
                !busy && matches_source,
                move || {
                    confirm_sig.set(false);
                    let mut payload = json!({
                        "include_prefs": prefs_sig.get_untracked(),
                        "include_dns": dns_sig.get_untracked(),
                    });
                    if let Some(sel) = &selected_for_preview {
                        payload["selected_candidates"] = json!(sel);
                    }
                    if let Some(act) = &active_for_preview {
                        payload["active_candidate"] = json!(act);
                    }
                    send(rev, "preview_native", payload);
                },
            ));
            if let Some(plan) = snap["plan"].as_object() {
                let plan_selected: Option<Vec<String>> = plan
                    .get("selected_candidates")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    });
                let plan_active = plan
                    .get("active_candidate")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let matches_flags = plan["include_prefs"].as_bool()
                    == Some(prefs_sig.get_untracked())
                    && plan["include_dns"].as_bool() == Some(dns_sig.get_untracked())
                    && plan_selected == selected_param
                    && plan_active == active_param;
                if !matches_flags || !matches_source {
                    imp = imp.child(label(tr("ui.plan_stale")));
                } else {
                    let token = plan["token"].as_u64().unwrap_or(0);
                    let summary = &plan["summary"];
                    let mut review = view()
                        .flex_col()
                        .gap_2()
                        .child(heading_text(tr("ui.plan_title")))
                        .child(label(tr("ui.plan_profiles").replace(
                            "{n}",
                            &summary["profiles"].as_u64().unwrap_or(0).to_string(),
                        )))
                        .child(label(tr("ui.plan_active").replace(
                            "{n}",
                            &summary["active_profiles"].as_u64().unwrap_or(0).to_string(),
                        )));
                    let skipped = summary["skipped_invalid"].as_u64().unwrap_or(0);
                    if skipped > 0 {
                        review = review.child(label(
                            tr("ui.plan_skipped").replace("{n}", &skipped.to_string()),
                        ));
                    }
                    let same_name = summary["same_name"].as_u64().unwrap_or(0);
                    if same_name > 0 {
                        review = review.child(label(
                            tr("ui.plan_same_name").replace("{n}", &same_name.to_string()),
                        ));
                    }
                    let duplicate_names = summary["duplicate_names"].as_u64().unwrap_or(0);
                    if duplicate_names > 0 {
                        review = review.child(
                            text(tr("ui.plan_duplicate_names"))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(warn_color()),
                        );
                    }
                    if summary["active_conflict"].as_bool() == Some(true) {
                        review = review.child(
                            text(tr("ui.plan_active_conflict"))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(warn_color()),
                        );
                    }
                    if let Some(keys) = summary["prefs_changed_keys"].as_array()
                        && !keys.is_empty()
                    {
                        let names = keys
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ");
                        review = review
                            .child(label(tr("ui.plan_prefs_changed").replace("{keys}", &names)));
                    }
                    if summary["dns_changed"].as_bool() == Some(true) {
                        review = review.child(label(tr("ui.plan_dns_changed")));
                    }
                    review = review.child(setting_switch(
                        tr_static("ui.confirm_check"),
                        confirm_sig.get(),
                        !busy,
                        move || confirm_sig.set(!confirm_sig.get_untracked()),
                    ));
                    let can_apply = !busy && confirm_sig.get() && duplicate_names == 0;
                    let selected_for_apply = selected_param.clone();
                    let active_for_apply = active_param.clone();
                    review = review.child(primary_action(&tr("ui.apply"), can_apply, move || {
                        confirm_sig.set(false);
                        let mut payload = json!({
                            "token": token,
                            "confirm": true,
                            "include_prefs": prefs_sig.get_untracked(),
                            "include_dns": dns_sig.get_untracked(),
                        });
                        if let Some(sel) = &selected_for_apply {
                            payload["selected_candidates"] = json!(sel);
                        }
                        if let Some(act) = &active_for_apply {
                            payload["active_candidate"] = json!(act);
                        }
                        send(rev, "apply_native", payload);
                    }));
                    imp = imp.child(card(review));
                }
            }
        }
        root = root.child(card(imp));
        if let Some(undo) = snap["undo"].as_object() {
            let undo_id = undo["id"].as_u64().unwrap_or(0);
            let (undo_confirm, discard_confirm) =
                with_ui(|ui| (ui.confirm_undo, ui.confirm_discard));
            let mut points = view()
                .flex_col()
                .gap_2()
                .child(heading_text(tr("ui.restore_points_title")))
                .child(label(tr("ui.last_apply")));
            if undo["interrupted"].as_bool() == Some(true) {
                points = points.child(label(tr("ui.undo_interrupted")));
            }
            points = points
                .child(setting_switch(
                    tr_static("ui.undo_confirm"),
                    undo_confirm.get(),
                    !busy,
                    move || undo_confirm.set(!undo_confirm.get_untracked()),
                ))
                .child(primary_action(
                    &tr("ui.undo"),
                    !busy && undo_confirm.get(),
                    move || {
                        undo_confirm.set(false);
                        send(rev, "undo_native", json!({"id": undo_id}));
                    },
                ))
                .child(setting_switch(
                    tr_static("ui.discard_confirm"),
                    discard_confirm.get(),
                    !busy,
                    move || discard_confirm.set(!discard_confirm.get_untracked()),
                ))
                .child(danger_action(
                    &tr("ui.discard_restore_point"),
                    !busy && discard_confirm.get(),
                    move || {
                        discard_confirm.set(false);
                        send(rev, "discard_undo", json!({"id": undo_id}));
                    },
                ));
            root = root.child(card(points));
        }
        return root.into_element();
    }

    // 2. WebDAV direct backup & restore against live Files
    let (ep, user, pass, rem, keep, links_sig, confirm_remove, confirm_restore) = with_ui(|ui| {
        (
            ui.dv_endpoint,
            ui.dv_user,
            ui.dv_password,
            ui.dv_remote,
            ui.dv_keep,
            ui.include_links,
            ui.confirm_remove,
            ui.confirm_restore,
        )
    });
    let has_dav = snap["webdav"].is_object();
    let has_password = snap["webdav"]["has_password"].as_bool() == Some(true);
    let mut dav = view()
        .flex_col()
        .gap_3()
        .child(heading_text(tr("ui.webdav_title")))
        .child(label(tr("ui.remote_hint")))
        .child(label(tr("ui.webdav_endpoint")))
        .child(field(ep, "https://example.invalid/dav"))
        .child(label(tr("ui.webdav_user")))
        .child(field(user, tr_static("ui.placeholder_user")))
        .child(label(tr("ui.webdav_password")))
        .child(label(if has_password {
            tr("ui.webdav_password_saved")
        } else {
            tr("ui.webdav_password_none")
        }))
        .child(masked_field(pass, tr_static("ui.placeholder_password")))
        .child(label(tr("ui.webdav_remote")))
        .child(field(rem, "clash-lite"))
        .child(label(tr("ui.webdav_keep")))
        .child(field(keep, "10"))
        .child(setting_switch(
            tr_static("ui.export_links"),
            links_sig.get(),
            !busy,
            move || links_sig.set(!links_sig.get_untracked()),
        ));
    let mut buttons = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .child(primary_action(&tr("ui.webdav_save"), !busy, move || {
            let k = keep.get_untracked().trim().parse::<u64>().unwrap_or(10);
            send(
                rev,
                "webdav_save",
                json!({
                    "endpoint": ep.get_untracked(),
                    "username": user.get_untracked(),
                    "password": pass.get_untracked(),
                    "remote": rem.get_untracked(),
                    "keep": k,
                }),
            );
        }))
        .child(action(
            &tr("ui.webdav_test"),
            !busy && has_dav && has_password,
            move || {
                send(rev, "webdav_test", json!({}));
            },
        ))
        .child(action(
            &tr("ui.webdav_backup"),
            !busy && has_dav && has_password,
            move || {
                send(
                    rev,
                    "webdav_upload",
                    json!({"include_links": links_sig.get_untracked()}),
                );
            },
        ))
        .child(action(
            &tr("ui.webdav_list"),
            !busy && has_dav && has_password,
            move || {
                send(rev, "webdav_list", json!({}));
            },
        ))
        .child(action(
            &tr("ui.webdav_clear_password"),
            !busy && has_password,
            move || {
                confirm_remove.set(false);
                send(rev, "webdav_forget_password", json!({}));
            },
        ));
    if confirm_remove.get() && has_dav {
        buttons = buttons
            .child(label(tr("ui.webdav_remove_confirm")))
            .child(action(&tr("ui.cancel_action"), true, move || {
                confirm_remove.set(false);
            }))
            .child(danger_action(
                &tr("ui.webdav_remove_do"),
                !busy,
                move || {
                    confirm_remove.set(false);
                    send(rev, "webdav_clear", json!({}));
                },
            ));
    } else {
        buttons = buttons.child(danger_action(
            &tr("ui.webdav_remove"),
            !busy && has_dav,
            move || confirm_remove.set(true),
        ));
    }
    dav = dav.child(buttons);

    if let Some(versions) = snap["webdav_versions"].as_array() {
        for v in versions.iter().take(15) {
            let name = v["name"].as_str().unwrap_or("").to_owned();
            if name.is_empty() {
                continue;
            }
            let n2 = name.clone();
            let pick = name.clone();
            let pending = confirm_restore.get() == name;
            let mut row = view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(label(name));
            if pending {
                row = row
                    .child(label(tr("ui.webdav_restore_confirm")))
                    .child(action(&tr("ui.cancel_action"), true, move || {
                        confirm_restore.set(String::new());
                    }))
                    .child(action(&tr("ui.webdav_restore_do"), !busy, move || {
                        confirm_restore.set(String::new());
                        send(
                            rev,
                            "webdav_restore",
                            json!({"name": n2.clone(), "confirm": true}),
                        );
                    }));
            } else {
                row = row.child(action(&tr("ui.webdav_restore"), !busy, move || {
                    confirm_restore.set(pick.clone())
                }));
            }
            dav = dav.child(row);
        }
    }
    root = root.child(card(dav));
    root.into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[component]
    fn MigrationPreview() -> impl IntoElement {
        panel_for(false, |_| {})
    }
    #[test]
    fn import_and_webdav_are_separate() {
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(840.), px(720.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MigrationPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(&tr("ui.pick_source")).unwrap();
        assert!(!app.shows(&tr("ui.webdav_endpoint")));
        app.press(&tr("ui.webdav_title")).unwrap();
        app.wait_for(&tr("ui.webdav_endpoint")).unwrap();
        assert!(!app.shows(&tr("ui.pick_source")));
        app.press(&tr("ui.heading")).unwrap();
        app.wait_for(&tr("ui.pick_source")).unwrap();
    }

    #[component]
    fn MobileMigration() -> impl IntoElement {
        panel_for(true, |_| {})
    }

    #[test]
    fn mobile_migration_only_offers_files_and_preserves_preview_on_cancel() {
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(360.), px(800.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MobileMigration>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(&tr("ui.pick_source")).unwrap();
        assert!(app.shows(&tr("ui.file_intro")));
        for key in [
            "ui.pick_source_folder",
            "ui.path_hint",
            "ui.load",
            "ui.intro",
        ] {
            assert!(!app.shows(&tr(key)), "{key}");
        }
        let mut previous = "old.zip".to_owned();
        let mut error = String::new();
        for result in [Ok(None), Err("timeout".into()), Ok(Some("new.yaml".into()))] {
            let cancelled = matches!(result, Ok(None));
            let failed = result.is_err();
            picked(result, |s| error = s.to_owned(), |path| previous = path);
            if cancelled || failed {
                assert_eq!(previous, "old.zip");
                assert_eq!(error, if cancelled { "" } else { "timeout" });
            }
        }
        assert_eq!(previous, "new.yaml");
    }
}
