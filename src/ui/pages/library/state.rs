use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingCardOp {
    Update,
    Select,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct CardError {
    pub(super) is_switch: bool,
    pub(super) message: String,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PickAction {
    Import,
    Replace(u64),
    Image,
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Editor {
    #[cfg(any(target_os = "android", test))]
    pub(super) pick_failure: Signal<Option<(PickAction, String)>>,
    pub(super) owner: Owner,
    pub(super) generation: Signal<u64>,
    pub(super) crlf: Signal<bool>,
    pub(super) id: Signal<Option<u64>>,
    pub(super) name: Signal<String>,
    pub(super) auto: Signal<bool>,
    pub(super) interval: Signal<String>,
    pub(super) via: Signal<clashlite::subscriptions::FetchVia>,
    pub(super) user_agent: Signal<String>,
    pub(super) timeout: Signal<String>,
    pub(super) include: Signal<String>,
    pub(super) exclude: Signal<String>,
    pub(super) rename: Signal<String>,
    pub(super) qr_confirm: Signal<Option<u64>>,
    pub(super) qr_svg: Signal<Option<String>>,
    pub(super) request: Signal<u64>,
    pub(super) revealed: Signal<Option<String>>,
    pub(super) link: Signal<String>,
    pub(super) saving: Signal<bool>,
    pub(super) loading: Signal<bool>,
    pub(super) hash: Signal<Option<String>>,
    pub(super) body: Signal<SharedString>,
    pub(super) json: Signal<bool>,
    pub(super) cursor: Signal<EditorPosition>,
    pub(super) confirm: Signal<Option<u64>>,
    pub(super) notice: Signal<String>,
    pub(super) links: Signal<bool>,
    pub(super) restore: Signal<Option<std::path::PathBuf>>,
    pub(super) patch: Signal<SharedString>,
    pub(super) patch_open: Signal<bool>,
    pub(super) merge_open: Signal<bool>,
    pub(super) merge_name: Signal<String>,
    pub(super) merge_ids: Signal<Vec<u64>>,
    pub(super) check: Check,
    pub(super) history: History,
    /// The import text sent to the service and how many operations had finished
    /// then. The field is only cleared by the answer to that text.
    pub(super) importing: Signal<Option<(String, u64)>>,
    /// The question whether unsaved changes are dropped is showing.
    pub(super) discard: Signal<bool>,
    /// The last save was refused because the source changed since it was opened.
    pub(super) conflict: Signal<bool>,
    /// Where the open document was read from, to compare with what is there now.
    pub(super) path: Signal<Option<std::path::PathBuf>>,
    /// `Err` when the source and the document cannot be compared.
    pub(super) compare: Signal<Option<std::result::Result<Vec<String>, ()>>>,
    /// Card-scoped operation currently in flight (`(kind, card_id, results_at_submit)`).
    pub(super) pending_op: Signal<Option<(PendingCardOp, u64, u64)>>,
    /// Per-card last failure reported by the service, cleared on next success or removal.
    pub(super) card_errors: Signal<HashMap<u64, CardError>>,
}
impl Editor {
    pub(in crate::ui) fn new() -> Self {
        Self {
            owner: Owner::current(),
            #[cfg(any(target_os = "android", test))]
            pick_failure: signal(None),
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
            via: signal(clashlite::subscriptions::FetchVia::Auto),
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
            pending_op: signal(None),
            card_errors: signal(HashMap::new()),
        }
    }
    pub(super) fn begin_card_op(self, kind: PendingCardOp, id: u64) {
        self.pending_op
            .set(Some((kind, id, session::library_results())));
        let mut errors = self.card_errors.get_untracked();
        if errors.remove(&id).is_some() {
            self.card_errors.set(errors);
        }
    }
    /// `finished` is how many library operations the service has answered so far
    /// (`session::library_results`), taken with the status.
    pub(in crate::ui) fn complete(
        self,
        url: Signal<String>,
        status: &clashlite::service::Status,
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
        let mut errors = self.card_errors.get_untracked();
        let mut errors_changed = false;
        if let Some((kind, id, results)) = self.pending_op.get_untracked()
            && finished != results
        {
            self.pending_op.set(None);
            match &status.library.result {
                Some(Err(msg)) => {
                    errors.insert(
                        id,
                        CardError {
                            is_switch: kind == PendingCardOp::Select,
                            message: msg.clone(),
                        },
                    );
                    errors_changed = true;
                }
                Some(Ok(_)) => {
                    if errors.remove(&id).is_some() {
                        errors_changed = true;
                    }
                }
                None => {}
            }
        }
        if !status.library.busy
            && let Some(batch) = &status.library.updates
        {
            for &id in &batch.updated {
                if errors.remove(&id).is_some() {
                    errors_changed = true;
                }
            }
            for (id, reason) in &batch.failed {
                let entry = CardError {
                    is_switch: false,
                    message: reason.clone(),
                };
                if errors.get(id) != Some(&entry) {
                    errors.insert(*id, entry);
                    errors_changed = true;
                }
            }
        }
        let prev_len = errors.len();
        errors.retain(|id, _| status.library.cards.iter().any(|c| c.id == *id));
        if errors.len() != prev_len {
            errors_changed = true;
        }
        if errors_changed {
            self.card_errors.set(errors);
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
    /// Whether a card edit modal is currently open.
    pub(in crate::ui) fn editing_card(self) -> bool {
        self.id.get_untracked().is_some()
    }
    /// Whether the open document differs from what it was read from.
    pub(super) fn dirty(self) -> bool {
        let Some(original) = self.hash.get_untracked() else {
            return false;
        };
        let text = clashlite::subscriptions::document::restore_newlines(
            self.body.get_untracked().to_string(),
            self.crlf.get_untracked(),
        );
        clashlite::subscriptions::file_hash(&text) != original
    }
    /// Shows or hides where the open document differs from the source on disk. The
    /// diff leaves secrets out itself, so the list can be read and copied safely.
    pub(super) fn compare(self) {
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
    pub(super) fn reveal(self, id: u64, i: Inputs, copy: bool) {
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
                i.notify_error(t().files.link_unreadable);
                return;
            };
            if copy {
                let result = nsh_core::element::set_clipboard_text(url).await;
                if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                    i.notify_error(t().files.copy_failed);
                } else {
                    i.feedback.mark_copied("library-link");
                    i.notify_info(t().files.copied);
                }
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
    pub(super) fn manage(self, id: u64) {
        // Both entry points must read the same revision, even after a background update.
        let status = session::status();
        let Some(card) = status.library.cards.iter().find(|card| card.id == id) else {
            return;
        };
        self.manage_card(card);
    }
    pub(super) fn manage_card(self, card: &clashlite::subscriptions::Card) {
        use clashlite::routing::NodeTransform;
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
    pub(super) fn close(self) {
        #[cfg(any(target_os = "android", test))]
        self.pick_failure.set(None);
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
    pub(super) fn request_document_close(self) {
        if self.saving.get_untracked() {
            return;
        }
        // Esc on the question keeps the document. A changed document is never
        // closed without asking.
        if self.discard.get_untracked() {
            self.discard.set(false);
            return;
        }
        if self.dirty() {
            self.discard.set(true);
            return;
        }
        self.close()
    }

    pub(in crate::ui) fn back(self) -> bool {
        #[cfg(any(target_os = "android", test))]
        if self.pick_failure.get_untracked().is_some() {
            self.pick_failure.set(None);
            return true;
        }
        if self.is_dismissible() {
            self.dismiss();
            return true;
        }
        if self.id.get_untracked().is_none() {
            return false;
        }
        if self.saving.get_untracked() {
            return true;
        }
        if self.compare.get_untracked().is_some() && !self.discard.get_untracked() {
            self.compare.set(None);
        } else {
            self.request_document_close();
        }
        true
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
            self.merge_name.set(String::new());
        } else if self.id.get_untracked().is_some()
            && self.hash.get_untracked().is_none()
            && !self.loading.get_untracked()
        {
            self.close();
        }
    }
    pub(super) fn load(self, i: Inputs, id: u64, path: std::path::PathBuf) {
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
            let _ = tx.send_blocking(clashlite::subscriptions::document::open(&path));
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
                        i.notify_error(e);
                    }
                }
            }
        });
    }
}
pub(super) fn submit(op: Operation) {
    session::send(Message::Subscription(op));
}
#[cfg(target_os = "android")]
fn config_action(replace: Option<&(u64, String)>) -> PickAction {
    replace.map_or(PickAction::Import, |(id, _)| PickAction::Replace(*id))
}

pub(super) fn pick(i: Inputs, replace: Option<(u64, String)>) {
    run_task(i.owner, async move {
        match crate::ui::platform_io::open_file(Some(t().files.pick_title)).await {
            Ok(None) => {}
            Err(reason) => {
                #[cfg(target_os = "android")]
                i.files
                    .pick_failure
                    .set(Some((config_action(replace.as_ref()), reason)));
                #[cfg(not(target_os = "android"))]
                i.notify_warn(&reason);
            }
            Ok(Some(path)) => {
                #[cfg(target_os = "android")]
                if !path
                    .extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "yaml" | "yml" | "json" | "txt" | "conf"
                        )
                    })
                {
                    clashlite::platform::android::discard_picked_document(&path);
                    i.files.pick_failure.set(Some((
                        config_action(replace.as_ref()),
                        t().files.picker_extension.into(),
                    )));
                    return;
                }
                let source = Source::Local(path);
                submit(match replace {
                    Some((id, name)) => Operation::Edit {
                        id,
                        name,
                        source: Some(source),
                        interval: None,
                        via: clashlite::subscriptions::FetchVia::Auto,
                        user_agent: None,
                        timeout_secs: None,
                        transform: None,
                    },
                    None => Operation::Import(source),
                });
            }
        }
    });
}
fn finish_qr(i: Inputs, result: Result<clashlite::qr::Payload, &'static str>) {
    match result.and_then(clashlite::qr::Payload::into_operation) {
        Ok(operation) => submit(operation),
        Err(reason) => i.notify_warn(reason),
    }
}

pub(super) fn pick_qr(i: Inputs) {
    run_task(i.owner, async move {
        let path = match crate::ui::platform_io::open_file_filtered(
            t().files.qr_pick_title,
            "Image",
            &["png", "jpg", "jpeg", "bmp", "ico"],
        )
        .await
        {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(reason) => {
                #[cfg(target_os = "android")]
                i.files.pick_failure.set(Some((PickAction::Image, reason)));
                #[cfg(not(target_os = "android"))]
                i.notify_warn(&reason);
                return;
            }
        };
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            #[cfg(target_os = "android")]
            let result = clashlite::qr::decode_staged(&path);
            #[cfg(not(target_os = "android"))]
            let result = clashlite::qr::decode_file(&path);
            let _ = tx.send_blocking(result);
        });
        finish_qr(
            i,
            rx.recv().await.unwrap_or(Err(t().files.qr_invalid_image)),
        );
    });
}
pub(super) fn paste_clipboard_link(i: Inputs) {
    let clipboard = nsh_core::element::clipboard_text();
    run_task(i.owner, async move {
        let text = clipboard.await;
        let trimmed = text.trim();
        if trimmed.is_empty() {
            i.notify_warn(t().files.clipboard_empty);
            return;
        }
        i.url.set(trimmed.to_owned());
        i.clear_field_warn("library-url");
        i.files.notice.set(String::new());
    });
}
pub(super) fn paste_qr(i: Inputs) {
    run_task(i.owner, async move {
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(clashlite::qr::decode_clipboard());
        });
        finish_qr(
            i,
            rx.recv().await.unwrap_or(Err(t().files.qr_clipboard_empty)),
        );
    });
}
#[test]
fn conceal_clears_revealed_link_and_qr_state() {
    #[component]
    fn ConcealPreview() -> impl IntoElement {
        let e = Editor::new();
        e.revealed.set(Some("https://example.invalid/sub".into()));
        e.qr_confirm.set(Some(7));
        e.qr_svg.set(Some("<svg/>".into()));
        let generation = e.request.get_untracked();
        e.conceal();
        assert!(e.revealed.get_untracked().is_none());
        assert!(e.qr_confirm.get_untracked().is_none());
        assert!(e.qr_svg.get_untracked().is_none());
        assert_eq!(e.request.get_untracked(), generation.wrapping_add(1));
        text("concealed")
    }
    let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ConcealPreview>());
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("concealed").unwrap();
}
#[test]
fn release_if_clean_drops_only_a_clean_open_document() {
    #[component]
    fn ReleasePreview() -> impl IntoElement {
        let e = Editor::new();
        // A clean open document is dropped so its YAML buffer does not linger.
        let clean = "mode: global\n";
        e.id.set(Some(3));
        e.hash.set(Some(clashlite::subscriptions::file_hash(clean)));
        e.body.set(SharedString::from(clean));
        e.release_if_clean();
        assert!(e.id.get_untracked().is_none());
        assert!(e.hash.get_untracked().is_none());
        assert!(e.body.get_untracked().is_empty());
        // Unsaved edits survive hiding the window, but the revealed link does not.
        e.id.set(Some(3));
        e.hash.set(Some(clashlite::subscriptions::file_hash(clean)));
        e.body.set(SharedString::from("mode: rule\n"));
        e.revealed.set(Some("https://example.invalid/sub".into()));
        e.release_if_clean();
        assert_eq!(e.id.get_untracked(), Some(3));
        assert!(e.hash.get_untracked().is_some());
        assert_eq!(e.body.get_untracked().as_str(), "mode: rule\n");
        assert!(e.revealed.get_untracked().is_none());
        assert!(e.back());
        assert!(e.discard.get_untracked());
        assert!(e.back());
        assert!(!e.discard.get_untracked());
        assert_eq!(e.id.get_untracked(), Some(3));
        e.body.set(SharedString::from(clean));
        assert!(e.back());
        assert!(!e.back());
        // An open Manage form (no document) is kept intact.
        e.close();
        e.id.set(Some(4));
        e.name.set("demo".into());
        e.release_if_clean();
        assert_eq!(e.id.get_untracked(), Some(4));
        assert_eq!(e.name.get_untracked(), "demo");
        // A save in flight keeps even a clean document open.
        e.hash.set(Some(clashlite::subscriptions::file_hash(clean)));
        e.body.set(SharedString::from(clean));
        e.saving.set(true);
        assert!(e.back());
        e.release_if_clean();
        assert_eq!(e.id.get_untracked(), Some(4));
        assert!(e.hash.get_untracked().is_some());
        text("released")
    }
    let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ReleasePreview>());
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("released").unwrap();
}
