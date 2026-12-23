use super::*;
mod backup;
mod check;
mod editor;
mod history;
pub(super) use backup::backup_controls;
use backup::legacy;
use check::Check;
use editor::{compare_lines, document};
use history::History;

const ICON_REFRESH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M21 12A9 9 0 0 1 5.6 18.4L3 16M3 12A9 9 0 0 1 18.4 5.6L21 8M21 3V8H16M3 21V16H8" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const ICON_MORE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="1.6" fill="currentColor"/><circle cx="19" cy="12" r="1.6" fill="currentColor"/><circle cx="5" cy="12" r="1.6" fill="currentColor"/></svg>"#;

fn card_icon_button(
    icon: &'static str,
    label: &'static str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    button()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(CHIP_RADIUS))
        .items_center()
        .justify_center()
        .accessibility_label(label)
        .disabled(!enabled)
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when(enabled, interactive)
        .on_press(press)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(icon))
                .w(px(15.))
                .h(px(15.))
                .text_color(muted()),
        )
}
use nsh_base::editor::{
    Editor as CodeEditor, EditorApi, EditorCommand, EditorFoldRange, EditorPosition,
    EditorSelection,
};
#[derive(Clone, Copy)]
pub(in crate::ui) struct Editor {
    owner: Owner,
    generation: Signal<u64>,
    crlf: Signal<bool>,
    id: Signal<Option<u64>>,
    name: Signal<String>,
    auto: Signal<bool>,
    interval: Signal<String>,
    via: Signal<crate::subscriptions::FetchVia>,
    user_agent: Signal<String>,
    timeout: Signal<String>,
    include: Signal<String>,
    exclude: Signal<String>,
    rename: Signal<String>,
    qr_confirm: Signal<Option<u64>>,
    qr_svg: Signal<Option<String>>,
    request: Signal<u64>,
    revealed: Signal<Option<String>>,
    link: Signal<String>,
    saving: Signal<bool>,
    loading: Signal<bool>,
    hash: Signal<Option<String>>,
    body: Signal<SharedString>,
    json: Signal<bool>,
    cursor: Signal<EditorPosition>,
    confirm: Signal<Option<u64>>,
    notice: Signal<String>,
    links: Signal<bool>,
    restore: Signal<Option<std::path::PathBuf>>,
    patch: Signal<SharedString>,
    patch_open: Signal<bool>,
    merge_open: Signal<bool>,
    merge_name: Signal<String>,
    merge_ids: Signal<Vec<u64>>,
    check: Check,
    history: History,
    /// The import text sent to the service and how many operations had finished
    /// then. The field is only cleared by the answer to that text.
    importing: Signal<Option<(String, u64)>>,
    /// The question whether unsaved changes are dropped is showing.
    discard: Signal<bool>,
    /// The last save was refused because the source changed since it was opened.
    conflict: Signal<bool>,
    /// Where the open document was read from, to compare with what is there now.
    path: Signal<Option<std::path::PathBuf>>,
    /// `Err` when the source and the document cannot be compared.
    compare: Signal<Option<std::result::Result<Vec<String>, ()>>>,
}
impl Editor {
    pub(in crate::ui) fn new() -> Self {
        Self {
            owner: Owner::current(),
            check: Check::new(),
            history: History::new(),
            importing: signal(None),
            discard: signal(false),
            conflict: signal(false),
            path: signal(None),
            compare: signal(None),
            generation: signal(0),
            crlf: signal(false),
            id: signal(None),
            name: signal(String::new()),
            auto: signal(false),
            interval: signal(String::new()),
            via: signal(crate::subscriptions::FetchVia::Auto),
            user_agent: signal(String::new()),
            timeout: signal(String::new()),
            include: signal(String::new()),
            exclude: signal(String::new()),
            rename: signal(String::new()),
            qr_confirm: signal(None),
            qr_svg: signal(None),
            request: signal(0),
            revealed: signal(None),
            link: signal(String::new()),
            saving: signal(false),
            loading: signal(false),
            hash: signal(None),
            body: signal(SharedString::from("")),
            json: signal(false),
            cursor: signal(EditorPosition::default()),
            confirm: signal(None),
            notice: signal(String::new()),
            links: signal(false),
            restore: signal(None),
            patch: signal(SharedString::from("")),
            patch_open: signal(false),
            merge_open: signal(false),
            merge_name: signal(String::new()),
            merge_ids: signal(Vec::new()),
        }
    }
    /// `finished` is how many library operations the service has answered so far
    /// (`session::library_results`), taken with the status.
    pub(in crate::ui) fn complete(
        self,
        url: Signal<String>,
        status: &crate::service::Status,
        finished: u64,
    ) {
        if let Some((sent, results)) = self.importing.get_untracked()
            && finished != results
        {
            self.importing.set(None);
            // Only the text that was sent goes; anything typed since is the next import.
            // A failed import keeps its text for correcting.
            if status.library.result.as_ref().is_some_and(Result::is_ok)
                && url.get_untracked().trim() == sent
            {
                url.set(String::new());
            }
        }
        if self.saving.get_untracked()
            && !status.library.busy
            && let Some(result) = &status.library.result
        {
            self.saving.set(false);
            if result.is_ok() {
                self.close();
            } else if result
                .as_ref()
                .is_err_and(|e| *e == t().subscription.file_changed)
                && self.hash.get_untracked().is_some()
            {
                // The document stays open; it can be compared with the source or
                // kept as another card.
                self.conflict.set(true);
            }
        }
    }
    /// Whether the open document differs from what it was read from.
    fn dirty(self) -> bool {
        let Some(original) = self.hash.get_untracked() else {
            return false;
        };
        let mut text = self.body.get_untracked().to_string();
        if self.crlf.get_untracked() {
            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        crate::subscriptions::file_hash(&text) != original
    }
    /// Shows or hides where the open document differs from the source on disk. The
    /// diff leaves secrets out itself, so the list can be read and copied safely.
    fn compare(self) {
        if self.compare.get_untracked().is_some() {
            self.compare.set(None);
            return;
        }
        let Some(path) = self.path.get_untracked() else {
            return;
        };
        let mut draft = self.body.get_untracked().to_string();
        if self.crlf.get_untracked() {
            draft = draft.replace("\r\n", "\n");
        }
        let generation = self.generation.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(compare_lines(&path, &draft));
        });
        run_task(self.owner, async move {
            let Ok(lines) = rx.recv().await else {
                return;
            };
            // Closed or another document was opened meanwhile.
            if self.generation.get_untracked() == generation {
                self.compare.set(Some(lines));
            }
        });
    }
    pub(in crate::ui) fn conceal(self) {
        self.request
            .set(self.request.get_untracked().wrapping_add(1));
        self.revealed.set(None);
        self.qr_confirm.set(None);
        self.qr_svg.set(None);
        // A check or a history shows the configuration's fields; neither survives hiding.
        self.check.close();
        self.history.close();
    }
    /// Drops an opened profile buffer when the window closes, preserving unsaved edits and manage forms.
    pub(in crate::ui) fn release_if_clean(self) {
        self.conceal();
        if self.saving.get_untracked() {
            return;
        }
        // Only the full document editor holds a large YAML buffer; keep an open
        // subscription Manage form intact when the window is hidden and reopened.
        if (!self.loading.get_untracked() && self.hash.get_untracked().is_none()) || self.dirty() {
            return;
        }
        self.close();
    }
    fn reveal(self, id: u64, i: Inputs, copy: bool) {
        if !copy && self.revealed.get_untracked().is_some() {
            self.conceal();
            return;
        }
        let generation = self.request.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        session::send(Message::ReadLink(id, tx));
        run_task(self.owner, async move {
            let url = rx.recv().await.ok().flatten();
            if self.request.get_untracked() != generation
                || self.id.get_untracked() != Some(id)
                || !session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            {
                return;
            }
            let Some(url) = url else {
                i.notify(t().files.link_unreadable);
                return;
            };
            if copy {
                let result = nsh_core::element::set_clipboard_text(url).await;
                i.notify(
                    if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                        t().files.copy_failed
                    } else {
                        t().files.copied
                    },
                );
            } else {
                self.revealed.set(Some(url));
                set_timeout(std::time::Duration::from_secs(20), move || {
                    if self.request.get_untracked() == generation {
                        self.conceal();
                    }
                });
            }
        });
    }
    fn manage(self, id: u64) {
        // Both entry points must read the same revision, even after a background update.
        let status = session::status();
        let Some(card) = status.library.cards.iter().find(|card| card.id == id) else {
            return;
        };
        self.manage_card(card);
    }
    fn manage_card(self, card: &crate::subscriptions::Card) {
        use crate::routing::NodeTransform;
        let transform = &card.routes.transform;
        self.close();
        self.name.set(card.name.clone());
        self.auto.set(card.interval.is_some());
        self.interval.set(card.interval.unwrap_or(60).to_string());
        self.via.set(card.via);
        self.user_agent
            .set(card.user_agent.clone().unwrap_or_default());
        self.timeout
            .set(card.timeout_secs.map(|n| n.to_string()).unwrap_or_default());
        self.include
            .set(NodeTransform::format_keywords(&transform.include));
        self.exclude
            .set(NodeTransform::format_keywords(&transform.exclude));
        self.rename
            .set(NodeTransform::format_renames(&transform.rename));
        self.patch.set(SharedString::from(
            card.routes.patch.clone().unwrap_or_default(),
        ));
        self.id.set(Some(card.id));
    }
    fn close(self) {
        self.conceal();
        self.generation
            .set(self.generation.get_untracked().wrapping_add(1));
        self.saving.set(false);
        self.id.set(None);
        self.link.set(String::new());
        self.hash.set(None);
        self.body.set(SharedString::from(""));
        self.cursor.set(EditorPosition::default());
        self.notice.set(String::new());
        self.confirm.set(None);
        self.loading.set(false);
        self.patch.set(SharedString::from(""));
        self.patch_open.set(false);
        self.discard.set(false);
        self.conflict.set(false);
        self.path.set(None);
        self.compare.set(None);
    }
    pub(in crate::ui) fn is_dismissible(self) -> bool {
        !self.saving.get()
            && (self.qr_confirm.get().is_some()
                || self.qr_svg.get().is_some()
                || self.confirm.get().is_some()
                || self.merge_open.get()
                || self.history.is_open()
                || (self.id.get().is_some() && self.hash.get().is_none() && !self.loading.get()))
    }
    pub(in crate::ui) fn dismiss(self) {
        if self.saving.get_untracked() {
            return;
        }
        if self.history.dismiss() {
            return;
        }
        if self.qr_confirm.get_untracked().is_some() || self.qr_svg.get_untracked().is_some() {
            self.conceal();
        } else if self.confirm.get_untracked().is_some() {
            self.confirm.set(None);
        } else if self.merge_open.get_untracked() {
            self.merge_open.set(false);
            self.merge_ids.set(Vec::new());
        } else if self.id.get_untracked().is_some()
            && self.hash.get_untracked().is_none()
            && !self.loading.get_untracked()
        {
            self.close();
        }
    }
    fn load(self, id: u64, path: std::path::PathBuf) {
        self.close();
        self.path.set(Some(path.clone()));
        self.id.set(Some(id));
        self.json.set(
            path.extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("json")),
        );
        self.loading.set(true);
        let token = self.generation.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(crate::subscriptions::read_snapshot(&path).map(|s| {
                let crlf = s.contains("\r\n");
                let hash = crate::subscriptions::file_hash(&s);
                (hash, if crlf { s.replace("\r\n", "\n") } else { s }, crlf)
            }));
        });
        run_task(self.owner, async move {
            let deadline = rx.clone();
            let timeout = set_timeout(std::time::Duration::from_secs(12), move || {
                deadline.close();
            });
            let result = rx.recv().await.unwrap_or(Err(t().files.read_timeout));
            timeout.cancel();
            if self.generation.get_untracked() == token
                && self.id.get_untracked() == Some(id)
                && self.loading.get_untracked()
            {
                self.loading.set(false);
                match result {
                    Ok((hash, raw, crlf)) => {
                        self.crlf.set(crlf);
                        self.body.set(raw.into());
                        self.hash.set(Some(hash));
                    }
                    Err(e) => {
                        self.close();
                        self.notice.set(e.into());
                    }
                }
            }
        });
    }
}
fn submit(op: Operation) {
    session::send(Message::Subscription(op));
}
fn pick(owner: Owner, replace: Option<(u64, String)>) {
    run_task(owner, async move {
        if let Ok(Some(path)) = file_dialog().title(t().files.pick_title).open_file().await {
            let source = Source::Local(path);
            submit(match replace {
                Some((id, name)) => Operation::Edit {
                    id,
                    name,
                    source: Some(source),
                    interval: None,
                    via: crate::subscriptions::FetchVia::Auto,
                    user_agent: None,
                    timeout_secs: None,
                    transform: None,
                },
                None => Operation::Import(source),
            });
        }
    });
}
fn pick_qr(i: Inputs) {
    run_task(i.owner, async move {
        let Ok(Some(path)) = file_dialog()
            .title(t().files.qr_pick_title)
            .open_file()
            .await
        else {
            return;
        };
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(crate::qr::decode_file(&path));
        });
        match rx.recv().await {
            Ok(Ok(crate::qr::Payload::Remote(url))) => {
                submit(Operation::Import(Source::Remote(url)))
            }
            Ok(Ok(crate::qr::Payload::Links(links))) => submit(Operation::Paste(links)),
            Ok(Err(e)) => i.notify(e),
            Err(_) => i.notify(t().files.qr_invalid_image),
        }
    });
}
fn paste_qr(i: Inputs) {
    run_task(i.owner, async move {
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(crate::qr::decode_clipboard());
        });
        match rx.recv().await {
            Ok(Ok(crate::qr::Payload::Remote(url))) => {
                submit(Operation::Import(Source::Remote(url)))
            }
            Ok(Ok(crate::qr::Payload::Links(links))) => submit(Operation::Paste(links)),
            Ok(Err(e)) => i.notify(e),
            Err(_) => i.notify(t().files.qr_clipboard_empty),
        }
    });
}
pub(in crate::ui) fn age(time: u64) -> String {
    let f = &t().files;
    if time == 0 {
        return f.never_updated.into();
    }
    match crate::subscriptions::now().saturating_sub(time) {
        0..60 => f.just_updated.into(),
        v @ 60..3600 => f.minutes_ago(v / 60),
        v @ 3600..86400 => f.hours_ago(v / 3600),
        v => f.days_ago(v / 86400),
    }
}
pub(in crate::ui) fn usage_line(u: &crate::subscriptions::Usage, now: u64) -> String {
    let f = &t().files;
    let mut parts = Vec::new();
    if u.total > 0 {
        parts.push(f.usage(super::bytes(u.used()), super::bytes(u.total)));
    } else if u.used() > 0 {
        parts.push(f.used(super::bytes(u.used())));
    }
    if let Some(expire) = u.expire {
        let (y, m, d) = crate::logs::civil((expire / 86400) as i64);
        let date = format!("{y}-{m:02}-{d:02}");
        parts.push(if expire <= now {
            f.expired(date)
        } else {
            f.expires(date)
        });
    }
    parts.join("  ·  ")
}
fn interval(s: &str) -> Result<Option<u32>, &'static str> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    s.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=10080).contains(n))
        .map(Some)
        .ok_or(t().subscription.interval_range)
}
/// What removing this card means for the enabled configuration, and whether the
/// service accepts the removal right now.
fn remove_hint(
    card: &crate::subscriptions::Card,
    cards: &[crate::subscriptions::Card],
    running: bool,
) -> (String, bool) {
    let f = &t().files;
    if cards.len() <= 1 {
        return (
            if running {
                f.remove_last_running.into()
            } else {
                f.remove_last_stopped.into()
            },
            !running,
        );
    }
    if !card.active {
        return (f.remove_keeps_active.into(), true);
    }
    // The service falls back to the first card left.
    let next = cards
        .iter()
        .find(|c| c.id != card.id)
        .map_or_else(String::new, |c| c.name.clone());
    (f.remove_replaces_active(&next), true)
}
pub(super) fn feedback() -> impl IntoElement {
    view().when(session::status().library.busy, |v| {
        v.child(subtle(crate::i18n::t().files.applying))
    })
}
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
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(toolbar_action(t().studio.enhance_global, true, move || {
                crate::ui::features::enhance::open(None);
                selected.set(Some(crate::ui::features::Tab::Enhance))
            }))
            .when(s.library.cards.len() >= 2, |v| {
                let open = e.merge_open.get();
                v.child(toolbar_action(f.merge_title, ready, move || {
                    e.merge_open.set(!open);
                }))
            })
            .when(remote_count >= 2 && !batch_running, |v| {
                v.child(toolbar_action(f.update_all, ready, move || {
                    submit(Operation::UpdateAll)
                }))
            })
            .when(batch_running, |v| {
                v.child(toolbar_action(
                    f.batch_cancel,
                    !s.library.cancelling,
                    || session::send(Message::CancelUpdates),
                ))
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
    let new_menu = nsh_base::menu()
        .trigger(
            view()
                .test_id("library-new-menu")
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(BTN_H))
                .px_3()
                .rounded(px(PILL_RADIUS))
                .border_1()
                .border_color(hairline())
                .bg(tile())
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(text(f.new_menu).text_size(px(TEXT_SMALL)).text_color(ink()))
                .child(chevron(true)),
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
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(200.))
                                .flex_row()
                                .child(masked_field_submit(url, f.paste_link, do_import)),
                        )
                        .child(dynamic(move || {
                            view().when(!url.get().is_empty(), |v| {
                                v.child(compact(t().common.clear, true, move || {
                                    url.set(String::new())
                                }))
                            })
                        }))
                        .child(primary_action(f.import, ready, do_import))
                        .child(new_menu),
                )
                .when(!e.notice.get().is_empty(), |v| {
                    v.child(warning(e.notice.get()))
                }),
        ))
        .when(s.library.busy, |v| v.child(feedback()))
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
    // An import that stopped halfway is offered here first: nothing else may start
    // before it is continued, undone or dropped.
    let out = out.when(crate::features::onboarding::unfinished(), |v| {
        let resume = i;
        v.child(card(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_3()
                .test_id("library-onboarding-unfinished")
                .child(
                    view()
                        .flex_1()
                        .child(text(t().onboarding.unfinished_title))
                        .child(subtle(t().onboarding.unfinished_hint)),
                )
                .child(
                    primary_action(t().onboarding.resume, true, move || {
                        crate::ui::features::open_onboarding(&resume, resume.page, false)
                    })
                    .test_id("library-onboarding-resume"),
                ),
        ))
    });
    if s.library.cards.is_empty() {
        // A first configuration arrives directly or through the guide; both stay.
        let guide = i;
        return out
            .child(card(
                view()
                    .gap_2()
                    .items_center()
                    .py_3()
                    .child(view().text_color(muted()).child(glyph(Page::Files)))
                    .child(title(f.first))
                    .child(subtle(f.first_hint))
                    .child(
                        view().pt_1().child(
                            action(t().onboarding.begin, true, move || {
                                crate::ui::features::open_onboarding(&guide, guide.page, true)
                            })
                            .test_id("library-onboarding-begin"),
                        ),
                    ),
            ))
            .when_some(legacy(i), |v, card| v.child(view().pt_4().child(card)));
    }
    let open_document = e.loading.get() || e.hash.get().is_some();
    let total_cards = s.library.cards.len();
    let now = crate::subscriptions::now();
    // Keep the grid stable while the selected form spans the row below it.
    let columns = i.profile_cols.get().max(1);
    let mut expanded = None;
    let mut grid = view().w_full().gap_3();
    let mut row = view().w_full().flex_row().gap_3().items_start();
    for (card_idx, p) in s.library.cards.iter().enumerate() {
        let id = p.id;
        let name = p.name.clone();
        let remote = p.remote;
        let minutes = p.interval;
        let has_patch = p.routes.patch.is_some();
        let card_editing = e
            .confirm
            .get()
            .or_else(|| e.id.get().filter(|_| !open_document))
            == Some(id);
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
            crate::features::enhance::i18n::tr("enhance.ui.open_applied")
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
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .min_w(px(0.))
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
                            .flex_1()
                            .min_w(px(0.))
                            .number_of_lines(1)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    ),
            );
        let title_trigger = if !card_editing && !p.active {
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
        let card_hover = hover_fill();
        let more_trigger = nsh_base::menu()
            .trigger(
                view()
                    .test_id(&format!("library-card-menu-{id}"))
                    .w(px(30.))
                    .h(px(30.))
                    .rounded(px(CHIP_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(card_hover))
                    .child(
                        svg(nsh_core::element::ImageSrc::svg_markup(ICON_MORE))
                            .w(px(16.))
                            .h(px(16.))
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
            .when(!card_editing, |v| {
                v.when(!p.active, |v| {
                    v.child(
                        card_action(t().common.switch, ready, false, move || {
                            submit(Operation::Select(id))
                        })
                        .test_id(&format!("library-switch-{id}")),
                    )
                })
                .child(
                    card_icon_button(ICON_REFRESH, t().common.update, ready, move || {
                        submit(Operation::Update(id))
                    })
                    .test_id(&format!("library-update-{id}")),
                )
                .child(more_trigger)
            });

        let summary = panel_frame()
            .test_id(&format!("library-summary-{id}"))
            .w_full()
            .h(px(126.))
            .px(px(15.))
            .py(px(12.))
            .justify_between()
            .rounded(px(16.))
            .when(p.active || card_editing, |v| {
                v.bg(with_alpha(accent(), 26))
                    .border_color(with_alpha(accent(), 82))
            })
            .child(header_row)
            .child(if quota.has_details() {
                compact_quota_strip(&quota).into_element()
            } else {
                divider()
                    .when(p.active, |v| v.bg(with_alpha(accent(), 90)))
                    .into_element()
            })
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        text(nodes_text)
                            .number_of_lines(1)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(
                        text(age_text)
                            .flex_1()
                            .min_w(px(0.))
                            .number_of_lines(1)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(
                        card_action(
                            if card_editing {
                                t().common.close
                            } else {
                                f.manage_subscription
                            },
                            ready,
                            !card_editing,
                            move || {
                                if card_editing {
                                    e.close();
                                } else {
                                    e.manage(id);
                                }
                            },
                        )
                        .test_id(&format!("library-manage-{id}")),
                    ),
            );

        if card_editing {
            let mut body = panel_frame()
                .w_full()
                .p_5()
                .gap_3()
                .child(section_header(
                    if e.confirm.get() == Some(id) {
                        f.confirm_remove
                    } else {
                        f.manage_subscription
                    },
                    Some(p.name.clone()),
                    None,
                ))
                .child(divider());
            if e.confirm.get() == Some(id) {
                let (impact, allowed) = remove_hint(p, &s.library.cards, s.phase == Phase::Running);
                body = body
                    .child(warning(f.remove_hint))
                    .child(subtle(impact))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(action(t().common.cancel, true, move || e.confirm.set(None)))
                            .child(
                                danger_action(f.confirm_remove, ready && allowed, move || {
                                    e.close();
                                    submit(Operation::Remove(id));
                                })
                                .test_id("library-remove-confirm"),
                            ),
                    );
            } else {
                let split = columns >= 3;
                let column = || view().gap_3().min_w(px(0.)).when(split, |v| v.flex_1());
                let mut options = column();
                let mut profile = column()
                    .when(quota.has_details(), |v| {
                        v.child(quota_details(&quota)).child(divider())
                    })
                    .child(title(f.profile_details))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .child(subtle(f.name))
                            .child(field(e.name, f.name)),
                    );
                if remote {
                    let visible = e.revealed.get();
                    let icon = |shape: &'static str, copy: bool| {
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
                    profile = profile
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
                                .child(icon(if visible.is_some() { EYE_OFF } else { EYE }, false))
                                .child(icon(COPY, true))
                                .child(compact(f.qr_share, ready, move || {
                                    e.qr_svg.set(None);
                                    e.qr_confirm.set(Some(id));
                                })),
                        )
                        .child(view().flex_row().child(masked_field(e.link, f.new_link)))
                        // A remote card never loses its link: what it has is kept as a
                        // local copy instead, without the link or the schedule.
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(subtle(f.keep_link_hint))
                                .child(
                                    compact(
                                        f.save_local_copy,
                                        ready && !e.saving.get(),
                                        move || {
                                            e.saving.set(true);
                                            let base: String = name.chars().take(56).collect();
                                            submit(Operation::SaveLocalCopy {
                                                id,
                                                name: f.local_copy_name(&base),
                                            });
                                        },
                                    )
                                    .test_id("library-save-local-copy"),
                                ),
                        );
                    options = options
                        .child(title(f.update_settings))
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
                                .child(segmented_bar(
                                    [
                                        (crate::subscriptions::FetchVia::Auto, f.fetch_auto),
                                        (crate::subscriptions::FetchVia::Direct, f.fetch_direct),
                                        (crate::subscriptions::FetchVia::Proxy, f.fetch_proxy),
                                    ]
                                    .into_iter()
                                    .map(|(mode, label)| {
                                        segment_button(
                                            label,
                                            e.via.get() == mode,
                                            ready,
                                            move || e.via.set(mode),
                                        )
                                        .into_element()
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
                    profile = profile.child(action(f.replace_file, ready, move || {
                        pick(i.owner, Some((id, name.clone())))
                    }));
                }
                let filters = view()
                    .gap_3()
                    .child(title(f.node_filters))
                    .child(view().flex_row().child(field(e.include, f.filter_include)))
                    .child(view().flex_row().child(field(e.exclude, f.filter_exclude)))
                    .child(view().flex_row().child(field(e.rename, f.filter_rename)));
                if remote {
                    profile = profile.child(divider()).child(filters);
                } else {
                    options = options.child(filters);
                }
                let patch_open = e.patch_open.get();
                options = options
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
                    // What a patch meets, in the order the service applies it.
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
                let form = view()
                    .gap_4()
                    .when(split, |v| v.flex_row())
                    .child(profile)
                    .child(if split {
                        view().w(px(1.)).bg(hairline())
                    } else {
                        divider()
                    })
                    .child(options);
                body = body.child(form).child(divider());
                body = body.child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            action(t().common.remove, ready, move || e.confirm.set(Some(id)))
                                .text_color(danger_color()),
                        )
                        .child(view().flex_1())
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
                        .child(action(t().common.cancel, true, move || e.close()))
                        .child(primary_action(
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
                                // The service fetches and checks a new link before it
                                // replaces anything; a malformed one is refused here.
                                if !link.is_empty()
                                    && Source::Remote(link.clone()).validate().is_err()
                                {
                                    e.notice.set(t().subscription.invalid_link.into());
                                    return;
                                }
                                let transform = crate::routing::NodeTransform {
                                    include: crate::routing::NodeTransform::parse_keywords(
                                        &e.include.get_untracked(),
                                    ),
                                    exclude: crate::routing::NodeTransform::parse_keywords(
                                        &e.exclude.get_untracked(),
                                    ),
                                    rename: crate::routing::NodeTransform::parse_renames(
                                        &e.rename.get_untracked(),
                                    ),
                                };
                                let user_agent = if remote {
                                    let raw = e.user_agent.get_untracked();
                                    match crate::subscriptions::sanitize_user_agent(Some(raw)) {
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
                                                crate::subscriptions::sanitize_timeout(Some(n)).ok()
                                            })
                                            .flatten()
                                        {
                                            Some(n) => Some(n),
                                            None => {
                                                e.notice
                                                    .set(t().subscription.invalid_timeout.into());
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
                                        crate::subscriptions::FetchVia::Auto
                                    },
                                    user_agent,
                                    timeout_secs,
                                    transform: Some(transform),
                                    source: (!link.is_empty()).then_some(Source::Remote(link)),
                                });
                                e.notice.set(String::new());
                            },
                        )),
                );
            }
            expanded = Some(body);
        }
        let card_el = if card_editing {
            summary.into_element()
        } else {
            nsh_base::context_menu()
                .trigger(summary)
                .popup_style(|s| {
                    s.bg(surface())
                        .border_1()
                        .border_color(edge())
                        .rounded(px(CONTROL_RADIUS))
                        .p_1()
                        .min_w(px(176.))
                        .shadow_lg()
                })
                .children(build_card_menu_items())
                .into_element()
        };
        row = row.child(view().flex_1().min_w(px(0.)).max_w(px(420.)).child(card_el));
        if (card_idx + 1).is_multiple_of(columns) || card_idx + 1 == total_cards {
            for _ in (card_idx % columns + 1)..columns {
                row = row.child(view().flex_1().max_w(px(420.)));
            }
            grid = grid
                .child(row)
                .when_some(expanded.take(), |v, panel| v.child(panel));
            row = view().w_full().flex_row().gap_3().items_start();
        }
    }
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
                                    Some(url) => match crate::qr::encode_svg(&url) {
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
        .when_some(qr_modal, |v, m| v.child(m))
        .when_some(e.check.modal(i, selected), |v, m| v.child(m))
        .when_some(e.history.modal(ready), |v, m| v.child(m))
        .when(open_document, |v| v.child(document(e, ready)))
        .when_some(legacy(i), |v, card| v.child(view().pt_4().child(card)))
}
struct QuotaView {
    total: u64,
    used: u64,
    remain: u64,
    percent: u8,
    near_limit: bool,
    expiry_date: Option<String>,
    expired: bool,
}

impl QuotaView {
    fn from_usage(usage: Option<crate::subscriptions::Usage>, now: u64) -> Self {
        let Some(u) = usage else {
            return Self {
                total: 0,
                used: 0,
                remain: 0,
                percent: 0,
                near_limit: false,
                expiry_date: None,
                expired: false,
            };
        };
        let used = u.used();
        let total = u.total;
        let remain = total.saturating_sub(used);
        let percent = if total > 0 {
            ((used as f64 / total as f64) * 100.)
                .round()
                .clamp(0., 100.) as u8
        } else {
            0
        };
        let (expiry_date, expired) = match u.expire {
            Some(ts) => {
                let (y, m, d) = crate::logs::civil((ts / 86400) as i64);
                (Some(format!("{y}-{m:02}-{d:02}")), ts <= now)
            }
            None => (None, false),
        };
        Self {
            total,
            used,
            remain,
            percent,
            near_limit: total > 0 && percent >= 90,
            expiry_date,
            expired,
        }
    }

    fn has_details(&self) -> bool {
        self.total > 0 || self.used > 0 || self.expiry_date.is_some()
    }
}

fn split_metric(formatted: String) -> (String, String) {
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (formatted, String::new()),
    }
}

fn quota_details(q: &QuotaView) -> AnyElement {
    let f = &t().files;
    if q.total > 0 {
        let ring_rgb = if q.near_limit { 0xedb774 } else { accent_hex() };
        let ring_svg = crate::ui::dashboard::usage_ring_svg(q.percent, ring_rgb, edge_hex());
        let (rem_num, rem_unit) = split_metric(bytes(q.remain));
        let ring = view()
            .w(px(94.))
            .h(px(94.))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(
                view().absolute().inset_0().child(
                    canvas(nsh_core::svg::drawing(&ring_svg).unwrap_or_default())
                        .w(px(94.))
                        .h(px(94.)),
                ),
            )
            .child(
                view()
                    .items_center()
                    .child(
                        text(format!("{}%", q.percent))
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if q.near_limit { warn_color() } else { ink() }),
                    )
                    .child(text(f.used_short).text_size(px(11.)).text_color(muted())),
            );
        let remaining_block = view()
            .gap(px(2.))
            .child(
                text(f.remaining_traffic)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(
                view()
                    .flex_row()
                    .items_end()
                    .gap(px(6.))
                    .child(
                        text(rem_num)
                            .text_size(px(28.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if q.near_limit { warn_color() } else { ink() }),
                    )
                    .when(!rem_unit.is_empty(), |v| {
                        v.child(
                            text(rem_unit)
                                .pb(px(4.))
                                .text_size(px(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted()),
                        )
                    }),
            )
            .child(
                text(f.usage(bytes(q.used), bytes(q.total)))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        return view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(ring)
            .child(remaining_block)
            .when_some(q.expiry_date.clone(), |v, date| {
                let expired = q.expired;
                v.child(view().flex_1().min_w(px(8.))).child(
                    view()
                        .border_l_1()
                        .border_color(with_alpha(accent(), 90))
                        .pl(px(20.))
                        .pr(px(10.))
                        .gap(px(4.))
                        .child(
                            text(f.expiry_date)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(
                            text(if expired { f.expired(date) } else { date })
                                .text_size(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if expired { danger_color() } else { ink() }),
                        ),
                )
            })
            .into_element();
    }
    if q.has_details() {
        return view()
            .py(px(14.))
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(24.))
            .when(q.used > 0, |v| {
                v.child(
                    view()
                        .gap(px(2.))
                        .child(
                            text(f.used_short)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(
                            text(bytes(q.used))
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
            })
            .when_some(q.expiry_date.clone(), |v, date| {
                let expired = q.expired;
                v.child(
                    view()
                        .gap(px(2.))
                        .child(
                            text(f.expiry_date)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(
                            text(if expired { f.expired(date) } else { date })
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if expired { danger_color() } else { ink() }),
                        ),
                )
            })
            .into_element();
    }
    view().h(px(12.)).into_element()
}

fn compact_quota_strip(q: &QuotaView) -> impl IntoElement {
    let f = &t().files;
    let fill_ratio = (f32::from(q.percent) / 100.).clamp(0.02, 1.0);
    view()
        .flex_row()
        .items_center()
        .gap(px(14.))
        .when(q.total > 0, |v| {
            v.child(
                view()
                    .flex_1()
                    .min_w(px(20.))
                    .h(px(4.))
                    .rounded(px(PILL_RADIUS))
                    .bg(tone(0x353b45, 0xe2e6ee))
                    .overflow_hidden()
                    .child(
                        view()
                            .h_full()
                            .w(relative(fill_ratio))
                            .rounded(px(PILL_RADIUS))
                            .bg(if q.near_limit { warn_color() } else { accent() }),
                    ),
            )
            .child(
                text(f.remaining_short(bytes(q.remain)))
                    .text_size(px(TEXT_CAPTION))
                    .font_weight(if q.near_limit {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if q.near_limit { warn_color() } else { muted() }),
            )
        })
        .when(q.total == 0 && q.used > 0, |v| {
            v.child(
                text(f.used(bytes(q.used)))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
        })
        .when_some(q.expiry_date.clone(), |v, date| {
            let expired = q.expired;
            v.child(
                text(if expired {
                    f.expired(date)
                } else {
                    f.expires(date)
                })
                .text_size(px(TEXT_CAPTION))
                .text_color(if expired { danger_color() } else { muted() }),
            )
        })
}

pub(in crate::ui) fn profile_columns(width: usize) -> usize {
    match width {
        1032.. => 3,
        684.. => 2,
        _ => 1,
    }
}
#[test]
fn manage_reloads_profile_options_and_escape_dismisses_qr_first() {
    use crate::subscriptions::{Card, FetchVia};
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
        [300, 683, 684, 1031, 1032].map(profile_columns),
        [1, 1, 2, 2, 3]
    );
}
#[test]
fn quota_view_classifies_full_near_limit_expired_and_limited() {
    use crate::subscriptions::Usage;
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
    use crate::subscriptions::Usage;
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
    use crate::subscriptions::{Card, FetchVia};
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
        let mut status = crate::service::Status::default();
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
