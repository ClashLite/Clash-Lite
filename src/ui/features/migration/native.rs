//! Lean native Migration & WebDAV panel wired directly to live `Files` and `backup::Bundle`.
use crate::features::common::{FeatureCommand, RequestEnvelope};
use crate::features::migration::locale::{tr, tr_static};
use crate::service::Message;
use crate::ui::components::*;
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
    dv_endpoint: Signal<String>,
    dv_user: Signal<String>,
    dv_password: Signal<String>,
    dv_remote: Signal<String>,
    dv_keep: Signal<String>,
    dv_loaded: Signal<bool>,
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
                dv_endpoint: signal(String::new()),
                dv_user: signal(String::new()),
                dv_password: signal(String::new()),
                dv_remote: signal("clash-lite".to_owned()),
                dv_keep: signal("10".to_owned()),
                dv_loaded: signal(false),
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
    crate::session::send(Message::Feature(FeatureCommand::new(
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
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(15.))
        .into_element()
}

fn label(s: impl Into<String>) -> AnyElement {
    text(s.into())
        .text_size(px(TEXT_CAPTION))
        .text_color(muted())
        .into_element()
}

pub(crate) fn panel() -> AnyElement {
    dynamic(move || content(with_ui(|ui| ui.remote))).into_element()
}
fn content(remote: Signal<bool>) -> AnyElement {
    let snap = crate::features::migration::snapshot();
    let rev = snap["revision"].as_u64().unwrap_or(0);
    let busy = snap["busy"].as_bool().unwrap_or(false) || crate::session::status().library.busy;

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

    let mut root = view().flex_col().gap_4().w_full().child(segmented_bar(vec![
        segment_button(tr_static("ui.heading"), !remote.get(), true, move || {
            remote.set(false)
        })
        .into_element(),
        segment_button(
            tr_static("ui.webdav_title"),
            remote.get(),
            true,
            move || remote.set(true),
        )
        .into_element(),
    ]));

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
        let (src_sig, prefs_sig, dns_sig) =
            with_ui(|ui| (ui.source_path, ui.include_prefs, ui.include_dns));
        let mut imp = view()
            .flex_col()
            .gap_3()
            .child(label(tr("ui.intro")))
            .child(field(src_sig, tr_static("ui.path_hint")))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(primary_action(&tr("ui.pick_source"), !busy, move || {
                        run_dialog(async move {
                            if let Ok(Some(path)) = file_dialog().open_file().await {
                                let s = path.to_string_lossy().into_owned();
                                src_sig.set(s.clone());
                                send(rev, "scan", json!({"path": s}));
                            }
                        });
                    }))
                    .child(action(&tr("ui.pick_source_folder"), !busy, move || {
                        run_dialog(async move {
                            if let Ok(Some(path)) = file_dialog().open_folder().await {
                                let s = path.to_string_lossy().into_owned();
                                src_sig.set(s.clone());
                                send(rev, "scan", json!({"path": s}));
                            }
                        });
                    }))
                    .child(dynamic(move || {
                        action(
                            &tr("ui.load"),
                            !busy && !src_sig.get().trim().is_empty(),
                            move || {
                                send(rev, "scan", json!({"path": src_sig.get_untracked().trim()}));
                            },
                        )
                    }))
                    .child(action(&tr("ui.clear_plan"), !busy, move || {
                        src_sig.set(String::new());
                        send(rev, "clear", json!({}));
                    })),
            );

        if let Some(head) = snap["source"].as_object() {
            let fmt = head.get("format").and_then(Value::as_str).unwrap_or("");
            let valid_count = snap["valid_count"].as_u64().unwrap_or(0);
            let invalid_count = snap["invalid_count"].as_u64().unwrap_or(0);
            imp = imp.child(label(format!("{fmt} · +{valid_count} / !{invalid_count}")));
            if let Some(list) = snap["profiles"].as_array() {
                for item in list.iter().take(20) {
                    let name = item["name"].as_str().unwrap_or("");
                    let ok = item["valid"].as_bool().unwrap_or(false);
                    let tag = if ok { "OK" } else { "SKIP" };
                    imp = imp.child(label(format!("[{tag}] {name}")));
                }
            }
            if snap["has_prefs"].as_bool().unwrap_or(false) {
                imp = imp.child(setting_switch(
                    tr_static("item.prefs"),
                    prefs_sig.get(),
                    !busy,
                    move || prefs_sig.set(!prefs_sig.get_untracked()),
                ));
            }
            if snap["has_dns"].as_bool().unwrap_or(false) {
                imp = imp.child(setting_switch(
                    tr_static("item.dns"),
                    dns_sig.get(),
                    !busy,
                    move || dns_sig.set(!dns_sig.get_untracked()),
                ));
            }
            let can_apply = !busy
                && (valid_count > 0
                    || snap["has_prefs"].as_bool().unwrap_or(false)
                    || snap["has_dns"].as_bool().unwrap_or(false));
            imp = imp.child(primary_action(&tr("ui.apply"), can_apply, move || {
                send(
                    rev,
                    "apply_native",
                    json!({
                        "include_prefs": prefs_sig.get_untracked(),
                        "include_dns": dns_sig.get_untracked(),
                    }),
                );
            }));
        }
        return root.child(card(imp)).into_element();
    }

    // 2. WebDAV direct backup & restore against live Files
    let (ep, user, pass, rem, keep, links_sig) = with_ui(|ui| {
        (
            ui.dv_endpoint,
            ui.dv_user,
            ui.dv_password,
            ui.dv_remote,
            ui.dv_keep,
            ui.include_links,
        )
    });
    let has_dav = snap["webdav"].is_object();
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
        .child(field(pass, tr_static("ui.placeholder_password")))
        .child(label(tr("ui.webdav_remote")))
        .child(field(rem, "clash-lite"))
        .child(label(tr("ui.webdav_keep")))
        .child(field(keep, "10"))
        .child(setting_switch(
            tr_static("ui.export_links"),
            links_sig.get(),
            !busy,
            move || links_sig.set(!links_sig.get_untracked()),
        ))
        .child(
            view()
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
                    pass.set(String::new());
                }))
                .child(action(&tr("ui.webdav_test"), !busy && has_dav, move || {
                    send(rev, "webdav_test", json!({}));
                }))
                .child(action(
                    &tr("ui.webdav_backup"),
                    !busy && has_dav,
                    move || {
                        send(
                            rev,
                            "webdav_upload",
                            json!({"include_links": links_sig.get_untracked()}),
                        );
                    },
                ))
                .child(action(&tr("ui.webdav_list"), !busy && has_dav, move || {
                    send(rev, "webdav_list", json!({}));
                }))
                .child(danger_action(
                    &tr("ui.webdav_clear_password"),
                    !busy && has_dav,
                    move || {
                        send(rev, "webdav_clear", json!({}));
                    },
                )),
        );

    if let Some(versions) = snap["webdav_versions"].as_array() {
        for v in versions.iter().take(15) {
            let name = v["name"].as_str().unwrap_or("").to_owned();
            if name.is_empty() {
                continue;
            }
            let n2 = name.clone();
            dav = dav.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(label(name))
                    .child(action(&tr("ui.webdav_restore"), !busy, move || {
                        send(rev, "webdav_restore", json!({"name": n2.clone()}));
                    })),
            );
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
        panel()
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
}
