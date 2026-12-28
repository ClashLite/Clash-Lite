use super::super::settings::b4_toggle;
use super::*;
pub(in crate::ui::pages) fn backup_controls(i: Inputs, ready: bool) -> impl IntoElement {
    let links = i.files.links;
    let restore = i.files.restore;
    let b = &t().files.backup;
    // The group heading already names the section, so the body opens with its
    // explanation and keeps the standard rows of the other settings groups.
    view()
        .gap_2()
        .child(text(b.hint).text_size(px(TEXT_SMALL)).text_color(muted()))
        .child(b4_toggle(b.links, None, links.get(), ready, move || {
            links.set(!links.get_untracked())
        }))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action(b.export, ready, move || {
                    let links = links.get_untracked();
                    #[cfg(not(target_os = "android"))]
                    run_task(i.owner, async move {
                        if let Ok(Some(mut path)) = crate::ui::platform_io::save_file(
                            b.export_title,
                            "clash-lite-backup.json",
                            "JSON",
                            &["json"],
                        )
                        .await
                        {
                            if path.extension().is_none() {
                                path.set_extension("json");
                            }
                            session::send(Message::Backup { path, links });
                        }
                    });
                    #[cfg(target_os = "android")]
                    {
                        let Some(base_dir) =
                            clashlite::platform::android::data_dir().map(|d| d.join("exports"))
                        else {
                            i.notify_error(&t().settings.android_vpn.save_failed("data_dir"));
                            return;
                        };
                        if std::fs::create_dir_all(&base_dir).is_err() {
                            i.notify_error(&t().settings.android_vpn.save_failed("exports"));
                            return;
                        }
                        let staging =
                            base_dir.join(format!("{}-clash-lite-backup.json", std::process::id()));
                        let _ = std::fs::remove_file(&staging);
                        session::send(Message::Backup {
                            path: staging.clone(),
                            links,
                        });
                        run_task(i.owner, async move {
                            let (tx, rx) = async_channel::bounded(1);
                            let wait_path = staging.clone();
                            std::thread::spawn(move || {
                                let deadline =
                                    std::time::Instant::now() + std::time::Duration::from_secs(15);
                                while std::time::Instant::now() < deadline {
                                    if wait_path.is_file() && !session::status().library.busy {
                                        let _ = tx.send_blocking(true);
                                        return;
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(80));
                                }
                                let _ = tx.send_blocking(false);
                            });
                            if matches!(rx.recv().await, Ok(true)) {
                                match crate::ui::platform_io::export_staged_file(
                                    "clash-lite-backup.json",
                                    &["json"],
                                    staging,
                                )
                                .await
                                {
                                    Ok(true) => i.notify_success(b.export),
                                    Ok(false) => {}
                                    Err(err) => i.notify_error(&err),
                                }
                            } else {
                                let _ = std::fs::remove_file(&staging);
                                i.notify_error(t().files.picker_io);
                            }
                        });
                    }
                }))
                .child(action(b.restore, ready, move || {
                    run_task(i.owner, async move {
                        match crate::ui::platform_io::open_file_filtered(
                            b.restore_title,
                            "JSON",
                            &["json"],
                        )
                        .await
                        {
                            Ok(Some(path)) => {
                                #[cfg(target_os = "android")]
                                if let Some(old) = restore.get_untracked() {
                                    clashlite::platform::android::discard_picked_document(&old);
                                }
                                restore.set(Some(path));
                            }
                            Ok(None) => {}
                            Err(reason) => i.notify_warn(&reason),
                        }
                    });
                })),
        )
        .when_some(restore.get(), |v, path| {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            #[cfg(target_os = "android")]
            let name = clashlite::platform::android::picked_document_name(
                &path,
                clashlite::platform::android::data_dir(),
            )
            .map(str::to_owned)
            .unwrap_or(name);
            v.child(
                text(b.restore_confirm(name))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color()),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(action(t().common.cancel, true, move || {
                        #[cfg(target_os = "android")]
                        if let Some(old) = restore.get_untracked() {
                            clashlite::platform::android::discard_picked_document(&old);
                        }
                        restore.set(None)
                    }))
                    .child(danger_action(b.restore_apply, ready, move || {
                        restore.set(None);
                        session::send(Message::Restore(path.clone()));
                    })),
            )
        })
}

/// The workbench store an earlier build left behind, when there is one. It is offered
/// for export only: nothing of it enters the library on its own, and a global override
/// in it has no place there.
pub(super) fn legacy(i: Inputs) -> Option<AnyElement> {
    static FOUND: std::sync::OnceLock<Option<clashlite::legacy_store::LegacyStore>> =
        std::sync::OnceLock::new();
    let store = (*FOUND.get_or_init(|| clashlite::legacy_store::find(&session::data_dir())))?;
    let l = &t().legacy;
    let lost = match store.configs.1 {
        0 => l.lost_none.into(),
        n => l.lost(n),
    };
    Some(
        card(
            view()
                .gap_3()
                .child(title(l.title))
                .child(text(l.line(store.configs.0, &lost)).text_size(px(TEXT_CAPTION)))
                .when(store.global_override, |v| {
                    v.child(
                        text(l.global_override)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(warn_color()),
                    )
                })
                .child(
                    action(l.export, true, move || {
                        run_task(i.owner, async move {
                            if let Ok(Some(into)) =
                                crate::ui::platform_io::open_folder(Some(l.export_title)).await
                            {
                                // The folder is the user's own; the store is only read.
                                let (tx, rx) = async_channel::bounded(1);
                                std::thread::spawn(move || {
                                    let _ = tx.send_blocking(clashlite::legacy_store::export(
                                        &session::data_dir(),
                                        &into,
                                    ));
                                });
                                match rx.recv().await {
                                    Ok(Ok(count)) => i.notify_success(&l.exported(count)),
                                    _ => i.notify_error(l.export_failed),
                                }
                            }
                        });
                    })
                    .test_id("legacy-export"),
                ),
        )
        .into_element(),
    )
}
