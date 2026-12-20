//! Migration workbench. It reads the module snapshot and sends typed intents; it never writes backend state.
use crate::features::common::{FeatureCommand, RequestEnvelope};
use crate::features::migration::locale::tr;
use crate::service::Message;
use crate::ui::components::*;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;

struct Ui {
    chosen_source: Signal<String>,
    chosen_target: Signal<String>,
    export_links: Signal<bool>,
    confirm_apply: Signal<bool>,
    last_digest: Signal<String>,
    dv_endpoint: Signal<String>,
    dv_user: Signal<String>,
    dv_password: Signal<String>,
    dv_remote: Signal<String>,
    dv_keep: Signal<String>,
    dv_loaded: Signal<bool>,
    dv_confirm_cleanup: Signal<bool>,
    seq: Cell<u64>,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static HINTS: RefCell<HashMap<(String, String), &'static str>> = RefCell::new(HashMap::new());
}

fn init_ui() -> Ui {
    Owner::detached().run(|| Ui {
        chosen_source: signal(String::new()),
        chosen_target: signal(String::new()),
        export_links: signal(false),
        confirm_apply: signal(false),
        last_digest: signal(String::new()),
        dv_endpoint: signal(String::new()),
        dv_user: signal(String::new()),
        dv_password: signal(String::new()),
        dv_remote: signal("clash-lite".to_string()),
        dv_keep: signal("10".to_string()),
        dv_loaded: signal(false),
        dv_confirm_cleanup: signal(false),
        seq: Cell::new(0),
    })
}

fn with_ui<R>(f: impl FnOnce(&Ui) -> R) -> R {
    UI.with(|cell| {
        if cell.borrow().is_none() {
            let created = init_ui();
            *cell.borrow_mut() = Some(created);
        }
        f(cell.borrow().as_ref().expect("migration ui"))
    })
}

/// Localized placeholder text that must outlive a widget rebuild. Cached per language and key.
fn hint(key: &str) -> &'static str {
    let locale = crate::i18n::current_tag().to_string();
    HINTS.with(|cache| {
        if let Some(found) = cache.borrow().get(&(locale.clone(), key.to_string())) {
            return *found;
        }
        let leaked: &'static str = Box::leak(tr(key).into_boxed_str());
        cache.borrow_mut().insert((locale, key.to_string()), leaked);
        leaked
    })
}

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}
fn b(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}
fn u(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}
fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Send one typed intent. The backend owns all state and mutations; the panel only reads snapshots.
/// Pure intent construction, kept separate so the UI contract is unit-testable.
fn intent_command(revision: u64, seq: u64, action: &str, payload: Value) -> FeatureCommand {
    let request_id = format!("migration-ui-{revision}-{seq}");
    let envelope = RequestEnvelope::new(request_id, None, revision);
    FeatureCommand::new("migration", action, envelope, payload)
}

fn send(revision: u64, action: &str, payload: Value) {
    let seq = with_ui(|ui| {
        let next = ui.seq.get().wrapping_add(1);
        ui.seq.set(next);
        next
    });
    crate::session::send(Message::Feature(intent_command(
        revision, seq, action, payload,
    )));
}

fn spawn_detached(task: impl Future<Output = ()> + 'static) {
    Owner::detached().run(|| {
        spawn(task);
    });
}

fn pick_source_file() {
    let title = tr("ui.pick_source_title");
    spawn_detached(async move {
        if let Ok(Some(path)) = file_dialog()
            .title(title)
            .filter(FileFilter::new("JSON", ["json"]))
            .open_file()
            .await
        {
            with_ui(|ui| ui.chosen_source.set(path.to_string_lossy().into_owned()));
            crate::session::poke();
        }
    });
}

fn pick_source_folder() {
    let title = tr("ui.pick_source_folder_title");
    spawn_detached(async move {
        if let Ok(Some(path)) = file_dialog().title(title).open_folder().await {
            with_ui(|ui| ui.chosen_source.set(path.to_string_lossy().into_owned()));
            crate::session::poke();
        }
    });
}

fn pick_target(open: bool) {
    let title = tr(if open {
        "ui.pick_target_title"
    } else {
        "ui.new_target_title"
    });
    spawn_detached(async move {
        let dialog = file_dialog()
            .title(title)
            .file_name("migration-target.json")
            .filter(FileFilter::new("JSON", ["json"]));
        let picked = if open {
            dialog.open_file().await
        } else {
            dialog.save_file().await
        };
        if let Ok(Some(path)) = picked {
            with_ui(|ui| ui.chosen_target.set(path.to_string_lossy().into_owned()));
            crate::session::poke();
        }
    });
}

fn export_with_dialog(revision: u64) {
    let title = tr("ui.pick_export_title");
    let links = with_ui(|ui| ui.export_links.get());
    spawn_detached(async move {
        let name = "clash-lite-backup.json".to_string();
        let dialog = file_dialog()
            .title(title)
            .file_name(name)
            .filter(FileFilter::new("JSON", ["json"]));
        if let Ok(Some(mut path)) = dialog.save_file().await {
            if path.extension().is_none() {
                path.set_extension("json");
            }
            send(
                revision,
                "export",
                json!({"output": path.to_string_lossy(), "links": links}),
            );
        }
    });
}

pub(crate) fn panel() -> AnyElement {
    let snap = crate::features::migration::snapshot();
    let rev = u(&snap, "revision");
    let busy = b(&snap, "busy");
    let job = snap.get("job").cloned().unwrap_or(Value::Null);
    let plan = snap.get("plan").cloned().unwrap_or(Value::Null);
    let source = snap.get("source").cloned().unwrap_or(Value::Null);
    let webdav = snap.get("webdav").cloned().unwrap_or(Value::Null);
    let last_error = snap.get("last_error").cloned().unwrap_or(Value::Null);
    let last_notice = s(&snap, "last_notice");
    let last_result = snap.get("last_result").cloned().unwrap_or(Value::Null);
    let sources = arr(&snap, "sources").to_vec();
    let restore_points = arr(&snap, "restore_points").to_vec();
    let target_path = s(&snap, "target_path");

    let chosen_source = with_ui(|ui| ui.chosen_source.get());
    let chosen_target = with_ui(|ui| ui.chosen_target.get());
    let export_links = with_ui(|ui| ui.export_links.get());
    let confirm_apply = with_ui(|ui| ui.confirm_apply.get());
    let dv_endpoint_sig = with_ui(|ui| ui.dv_endpoint);
    let dv_user_sig = with_ui(|ui| ui.dv_user);
    let dv_password_sig = with_ui(|ui| ui.dv_password);
    let dv_remote_sig = with_ui(|ui| ui.dv_remote);
    let dv_keep_sig = with_ui(|ui| ui.dv_keep);
    let confirm_cleanup = with_ui(|ui| ui.dv_confirm_cleanup.get());

    if b(&webdav, "configured") && !with_ui(|ui| ui.dv_loaded.get_untracked()) {
        let endpoint = s(&webdav, "endpoint");
        let username = s(&webdav, "username");
        let remote = s(&webdav, "remote");
        let keep = u(&webdav, "keep").to_string();
        with_ui(|ui| {
            ui.dv_endpoint.set(endpoint);
            ui.dv_user.set(username);
            ui.dv_remote.set(remote);
            ui.dv_keep.set(keep);
            ui.dv_loaded.set(true);
        });
    }
    let dv_endpoint = with_ui(|ui| ui.dv_endpoint.get());
    let dv_user = with_ui(|ui| ui.dv_user.get());
    let dv_password = with_ui(|ui| ui.dv_password.get());
    let dv_remote = with_ui(|ui| ui.dv_remote.get());
    let dv_keep = with_ui(|ui| ui.dv_keep.get());

    if plan.is_object() {
        let digest = s(&plan, "digest");
        if with_ui(|ui| ui.last_digest.get_untracked()) != digest {
            with_ui(|ui| {
                ui.last_digest.set(digest.clone());
                ui.confirm_apply.set(false);
            });
        }
    }

    let mut root = view().flex_col().w_full().items_stretch().gap_3();
    root = root.child(
        text(tr("ui.heading"))
            .text_size(px(20.0))
            .text_color(rgb(ink())),
    );
    root = root.child(
        text(tr("ui.intro"))
            .text_size(px(12.0))
            .text_color(rgb(muted())),
    );

    // Running task: phase, stage, counts, cancel.
    if busy {
        let phase = s(&job, "phase");
        let stage = s(&job, "stage");
        let done = u(&job, "done");
        let total = u(&job, "total");
        let cancel_requested = b(&job, "cancel_requested");
        let mut column = view()
            .flex_col()
            .gap_2()
            .child(
                text(format!(
                    "{} · {stage} · {done}/{total}",
                    tr(&format!("state.{phase}"))
                ))
                .text_color(rgb(ink())),
            )
            .child(
                text(tr("ui.busy_hint"))
                    .text_size(px(12.0))
                    .text_color(rgb(muted())),
            );
        if b(&job, "cancellable") {
            let label = if cancel_requested {
                tr("ui.cancelling")
            } else {
                tr("ui.cancel")
            };
            column = column.child(action(&label, !cancel_requested, move || {
                send(rev, "cancel", json!({}))
            }));
        }
        root = root.child(card(column));
    }

    if last_error.is_object() {
        let code = s(&last_error, "code");
        let message = s(&last_error, "message");
        root = root.child(card(
            view()
                .flex_col()
                .gap_2()
                .child(text(tr("ui.error_title")).text_color(rgb(warn_color())))
                .child(text(message).text_color(rgb(ink())))
                .child(
                    text(format!("[{code}]"))
                        .text_size(px(11.0))
                        .text_color(rgb(muted())),
                )
                .child(action(&tr("ui.dismiss"), true, move || {
                    send(rev, "dismiss_error", json!({}))
                })),
        ));
    }
    if !last_notice.is_empty() {
        root = root.child(card(
            text(tr(&format!("notice.{last_notice}"))).text_color(rgb(ink())),
        ));
    }
    if last_result.is_object() {
        let mut shown = last_result.clone();
        if let Some(object) = shown.as_object_mut() {
            object.remove("doc");
        }
        root = root.child(card(
            view()
                .flex_col()
                .gap_1()
                .child(
                    text(tr("ui.last_result"))
                        .text_size(px(12.0))
                        .text_color(rgb(muted())),
                )
                .child(
                    text(shown.to_string())
                        .text_size(px(11.0))
                        .text_color(rgb(muted())),
                ),
        ));
    }

    // Source and target selection.
    let mut source_column = view()
        .flex_col()
        .gap_2()
        .child(text(tr("ui.source_title")).text_color(rgb(ink())));
    source_column = source_column
        .child(
            text(format!(
                "{}: {}",
                tr("ui.source_path"),
                s(&snap, "source_path")
            ))
            .text_size(px(12.0))
            .text_color(rgb(muted())),
        )
        .child(
            text(format!("{}: {target_path}", tr("ui.target_path")))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        );
    if !chosen_source.is_empty() {
        source_column = source_column.child(
            text(format!("{}: {chosen_source}", tr("ui.chosen_source"))).text_size(px(12.0)),
        );
    }
    if !chosen_target.is_empty() {
        source_column = source_column.child(
            text(format!("{}: {chosen_target}", tr("ui.chosen_target"))).text_size(px(12.0)),
        );
    }
    source_column = source_column.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(action(&tr("ui.pick_source"), !busy, pick_source_file))
            .child(action(
                &tr("ui.pick_source_folder"),
                !busy,
                pick_source_folder,
            ))
            .child(action(&tr("ui.pick_target"), !busy, || pick_target(true)))
            .child(action(&tr("ui.new_target"), !busy, || pick_target(false))),
    );
    source_column = source_column.child(primary_action(
        &tr("ui.load"),
        !busy && !chosen_source.is_empty(),
        {
            let chosen_source = chosen_source.clone();
            let chosen_target = chosen_target.clone();
            move || {
                let mut payload = json!({"source": chosen_source});
                if !chosen_target.is_empty() {
                    payload["target"] = Value::String(chosen_target.clone());
                }
                send(rev, "load", payload);
            }
        },
    ));
    root = root.child(card(source_column));

    if source.is_object() {
        let mut info = view().flex_col().gap_1().child(
            text(format!(
                "{} {} · {}",
                s(&source, "format"),
                s(&source, "version"),
                s(&source, "label")
            ))
            .text_color(rgb(ink())),
        );
        info = info.child(
            text(format!(
                "{}: {} · {}: {} · {}: {} · {}: {}",
                tr("ui.sources"),
                u(&snap, "source_count"),
                tr("ui.unread"),
                u(&snap, "unread_count"),
                tr("ui.has_prefs"),
                b(&source, "has_prefs"),
                tr("ui.tun"),
                b(&source, "tun_detected")
            ))
            .text_size(px(12.0))
            .text_color(rgb(muted())),
        );
        for note in arr(&source, "notes") {
            info = info.child(
                text(note.as_str().unwrap_or("").to_string())
                    .text_size(px(12.0))
                    .text_color(rgb(warn_color())),
            );
        }
        for candidate in &sources {
            let name = s(candidate, "name");
            if name.is_empty() {
                continue;
            }
            let mut line = name.clone();
            if b(candidate, "active") {
                line.push_str(" · ");
                line.push_str(&tr("ui.active"));
            }
            if let Some(link) = candidate.get("link").filter(|l| l.is_object())
                && b(link, "available")
            {
                line.push_str(" · ");
                line.push_str(&s(link, "host"));
            }
            if let Some(interval) = candidate.get("interval").and_then(Value::as_u64) {
                line.push_str(&format!(" · {interval}"));
            }
            if let Some(invalid) = candidate.get("invalid").and_then(Value::as_str) {
                line.push_str(&format!(" · {}", tr(&format!("err.{invalid}"))));
            }
            for note in arr(candidate, "notes") {
                line.push_str(&format!(" · {}", note.as_str().unwrap_or("")));
            }
            info = info.child(text(line).text_size(px(11.0)).text_color(rgb(muted())));
        }
        root = root.child(card(info));
    }

    // Plan and conflict resolution.
    if plan.is_object() {
        let items = arr(&plan, "items");
        let digest = s(&plan, "digest");
        let mut plan_column = view().flex_col().gap_2().child(
            text(format!(
                "{} · {} {}",
                tr("ui.plan_title"),
                s(&plan, "source_label"),
                s(&plan, "target_name")
            ))
            .text_color(rgb(ink())),
        );
        if b(&plan, "stale") {
            plan_column =
                plan_column.child(text(tr("ui.plan_stale")).text_color(rgb(warn_color())));
        }
        for warning in arr(&plan, "warnings") {
            plan_column = plan_column.child(
                text(tr(&format!("warn.{}", warning.as_str().unwrap_or(""))))
                    .text_color(rgb(warn_color()))
                    .text_size(px(12.0)),
            );
        }
        plan_column = plan_column.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action(&tr("ui.select_all"), !busy, move || {
                    send(
                        rev,
                        "select",
                        json!({"selected": true, "scope": "selectable"}),
                    )
                }))
                .child(action(&tr("ui.select_none"), !busy, move || {
                    send(rev, "select", json!({"selected": false, "scope": "all"}))
                }))
                .child(action(&tr("ui.select_review"), !busy, move || {
                    send(rev, "select", json!({"selected": true, "scope": "review"}))
                })),
        );
        for item in items {
            let id = s(item, "id");
            let kind = s(item, "kind");
            let name = s(item, "name");
            let state = s(item, "state");
            let selected = b(item, "selected");
            let title_text = if kind == "profile" || name.is_empty() {
                if name.is_empty() {
                    tr(&format!("item.{kind}"))
                } else {
                    name.clone()
                }
            } else {
                format!("{name} · {}", tr(&format!("item.{kind}")))
            };
            let mut row = view().flex_col().gap_1().child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        text(format!("{title_text} · {}", tr(&format!("state.{state}"))))
                            .text_size(px(13.0))
                            .text_color(rgb(ink())),
                    )
                    .when(kind == "profile" && !busy, |r| {
                        let id = id.clone();
                        r.child(action(
                            &tr(if selected { "ui.unselect" } else { "ui.select" }),
                            true,
                            move || {
                                send(
                                    rev,
                                    "select",
                                    json!({"selected": !selected, "ids": [id.clone()]}),
                                )
                            },
                        ))
                    }),
            );
            let reason = s(item, "reason");
            if !reason.is_empty() {
                row = row.child(
                    text(tr(&format!("reason.{reason}")))
                        .text_size(px(12.0))
                        .text_color(rgb(warn_color())),
                );
            }
            for diagnostic in arr(item, "diagnostics") {
                let message = s(diagnostic, "message");
                row = row.child(
                    text(format!("• {message}"))
                        .text_size(px(12.0))
                        .text_color(rgb(muted())),
                );
            }
            let resolution = s(item, "resolution");
            let active_resolution = s(item, "active_resolution");
            let mut choices = view().flex_row().flex_wrap().gap_2();
            for decision in arr(item, "decisions") {
                let value = decision.as_str().unwrap_or("").to_string();
                let chosen = resolution == value;
                let id2 = id.clone();
                let value2 = value.clone();
                let label = format!(
                    "{} {}",
                    if chosen { "●" } else { "○" },
                    tr(&format!("decision.{value}"))
                );
                choices = choices.child(action(&label, !busy, move || {
                    send(
                        rev,
                        "resolve",
                        json!({"item_id": id2.clone(), "value": value2.clone()}),
                    )
                }));
            }
            for decision in arr(item, "active_choices") {
                let value = decision.as_str().unwrap_or("").to_string();
                let chosen = active_resolution == value;
                let id2 = id.clone();
                let value2 = value.clone();
                let label = format!(
                    "{} {}",
                    if chosen { "●" } else { "○" },
                    tr(&format!("decision.{value}"))
                );
                choices = choices.child(action(&label, !busy, move || {
                    send(
                        rev,
                        "resolve",
                        json!({"item_id": id2.clone(), "value": value2.clone()}),
                    )
                }));
            }
            row = row.child(choices);
            plan_column = plan_column.child(row);
        }
        let ready = b(&plan, "ready") && !busy && !items.is_empty();
        plan_column = plan_column.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .when(ready, |r| {
                    let digest = digest.clone();
                    r.child(action(&tr("ui.confirm_check"), true, move || {
                        let current = with_ui(|ui| ui.confirm_apply.get());
                        with_ui(|ui| ui.confirm_apply.set(!current));
                    }))
                    .child(primary_action(
                        &tr("ui.apply"),
                        confirm_apply && ready,
                        move || {
                            with_ui(|ui| ui.confirm_apply.set(false));
                            send(
                                rev,
                                "apply",
                                json!({"digest": digest.clone(), "confirm": true}),
                            );
                        },
                    ))
                })
                .child(action(&tr("ui.clear_plan"), !busy, move || {
                    send(rev, "clear_plan", json!({}))
                })),
        );
        if !ready && !busy {
            plan_column = plan_column.child(
                text(tr("ui.apply_blocked"))
                    .text_size(px(12.0))
                    .text_color(rgb(muted())),
            );
        }
        root = root.child(card(plan_column));
    }

    // History, undo latest apply, export.
    let mut history = view()
        .flex_col()
        .gap_2()
        .child(text(tr("ui.history_title")).text_color(rgb(ink())));
    let last_apply = snap.get("last_apply").cloned().unwrap_or(Value::Null);
    if last_apply.is_object() {
        history = history.child(
            text(format!(
                "{} · {} · {}",
                tr("ui.last_apply"),
                s(&last_apply, "restore_point"),
                s(&last_apply, "at")
            ))
            .text_size(px(12.0))
            .text_color(rgb(muted())),
        );
        history = history.child(action(&tr("ui.undo"), !busy, move || {
            send(rev, "undo", json!({}))
        }));
    }
    history = history
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action(
                    &format!(
                        "{} {}",
                        if export_links { "●" } else { "○" },
                        tr("ui.export_links")
                    ),
                    !busy,
                    move || {
                        let current = with_ui(|ui| ui.export_links.get());
                        with_ui(|ui| ui.export_links.set(!current));
                    },
                ))
                .child(primary_action(
                    &tr("ui.export"),
                    !busy && !target_path.is_empty(),
                    move || export_with_dialog(rev),
                )),
        )
        .child(
            text(tr("ui.export_hint"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        )
        .child(
            text(tr("ui.export_links_warning"))
                .text_size(px(11.0))
                .text_color(rgb(warn_color())),
        );
    root = root.child(card(history));

    let mut points = view()
        .flex_col()
        .gap_2()
        .child(text(tr("ui.restore_points_title")).text_color(rgb(ink())));
    if restore_points.is_empty() {
        points = points.child(
            text(tr("ui.no_restore_points"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        );
    }
    for point in &restore_points {
        let id = s(point, "id");
        let corrupt = b(point, "corrupt");
        let line = format!(
            "{} · {} · {} · {} {}",
            id,
            s(point, "kind"),
            s(point, "created"),
            u(point, "profiles"),
            tr("ui.profiles")
        );
        let id2 = id.clone();
        points = points.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(text(line).text_size(px(12.0)).text_color(rgb(ink())))
                .child(action(
                    &tr(if corrupt {
                        "ui.corrupt"
                    } else {
                        "ui.restore_point"
                    }),
                    !busy && !corrupt,
                    move || send(rev, "restore_point", json!({"id": id2.clone()})),
                )),
        );
    }
    root = root.child(card(points));

    // WebDAV connection, versions, backup and cleanup.
    let configured = b(&webdav, "configured");
    let versions = arr(&webdav, "versions").to_vec();
    let mut dav = view()
        .flex_col()
        .gap_2()
        .child(text(tr("ui.webdav_title")).text_color(rgb(ink())));
    dav = dav.child(
        text(tr("ui.webdav_hint"))
            .text_size(px(12.0))
            .text_color(rgb(muted())),
    );
    if configured {
        dav = dav.child(
            text(format!(
                "{}: {} · {}: {} · {}: {} · {}: {}",
                tr("ui.webdav_configured"),
                s(&webdav, "endpoint"),
                tr("ui.webdav_user"),
                s(&webdav, "username"),
                tr("ui.webdav_remote"),
                s(&webdav, "remote"),
                tr("ui.webdav_keep"),
                u(&webdav, "keep")
            ))
            .text_size(px(12.0))
            .text_color(rgb(muted())),
        );
    } else {
        dav = dav.child(
            text(tr("ui.webdav_not_configured"))
                .text_size(px(12.0))
                .text_color(rgb(warn_color())),
        );
    }
    dav = dav
        .child(
            text(tr("ui.webdav_endpoint"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        )
        .child(field(dv_endpoint_sig, hint("ui.placeholder_endpoint")))
        .child(
            text(tr("ui.webdav_user"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        )
        .child(field(dv_user_sig, hint("ui.placeholder_user")))
        .child(
            text(tr("ui.webdav_password"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        )
        .child(masked_field(
            dv_password_sig,
            hint("ui.placeholder_password"),
        ))
        .child(
            text(tr("ui.webdav_password_note"))
                .text_size(px(11.0))
                .text_color(rgb(muted())),
        )
        .child(
            text(tr("ui.webdav_remote"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        )
        .child(field(dv_remote_sig, hint("ui.placeholder_remote")))
        .child(
            text(tr("ui.webdav_keep"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        )
        .child(field(dv_keep_sig, "10"));
    let keep_number = dv_keep.trim().parse::<u64>().unwrap_or(10).clamp(1, 50);
    dav = dav.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(primary_action(
                &tr("ui.webdav_save"),
                !busy && !dv_endpoint.trim().is_empty(),
                {
                    let endpoint = dv_endpoint.clone();
                    let username = dv_user.clone();
                    let password = dv_password.clone();
                    let remote = dv_remote.clone();
                    move || {
                        let mut payload = json!({"endpoint": endpoint.trim(), "username": username, "remote": remote, "keep": keep_number});
                        if !password.is_empty() {
                            payload["password"] = Value::String(password.clone());
                        }
                        with_ui(|ui| ui.dv_password.set(String::new()));
                        send(rev, "webdav_config", payload);
                    }
                },
            ))
            .child(action(&tr("ui.webdav_test"), configured && !busy, move || send(rev, "webdav_test", json!({}))))
            .child(action(&tr("ui.webdav_list"), configured && !busy, move || send(rev, "webdav_list", json!({}))))
            .child(action(&tr("ui.webdav_backup"), configured && !busy, {
                let links = export_links;
                move || send(rev, "webdav_backup", json!({"links": links}))
            }))
            .when(configured && !busy, |row| {
                let endpoint = s(&webdav, "endpoint");
                let username = s(&webdav, "username");
                let remote = s(&webdav, "remote");
                let keep = u(&webdav, "keep");
                row.when(b(&webdav, "has_password"), |row| {
                    row.child(action(&tr("ui.webdav_clear_password"), true, move || {
                        send(rev, "webdav_config", json!({"endpoint": endpoint.clone(), "username": username.clone(), "remote": remote.clone(), "keep": keep, "clear_password": true}));
                    }))
                })
            }),
    );
    dav = dav.child(text(tr("ui.webdav_versions")).text_color(rgb(ink())));
    if versions.is_empty() {
        dav = dav.child(
            text(tr("ui.webdav_no_versions"))
                .text_size(px(12.0))
                .text_color(rgb(muted())),
        );
    }
    for version in &versions {
        let name = s(version, "name");
        let name2 = name.clone();
        dav = dav.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(
                    text(format!(
                        "{name} · {} B · {} · {}",
                        u(version, "bytes"),
                        s(version, "sha256"),
                        u(version, "at")
                    ))
                    .text_size(px(11.0))
                    .text_color(rgb(ink())),
                )
                .child(action(&tr("ui.webdav_restore"), !busy, move || {
                    send(rev, "webdav_restore", json!({"name": name2.clone()}))
                })),
        );
    }
    if confirm_cleanup {
        dav = dav.child(
            text(tr("ui.webdav_cleanup_confirm"))
                .text_size(px(12.0))
                .text_color(rgb(warn_color())),
        );
        dav = dav.child(
            view()
                .flex_row()
                .gap_2()
                .child(danger_action(
                    &tr("ui.webdav_cleanup_do"),
                    !busy,
                    move || {
                        with_ui(|ui| ui.dv_confirm_cleanup.set(false));
                        send(rev, "webdav_cleanup", json!({"confirm": true}));
                    },
                ))
                .child(action(&tr("ui.cancel"), true, move || {
                    with_ui(|ui| ui.dv_confirm_cleanup.set(false))
                })),
        );
    } else {
        dav = dav.child(action(
            &tr("ui.webdav_cleanup"),
            configured && !busy && !versions.is_empty(),
            move || {
                with_ui(|ui| ui.dv_confirm_cleanup.set(true));
            },
        ));
    }
    root = root.child(card(dav));

    root.into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::common::FeaturePhase;

    #[test]
    fn intents_are_migration_feature_commands_carrying_revision_and_payload() {
        let cases = [
            ("apply", json!({"digest": "abc", "confirm": true})),
            ("select", json!({"selected": true, "scope": "all"})),
            ("webdav_restore", json!({"name": "fixture.json"})),
            ("cancel", json!({})),
        ];
        for (action, payload) in cases {
            let c = intent_command(9, 7, action, payload.clone());
            assert_eq!(c.module, "migration");
            assert_eq!(c.action, action);
            assert_eq!(c.envelope.base_revision, 9);
            assert_eq!(c.envelope.request_id, "migration-ui-9-7");
            assert_eq!(c.envelope.profile_id, None);
            assert_eq!(c.envelope.phase, FeaturePhase::Waiting);
            assert!(!c.envelope.cancelled);
            assert_eq!(c.payload, payload);
        }
    }

    #[test]
    fn every_static_ui_translation_key_resolves() {
        let source = include_str!("mod.rs");
        let mut rest = source;
        let mut seen = std::collections::BTreeSet::new();
        while let Some(i) = rest.find("tr(\"") {
            rest = &rest[i + 4..];
            if let Some(e) = rest.find('"') {
                let k = &rest[..e];
                if k.starts_with("ui.") || k.starts_with("decision.") || k.starts_with("reason.") {
                    seen.insert(k.to_string());
                }
                rest = &rest[e..];
            }
        }
        assert!(seen.len() > 50, "expected many UI keys, got {}", seen.len());
        for k in seen {
            assert_ne!(tr(&k), k, "missing UI translation key {k}");
        }
    }
}
