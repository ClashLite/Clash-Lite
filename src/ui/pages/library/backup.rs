use super::*;
pub(super) fn backup(i: Inputs, ready: bool) -> impl IntoElement {
    let links = i.files.links;
    let restore = i.files.restore;
    let b = &t().files.backup;
    card(
        view()
            .gap_3()
            .child(title(b.title))
            .child(text(b.hint).text_size(px(TEXT_CAPTION)).text_color(muted()))
            .child(setting_switch(b.links, links.get(), ready, move || {
                links.set(!links.get_untracked())
            }))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(action(b.export, ready, move || {
                        let links = links.get_untracked();
                        run_task(i.owner, async move {
                            if let Ok(Some(mut path)) = file_dialog()
                                .title(b.export_title)
                                .file_name("clash-lite-backup.json")
                                .filter(FileFilter::new("JSON", ["json"]))
                                .save_file()
                                .await
                            {
                                if path.extension().is_none() {
                                    path.set_extension("json");
                                }
                                session::send(Message::Backup { path, links });
                            }
                        });
                    }))
                    .child(action(b.restore, ready, move || {
                        run_task(i.owner, async move {
                            if let Ok(Some(path)) = file_dialog()
                                .title(b.restore_title)
                                .filter(FileFilter::new("JSON", ["json"]))
                                .open_file()
                                .await
                            {
                                restore.set(Some(path));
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
                v.child(
                    text(b.restore_confirm(name))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action(t().common.cancel, true, move || restore.set(None)))
                        .child(danger_action(b.restore_apply, ready, move || {
                            restore.set(None);
                            session::send(Message::Restore(path.clone()));
                        })),
                )
            }),
    )
}

/// The workbench store an earlier build left behind, when there is one. It is offered
/// for export only: nothing of it enters the library on its own, and a global override
/// in it has no place there.
pub(super) fn legacy(i: Inputs) -> Option<AnyElement> {
    static FOUND: std::sync::OnceLock<Option<crate::legacy_store::LegacyStore>> =
        std::sync::OnceLock::new();
    let store = (*FOUND.get_or_init(|| crate::legacy_store::find(&session::data_dir())))?;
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
                                file_dialog().title(l.export_title).open_folder().await
                            {
                                // The folder is the user's own; the store is only read.
                                let (tx, rx) = async_channel::bounded(1);
                                std::thread::spawn(move || {
                                    let _ = tx.send_blocking(crate::legacy_store::export(
                                        &session::data_dir(),
                                        &into,
                                    ));
                                });
                                match rx.recv().await {
                                    Ok(Ok(count)) => i.notify(&l.exported(count)),
                                    _ => i.notify(l.export_failed),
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
