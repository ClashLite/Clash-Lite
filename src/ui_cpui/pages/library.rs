//! Subscription library: import toolbar, equal-height card grid with quota,
//! manage/edit dialogs, compatibility check, history, backup controls.
//! Static counterpart of `src/ui/pages/library.rs` and its submodules;
//! no animation, every state change is instant.

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::service::{Message, Phase};
use clashlite::subscriptions::{Card, FetchVia, Operation, Source};
use cpui::{FileDialog, IconName, Sizing, Style, Ui};
use std::cell::RefCell;
use std::path::PathBuf;

#[derive(Default)]
struct LibState {
    // Manage / editor dialog for one card (or a fresh blank config).
    edit_id: Option<u64>,
    edit_name: String,
    edit_url: String,
    edit_body: String,
    edit_interval: String,
    edit_ua: String,
    edit_auto: bool,
    edit_via: usize,
    edit_patch: String,
    edit_patch_open: bool,
    revealed: Option<String>,
    notice: String,
    // Rendered original text for SaveLocal conflict-less save.
    edit_original: String,
    edit_path: Option<PathBuf>,
    // QR share.
    qr_confirm: Option<u64>,
    qr_svg: Option<String>,
    // Remove confirmation.
    confirm_remove: Option<u64>,
    // History.
    history_id: Option<(u64, String)>,
    histories: Vec<clashlite::subscriptions::Version>,
    history_loading: bool,
    history_loaded_for: Option<u64>,
    history_preview: Option<String>,
    history_name: String,
    // Compatibility check outcome text.
    check_id: Option<u64>,
    check_name: String,
    check_text: String,
    check_running: bool,
    // Merge picker.
    merge_open: bool,
    merge_name: String,
    merge_ids: Vec<u64>,
    // Channel receiver for in-flight history/check reads (kept across frames).
    pending: Option<Pending>,
}

enum Pending {
    History(
        u64,
        async_channel::Receiver<Vec<clashlite::subscriptions::Version>>,
    ),
    Version(async_channel::Receiver<Result<String, String>>),
    Check(u64, std::sync::mpsc::Receiver<Result<String, String>>),
    Link(u64, async_channel::Receiver<Option<String>>),
    QrLink(async_channel::Receiver<Option<String>>),
}

thread_local! {
    static STATE: RefCell<LibState> = RefCell::new(LibState::default());
}

fn with_state<R>(f: impl FnOnce(&mut LibState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn submit(op: Operation) {
    clashlite::session::send(Message::Subscription(op));
}

pub fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}

fn age(time: u64) -> String {
    let f = &clashlite::i18n::t().files;
    if time == 0 {
        return f.never_updated.into();
    }
    match clashlite::subscriptions::now().saturating_sub(time) {
        0..60 => f.just_updated.into(),
        v @ 60..3600 => f.minutes_ago(v / 60),
        v @ 3600..86400 => f.hours_ago(v / 3600),
        v => f.days_ago(v / 86400),
    }
}

fn interval_parse(s: &str) -> Result<Option<u32>, &'static str> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    s.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=10080).contains(n))
        .map(Some)
        .ok_or(clashlite::i18n::t().subscription.interval_range)
}

struct Quota {
    total: u64,
    used: u64,
    remain: u64,
    percent: u8,
    near_limit: bool,
    expiry: Option<String>,
    expired: bool,
}

impl Quota {
    fn from_usage(u: Option<clashlite::subscriptions::Usage>, now: u64) -> Self {
        let Some(u) = u else {
            return Self {
                total: 0,
                used: 0,
                remain: 0,
                percent: 0,
                near_limit: false,
                expiry: None,
                expired: false,
            };
        };
        let used = u.used();
        let percent = if u.total > 0 {
            ((used as f64 / u.total as f64) * 100.)
                .round()
                .clamp(0., 100.) as u8
        } else {
            0
        };
        let (expiry, expired) = match u.expire {
            Some(ts) => {
                let (y, m, d) = clashlite::logs::civil((ts / 86400) as i64);
                (Some(format!("{y}-{m:02}-{d:02}")), ts <= now)
            }
            None => (None, false),
        };
        Self {
            total: u.total,
            used,
            remain: u.total.saturating_sub(used),
            percent,
            near_limit: u.total > 0 && percent >= 90,
            expiry,
            expired,
        }
    }
    fn has_details(&self) -> bool {
        self.total > 0 || self.used > 0 || self.expiry.is_some()
    }
}

fn remove_hint(card: &Card, cards: &[Card], running: bool) -> (String, bool) {
    let f = &clashlite::i18n::t().files;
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
    let next = cards
        .iter()
        .find(|c| c.id != card.id)
        .map_or_else(String::new, |c| c.name.clone());
    (f.remove_replaces_active(&next), true)
}

fn open_manage(card: &Card) {
    with_state(|s| {
        s.edit_id = Some(card.id);
        s.edit_name = card.name.clone();
        s.edit_url.clear();
        s.edit_body.clear();
        s.edit_original.clear();
        s.edit_path = card.local.clone();
        s.edit_interval = card.interval.map(|m| m.to_string()).unwrap_or_default();
        s.edit_ua = card.user_agent.clone().unwrap_or_default();
        s.edit_auto = card.interval.is_some();
        s.edit_via = match card.via {
            FetchVia::Auto => 0,
            FetchVia::Direct => 1,
            FetchVia::Proxy => 2,
        };
        s.edit_patch = card.routes.patch.clone().unwrap_or_default();
        s.edit_patch_open = false;
        s.revealed = None;
        s.notice.clear();
        s.qr_confirm = None;
        s.qr_svg = None;
    });
}

fn open_editor(card: &Card) {
    open_manage(card);
    // Load the local file body synchronously (small config files); the
    // service re-reads on save and reports conflicts there.
    if let Some(path) = &card.local
        && let Ok(text) = std::fs::read_to_string(path)
    {
        with_state(|s| {
            s.edit_original = text.clone();
            s.edit_body = text;
        });
    }
}

fn open_blank() {
    with_state(|s| {
        s.edit_id = None;
        s.edit_name.clear();
        s.edit_url.clear();
        s.edit_body = "mode: rule\nproxies: []\nrules:\n  - MATCH,DIRECT\n".into();
        s.edit_original.clear();
        s.edit_path = None;
        s.edit_interval.clear();
        s.edit_ua.clear();
        s.edit_auto = false;
        s.edit_via = 0;
        s.edit_patch.clear();
        s.edit_patch_open = false;
        s.notice.clear();
        s.revealed = None;
    });
}

fn poll_pending() {
    // Take the pending slot, drain whatever arrived, put it back if still running.
    let pending = with_state(|s| s.pending.take());
    let Some(pending) = pending else { return };
    match pending {
        Pending::History(id, rx) => match rx.try_recv() {
            Ok(list) => with_state(|s| {
                s.histories = list;
                s.history_loading = false;
                s.history_loaded_for = Some(id);
            }),
            Err(async_channel::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::History(id, rx)));
            }
            Err(_) => with_state(|s| {
                s.history_loading = false;
                s.histories.clear();
            }),
        },
        Pending::Version(rx) => match rx.try_recv() {
            Ok(Ok(text)) => with_state(|s| s.history_preview = Some(text)),
            Ok(Err(e)) => with_state(|s| s.notice = e),
            Err(async_channel::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::Version(rx)));
            }
            Err(_) => {}
        },
        Pending::Check(id, rx) => match rx.try_recv() {
            Ok(Ok(text)) => with_state(|s| {
                s.check_running = false;
                s.check_text = text;
                let _ = id;
            }),
            Ok(Err(e)) => with_state(|s| {
                s.check_running = false;
                s.check_text = e;
            }),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::Check(id, rx)));
            }
            Err(_) => with_state(|s| s.check_running = false),
        },
        Pending::Link(id, rx) => match rx.try_recv() {
            Ok(Some(link)) => with_state(|s| s.revealed = Some(link)),
            Ok(None) => with_state(|s| s.revealed = None),
            Err(async_channel::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::Link(id, rx)));
            }
            Err(_) => {
                let _ = id;
            }
        },
        Pending::QrLink(rx) => match rx.try_recv() {
            Ok(Some(link)) => with_state(|s| {
                s.qr_svg = clashlite::qr::encode_svg(&link).ok();
            }),
            Ok(None) => {}
            Err(async_channel::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::QrLink(rx)));
            }
            Err(_) => {}
        },
    }
}

fn check_report(outcome: &clashlite::features::compat::check::CheckOutcome) -> String {
    clashlite::features::compat::check::redacted_report(outcome)
}

fn start_check(id: u64, name: String, draft: Option<String>) {
    with_state(|s| {
        s.check_id = Some(id);
        s.check_name = name.clone();
        s.check_running = true;
        s.check_text.clear();
    });
    let body = draft.or_else(|| {
        // Read the snapshot the service would use for this card.
        clashlite::session::status()
            .library
            .cards
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.local.as_ref())
            .and_then(|p| std::fs::read_to_string(p).ok())
    });
    let Some(body) = body else {
        with_state(|s| {
            s.check_running = false;
            s.check_text = clashlite::i18n::t().files.history_unreadable.into();
        });
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let policy = clashlite::features::compat::check::HostPolicy { ipv6: true };
        let report = clashlite::features::compat::check::check(&body, &policy, &[]);
        let outcome = clashlite::features::compat::check::CheckOutcome {
            report,
            diff: serde_json::Value::Null,
            changes: Vec::new(),
            kernel: clashlite::features::compat::check::KernelVerdict::NotRun,
        };
        let _ = tx.send(Ok(check_report(&outcome)));
    });
    with_state(|s| s.pending = Some(Pending::Check(id, rx)));
}

fn start_history(id: u64, name: String) {
    with_state(|s| {
        s.history_id = Some((id, name));
        s.history_loading = true;
        s.histories.clear();
        s.history_preview = None;
    });
    let (tx, rx) = async_channel::bounded(1);
    clashlite::session::send(Message::ReadHistory(id, tx));
    with_state(|s| s.pending = Some(Pending::History(id, rx)));
}

fn apply_qr_payload(app: &mut CpuiApp, payload: clashlite::qr::Payload) {
    match payload {
        clashlite::qr::Payload::Remote(url) => submit(Operation::Import(Source::Remote(url))),
        clashlite::qr::Payload::Links(links) => submit(Operation::Paste(links)),
    }
    let _ = app;
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    poll_pending();
    let strings = clashlite::i18n::t();
    let f = &strings.files;
    let status = app.status.clone();
    let ready = !status.library.busy && status.phase != Phase::Starting;
    let cards = status.library.cards.clone();
    let now = clashlite::subscriptions::now();

    // Header: page title + extensions entry (opens the enhance overlay in
    // place). NSH `header_controls`: a 28px 999px pill capsule (`chip_action`)
    // with the sliders icon, control fill, 1px edge border, muted label.
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            c::page_title(ui, pal, strings.pages.files);
            ui.spacer();
            let ext_label = strings.studio.enhance_global;
            let ext_icon = app.assets.bitmap(
                "sliders-horizontal",
                include_str!("../../../assets/ui/sliders-horizontal.svg"),
                28,
                Some(pal.muted),
            );
            let mut ext_clicked = false;
            c::hover_fill_look(
                ui.container(
                    Style::row()
                        .h(28.0)
                        .px(12.0)
                        .gap(4.0)
                        .rounded(tokens::PILL_RADIUS)
                        .bg(pal.control)
                        .border(1.0, pal.edge)
                        .items_center()
                        .justify_center(),
                ),
                pal,
            )
            .children(|ui| {
                if let Some(bitmap) = &ext_icon {
                    ui.image(bitmap).size(14.0, 14.0).alt(ext_label.to_owned());
                }
                ui.text(ext_label.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted)
                    .font_medium();
                ext_clicked = c::overlay_click(ui, ext_label, true);
            });
            if ext_clicked {
                super::features::open(app, 0);
            }
        });

    // ---- Toolbar: link field box, paste icon, import icon, split "+" menu.
    ui.column().w(Sizing::FILL).gap(8.0).children(|ui| {
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .children(|ui| {
                // NSH link input: one bordered box (BTN_H, control bg) with
                // the link glyph left inside, the unframed masked input in
                // the middle, and the paste icon right inside; only Download
                // and the split "+" button sit outside.
                ui.container(
                    Style::row()
                        .fill()
                        .h(tokens::BTN_H)
                        .gap(8.0)
                        .items_center()
                        .pl(12.0)
                        .pr(4.0)
                        .rounded(tokens::CONTROL_RADIUS)
                        .border(1.0, pal.edge)
                        .bg(pal.control),
                )
                .focus_within(|s| s.ring(2.0, pal.accent.alpha(0.35)))
                .children(|ui| {
                    if let Some(bitmap) = app.assets.bitmap(
                        "link",
                        include_str!("../../../assets/ui/link.svg"),
                        32,
                        Some(pal.muted),
                    ) {
                        ui.image(&bitmap)
                            .size(15.0, 15.0)
                            .alt(f.paste_link.to_owned());
                    }
                    ui.container(Style::row().fill()).children(|ui| {
                        let _ = ui
                            .text_input(&mut app.drafts.subscription_url)
                            .placeholder(f.paste_link.to_owned())
                            .password()
                            .unframed()
                            .w(Sizing::FILL)
                            .changed();
                    });
                    if let Some(bitmap) = app.assets.bitmap(
                        "clipboard",
                        include_str!("../../../assets/ui/clipboard.svg"),
                        32,
                        Some(pal.muted),
                    ) {
                        let paste_resp = ui
                            .button(f.paste.to_owned())
                            .ghost()
                            .small()
                            .icon(&bitmap)
                            .icon_only()
                            .disabled(!ready)
                            .aria_label(f.paste.to_owned())
                            .tooltip(f.paste.to_owned())
                            .response();
                        c::pointer_cursor(ui, &paste_resp, ready);
                        let paste_clicked = paste_resp.clicked();
                        if paste_clicked {
                            if let Some(text) = ui.clipboard_text() {
                                let trimmed = text.trim().to_owned();
                                if trimmed.is_empty() {
                                    app.notify(ToastLevel::Warn, f.clipboard_empty);
                                } else {
                                    app.drafts.subscription_url = trimmed;
                                }
                            } else {
                                app.notify(ToastLevel::Warn, f.clipboard_empty);
                            }
                        }
                    }
                });
                // Import (primary download icon).
                match app.assets.bitmap(
                    "download",
                    include_str!("../../../assets/ui/download.svg"),
                    32,
                    Some(pal.on_primary),
                ) {
                    Some(bitmap) => {
                        let r = ui
                            .button(f.import.to_owned())
                            .primary()
                            .icon(&bitmap)
                            .icon_only()
                            .disabled(!ready)
                            .aria_label(f.import.to_owned())
                            .tooltip(f.import.to_owned())
                            .response();
                        c::pointer_cursor(ui, &r, ready);
                        if r.clicked() {
                            do_import(app);
                        }
                    }
                    None => {
                        if c::primary_action(ui, f.import, ready) {
                            do_import(app);
                        }
                    }
                }
                // One compact bordered "+v" button (NSH `new_menu` trigger:
                // 32px tall, 12px side padding, plus glyph + chevron tight
                // together) opening the secondary import dropdown: local
                // file, new blank config, paste YAML from the clipboard,
                // QR file / clipboard image.
                let plus_icon = app.assets.bitmap(
                    "plus",
                    include_str!("../../../assets/ui/plus.svg"),
                    30,
                    Some(pal.ink),
                );
                let chev_icon = app.assets.bitmap(
                    "chevron-down",
                    include_str!("../../../assets/ui/chevron-down.svg"),
                    26,
                    Some(pal.muted),
                );
                let mut new_resp = None;
                c::hover_fill_look(
                    ui.container(
                        Style::row()
                            .h(tokens::BTN_H)
                            .px(12.0)
                            .gap(4.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .border(1.0, pal.edge)
                            .bg(pal.control)
                            .items_center()
                            .justify_center(),
                    ),
                    pal,
                )
                .children(|ui| {
                    match (&plus_icon, &chev_icon) {
                        (Some(plus), Some(chev)) => {
                            ui.image(plus).size(15.0, 15.0).alt(f.new_menu.to_owned());
                            ui.image(chev).size(13.0, 13.0).alt(f.new_menu.to_owned());
                        }
                        _ => {
                            ui.text("+v".to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.ink)
                                .font_medium();
                        }
                    }
                    new_resp = Some(c::overlay_response(
                        ui,
                        f.new_menu,
                        ready,
                        Some(f.new_menu.to_owned()),
                    ));
                });
                let new_resp = new_resp.expect("new-menu trigger always built");
                ui.dropdown_menu(&new_resp)
                    .align(cpui::Align::End)
                    .children(|ui| {
                        if ui
                            .menu_item(f.local_file)
                            .icon(IconName::Folder)
                            .disabled(!ready)
                            .clicked()
                        {
                            ui.show_file_dialog(
                                "library-local",
                                FileDialog::open_file().title(f.pick_title.to_owned()),
                            );
                        }
                        if ui
                            .menu_item(clashlite::i18n::t().studio.new_custom)
                            .icon(IconName::FilePlus)
                            .disabled(!ready)
                            .clicked()
                        {
                            open_blank();
                            app.drafts.open_dialog("library-editor");
                        }
                        if ui
                            .menu_item(f.paste)
                            .icon(IconName::FileText)
                            .disabled(!ready)
                            .clicked()
                        {
                            match ui.clipboard_text() {
                                Some(text) if !text.trim().is_empty() => {
                                    open_blank();
                                    with_state(|s| {
                                        s.edit_body = text;
                                        s.edit_original.clear();
                                    });
                                    app.drafts.open_dialog("library-editor");
                                }
                                _ => app.notify(ToastLevel::Warn, f.clipboard_empty),
                            }
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item(f.qr_import)
                            .icon(IconName::FileImage)
                            .disabled(!ready)
                            .clicked()
                        {
                            ui.show_file_dialog(
                                "library-qr-file",
                                FileDialog::open_file().title(f.qr_pick_title.to_owned()),
                            );
                        }
                        if ui
                            .menu_item(f.qr_clipboard)
                            .icon(IconName::Clipboard)
                            .disabled(!ready)
                            .clicked()
                        {
                            match ui.clipboard_image() {
                                Some(image) => match clashlite::qr::decode_bytes(image.png()) {
                                    Ok(payload) => apply_qr_payload(app, payload),
                                    Err(e) => app.notify(ToastLevel::Warn, e),
                                },
                                None => app.notify(ToastLevel::Warn, f.qr_clipboard_empty),
                            }
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item(clashlite::i18n::t().studio.nodes)
                            .icon(IconName::Layers)
                            .clicked()
                        {
                            super::features::open(app, 2);
                        }
                    });
                let remote_count = cards.iter().filter(|c| c.remote).count();
                if remote_count >= 2 && c::compact(ui, f.update_all, ready) {
                    submit(Operation::UpdateAll);
                }
                if status.library.busy
                    && status.library.updates.is_some()
                    && c::compact(ui, f.batch_cancel, !status.library.cancelling)
                {
                    clashlite::session::send(Message::CancelUpdates);
                }
                if cards.len() >= 2 && c::compact(ui, f.merge_title, ready) {
                    with_state(|s| s.merge_open = !s.merge_open);
                }
            });
        // File dialog results (this frame).
        if let Some(paths) = ui
            .file_dialog_result("library-local")
            .map(<[PathBuf]>::to_vec)
            && let Some(path) = paths.into_iter().next()
        {
            submit(Operation::Import(Source::Local(path)));
        }
        if let Some(paths) = ui
            .file_dialog_result("library-qr-file")
            .map(<[PathBuf]>::to_vec)
            && let Some(path) = paths.into_iter().next()
        {
            match clashlite::qr::decode_file(&path) {
                Ok(payload) => apply_qr_payload(app, payload),
                Err(e) => app.notify(ToastLevel::Warn, e),
            }
        }
        // Untouched hint rowsNS: keep-line etc are shown in the manage dialog.
        let _ = Sizing::FILL;
    });

    // Removed-card undo strip.
    if let Some(name) = &status.library.removed {
        c::card(ui, pal, |ui| {
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text(f.removed_line(name)).text_size(tokens::TEXT_SMALL);
                ui.text(f.removed_hint.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.spacer();
                if c::action(ui, f.undo_remove, ready) {
                    submit(Operation::UndoRemove);
                }
                if c::ghost_action(ui, strings.common.close, true) {
                    clashlite::session::send(Message::DismissRemoval);
                }
            });
        });
    }

    // Last batch summary with retry.
    if let Some(batch) = status
        .library
        .updates
        .as_ref()
        .filter(|_| !status.library.busy)
        && (!batch.failed.is_empty() || !batch.cancelled.is_empty())
    {
        let failed = batch.failed.clone();
        let retry: Vec<u64> = failed.iter().map(|(id, _)| *id).collect();
        c::card(ui, pal, |ui| {
            ui.text(batch.summary())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            for (id, reason) in &failed {
                let name = cards
                    .iter()
                    .find(|c| c.id == *id)
                    .map_or_else(String::new, |c| c.name.clone());
                ui.text(name)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                ui.text(reason.clone())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.warn);
            }
            if !retry.is_empty() && c::compact(ui, f.batch_retry_failed, true) {
                submit(Operation::UpdateMany(retry.clone()));
            }
        });
    }

    // Merge picker.
    let merge_open = with_state(|s| s.merge_open);
    if merge_open && cards.len() >= 2 {
        render_merge(ui, app, pal, &cards, ready);
    }

    // Empty state (NSH `library-empty`): 64px vertical padding, centered
    // 44px muted icon over the muted body text — no card frame.
    if cards.is_empty() {
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .py(64.0)
                .gap(12.0)
                .items_center()
                .justify_center(),
        )
        .children(|ui| {
            if let Some(bitmap) = app.assets.bitmap(
                "empty-subscriptions",
                include_str!("../../../assets/ui/empty-subscriptions.svg"),
                88,
                Some(pal.muted),
            ) {
                ui.image(&bitmap).size(44.0, 44.0).alt(f.empty.to_owned());
            }
            ui.text(f.empty.to_owned())
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.muted);
        });
    } else {
        // Equal-height two-column grid (one column for a single card).
        let cols = if cards.len() == 1 { 1 } else { 2 };
        let mut idx = 0;
        while idx < cards.len() {
            let row_cards: Vec<Card> = cards[idx..(idx + cols).min(cards.len())].to_vec();
            let n = row_cards.len();
            ui.container(Style::row().w(Sizing::FILL).gap(12.0).items_stretch())
                .children(|ui| {
                    for card in &row_cards {
                        ui.container(Style::column().fill().gap(4.0))
                            .children(|ui| {
                                render_card(ui, app, pal, card, ready, now);
                            });
                    }
                    for _ in n..cols {
                        ui.container(Style::column().fill()).children(|_| {});
                    }
                });
            idx += cols;
        }
    }

    // Dialogs.
    render_manage_dialog(ui, app, pal, &cards, ready);
    render_remove_confirm(ui, app, pal, &cards, ready, &status);
    render_history_dialog(ui, app, pal, ready);
    render_check_dialog(ui, app, pal);
    render_qr_dialog(ui, app, pal, &cards);
}

fn do_import(app: &mut CpuiApp) {
    let f = &clashlite::i18n::t().files;
    let value = app.drafts.subscription_url.trim().to_owned();
    if value.is_empty() {
        app.notify(ToastLevel::Warn, f.link_required);
        return;
    }
    let http = ["http://", "https://"].iter().any(|s| {
        value
            .get(..s.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(s))
    });
    if http {
        if Source::Remote(value.clone()).validate().is_err() {
            app.notify(
                ToastLevel::Warn,
                clashlite::i18n::t().subscription.invalid_link,
            );
            return;
        }
        submit(Operation::Import(Source::Remote(value)));
    } else {
        submit(Operation::Paste(value));
    }
    app.drafts.subscription_url.clear();
}

/// Card secondary menu shared by the `...` trigger and the whole-card
/// right-click menu (NSH `build_card_menu_items` + `menu_popup_style`:
/// theme menu panel, `surface` fill, 1px `edge` border, hover-filled
/// rows, a divider before the red remove item at the end). A separator is
/// emitted only immediately before a section that actually renders an
/// item (`need_sep` guard), so two never stack and none trails.
fn card_menu_items(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    card: &Card,
    ready: bool,
    idx: usize,
    total_cards: usize,
) {
    let f = &clashlite::i18n::t().files;
    // A separator is owed before the second section; the edit-item guard
    // below pays it (and clears the flag) only when that item renders.
    let mut need_sep = true;
    if !card.active
        && ui
            .menu_item(clashlite::i18n::t().common.switch)
            .icon(IconName::Power)
            .disabled(!ready)
            .clicked()
    {
        submit(Operation::Select(card.id));
    }
    if ui
        .menu_item(clashlite::i18n::t().common.update)
        .icon(IconName::Refresh)
        .disabled(!ready)
        .clicked()
    {
        submit(Operation::Update(card.id));
    }
    if ui
        .menu_item(f.manage_subscription)
        .icon(IconName::Settings)
        .disabled(!ready)
        .clicked()
    {
        app.drafts.selected_subscription = Some(card.id);
        open_manage(card);
        app.drafts.open_dialog("library-manage");
    }
    if ui
        .menu_item(f.check_title)
        .icon(IconName::ShieldCheck)
        .clicked()
    {
        start_check(card.id, card.name.clone(), None);
    }
    if ui
        .menu_item(f.history_title)
        .icon(IconName::History)
        .clicked()
    {
        start_history(card.id, card.name.clone());
    }
    // Second section: local-file edit (only when the card has one), then
    // enhance and copy-custom, which NSH always renders.
    if card.local.is_some() {
        if need_sep {
            ui.menu_separator();
            need_sep = false;
        }
        if ui
            .menu_item(f.edit_file)
            .icon(IconName::Edit)
            .disabled(!ready)
            .clicked()
        {
            open_editor(card);
            app.drafts.open_dialog("library-editor");
        }
    }
    if need_sep {
        ui.menu_separator();
    }
    let applied = card
        .draft
        .as_ref()
        .is_some_and(|(key, _)| key.starts_with("enhanced:"));
    let enhance_label = if applied {
        clashlite::features::enhance::i18n::tr("enhance.ui.open_applied")
    } else {
        clashlite::i18n::t().studio.enhance
    };
    if ui
        .menu_item(enhance_label)
        .icon(IconName::Sparkle)
        .clicked()
    {
        super::features::open(app, 0);
    }
    if ui
        .menu_item(clashlite::i18n::t().studio.copy_custom)
        .icon(IconName::Copy)
        .disabled(!ready)
        .clicked()
    {
        super::features::open(app, 2);
    }
    // Reorder section: only when it renders at least one item.
    need_sep = true;
    if total_cards > 1 && (idx > 0 || idx + 1 < total_cards) {
        if need_sep {
            ui.menu_separator();
        }
        if idx > 0
            && ui
                .menu_item(f.pin_top)
                .icon(IconName::Pin)
                .disabled(!ready)
                .clicked()
        {
            submit(Operation::Reorder { id: card.id, to: 0 });
        }
        if idx > 0
            && ui
                .menu_item(f.move_up)
                .icon(IconName::ArrowUp)
                .disabled(!ready)
                .clicked()
        {
            submit(Operation::Reorder {
                id: card.id,
                to: idx - 1,
            });
        }
        if idx + 1 < total_cards
            && ui
                .menu_item(f.move_down)
                .icon(IconName::ArrowDown)
                .disabled(!ready)
                .clicked()
        {
            submit(Operation::Reorder {
                id: card.id,
                to: idx + 1,
            });
        }
    }
    // Remove always renders, so its divider is always due here.
    need_sep = true;
    if need_sep {
        ui.menu_separator();
    }
    if ui
        .menu_item(clashlite::i18n::t().common.remove)
        .icon(IconName::Trash)
        .disabled(!ready)
        .danger()
        .clicked()
    {
        with_state(|s| s.confirm_remove = Some(card.id));
    }
}

fn render_card(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    card: &Card,
    ready: bool,
    now: u64,
) {
    let refreshing = app.status.library.refreshing;
    let total_cards = app.status.library.cards.len();
    let f = &clashlite::i18n::t().files;
    let quota = Quota::from_usage(card.usage, now);
    let selected = app.drafts.selected_subscription == Some(card.id);
    let bg = pal.surface;
    let border = if selected {
        pal.selected_edge
    } else {
        pal.edge
    };
    let idx = app
        .status
        .library
        .cards
        .iter()
        .position(|c| c.id == card.id)
        .unwrap_or(0);
    let spinning = refreshing == Some(card.id);

    let mut meta_parts: Vec<String> = Vec::new();
    if let Some(n) = card.nodes {
        meta_parts.push(f.nodes(n));
    }
    meta_parts.push(age(card.updated));
    if card.routes.patch.is_some() {
        meta_parts.push(f.patch_active.to_owned());
    }
    if let Some(m) = card.interval {
        meta_parts.push(f.auto_every(m));
    }

    let mut card_resp: Option<cpui::Response> = None;
    c::card_tinted(ui, pal, bg, border, |ui| {
        // Whole-card overlay: the right-click menu trigger (NSH wraps the
        // card in `context_menu`); later siblings paint and hit-test above.
        card_resp = Some(c::overlay_response(ui, &card.name, true, None));
        // Title + meta grouped tight (4px) like NSH.
        ui.column().w(Sizing::FILL).gap(4.0).children(|ui| {
            // Header: name (opens manage), active mark, refresh icon, overflow menu.
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        // NSH title link: name hovers with `hover_fill`.
                        c::hover_fill_look(
                            ui.container(
                                Style::row()
                                    .items_center()
                                    .px(4.0)
                                    .mx(-4.0)
                                    .rounded(tokens::CONTROL_RADIUS),
                            ),
                            pal,
                        )
                        .children(|ui| {
                            ui.text(card.name.clone())
                                .text_size(tokens::TEXT_TITLE)
                                .text_color(pal.ink)
                                .font_semibold();
                            let clicked = c::overlay_response(
                                ui,
                                &format!("{} · {}", card.name, f.manage_subscription),
                                ready,
                                Some(card.name.clone()),
                            )
                            .clicked();
                            if clicked {
                                app.drafts.selected_subscription = Some(card.id);
                                open_manage(card);
                                app.drafts.open_dialog("library-manage");
                            }
                        });
                        if card.active {
                            // NSH active mark: a 16px blue circle holding a
                            // white check, then blue Medium `使用中` text — no
                            // pill behind the label.
                            ui.row().gap(4.0).items_center().children(|ui| {
                                ui.container(
                                    Style::row()
                                        .w(16.0)
                                        .h(16.0)
                                        .rounded(tokens::PILL_RADIUS)
                                        .bg(pal.accent)
                                        .items_center()
                                        .justify_center(),
                                )
                                .children(|ui| {
                                    match app.assets.bitmap(
                                        "check",
                                        include_str!("../../../assets/ui/check.svg"),
                                        20,
                                        Some(pal.on_primary),
                                    ) {
                                        Some(bitmap) => {
                                            ui.image(&bitmap)
                                                .size(10.0, 10.0)
                                                .alt(f.in_use.to_owned());
                                        }
                                        None => {
                                            ui.text("✓".to_owned())
                                                .text_size(10.0)
                                                .text_color(pal.on_primary)
                                                .font_bold();
                                        }
                                    }
                                });
                                ui.text(f.in_use.to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.accent)
                                    .font_medium();
                            });
                        }
                    });
                    ui.row().gap(4.0).items_center().children(|ui| {
                        let update_label = clashlite::i18n::t().common.update;
                        match app.assets.bitmap(
                            "refresh",
                            include_str!("../../../assets/ui/refresh.svg"),
                            32,
                            Some(if spinning { pal.accent } else { pal.muted }),
                        ) {
                            Some(bitmap) => {
                                let r = ui
                                    .button(update_label.to_owned())
                                    .ghost()
                                    .small()
                                    .icon(&bitmap)
                                    .icon_only()
                                    .disabled(!ready)
                                    .aria_label(update_label.to_owned())
                                    .tooltip(update_label.to_owned())
                                    .response();
                                c::pointer_cursor(ui, &r, ready);
                                if r.clicked() {
                                    submit(Operation::Update(card.id));
                                }
                            }
                            None => {
                                if c::icon_button(ui, pal, "↻", update_label, ready, spinning) {
                                    submit(Operation::Update(card.id));
                                }
                            }
                        }
                        let more_resp = match app.assets.bitmap(
                            "more-horizontal",
                            include_str!("../../../assets/ui/more-horizontal.svg"),
                            32,
                            Some(pal.muted),
                        ) {
                            Some(bitmap) => ui
                                .button("...".to_owned())
                                .ghost()
                                .small()
                                .icon(&bitmap)
                                .icon_only()
                                .aria_label("...".to_owned())
                                .tooltip("...".to_owned())
                                .response(),
                            None => ui.button("•••").ghost().small().response(),
                        };
                        c::pointer_cursor(ui, &more_resp, true);
                        ui.dropdown_menu(&more_resp)
                            .align(cpui::Align::End)
                            .children(|ui| {
                                card_menu_items(ui, app, card, ready, idx, total_cards);
                            });
                    });
                });
            if !meta_parts.is_empty() {
                ui.text(meta_parts.join("  ·  "))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        });
        if quota.has_details() {
            render_quota(ui, app, pal, &quota);
        }
    });
    if let Some(resp) = &card_resp {
        ui.context_menu(resp).children(|ui| {
            card_menu_items(ui, app, card, ready, idx, total_cards);
        });
    }
}

/// NSH `quota_body`: bottom-aligned stats row (12px gap) with a bold
/// remaining figure, a spacer pushing the calendar expiry to the right
/// edge, then a thin bar filled by the *remaining* ratio 10px below,
/// carrying used/percent in its tooltip (no inline usage or `%` line).
fn render_quota(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, q: &Quota) {
    let f = &clashlite::i18n::t().files;
    let has_left = q.total > 0 || q.used > 0;
    ui.column().gap(0.0).children(|ui| {
        ui.row()
            .w(Sizing::FILL)
            .gap(12.0)
            .items_end()
            .children(|ui| {
                if q.total > 0 {
                    let (num, unit) = split_metric(bytes(q.remain));
                    let suffix = if unit.is_empty() {
                        f.remaining_unit_suffix.to_owned()
                    } else {
                        format!("{unit} {}", f.remaining_unit_suffix)
                    };
                    ui.row().gap(6.0).items_end().children(|ui| {
                        ui.text(num)
                            .text_size(tokens::TEXT_PAGE)
                            .font_bold()
                            .text_color(if q.near_limit { pal.warn } else { pal.ink });
                        ui.text(suffix)
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                    });
                } else if q.used > 0 {
                    ui.text(f.used(bytes(q.used)).to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                }
                if has_left && q.expiry.is_some() {
                    ui.spacer();
                }
                if let Some(date) = &q.expiry {
                    let color = if q.expired { pal.danger } else { pal.muted };
                    let label = if q.expired {
                        f.expired(date.clone())
                    } else {
                        f.expires(date.clone())
                    };
                    ui.row().gap(6.0).items_center().children(|ui| {
                        if let Some(bitmap) = app.assets.bitmap(
                            "calendar",
                            include_str!("../../../assets/ui/calendar.svg"),
                            28,
                            Some(color),
                        ) {
                            ui.image(&bitmap).size(14.0, 14.0).alt(label.clone());
                        }
                        ui.text(label)
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(color);
                    });
                }
            });
        if q.total > 0 {
            let ratio = (q.remain as f64 / q.total as f64).clamp(0.0, 1.0);
            let tip = f.usage_tooltip(bytes(q.total), bytes(q.used), q.percent, bytes(q.remain));
            ui.container(Style::column().w(Sizing::FILL).pt(10.0))
                .children(|ui| {
                    let _ = ui.progress(ratio).tooltip(tip);
                });
        }
    });
}

fn split_metric(formatted: String) -> (String, String) {
    match formatted.split_once(' ') {
        Some((n, u)) => (n.to_owned(), u.to_owned()),
        None => (formatted, String::new()),
    }
}

fn render_merge(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, cards: &[Card], ready: bool) {
    let f = &clashlite::i18n::t().files;
    let (ids, count) = with_state(|s| (s.merge_ids.clone(), s.merge_ids.len()));
    c::card(ui, pal, |ui| {
        c::section_header(
            ui,
            pal,
            f.merge_title,
            Some(&f.merge_selected(count)),
            |ui| {
                if c::ghost_action(ui, clashlite::i18n::t().common.close, true) {
                    with_state(|s| {
                        s.merge_open = false;
                        s.merge_ids.clear();
                    });
                }
            },
        );
        ui.row().gap(6.0).children(|ui| {
            for card in cards {
                let picked = ids.contains(&card.id);
                if c::filter_chip(ui, pal, &card.name, picked, ready) {
                    with_state(|s| {
                        if let Some(pos) = s.merge_ids.iter().position(|x| *x == card.id) {
                            s.merge_ids.remove(pos);
                        } else {
                            s.merge_ids.push(card.id);
                        }
                    });
                }
            }
        });
        with_state(|s| {
            let _ = c::field(ui, pal, &mut s.merge_name, f.merge_name, false);
        });
        ui.row().gap(8.0).justify_end().children(|ui| {
            if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                with_state(|s| {
                    s.merge_open = false;
                    s.merge_ids.clear();
                    s.merge_name.clear();
                });
            }
            if c::primary_action(ui, f.merge_action, ready && count >= 2) {
                let (name, ids) = with_state(|s| {
                    let v = (s.merge_name.clone(), s.merge_ids.clone());
                    s.merge_open = false;
                    s.merge_ids.clear();
                    s.merge_name.clear();
                    v
                });
                submit(Operation::Merge { name, ids });
                let _ = app;
            }
        });
    });
}

fn render_manage_dialog(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    cards: &[Card],
    ready: bool,
) {
    if !app.drafts.dialog_open("library-manage") && !app.drafts.dialog_open("library-editor") {
        return;
    }
    let edit_id = with_state(|s| s.edit_id);
    let is_editor = app.drafts.dialog_open("library-editor");
    let card = edit_id.and_then(|id| cards.iter().find(|c| c.id == id).cloned());
    let title = if is_editor {
        clashlite::i18n::t().files.editor.title.to_owned()
    } else if let Some(c) = &card {
        format!(
            "{} · {}",
            c.name,
            clashlite::i18n::t().files.manage_subscription
        )
    } else {
        clashlite::i18n::t().files.manage_subscription.to_owned()
    };
    c::overlay_panel(ui, pal, 560.0, |ui| {
        ui.heading(title.clone());
        {
            let f = &clashlite::i18n::t().files;
            with_state(|s| {
                let _ = c::field(ui, pal, &mut s.edit_name, f.name, false);
            });
            if card.as_ref().is_some_and(|c| !c.remote) || edit_id.is_none() {
                // URL field doubles as the new-link field for remote cards; blank configs use it too.
                if edit_id.is_none() {
                    with_state(|s| {
                        let _ = c::field(ui, pal, &mut s.edit_url, f.paste_link, false);
                    });
                }
            } else if card.as_ref().is_some_and(|c| c.remote) {
                let revealed = with_state(|s| s.revealed.clone());
                let shown = revealed.as_deref().unwrap_or(f.hidden_link);
                ui.row().gap(6.0).items_center().children(|ui| {
                    ui.text(shown.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.muted);
                    if c::compact(ui, if revealed.is_some() { "◉" } else { "◎" }, true) {
                        if revealed.is_some() {
                            with_state(|s| s.revealed = None);
                        } else if let Some(id) = edit_id {
                            let (tx, rx) = async_channel::bounded(1);
                            clashlite::session::send(Message::ReadLink(id, tx));
                            with_state(|s| s.pending = Some(Pending::Link(id, rx)));
                        }
                    }
                    if c::compact(ui, clashlite::i18n::t().common.copy, true) {
                        if let Some(link) = &revealed {
                            ui.copy_text(link.clone());
                            app.notify(ToastLevel::Success, f.copied);
                        } else if let Some(id) = edit_id {
                            let (tx, rx) = async_channel::bounded(1);
                            clashlite::session::send(Message::ReadLink(id, tx));
                            with_state(|s| s.pending = Some(Pending::Link(id, rx)));
                        }
                    }
                    if c::compact(ui, f.qr_share, ready)
                        && let Some(id) = edit_id
                    {
                        with_state(|s| s.qr_confirm = Some(id));
                    }
                });
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.edit_url, f.new_link, false);
                });
                ui.row().gap(8.0).items_center().children(|ui| {
                    ui.text(f.keep_link_hint.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                    if c::compact(ui, f.save_local_copy, ready)
                        && let Some(c) = &card
                    {
                        let base: String = c.name.chars().take(56).collect();
                        submit(Operation::SaveLocalCopy {
                            id: c.id,
                            name: f.local_copy_name(&base),
                        });
                    }
                });
                // Auto-update interval + fetch-via + UA + timeout.
                with_state(|s| {
                    let _ = c::switch(ui, pal, f.auto_update, &mut s.edit_auto, ready);
                });
                let auto = with_state(|s| s.edit_auto);
                if auto {
                    ui.row().gap(6.0).items_center().children(|ui| {
                        ui.text(f.every.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                        with_state(|s| {
                            let _ = c::field(ui, pal, &mut s.edit_interval, "60", false);
                        });
                        ui.text(f.minutes_update.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                    });
                }
                ui.row().gap(6.0).items_center().children(|ui| {
                    ui.text(f.fetch_via.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                    with_state(|s| {
                        let items = [f.fetch_auto, f.fetch_direct, f.fetch_proxy];
                        let _ = c::segmented_bar(ui, pal, f.fetch_via, &mut s.edit_via, &items);
                    });
                });
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.edit_ua, f.user_agent_placeholder, false);
                });
                // Filter / rename transforms are edited through the patch + node filters in NSH;
                // CPUI exposes the patch editor below and keeps transforms untouched on save.
            }
            // YAML patch editor (existing cards).
            if card.is_some() {
                let open = with_state(|s| s.edit_patch_open);
                if c::compact(ui, if open { f.patch_hide } else { f.patch_edit }, true) {
                    with_state(|s| s.edit_patch_open = !s.edit_patch_open);
                }
                if open {
                    ui.text(f.patch_order.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.muted);
                    with_state(|s| {
                        let _ =
                            c::multiline_field(ui, pal, &mut s.edit_patch, f.patch_hint, 4, true);
                    });
                }
            }
            // Editor body for local-file / blank editing.
            if is_editor {
                let notice = with_state(|s| s.notice.clone());
                if !notice.is_empty() {
                    ui.text(notice)
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.warn);
                }
                with_state(|s| {
                    let _ =
                        c::multiline_field(ui, pal, &mut s.edit_body, f.editor.content, 10, true);
                });
                if card.is_some() {
                    ui.row().gap(6.0).children(|ui| {
                        if c::compact(ui, f.editor.check, true)
                            && let Some(c) = &card
                        {
                            let body = with_state(|s| s.edit_body.clone());
                            start_check(c.id, c.name.clone(), Some(body));
                        }
                    });
                }
            }
            let notice = with_state(|s| s.notice.clone());
            if !notice.is_empty() && !is_editor {
                ui.text(notice)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.warn);
            }
        }
        c::dialog_footer(ui, pal, |ui| {
            if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                app.drafts.close_dialog();
                with_state(|s| {
                    s.revealed = None;
                    s.qr_svg = None;
                    s.qr_confirm = None;
                });
            }
            if is_editor {
                if c::primary_action(ui, clashlite::i18n::t().files.editor.save, ready) {
                    save_editor(app, &card);
                }
            } else if c::primary_action(ui, clashlite::i18n::t().common.save, ready) {
                save_manage(app, &card);
            }
            if is_editor && c::compact(ui, clashlite::i18n::t().files.patch_save, ready) {
                save_patch(app);
            }
        });
    });
}

fn via_of(i: usize) -> FetchVia {
    match i {
        1 => FetchVia::Direct,
        2 => FetchVia::Proxy,
        _ => FetchVia::Auto,
    }
}

fn save_manage(app: &mut CpuiApp, card: &Option<Card>) {
    let (name, url, interval_s, ua, auto, via_idx) = with_state(|s| {
        (
            s.edit_name.clone(),
            s.edit_url.clone(),
            s.edit_interval.clone(),
            s.edit_ua.clone(),
            s.edit_auto,
            s.edit_via,
        )
    });
    let Some(card) = card else {
        // Blank config save: URL import, pasted links, or local body via Paste fallback.
        save_blank(app, &name, &url);
        return;
    };
    if name.trim().is_empty() {
        app.notify(ToastLevel::Warn, clashlite::i18n::t().files.name);
        with_state(|s| s.notice = clashlite::i18n::t().files.name.to_owned());
        return;
    }
    let interval = if card.remote {
        match interval_parse(if auto { &interval_s } else { "" }) {
            Ok(v) => v,
            Err(e) => {
                app.notify(ToastLevel::Warn, e);
                return;
            }
        }
    } else {
        None
    };
    let source = if card.remote && !url.trim().is_empty() {
        match Source::Remote(url.trim().to_owned()).validate() {
            Ok(s) => Some(s),
            Err(_) => {
                app.notify(
                    ToastLevel::Warn,
                    clashlite::i18n::t().subscription.invalid_link,
                );
                return;
            }
        }
    } else {
        None
    };
    submit(Operation::Edit {
        id: card.id,
        name: name.trim().to_owned(),
        source,
        interval,
        via: via_of(via_idx),
        user_agent: (!ua.trim().is_empty()).then(|| ua.trim().to_owned()),
        timeout_secs: None,
        transform: None,
    });
    app.drafts.close_dialog();
    app.notify(ToastLevel::Success, clashlite::i18n::t().common.saved);
}

fn save_blank(app: &mut CpuiApp, name: &str, url: &str) {
    let _ = name;
    let body = with_state(|s| s.edit_body.clone());
    let url = url.trim();
    if !url.is_empty() {
        let http = ["http://", "https://"].iter().any(|s| {
            url.get(..s.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(s))
        });
        if http {
            submit(Operation::Import(Source::Remote(url.to_owned())));
        } else {
            submit(Operation::Paste(url.to_owned()));
        }
        app.drafts.close_dialog();
        app.notify(ToastLevel::Success, clashlite::i18n::t().common.saved);
        return;
    }
    // No existing card to attach a draft to: hand the body to the service as
    // pasted share links; it reports invalid input itself.
    if body.trim().is_empty() {
        app.notify(ToastLevel::Warn, clashlite::i18n::t().files.link_required);
        with_state(|s| s.notice = clashlite::i18n::t().files.link_required.to_owned());
    } else {
        submit(Operation::Paste(body));
        app.drafts.close_dialog();
    }
}

fn save_editor(app: &mut CpuiApp, card: &Option<Card>) {
    let Some(card) = card else {
        let (name, url) = with_state(|s| (s.edit_name.clone(), s.edit_url.clone()));
        save_blank(app, &name, &url);
        return;
    };
    let (body, original) = with_state(|s| (s.edit_body.clone(), s.edit_original.clone()));
    if body.trim().is_empty() {
        app.notify(ToastLevel::Warn, clashlite::i18n::t().files.editor.content);
        return;
    }
    submit(Operation::SaveLocal {
        id: card.id,
        original,
        text: body,
    });
    app.drafts.close_dialog();
}

fn save_patch(app: &mut CpuiApp) {
    let id_patch = with_state(|s| (s.edit_id, s.edit_patch.clone()));
    let Some(id) = id_patch.0 else { return };
    let patch = id_patch.1;
    submit(Operation::Patch {
        id,
        patch: (!patch.trim().is_empty()).then_some(patch),
    });
    app.drafts.close_dialog();
    app.notify(ToastLevel::Success, clashlite::i18n::t().common.saved);
}

fn render_remove_confirm(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    cards: &[Card],
    ready: bool,
    status: &clashlite::service::Status,
) {
    let Some(id) = with_state(|s| s.confirm_remove) else {
        return;
    };
    let Some(card) = cards.iter().find(|c| c.id == id).cloned() else {
        with_state(|s| s.confirm_remove = None);
        return;
    };
    let running = status.phase == Phase::Running && status.network.active();
    let (impact, allowed) = remove_hint(&card, cards, running);
    let f = &clashlite::i18n::t().files;
    c::modal_shell(
        ui,
        pal,
        &f.remove_title(card.name.clone()),
        |ui| {
            ui.text(impact.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(if allowed { pal.ink } else { pal.warn });
            ui.text(f.remove_hint.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        },
        |ui| {
            c::dialog_footer(ui, pal, |ui| {
                if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                    with_state(|s| s.confirm_remove = None);
                }
                if c::danger_action(ui, f.remove_action, ready && allowed) {
                    with_state(|s| s.confirm_remove = None);
                    submit(Operation::Remove(id));
                }
            });
        },
    );
    let _ = app;
}

fn render_history_dialog(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, ready: bool) {
    let Some((id, name)) = with_state(|s| s.history_id.clone()) else {
        return;
    };
    let f = &clashlite::i18n::t().files;
    let (loading, versions, preview) = with_state(|s| {
        (
            s.history_loading,
            s.histories.clone(),
            s.history_preview.clone(),
        )
    });
    c::modal_shell(
        ui,
        pal,
        f.history_title,
        |ui| {
            ui.text(name.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            ui.text(f.history_hint(versions.len().min(10)).to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            if loading {
                ui.text(f.history_loading.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            } else if versions.is_empty() {
                ui.text(f.history_empty.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            } else {
                for v in &versions {
                    let _kind = history_kind(&v.kind);
                    ui.row().gap(6.0).items_center().children(|ui| {
                        ui.text(
                            f.history_line(history_kind(&v.kind).as_str(), history_when(v.saved))
                                .to_owned(),
                        )
                        .text_size(tokens::TEXT_SMALL);
                        if c::compact(ui, f.history_preview, true) {
                            let (tx, rx) = async_channel::bounded(1);
                            clashlite::session::send(Message::ReadVersion {
                                id,
                                version: v.id.clone(),
                                tx,
                            });
                            with_state(|s| s.pending = Some(Pending::Version(rx)));
                        }
                        if c::compact(ui, f.history_restore, ready) {
                            submit(Operation::RestoreVersion {
                                id,
                                version: v.id.clone(),
                            });
                            with_state(|s| s.history_id = None);
                        }
                    });
                }
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.history_name, f.history_name, false);
                });
                if c::action(ui, f.history_save_as, ready) {
                    let nm = with_state(|s| s.history_name.clone());
                    if let Some(v) = versions.first() {
                        let name2 = if nm.trim().is_empty() {
                            format!("{} ({})", name, v.id)
                        } else {
                            nm.trim().to_owned()
                        };
                        submit(Operation::SaveVersionAs {
                            id,
                            version: v.id.clone(),
                            name: name2,
                        });
                        with_state(|s| s.history_id = None);
                    }
                }
            }
            if let Some(text) = &preview {
                ui.text(text.clone())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
                if c::compact(ui, clashlite::i18n::t().common.copy, true) {
                    ui.copy_text(text.clone());
                    app.notify(ToastLevel::Success, f.copied);
                }
            }
        },
        |ui| {
            c::dialog_footer(ui, pal, |ui| {
                if c::action(ui, clashlite::i18n::t().common.close, true) {
                    with_state(|s| {
                        s.history_id = None;
                        s.history_preview = None;
                    });
                }
            });
        },
    );
}

fn history_kind(kind: &str) -> String {
    let f = &clashlite::i18n::t().files;
    match kind {
        "edit" => f.history_kind_edit.to_owned(),
        "restore" => f.history_kind_restore.to_owned(),
        _ => f.history_kind_update.to_owned(),
    }
}

fn history_when(time: u64) -> String {
    let f = &clashlite::i18n::t().files;
    if time == 0 {
        return f.history_now.into();
    }
    match clashlite::subscriptions::now().saturating_sub(time) {
        0..60 => f.history_now.into(),
        v @ 60..3600 => f.history_minutes_ago(v / 60),
        v @ 3600..86400 => f.history_hours_ago(v / 3600),
        v => f.history_days_ago(v / 86400),
    }
}

fn render_check_dialog(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let (Some(id), name) = (
        with_state(|s| s.check_id),
        with_state(|s| s.check_name.clone()),
    ) else {
        return;
    };
    let _ = id;
    let f = &clashlite::i18n::t().files;
    let (running, text) = with_state(|s| (s.check_running, s.check_text.clone()));
    let title = format!("{} · {}", f.check_title, name);
    c::modal_shell(
        ui,
        pal,
        &title,
        |ui| {
            ui.text(f.check_hint.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            if running {
                ui.text(f.check_running.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            } else if !text.is_empty() {
                ui.text(text.clone()).text_size(tokens::TEXT_SMALL);
            } else {
                ui.text(f.check_no_issues.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
            ui.row().gap(6.0).children(|ui| {
                if c::compact(ui, f.check_run, true) {
                    start_check(id, name.clone(), None);
                }
                if c::compact(ui, f.check_copy, !text.is_empty()) {
                    ui.copy_text(text.clone());
                    app.notify(ToastLevel::Success, f.check_copied);
                }
            });
        },
        |ui| {
            c::dialog_footer(ui, pal, |ui| {
                if c::action(ui, clashlite::i18n::t().common.close, true) {
                    with_state(|s| s.check_id = None);
                }
            });
        },
    );
}

fn render_qr_dialog(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, _cards: &[Card]) {
    let confirm = with_state(|s| s.qr_confirm);
    let svg = with_state(|s| s.qr_svg.clone());
    let Some(id) = confirm.or_else(|| {
        svg.as_ref()
            .map(|_| with_state(|s| s.qr_confirm).unwrap_or(0))
    }) else {
        return;
    };
    let f = &clashlite::i18n::t().files;
    if svg.is_none() {
        c::modal_shell(
            ui,
            pal,
            f.qr_share_title,
            |ui| {
                ui.text(f.qr_share_warning.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.warn);
                ui.text(f.qr_share_hint.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            },
            |ui| {
                c::dialog_footer(ui, pal, |ui| {
                    if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                        with_state(|s| s.qr_confirm = None);
                    }
                    if c::primary_action(ui, f.qr_share_confirm, true) {
                        let (tx, rx) = async_channel::bounded(1);
                        clashlite::session::send(Message::ReadLink(id, tx));
                        with_state(|s| s.pending = Some(Pending::QrLink(rx)));
                    }
                });
            },
        );
        return;
    }
    let svg = svg.unwrap_or_default();
    let _ = id;
    c::modal_shell(
        ui,
        pal,
        f.qr_share_title,
        |ui| {
            c::svg_icon(ui, &mut app.assets, "library-qr-share", &svg, 192, None);
        },
        |ui| {
            c::dialog_footer(ui, pal, |ui| {
                if c::action(ui, clashlite::i18n::t().common.close, true) {
                    with_state(|s| {
                        s.qr_confirm = None;
                        s.qr_svg = None;
                    });
                }
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role};

    fn harness_with_card() -> Harness<CpuiApp> {
        let mut status = clashlite::service::Status::default();
        status.library.cards = vec![test_card()];
        let mut h = Harness::new(CpuiApp::for_test_with_status(std::sync::Arc::new(status)));
        h.app.page = clashlite::preferences::Page::Files;
        h.frame();
        h
    }

    #[test]
    fn library_renders_card_quota_and_toolbar() {
        let mut h = harness_with_card();
        let manage = format!(
            "demo-sub · {}",
            clashlite::i18n::t().files.manage_subscription
        );
        assert!(h.find(Role::Button, &manage).is_some());
        assert!(
            h.find(Role::Button, clashlite::i18n::t().files.import)
                .is_some()
        );
        // Local-file / QR actions live in the one compact "+v" menu.
        h.click(Role::Button, clashlite::i18n::t().files.new_menu);
        assert!(
            h.find(Role::MenuItem, clashlite::i18n::t().files.local_file)
                .is_some()
        );
        assert!(
            h.find(Role::MenuItem, clashlite::i18n::t().files.qr_clipboard)
                .is_some()
        );
        assert!(
            h.find(Role::MenuItem, clashlite::i18n::t().studio.new_custom)
                .is_some()
        );
        assert!(
            h.find(Role::MenuItem, clashlite::i18n::t().files.paste)
                .is_some()
        );
        // The extension capsule is a pill button named by its label.
        assert!(
            h.find(Role::Button, clashlite::i18n::t().studio.enhance_global)
                .is_some()
        );
    }

    #[test]
    fn extensions_entry_opens_overlay_without_leaving_library() {
        let mut h = harness_with_card();
        h.click(Role::Button, clashlite::i18n::t().studio.enhance_global);
        assert!(h.app.drafts.dialog_open("feature-enhance"));
        assert_eq!(h.app.page, clashlite::preferences::Page::Files);
        // The overlay renders the enhance editor (新建扩展 action).
        let new_extension = clashlite::i18n::feature_tr(
            clashlite::i18n::feature_locales::ENHANCE,
            "enhance.v4.new_extension",
        )
        .unwrap_or("");
        assert!(h.find(Role::Button, new_extension).is_some());
    }

    #[test]
    fn quota_percent_and_age() {
        let q = Quota::from_usage(
            Some(clashlite::subscriptions::Usage {
                upload: 100,
                download: 200,
                total: 1000,
                expire: None,
            }),
            100,
        );
        assert_eq!(q.used, 300);
        assert_eq!(q.percent, 30);
        assert!(!q.near_limit);
        assert!(
            age(0).contains(
                &clashlite::i18n::t()
                    .files
                    .never_updated
                    .to_owned()
                    .chars()
                    .take(4)
                    .collect::<String>()
            )
        );
    }

    #[test]
    fn interval_parse_bounds() {
        assert_eq!(interval_parse("").unwrap(), None);
        assert_eq!(interval_parse("60").unwrap(), Some(60));
        assert!(interval_parse("0").is_err());
        assert!(interval_parse("99999").is_err());
    }

    fn test_card() -> Card {
        Card {
            draft: None,
            missing_targets: Vec::new(),
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            routes: clashlite::routing::Routes::default(),
            id: 7,
            name: "demo-sub".into(),
            origin: "hash".into(),
            local: None,
            remote: true,
            active: true,
            updated: clashlite::subscriptions::now(),
            nodes: Some(3),
            usage: Some(clashlite::subscriptions::Usage {
                upload: 100,
                download: 200,
                total: 1000,
                expire: None,
            }),
        }
    }

    #[test]
    fn remove_hint_blocks_last_running() {
        let card = test_card();
        let (hint, allowed) = remove_hint(&card, std::slice::from_ref(&card), true);
        assert!(!allowed);
        assert!(!hint.is_empty());
    }
}
