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
use cpui::{Color, FileDialog, IconName, Sizing, Style, Ui};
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
    edit_timeout: String,
    edit_include: String,
    edit_exclude: String,
    edit_rename: String,
    edit_discard: bool,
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
    history_selected: Option<String>,
    history_confirm: Option<(String, bool)>,
    history_notice: String,
    // Link fetched by the copy action, copied on the next frame (needs Ui).
    copy_after_fetch: Option<String>,
    // Compatibility check outcome text.
    check_id: Option<u64>,
    check_name: String,
    check_text: String,
    check_outcome: Option<clashlite::features::compat::check::CheckOutcome>,
    check_ack: Vec<String>,
    check_expanded: bool,
    check_stale: bool,
    check_draft: bool,
    check_notice: String,
    check_running: bool,
    // Merge picker.
    merge_open: bool,
    merge_name: String,
    merge_ids: Vec<u64>,
    // Card `...` compact anchored menu.
    open_menu_card: Option<u64>,
    // Channel receiver for in-flight history/check reads (kept across frames).
    pending: Option<Pending>,
}

enum Pending {
    History(
        u64,
        async_channel::Receiver<Vec<clashlite::subscriptions::Version>>,
    ),
    Version(async_channel::Receiver<Result<String, String>>),
    Check(
        u64,
        std::sync::mpsc::Receiver<Result<clashlite::features::compat::check::CheckOutcome, String>>,
    ),
    Link(u64, async_channel::Receiver<Option<String>>, bool),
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
        s.edit_interval = card
            .interval
            .map(|m| m.to_string())
            .unwrap_or_else(|| "60".to_string());
        s.edit_ua = card.user_agent.clone().unwrap_or_default();
        s.edit_timeout = card.timeout_secs.map(|n| n.to_string()).unwrap_or_default();
        s.edit_include =
            clashlite::routing::NodeTransform::format_keywords(&card.routes.transform.include);
        s.edit_exclude =
            clashlite::routing::NodeTransform::format_keywords(&card.routes.transform.exclude);
        s.edit_rename =
            clashlite::routing::NodeTransform::format_renames(&card.routes.transform.rename);
        s.edit_discard = false;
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
        s.edit_interval = "60".into();
        s.edit_ua.clear();
        s.edit_timeout.clear();
        s.edit_include.clear();
        s.edit_exclude.clear();
        s.edit_rename.clear();
        s.edit_discard = false;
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
            Ok(Err(e)) => with_state(|s| s.history_notice = e),
            Err(async_channel::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::Version(rx)));
            }
            Err(_) => {}
        },
        Pending::Check(id, rx) => match rx.try_recv() {
            Ok(Ok(outcome)) => with_state(|s| {
                s.check_running = false;
                s.check_text = check_report(&outcome);
                s.check_outcome = Some(outcome);
                let _ = id;
            }),
            Ok(Err(e)) => with_state(|s| {
                s.check_running = false;
                s.check_notice = e;
                s.check_outcome = None;
            }),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::Check(id, rx)));
            }
            Err(_) => with_state(|s| s.check_running = false),
        },
        Pending::Link(id, rx, copy) => match rx.try_recv() {
            Ok(Some(link)) => with_state(|s| {
                if copy {
                    s.copy_after_fetch = Some(link);
                } else {
                    s.revealed = Some(link);
                }
            }),
            Ok(None) => with_state(|s| s.revealed = None),
            Err(async_channel::TryRecvError::Empty) => {
                with_state(|s| s.pending = Some(Pending::Link(id, rx, copy)));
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
    start_check_ack(id, name, draft, Vec::new());
}

fn start_check_ack(id: u64, name: String, draft: Option<String>, ack: Vec<String>) {
    let is_draft = draft.is_some();
    with_state(|s| {
        s.check_id = Some(id);
        s.check_name = name.clone();
        s.check_running = true;
        s.check_text.clear();
        s.check_outcome = None;
        s.check_ack = ack.clone();
        s.check_expanded = is_draft;
        s.check_stale = false;
        s.check_draft = is_draft;
        s.check_notice.clear();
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
            s.check_notice = clashlite::i18n::t().files.history_unreadable.into();
        });
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let policy = clashlite::features::compat::check::HostPolicy { ipv6: true };
        let report = clashlite::features::compat::check::check(&body, &policy, &ack);
        let outcome = clashlite::features::compat::check::CheckOutcome {
            report,
            diff: serde_json::Value::Null,
            changes: Vec::new(),
            kernel: clashlite::features::compat::check::KernelVerdict::NotRun,
        };
        let _ = tx.send(Ok(outcome));
    });
    with_state(|s| s.pending = Some(Pending::Check(id, rx)));
}

fn start_history(id: u64, name: String) {
    with_state(|s| {
        s.history_id = Some((id, name));
        s.history_loading = true;
        s.histories.clear();
        s.history_preview = None;
        s.history_selected = None;
        s.history_confirm = None;
        s.history_notice.clear();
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
    if let Some(link) = with_state(|s| s.copy_after_fetch.take()) {
        ui.copy_text(link);
        app.notify(ToastLevel::Success, clashlite::i18n::t().files.copied);
    }
    let cards = status.library.cards.clone();
    let now = clashlite::subscriptions::now();

    // Header: page title + extensions entry (opens the enhance overlay in
    // place). NSH `header_controls`: a 28px 999px pill capsule (`chip_action`)
    // with the sliders icon, control fill, 1px edge border, muted label.
    ui.row()
        .w(Sizing::FILL)
        .h(c::PAGE_HEADER_H)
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
            // NSH `header_controls`: merge / update-all / batch-cancel sit in
            // the page header after the extensions capsule, not the toolbar.
            if cards.len() >= 2 && c::compact(ui, f.merge_title, ready) {
                with_state(|s| s.merge_open = !s.merge_open);
            }
            let remote_count = cards.iter().filter(|c| c.remote).count();
            let batch_running = status.library.busy && status.library.updates.is_some();
            if remote_count >= 2 && !batch_running && c::compact(ui, f.update_all, ready) {
                submit(Operation::UpdateAll);
            }
            if batch_running {
                if c::compact(ui, f.batch_cancel, !status.library.cancelling) {
                    clashlite::session::send(Message::CancelUpdates);
                }
                if status.library.cancelling {
                    ui.text(f.batch_cancelling.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                }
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
                    if !app.drafts.subscription_url.is_empty()
                        && let Some(bitmap) = app.assets.bitmap(
                            "window-close",
                            include_str!("../../../assets/ui/window-close.svg"),
                            24,
                            Some(pal.muted),
                        )
                    {
                        let clear_resp = ui
                            .button(clashlite::i18n::t().common.clear.to_owned())
                            .ghost()
                            .small()
                            .icon(&bitmap)
                            .icon_only()
                            .aria_label(clashlite::i18n::t().common.clear.to_owned())
                            .tooltip(clashlite::i18n::t().common.clear.to_owned())
                            .response();
                        c::pointer_cursor(ui, &clear_resp, true);
                        if clear_resp.clicked() {
                            app.drafts.subscription_url.clear();
                        }
                    }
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
    if let Some((name, ticket)) = status
        .library
        .removed
        .clone()
        .zip(status.library.removal_ticket)
    {
        c::card(ui, pal, |ui| {
            ui.row().gap(12.0).items_center().children(|ui| {
                ui.text(f.removed_line(&name)).text_size(tokens::TEXT_SMALL);
                ui.text(f.removed_hint.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.spacer();
                if c::action(ui, f.undo_remove, ready) {
                    submit(Operation::UndoRemove(ticket));
                }
                if c::action(ui, strings.common.close, true) {
                    clashlite::session::send(Message::DismissRemoval(ticket));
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
            if !failed.is_empty() {
                ui.text(f.batch_failed_title.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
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

    render_legacy(ui, app, pal);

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
    if let Some(moved_url) = card.provider.moved_to.as_ref()
        && ui
            .menu_item(f.apply_moved_url)
            .icon(IconName::Refresh)
            .disabled(!ready)
            .clicked()
    {
        submit(Operation::Edit {
            id: card.id,
            name: card.name.clone(),
            interval: card.interval,
            via: card.via,
            user_agent: card.user_agent.clone(),
            timeout_secs: card.timeout_secs,
            transform: None,
            source: Some(Source::Remote(moved_url.clone())),
        });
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
    if let Some(url) = card.provider.web_page_url.as_ref()
        && ui
            .menu_item(f.provider_homepage)
            .icon(IconName::Globe)
            .clicked()
    {
        clashlite::commands::open_url(url);
    }
    if let Some(url) = card.provider.support_url.as_ref()
        && ui
            .menu_item(f.provider_support)
            .icon(IconName::ExternalLink)
            .clicked()
    {
        clashlite::commands::open_url(url);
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
    let bg = pal.surface;
    // NSH card chrome: always the plain `edge` border (no selected tint).
    let border = pal.edge;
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
                    ui.row().fill().min_w(0.0).gap(8.0).items_center().children(|ui| {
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
                                .font_semibold()
                                .truncate();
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
                        // NSH `card_switch_button` on inactive cards: 28px
                        // bordered `control` button, accent Medium label.
                        if !card.active {
                            let switch_label = clashlite::i18n::t().common.switch;
                            let mut switch_clicked = false;
                            c::hover_fill_look(
                                ui.container(
                                    Style::row()
                                        .min_w(52.0)
                                        .h(28.0)
                                        .px(12.0)
                                        .rounded(tokens::CONTROL_RADIUS)
                                        .border(1.0, pal.edge)
                                        .bg(pal.control)
                                        .items_center()
                                        .justify_center(),
                                ),
                                pal,
                            )
                            .children(|ui| {
                                ui.text(switch_label.to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.accent)
                                    .font_medium()
                                    .truncate();
                                switch_clicked = c::overlay_response(
                                    ui,
                                    switch_label,
                                    ready,
                                    Some(switch_label.to_owned()),
                                )
                                .clicked();
                            });
                            if switch_clicked {
                                submit(Operation::Select(card.id));
                            }
                        }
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
                        if more_resp.clicked() {
                            with_state(|s| {
                                s.open_menu_card = if s.open_menu_card == Some(card.id) {
                                    None
                                } else {
                                    Some(card.id)
                                };
                            });
                        }
                        if with_state(|s| s.open_menu_card == Some(card.id)) {
                            if ui.take_key(cpui::Key::Escape) {
                                with_state(|s| s.open_menu_card = None);
                            } else {
                                let close = |s: &mut LibState| s.open_menu_card = None;
                                c::compact_menu(ui, pal, &more_resp, 188.0, |ui| {
                                    if !card.active
                                        && c::compact_menu_item(
                                            ui,
                                            &mut app.assets,
                                            pal,
                                            "power",
                                            include_str!("../../../assets/ui/power.svg"),
                                            clashlite::i18n::t().common.switch,
                                            ready,
                                            false,
                                        )
                                    {
                                        with_state(close);
                                        submit(Operation::Select(card.id));
                                    }
                                    if c::compact_menu_item(
                                        ui,
                                        &mut app.assets,
                                        pal,
                                        "refresh",
                                        include_str!("../../../assets/ui/refresh.svg"),
                                        clashlite::i18n::t().common.update,
                                        ready,
                                        false,
                                    ) {
                                        with_state(close);
                                        submit(Operation::Update(card.id));
                                    }
                                    if c::compact_menu_item(
                                        ui,
                                        &mut app.assets,
                                        pal,
                                        "settings",
                                        include_str!("../../../assets/ui/settings.svg"),
                                        f.manage_subscription,
                                        ready,
                                        false,
                                    ) {
                                        with_state(close);
                                        app.drafts.selected_subscription = Some(card.id);
                                        open_manage(card);
                                        app.drafts.open_dialog("library-manage");
                                    }
                                    if c::compact_menu_item(
                                        ui,
                                        &mut app.assets,
                                        pal,
                                        "shield-check",
                                        include_str!("../../../assets/ui/shield-check.svg"),
                                        f.check_title,
                                        true,
                                        false,
                                    ) {
                                        with_state(close);
                                        start_check(card.id, card.name.clone(), None);
                                    }
                                    if c::compact_menu_item(
                                        ui,
                                        &mut app.assets,
                                        pal,
                                        "history",
                                        include_str!("../../../assets/ui/clock.svg"),
                                        f.history_title,
                                        true,
                                        false,
                                    ) {
                                        with_state(close);
                                        start_history(card.id, card.name.clone());
                                    }
                                    c::compact_menu_separator(ui, pal);
                                    if card.local.is_some()
                                        && c::compact_menu_item(
                                            ui,
                                            &mut app.assets,
                                            pal,
                                            "edit",
                                            include_str!("../../../assets/ui/pencil.svg"),
                                            f.edit_file,
                                            ready,
                                            false,
                                        )
                                    {
                                        with_state(close);
                                        open_editor(card);
                                        app.drafts.open_dialog("library-editor");
                                    }
                                    let applied = card
                                        .draft
                                        .as_ref()
                                        .is_some_and(|(key, _)| key.starts_with("enhanced:"));
                                    let enhance_label = if applied {
                                        clashlite::features::enhance::i18n::tr(
                                            "enhance.ui.open_applied",
                                        )
                                    } else {
                                        clashlite::i18n::t().studio.enhance
                                    };
                                    if c::compact_menu_item(
                                        ui,
                                        &mut app.assets,
                                        pal,
                                        "sliders-horizontal",
                                        include_str!("../../../assets/ui/sliders-horizontal.svg"),
                                        enhance_label,
                                        true,
                                        false,
                                    ) {
                                        with_state(close);
                                        super::features::open(app, 0);
                                    }
                                    if c::compact_menu_item(
                                        ui,
                                        &mut app.assets,
                                        pal,
                                        "copy",
                                        include_str!("../../../assets/ui/copy.svg"),
                                        clashlite::i18n::t().studio.copy_custom,
                                        ready,
                                        false,
                                    ) {
                                        with_state(close);
                                        super::features::open(app, 2);
                                    }
                                    if total_cards > 1 && (idx > 0 || idx + 1 < total_cards) {
                                        c::compact_menu_separator(ui, pal);
                                        if idx > 0
                                            && c::compact_menu_item(
                                                ui,
                                                &mut app.assets,
                                                pal,
                                                "pin",
                                                include_str!("../../../assets/ui/pin.svg"),
                                                f.pin_top,
                                                ready,
                                                false,
                                            )
                                        {
                                            with_state(close);
                                            submit(Operation::Reorder { id: card.id, to: 0 });
                                        }
                                        if idx > 0
                                            && c::compact_menu_item(
                                                ui,
                                                &mut app.assets,
                                                pal,
                                                "arrow-up",
                                                include_str!("../../../assets/ui/arrow-up.svg"),
                                                f.move_up,
                                                ready,
                                                false,
                                            )
                                        {
                                            with_state(close);
                                            submit(Operation::Reorder {
                                                id: card.id,
                                                to: idx - 1,
                                            });
                                        }
                                        if idx + 1 < total_cards
                                            && c::compact_menu_item(
                                                ui,
                                                &mut app.assets,
                                                pal,
                                                "arrow-down",
                                                include_str!("../../../assets/ui/arrow-down-line.svg"),
                                                f.move_down,
                                                ready,
                                                false,
                                            )
                                        {
                                            with_state(close);
                                            submit(Operation::Reorder {
                                                id: card.id,
                                                to: idx + 1,
                                            });
                                        }
                                    }
                                    c::compact_menu_separator(ui, pal);
                                    if c::compact_menu_item(
                                        ui,
                                        &mut app.assets,
                                        pal,
                                        "trash",
                                        include_str!("../../../assets/ui/window-close.svg"),
                                        clashlite::i18n::t().common.remove,
                                        ready,
                                        true,
                                    ) {
                                        with_state(close);
                                        with_state(|s| s.confirm_remove = Some(card.id));
                                    }
                                });
                            }
                        }
                    });
                });
            if !meta_parts.is_empty() {
                ui.text(meta_parts.join("  ·  "))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted)
                    .truncate();
            }
        });
        if quota.has_details() {
            render_quota(ui, app, pal, &quota);
        }
    });
    if let Some(resp) = &card_resp {
        // NSH `body_trigger`: clicking the card body (meta / quota area,
        // anything not covered by a later sibling control) opens manage.
        if ready && resp.clicked() {
            app.drafts.selected_subscription = Some(card.id);
            open_manage(card);
            app.drafts.open_dialog("library-manage");
        }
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
    ui.column().w(Sizing::FILL).gap(0.0).children(|ui| {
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
                        // NSH suffix sits 1px off the row's bottom edge.
                        ui.container(Style::row().pb(1.0)).children(|ui| {
                            ui.text(suffix)
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        });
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
                    ui.row().gap(6.0).items_center().pb(1.0).children(|ui| {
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
                            .text_color(color)
                            .truncate();
                    });
                }
            });
        if q.total > 0 {
            let ratio = ((q.remain as f32 / q.total as f32).clamp(0.0, 1.0)) as f64;
            let tip = f.usage_tooltip(bytes(q.total), bytes(q.used), q.percent, bytes(q.remain));
            // NSH quota bar: full-width 3px pill track (`tone(0x353b45,
            // 0xe8ebf0)`) 10px below the stats row, filled by the
            // *remaining* ratio in accent (warn when near the limit);
            // the usage breakdown rides in the bar's tooltip.
            let track = Color::hex(tokens::Tone::new(0x353b45, 0xe8ebf0).pick(pal.dark));
            let fill = if q.near_limit { pal.warn } else { pal.accent };
            ui.container(Style::column().w(Sizing::FILL).pt(10.0))
                .children(|ui| {
                    let (_, resp) = ui
                        .container(
                            Style::row()
                                .w(Sizing::FILL)
                                .h(3.0)
                                .rounded(tokens::PILL_RADIUS)
                                .bg(track)
                                .overflow_hidden(),
                        )
                        .children_with_response(|ui| {
                            if ratio > 0.0 {
                                ui.container(
                                    Style::row()
                                        .w(Sizing::Percent(ratio as f32))
                                        .h(3.0)
                                        .rounded(tokens::PILL_RADIUS)
                                        .bg(fill),
                                )
                                .children(|_| {});
                            }
                        });
                    ui.tooltip(&resp, tip);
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
            |_| {},
        );
        ui.row().gap(8.0).flex_wrap().children(|ui| {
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
        ui.row().gap(8.0).items_center().flex_wrap().children(|ui| {
            ui.container(Style::row().fill()).children(|ui| {
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.merge_name, f.merge_name, false);
                });
            });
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

/// NSH `legacy` (backup.rs): the old workbench store, offered for export
/// only, below the cards with 16px (`pt_4`) above it.
fn render_legacy(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    static FOUND: std::sync::LazyLock<Option<clashlite::legacy_store::LegacyStore>> =
        std::sync::LazyLock::new(|| clashlite::legacy_store::find(&clashlite::session::data_dir()));
    let Some(store) = *FOUND else {
        return;
    };
    let l = &clashlite::i18n::t().legacy;
    let lost = match store.configs.1 {
        0 => l.lost_none.into(),
        n => l.lost(n),
    };
    ui.container(Style::column().w(Sizing::FILL).pt(16.0))
        .children(|ui| {
            c::card(ui, pal, |ui| {
                c::card_title(ui, pal, l.title);
                ui.text(l.line(store.configs.0, &lost))
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.ink);
                if store.global_override {
                    ui.text(l.global_override.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.warn);
                }
                if c::action(ui, l.export, true) {
                    ui.show_file_dialog(
                        "library-legacy-export",
                        FileDialog::open_folder().title(l.export_title.to_owned()),
                    );
                }
            });
        });
    if let Some(paths) = ui
        .file_dialog_result("library-legacy-export")
        .map(<[PathBuf]>::to_vec)
        && let Some(into) = paths.into_iter().next()
    {
        match clashlite::legacy_store::export(&clashlite::session::data_dir(), &into) {
            Ok(count) => app.notify(ToastLevel::Success, l.exported(count)),
            Err(_) => app.notify(ToastLevel::Error, l.export_failed),
        }
    }
}

/// Bare 32×32 icon square with hover fill (NSH `icon_button` geometry for
/// the manage dialog's eye/copy glyphs; the glyph itself is 18px).
fn icon_square(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    icon: (&str, &str),
    label: &str,
) -> bool {
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .w(32.0)
                .h(32.0)
                .rounded(tokens::CONTROL_RADIUS)
                .items_center()
                .justify_center(),
        ),
        pal,
    )
    .children(|ui| {
        if let Some(bitmap) = app.assets.bitmap(icon.0, icon.1, 36, Some(pal.muted)) {
            ui.image(&bitmap).size(18.0, 18.0).alt(label.to_owned());
        }
        clicked = c::overlay_response(ui, label, true, Some(label.to_owned())).clicked();
    });
    clicked
}

fn close_check() {
    with_state(|s| {
        s.check_id = None;
        s.check_running = false;
        s.check_outcome = None;
        s.check_ack.clear();
        s.check_stale = false;
        s.check_draft = false;
        s.check_notice.clear();
    });
}

/// Toggle one acknowledged path and re-run the check with the new set.
fn ack_toggle(path: String) {
    let (id, name, draft) = with_state(|s| {
        if let Some(pos) = s.check_ack.iter().position(|p| p == &path) {
            s.check_ack.remove(pos);
        } else {
            s.check_ack.push(path);
        }
        let draft = if s.check_draft {
            Some(s.edit_body.clone())
        } else {
            None
        };
        (s.check_id, s.check_name.clone(), draft)
    });
    if let Some(id) = id {
        let ack = with_state(|s| s.check_ack.clone());
        start_check_ack(id, name, draft, ack);
    }
}

/// Re-run the current check target with its current acknowledgements.
fn rerun_check() {
    let (id, name, draft, ack) = with_state(|s| {
        let draft = if s.check_draft {
            Some(s.edit_body.clone())
        } else {
            None
        };
        (s.check_id, s.check_name.clone(), draft, s.check_ack.clone())
    });
    if let Some(id) = id {
        start_check_ack(id, name, draft, ack);
    }
}

/// NSH `Check::body`: verdict/kernel badges, confirmation toggles,
/// diagnostic rows, the expandable taken-over list, and the re-run row.
/// Shared by the check dialog and the editor's inline draft result.
fn render_check_body(ui: &mut Ui<'_>, pal: &Palette) {
    use clashlite::features::compat::check::KernelVerdict;
    let f = &clashlite::i18n::t().files;
    let (running, notice, stale, ack, expanded, outcome) = with_state(|s| {
        (
            s.check_running,
            s.check_notice.clone(),
            s.check_stale,
            s.check_ack.clone(),
            s.check_expanded,
            s.check_outcome.clone(),
        )
    });
    ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
        if running {
            ui.text(f.check_running.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        if !notice.is_empty() {
            ui.text(notice)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.warn);
        }
        if stale {
            ui.text(f.check_stale.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.warn);
        }
        if let Some(outcome) = outcome.filter(|_| !stale) {
            let report = &outcome.report;
            let (verdict, vcolor) = if report.blocked {
                (f.check_verdict_blocked, pal.danger)
            } else if !report.needs_confirmation.is_empty() {
                (f.check_verdict_confirm, pal.warn)
            } else {
                (f.check_verdict_pass, pal.mint)
            };
            let (kernel_label, kcolor) = match &outcome.kernel {
                KernelVerdict::NotRun => (f.check_kernel_not_run, pal.muted),
                KernelVerdict::Passed => (f.check_kernel_verified, pal.mint),
                KernelVerdict::Failed(_) => (f.check_kernel_failed, pal.danger),
            };
            ui.row().gap(8.0).flex_wrap().children(|ui| {
                c::status_badge(ui, pal, verdict, vcolor, true);
                c::status_badge(ui, pal, kernel_label, kcolor, true);
            });
            if let KernelVerdict::Failed(reason) = &outcome.kernel {
                ui.text(reason.clone())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.warn);
            }
            if report.diagnostics.is_empty() {
                ui.text(f.check_no_issues.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
            if !report.needs_confirmation.is_empty() {
                ui.column().gap(8.0).children(|ui| {
                    ui.text(f.check_confirm_title.to_owned())
                        .text_size(tokens::TEXT_BODY)
                        .font_semibold()
                        .text_color(pal.ink);
                    ui.text(f.check_confirm_hint.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                    for path in &report.needs_confirmation {
                        let on = ack.iter().any(|p| p == path);
                        let r = ui
                            .button(format!("{}  {path}", if on { "☑" } else { "☐" }))
                            .outline()
                            .small()
                            .response();
                        if r.clicked() {
                            ack_toggle(path.clone());
                        }
                    }
                });
            }
            if !report.diagnostics.is_empty() {
                ui.column().gap(8.0).children(|ui| {
                    ui.text(f.check_issues.to_owned())
                        .text_size(tokens::TEXT_BODY)
                        .font_semibold()
                        .text_color(pal.ink);
                    for d in &report.diagnostics {
                        let (label, color) = match d.severity {
                            clashlite::features::common::Severity::Error
                            | clashlite::features::common::Severity::Blocking => {
                                (clashlite::i18n::t().diagnose.fail, pal.danger)
                            }
                            clashlite::features::common::Severity::Warning => {
                                (clashlite::i18n::t().diagnose.warn, pal.warn)
                            }
                            _ => (clashlite::i18n::t().diagnose.pass, pal.muted),
                        };
                        ui.row().gap(12.0).items_start().children(|ui| {
                            c::status_badge(ui, pal, label, color, true);
                            ui.column().gap(0.0).children(|ui| {
                                ui.text(d.path.clone())
                                    .text_size(tokens::TEXT_BODY)
                                    .font_semibold()
                                    .text_color(pal.ink);
                                ui.text(d.message.clone())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.muted);
                            });
                        });
                    }
                });
            }
            if !outcome.changes.is_empty() {
                ui.column().gap(8.0).children(|ui| {
                    let label = if expanded {
                        f.check_taken_over_hide.to_owned()
                    } else {
                        f.check_taken_over(outcome.changes.len())
                    };
                    if c::compact(ui, &label, true) {
                        with_state(|s| s.check_expanded = !s.check_expanded);
                    }
                    if expanded {
                        ui.text(f.check_taken_over_hint.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                        for change in &outcome.changes {
                            ui.text(format!("{}  {}", change.action, change.path))
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        }
                    }
                });
            }
        }
        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
            if c::compact(ui, f.check_run, !running) {
                rerun_check();
            }
            if with_state(|s| s.check_draft) {
                ui.text(f.check_draft_hint.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        });
    });
}

/// NSH `document` (editor.rs): 1040px panel, title + language + fold/check
/// actions in the header, the bordered code area, discard question,
/// conflict card and inline draft-check result below it.
fn render_editor_document(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    card: &Card,
    ready: bool,
) {
    let ed = &clashlite::i18n::t().files.editor;
    let (_, wh) = ui.window_size();
    let editor_h = (wh * 0.62).max(220.0);
    let lang = if card
        .local
        .as_ref()
        .and_then(|p| p.extension())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        "JSON"
    } else {
        "YAML"
    };
    c::overlay_panel(ui, pal, 1040.0, |ui| {
        ui.row()
            .w(Sizing::FILL)
            .gap(12.0)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                ui.heading(ed.title.to_owned());
                ui.text(lang.to_owned())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
                ui.spacer();
                if c::compact(ui, ed.check, true) {
                    let body = with_state(|s| s.edit_body.clone());
                    let n = with_state(|s| s.edit_name.clone());
                    start_check(card.id, n, Some(body));
                }
                if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                    let dirty = with_state(|s| s.edit_body != s.edit_original);
                    let discarding = with_state(|s| s.edit_discard);
                    if dirty && !discarding {
                        with_state(|s| s.edit_discard = true);
                    } else {
                        with_state(|s| s.edit_discard = false);
                        app.drafts.close_dialog();
                    }
                }
                if c::primary_action(ui, ed.save, ready) {
                    save_editor(app, &Some(card.clone()));
                }
            });
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .h(editor_h)
                .rounded(tokens::CONTROL_RADIUS)
                .border(1.0, pal.edge)
                .bg(pal.control)
                .overflow_hidden(),
        )
        .children(|ui| {
            let changed = with_state(|s| {
                ui.textarea(&mut s.edit_body)
                    .placeholder(ed.content.to_owned())
                    .mono()
                    .unframed()
                    .w(Sizing::FILL)
                    .h(Sizing::FILL)
                    .changed()
            });
            if changed {
                with_state(|s| {
                    if s.check_draft {
                        s.check_stale = true;
                        s.check_ack.clear();
                    }
                });
            }
        });
        if with_state(|s| s.edit_discard) {
            c::card(ui, pal, |ui| {
                ui.row()
                    .w(Sizing::FILL)
                    .gap(12.0)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        ui.text(ed.discard_hint.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.warn);
                        ui.spacer();
                        if c::action(ui, ed.keep_editing, true) {
                            with_state(|s| s.edit_discard = false);
                        }
                        if c::danger_action(ui, ed.discard, true) {
                            with_state(|s| s.edit_discard = false);
                            app.drafts.close_dialog();
                        }
                    });
            });
        }
        if with_state(|s| s.check_draft && s.check_id == Some(card.id)) {
            c::card(ui, pal, |ui| {
                ui.text(ed.check_result.to_owned())
                    .text_size(tokens::TEXT_BODY)
                    .font_semibold()
                    .text_color(pal.ink);
                render_check_body(ui, pal);
            });
        }
        let notice = with_state(|s| s.notice.clone());
        if !notice.is_empty() {
            ui.text(notice)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.warn);
        }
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
    // NSH manage modal is filtered out while the remove confirmation is up.
    if with_state(|s| s.confirm_remove.is_some()) {
        return;
    }
    let edit_id = with_state(|s| s.edit_id);
    let is_editor = app.drafts.dialog_open("library-editor");
    let card = edit_id.and_then(|id| cards.iter().find(|c| c.id == id).cloned());
    // Local-file editing is the NSH `document` dialog (1040px, header actions).
    if is_editor && let Some(c) = &card {
        render_editor_document(ui, app, pal, c, ready);
        return;
    }
    // Replace-file picker result (manage dialog, local cards): same submit
    // as NSH `pick` with a replace target.
    if let Some(paths) = ui
        .file_dialog_result("library-replace")
        .map(<[PathBuf]>::to_vec)
        && let (Some(path), Some(c)) = (paths.into_iter().next(), &card)
    {
        submit(Operation::Edit {
            id: c.id,
            name: c.name.clone(),
            source: Some(Source::Local(path)),
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            transform: None,
        });
    }
    let title = if is_editor {
        clashlite::i18n::t().files.editor.title.to_owned()
    } else if let Some(c) = &card {
        c.name.clone()
    } else {
        clashlite::i18n::t().files.manage_subscription.to_owned()
    };
    c::overlay_panel(ui, pal, 580.0, |ui| {
        ui.heading(title.clone());
        // NSH manage header subtitle: the card kind under its name.
        if !is_editor && let Some(c) = &card {
            ui.text(if c.remote {
                clashlite::i18n::t().files.remote.to_owned()
            } else {
                clashlite::i18n::t().files.local.to_owned()
            })
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        }
        if card.is_some() {
            c::divider(ui, pal);
        }
        {
            let f = &clashlite::i18n::t().files;
            with_state(|s| {
                let _ = c::field(ui, pal, &mut s.edit_name, f.name, false);
            });
            if edit_id.is_none() {
                // Blank config (CPUI-only entry): the link doubles as import.
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.edit_url, f.paste_link, false);
                });
            } else if card.as_ref().is_some_and(|c| !c.remote) {
                if c::action(ui, f.replace_file, ready) {
                    ui.show_file_dialog(
                        "library-replace",
                        FileDialog::open_file().title(f.pick_title.to_owned()),
                    );
                }
            } else if card.as_ref().is_some_and(|c| c.remote) {
                let revealed = with_state(|s| s.revealed.clone());
                let shown = revealed.as_deref().unwrap_or(f.hidden_link);
                ui.row().gap(4.0).items_center().children(|ui| {
                    ui.container(Style::row().fill()).children(|ui| {
                        ui.text(shown.to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.ink)
                            .truncate();
                    });
                    // NSH eye / copy icon buttons: 32px bare icon squares.
                    let eye_clicked = icon_square(
                        ui,
                        app,
                        pal,
                        if revealed.is_some() {
                            ("eye-off", include_str!("../../../assets/ui/eye-off.svg"))
                        } else {
                            ("eye", include_str!("../../../assets/ui/eye.svg"))
                        },
                        "",
                    );
                    if eye_clicked {
                        if revealed.is_some() {
                            with_state(|s| s.revealed = None);
                        } else if let Some(id) = edit_id {
                            let (tx, rx) = async_channel::bounded(1);
                            clashlite::session::send(Message::ReadLink(id, tx));
                            with_state(|s| s.pending = Some(Pending::Link(id, rx, false)));
                        }
                    }
                    let copy_clicked = icon_square(
                        ui,
                        app,
                        pal,
                        ("copy", include_str!("../../../assets/ui/copy.svg")),
                        clashlite::i18n::t().common.copy,
                    );
                    if copy_clicked {
                        if let Some(link) = &revealed {
                            ui.copy_text(link.clone());
                            app.notify(ToastLevel::Success, f.copied);
                        } else if let Some(id) = edit_id {
                            let (tx, rx) = async_channel::bounded(1);
                            clashlite::session::send(Message::ReadLink(id, tx));
                            with_state(|s| s.pending = Some(Pending::Link(id, rx, true)));
                        }
                    }
                    if c::compact(ui, f.qr_share, ready)
                        && let Some(id) = edit_id
                    {
                        with_state(|s| {
                            s.qr_svg = None;
                            s.qr_confirm = Some(id);
                        });
                    }
                });
                with_state(|s| {
                    let _ = c::masked_field(ui, pal, &mut s.edit_url, f.new_link);
                });
                ui.row().gap(8.0).items_center().flex_wrap().children(|ui| {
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
                // Auto-update switch tile (label + on/off detail), then the
                // interval / fetch-via / UA / timeout rows (NSH manage form).
                let auto_now = with_state(|s| s.edit_auto);
                let detail = if auto_now {
                    clashlite::i18n::t().common.on
                } else {
                    clashlite::i18n::t().common.off
                };
                with_state(|s| {
                    let _ = c::switch_tile(ui, pal, f.auto_update, detail, &mut s.edit_auto, ready);
                });
                let auto = with_state(|s| s.edit_auto);
                if auto {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.text(f.every.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                        ui.container(Style::row().fill()).children(|ui| {
                            with_state(|s| {
                                let _ = c::field(ui, pal, &mut s.edit_interval, "60", false);
                            });
                        });
                        ui.text(f.minutes_update.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                    });
                }
                ui.row().gap(8.0).items_center().children(|ui| {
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
                ui.row().gap(8.0).items_center().children(|ui| {
                    ui.text(f.timeout_label.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                    ui.container(Style::row().fill()).children(|ui| {
                        with_state(|s| {
                            let _ = c::field(ui, pal, &mut s.edit_timeout, "25", false);
                        });
                    });
                    ui.text(f.timeout_unit.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                });
            }
            // Node filter / rename transforms (NSH manage form, all cards).
            if card.is_some() {
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.edit_include, f.filter_include, false);
                });
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.edit_exclude, f.filter_exclude, false);
                });
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.edit_rename, f.filter_rename, false);
                });
            }
            // YAML patch editor (existing cards): divider, label row with
            // the edit/hide toggle, then the 140px editor and its own
            // save/clear actions (NSH manage form).
            if let Some(c) = &card {
                c::divider(ui, pal);
                let open = with_state(|s| s.edit_patch_open);
                ui.row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.text(if c.routes.patch.is_some() {
                            f.patch_active.to_owned()
                        } else {
                            f.patch_label.to_owned()
                        })
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                        if c::compact(ui, if open { f.patch_hide } else { f.patch_edit }, true) {
                            with_state(|s| s.edit_patch_open = !s.edit_patch_open);
                        }
                    });
                if open {
                    ui.text(f.patch_order.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                    ui.container(
                        Style::column()
                            .w(Sizing::FILL)
                            .h(140.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .border(1.0, pal.edge)
                            .bg(pal.control)
                            .overflow_hidden(),
                    )
                    .children(|ui| {
                        with_state(|s| {
                            let _ = ui
                                .textarea(&mut s.edit_patch)
                                .placeholder(f.patch_hint.to_owned())
                                .mono()
                                .unframed()
                                .w(Sizing::FILL)
                                .h(Sizing::FILL)
                                .changed();
                        });
                    });
                    ui.row().gap(8.0).flex_wrap().children(|ui| {
                        if c::compact(ui, f.patch_save, ready) {
                            save_patch(app);
                        }
                        if c.routes.patch.is_some() && c::compact(ui, f.patch_clear, ready) {
                            with_state(|s| s.edit_patch.clear());
                            submit(Operation::Patch {
                                id: c.id,
                                patch: None,
                            });
                        }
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
        if card.is_some() {
            c::divider(ui, pal);
        }
        c::dialog_footer(ui, pal, |ui| {
            // NSH manage footer: Remove / Check / History on the left,
            // Cancel / Save on the right.
            if let Some(c) = &card {
                if c::danger_action(ui, clashlite::i18n::t().common.remove, ready) {
                    with_state(|s| s.confirm_remove = Some(c.id));
                }
                if c::compact(ui, clashlite::i18n::t().files.check_title, true) {
                    let n = with_state(|s| s.edit_name.clone());
                    start_check(c.id, n, None);
                }
                if c::compact(ui, clashlite::i18n::t().files.history_title, true) {
                    let n = with_state(|s| s.edit_name.clone());
                    start_history(c.id, n);
                }
                ui.spacer();
            }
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
    let (name, url, interval_s, ua, auto, via_idx, timeout_s, include_s, exclude_s, rename_s) =
        with_state(|s| {
            (
                s.edit_name.clone(),
                s.edit_url.clone(),
                s.edit_interval.clone(),
                s.edit_ua.clone(),
                s.edit_auto,
                s.edit_via,
                s.edit_timeout.clone(),
                s.edit_include.clone(),
                s.edit_exclude.clone(),
                s.edit_rename.clone(),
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
    // NSH save validation: auto-update without minutes is an error, and
    // every rejection also lands in the inline notice under the form.
    let interval = if card.remote {
        if auto && interval_s.trim().is_empty() {
            let msg = clashlite::i18n::t().subscription.interval_range;
            app.notify(ToastLevel::Warn, msg);
            with_state(|s| s.notice = msg.to_owned());
            return;
        }
        match interval_parse(if auto { &interval_s } else { "" }) {
            Ok(v) => v,
            Err(e) => {
                app.notify(ToastLevel::Warn, e);
                with_state(|s| s.notice = e.to_owned());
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
                with_state(|s| {
                    s.notice = clashlite::i18n::t().subscription.invalid_link.to_owned()
                });
                return;
            }
        }
    } else {
        None
    };
    let user_agent = if card.remote {
        match clashlite::subscriptions::sanitize_user_agent(Some(ua)) {
            Ok(v) => v,
            Err(err) => {
                app.notify(ToastLevel::Warn, err);
                with_state(|s| s.notice = err.to_string());
                return;
            }
        }
    } else {
        None
    };
    let timeout_secs = if card.remote {
        let trimmed = timeout_s.trim();
        if trimmed.is_empty() {
            None
        } else {
            match trimmed
                .parse::<u32>()
                .ok()
                .and_then(|n| clashlite::subscriptions::sanitize_timeout(Some(n)).ok())
                .flatten()
            {
                Some(n) => Some(n),
                None => {
                    let msg = clashlite::i18n::t().subscription.invalid_timeout;
                    app.notify(ToastLevel::Warn, msg);
                    with_state(|s| s.notice = msg.to_owned());
                    return;
                }
            }
        }
    } else {
        None
    };
    let transform = Some(clashlite::routing::NodeTransform {
        include: clashlite::routing::NodeTransform::parse_keywords(&include_s),
        exclude: clashlite::routing::NodeTransform::parse_keywords(&exclude_s),
        rename: clashlite::routing::NodeTransform::parse_renames(&rename_s),
    });
    with_state(|s| s.notice.clear());
    submit(Operation::Edit {
        id: card.id,
        name: name.trim().to_owned(),
        source,
        interval,
        via: if card.remote {
            via_of(via_idx)
        } else {
            FetchVia::Auto
        },
        user_agent,
        timeout_secs,
        transform,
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
    // NSH patch save stays in the manage dialog (no close).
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
    // NSH `popup_sized(440)`: title, impact + hint (4px apart), footer.
    c::overlay_panel(ui, pal, 440.0, |ui| {
        c::card_title(ui, pal, &f.remove_title(card.name.clone()));
        ui.column().w(Sizing::FILL).gap(4.0).children(|ui| {
            ui.text(impact.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(if allowed { pal.ink } else { pal.warn });
            ui.text(f.remove_hint.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        });
        c::dialog_footer(ui, pal, |ui| {
            if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                with_state(|s| s.confirm_remove = None);
            }
            if c::danger_action(ui, f.remove_action, ready && allowed) {
                with_state(|s| s.confirm_remove = None);
                // NSH also closes the manage editor state on confirm.
                app.drafts.close_dialog();
                submit(Operation::Remove(id));
            }
        });
    });
}

fn render_history_dialog(ui: &mut Ui<'_>, _app: &mut CpuiApp, pal: &Palette, ready: bool) {
    let Some((id, name)) = with_state(|s| s.history_id.clone()) else {
        return;
    };
    let f = &clashlite::i18n::t().files;
    let (loading, versions, preview, selected, confirm, notice) = with_state(|s| {
        (
            s.history_loading,
            s.histories.clone(),
            s.history_preview.clone(),
            s.history_selected.clone(),
            s.history_confirm.clone(),
            s.history_notice.clone(),
        )
    });
    let (_, wh) = ui.window_size();
    let preview_h = (wh * 0.86 - 190.0).max(220.0);
    // NSH history modal: 880px, title + hint, 300px version list beside a
    // bordered read-only preview, question row, then the footer.
    c::overlay_panel(ui, pal, 880.0, |ui| {
        c::card_title(ui, pal, &format!("{} · {}", f.history_title, name));
        ui.text(
            f.history_hint(clashlite::subscriptions::HISTORY_KEPT)
                .to_owned(),
        )
        .text_size(tokens::TEXT_SMALL)
        .text_color(pal.muted);
        ui.row()
            .w(Sizing::FILL)
            .gap(12.0)
            .items_start()
            .children(|ui| {
                ui.scroll().w(300.0).max_h(preview_h).children(|ui| {
                    ui.column().w(Sizing::FILL).gap(4.0).children(|ui| {
                        if versions.is_empty() && notice.is_empty() {
                            ui.text(if loading {
                                f.history_loading.to_owned()
                            } else {
                                f.history_empty.to_owned()
                            })
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                        }
                        for v in &versions {
                            let key = v.id.clone();
                            let picked = selected.as_deref() == Some(key.as_str());
                            let line = f
                                .history_line(history_kind(&v.kind).as_str(), history_when(v.saved))
                                .to_owned();
                            let detail = history_detail(v);
                            let mut row_clicked = false;
                            c::hover_fill_look(
                                ui.container(
                                    Style::column()
                                        .w(Sizing::FILL)
                                        .p(8.0)
                                        .gap(0.0)
                                        .rounded(tokens::CONTROL_RADIUS)
                                        .bg(if picked {
                                            pal.selected_fill
                                        } else {
                                            pal.surface
                                        })
                                        .border(
                                            1.0,
                                            if picked { pal.selected_edge } else { pal.edge },
                                        ),
                                ),
                                pal,
                            )
                            .children(|ui| {
                                ui.text(line.clone())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.ink);
                                if let Some(detail) = &detail {
                                    ui.text(detail.clone())
                                        .text_size(tokens::TEXT_SMALL)
                                        .text_color(pal.muted);
                                }
                                row_clicked = c::overlay_response(ui, &line, true, None).clicked();
                            });
                            if row_clicked {
                                with_state(|s| {
                                    s.history_selected = Some(key.clone());
                                    s.history_preview = None;
                                    s.history_notice.clear();
                                    s.history_confirm = None;
                                });
                                let (tx, rx) = async_channel::bounded(1);
                                clashlite::session::send(Message::ReadVersion {
                                    id,
                                    version: key,
                                    tx,
                                });
                                with_state(|s| s.pending = Some(Pending::Version(rx)));
                            }
                        }
                    });
                });
                ui.container(Style::column().fill().gap(8.0))
                    .children(|ui| {
                        ui.container(
                            Style::column()
                                .w(Sizing::FILL)
                                .h(preview_h)
                                .rounded(tokens::CONTROL_RADIUS)
                                .border(1.0, pal.edge)
                                .bg(pal.control)
                                .overflow_hidden(),
                        )
                        .children(|ui| {
                            if let Some(text) = &preview {
                                let mut value = text.clone();
                                let _ = ui
                                    .textarea(&mut value)
                                    .mono()
                                    .unframed()
                                    .read_only()
                                    .w(Sizing::FILL)
                                    .h(Sizing::FILL)
                                    .changed();
                            } else if notice.is_empty() && selected.is_some() {
                                ui.container(Style::column().p(12.0)).children(|ui| {
                                    ui.text(f.history_loading.to_owned())
                                        .text_size(tokens::TEXT_SMALL)
                                        .text_color(pal.muted);
                                });
                            }
                        });
                    });
            });
        if !notice.is_empty() {
            ui.text(notice.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.warn);
        }
        // Confirmation question row (restore warning / save-as name field).
        match &confirm {
            Some((_, true)) => {
                with_state(|s| {
                    let _ = c::field(ui, pal, &mut s.history_name, f.history_name, false);
                });
            }
            Some(_) => {
                ui.text(f.history_restore_hint.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.warn);
            }
            None => {}
        }
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                if c::action(ui, clashlite::i18n::t().common.close, true) {
                    close_history();
                }
                ui.spacer();
                match &confirm {
                    Some((version, true)) => {
                        if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                            with_state(|s| s.history_confirm = None);
                        }
                        let nm = with_state(|s| s.history_name.clone());
                        if c::primary_action(
                            ui,
                            f.history_save_as,
                            ready && valid_history_name(&nm),
                        ) {
                            submit(Operation::SaveVersionAs {
                                id,
                                version: version.clone(),
                                name: nm.trim().to_owned(),
                            });
                            close_history();
                        }
                    }
                    Some((version, false)) => {
                        if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                            with_state(|s| s.history_confirm = None);
                        }
                        if c::primary_action(ui, f.history_restore, ready) {
                            submit(Operation::RestoreVersion {
                                id,
                                version: version.clone(),
                            });
                            close_history();
                        }
                    }
                    None => {
                        if let Some(version) = &selected {
                            if c::action(ui, f.history_save_as, ready) {
                                with_state(|s| {
                                    s.history_name = name.clone();
                                    s.history_confirm = Some((version.clone(), true));
                                });
                            }
                            if c::primary_action(ui, f.history_restore, ready) {
                                with_state(|s| {
                                    s.history_confirm = Some((version.clone(), false));
                                });
                            }
                        }
                    }
                }
            });
    });
}

fn close_history() {
    with_state(|s| {
        s.history_id = None;
        s.history_preview = None;
        s.history_selected = None;
        s.history_confirm = None;
        s.history_notice.clear();
    });
}

/// A card name as the catalog accepts it: 1 to 64 characters, none control.
fn valid_history_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed.chars().count() <= 64 && !trimmed.chars().any(char::is_control)
}

fn history_detail(v: &clashlite::subscriptions::Version) -> Option<String> {
    let f = &clashlite::i18n::t().files;
    let mut parts = Vec::new();
    if let Some(n) = v.nodes {
        parts.push(f.nodes(n));
    }
    if v.at != 0 {
        parts.push(f.history_adopted(history_when(v.at)));
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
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
    let (Some(_id), name) = (
        with_state(|s| s.check_id),
        with_state(|s| s.check_name.clone()),
    ) else {
        return;
    };
    // Draft results render inline in the editor, not as a second dialog.
    if with_state(|s| s.check_draft) {
        return;
    }
    let f = &clashlite::i18n::t().files;
    let (running, outcome) = with_state(|s| (s.check_running, s.check_outcome.clone()));
    let title = format!("{} · {}", f.check_title, name);
    // NSH check modal: 680px, title + hint, scrolling body, footer with
    // Close / Copy / (unusable only) Copy-edit.
    c::overlay_panel(ui, pal, 680.0, |ui| {
        c::card_title(ui, pal, &title);
        ui.text(f.check_hint.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        render_check_body(ui, pal);
        c::dialog_footer(ui, pal, |ui| {
            if c::action(ui, clashlite::i18n::t().common.close, true) {
                close_check();
            }
            if let Some(outcome) = &outcome {
                let text = with_state(|s| s.check_text.clone());
                if c::action(ui, f.check_copy, true) {
                    ui.copy_text(text);
                    app.notify(ToastLevel::Info, f.check_copied);
                }
                if !clashlite::features::compat::check::usable(outcome)
                    && !running
                    && c::primary_action(ui, f.check_copy_edit, true)
                {
                    close_check();
                    super::features::open(app, 2);
                }
            }
        });
    });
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
        // NSH share confirmation: 420px, title + warning, footer only.
        c::overlay_panel(ui, pal, 420.0, |ui| {
            c::card_title(ui, pal, f.qr_share_title);
            ui.text(f.qr_share_warning.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.warn);
            c::dialog_footer(ui, pal, |ui| {
                if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                    with_state(|s| s.qr_confirm = None);
                }
                if c::primary_action(ui, f.qr_share_confirm, true) {
                    with_state(|s| s.qr_confirm = None);
                    let (tx, rx) = async_channel::bounded(1);
                    clashlite::session::send(Message::ReadLink(id, tx));
                    with_state(|s| s.pending = Some(Pending::QrLink(rx)));
                }
            });
        });
        return;
    }
    let svg = svg.unwrap_or_default();
    let _ = id;
    // NSH QR display: 380px, header close, white padded 220px QR, hint.
    c::overlay_panel(ui, pal, 380.0, |ui| {
        ui.row()
            .w(Sizing::FILL)
            .gap(12.0)
            .items_start()
            .justify_between()
            .children(|ui| {
                ui.container(Style::row().fill()).children(|ui| {
                    ui.text(f.qr_share_title.to_owned())
                        .text_size(tokens::TEXT_TITLE)
                        .font_medium()
                        .text_color(pal.ink);
                });
                if c::close_button(ui, pal, clashlite::i18n::t().common.close) {
                    with_state(|s| {
                        s.qr_confirm = None;
                        s.qr_svg = None;
                    });
                }
            });
        ui.container(Style::column().w(Sizing::FILL).items_center())
            .children(|ui| {
                ui.container(
                    Style::column()
                        .p(12.0)
                        .rounded(tokens::CONTROL_RADIUS)
                        .bg(Color::hex(0xffffff)),
                )
                .children(|ui| {
                    c::svg_icon(ui, &mut app.assets, "library-qr-share", &svg, 220, None);
                });
            });
        ui.text(f.qr_share_hint.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    });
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
        // The overlay renders the enhance empty state (matching NSH: the
        // header "new extension" button is hidden until an extension exists).
        let empty_title = clashlite::i18n::feature_tr(
            clashlite::i18n::feature_locales::ENHANCE,
            "enhance.v4.empty_title",
        )
        .unwrap_or("");
        assert!(h.find(Role::Label, empty_title).is_some());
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
            provider: Default::default(),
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
