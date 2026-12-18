use super::*;
pub(super) fn backup(i: Inputs, ready: bool) -> impl IntoElement {
    let links = i.files.links;
    let restore = i.files.restore;
    let b = &t().files.backup;
    card(
        view()
            .gap_3()
            .child(title(b.title))
            .child(
                text(b.hint)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(rgb(muted())),
            )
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
                        .text_color(rgb(warn_color())),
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
