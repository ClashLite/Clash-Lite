//! CPUI frontend: pure-CPU, animation-free counterpart of the NSH frontend.
//! `run()` is selected by `main.rs` from `--ui`, the crash guard, or the
//! saved `Preferences::ui_backend`.

// Wave 2 page tracks consume the slots below; until then most shared
// controls are intentionally not yet called from pages.
#[allow(dead_code)]
pub mod components;
pub mod pages;
#[cfg(feature = "ui-preview")]
pub mod preview;
pub mod shell;
#[allow(dead_code)]
pub mod shortcuts;
#[allow(dead_code)]
pub mod state;
pub mod theme;
pub mod toast;
#[allow(dead_code)]
pub mod tray;

use clashlite::commands;
use clashlite::preferences::{Change, Page, UiBackend};
use clashlite::service::{Message, Status};
use cpui::{App, AppControl, Options, Ui, Waker, Window};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[cfg(test)]
mod tests;

pub const APP_ID: &str = "app.clashlite.desktop";

#[allow(dead_code)]
pub struct CpuiApp {
    pub status: Arc<Status>,
    pub rev: u64,
    pub page: Page,
    pub settings_tab: usize,
    pub sidebar_collapsed: bool,
    pub drafts: state::Drafts,
    pub toasts: Vec<toast::Toast>,
    pub assets: components::IconCache,
    pub tray: tray::TrayState,
    pub shortcuts: shortcuts::ShortcutsState,
    pub waker: Option<Waker>,
    pub dir: PathBuf,
    /// Offscreen `--preview` rendering: controls that need a live desktop
    /// query (login-at-startup) stay disabled, mirroring NSH preview.
    pub preview: bool,
    pub helper_mode: bool,
    pub hide_requested: bool,
    pub quit_requested: bool,
    ever_had_window: bool,
    first_frame_done: bool,
    last_visible: Option<bool>,
    last_library_busy: bool,
    last_save_failed: bool,
    crash_guard_path: Option<PathBuf>,
}

impl CpuiApp {
    pub fn new(dir: PathBuf, page: Page, visible: bool) -> Self {
        let status = clashlite::session::status();
        let mut app = Self::for_test_with_status(status);
        app.dir = dir;
        app.page = page;
        clashlite::session::VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
        clashlite::session::set_page(page);
        #[cfg(target_os = "macos")]
        clashlite::mac_lite::client_visible(visible, page);
        #[cfg(any(windows, target_os = "linux"))]
        if clashlite::session::is_helper() {
            clashlite::desktop_agent::client_visible(visible, page);
        }
        app.last_visible = Some(visible);
        // Apply saved language immediately so CPUI renders in the chosen locale.
        apply_language(app.status.prefs.language);
        // A live CPUI window is running CPUI even when launched via `--ui cpui`
        // while the saved preference is still NSH.
        app.drafts.ui_engine_index = 1;
        if clashlite::session::is_helper() {
            // Window processes attached to a background agent (macOS
            // `clashlite-agent`, Windows/Linux `clashlite-agent`) never
            // own the service or the tray.
            app.helper_mode = true;
        }
        app
    }

    #[allow(dead_code)]
    pub fn for_test() -> Self {
        Self::for_test_with_status(Arc::new(Status::default()))
    }

    pub fn for_test_with_status(status: Arc<Status>) -> Self {
        let ui_engine_index = match status.prefs.ui_backend {
            UiBackend::Cpui => 1,
            UiBackend::Nsh => 0,
        };
        Self {
            page: status.prefs.page,
            drafts: state::Drafts {
                ui_engine_index,
                ..state::Drafts::default()
            },
            status,
            rev: 0,
            settings_tab: 0,
            sidebar_collapsed: false,
            toasts: Vec::new(),
            assets: components::IconCache::default(),
            #[cfg(target_os = "macos")]
            tray: tray::TrayState,
            #[cfg(not(target_os = "macos"))]
            tray: tray::TrayState::default(),
            shortcuts: shortcuts::ShortcutsState::default(),
            waker: None,
            dir: PathBuf::from("."),
            preview: false,
            helper_mode: false,
            hide_requested: false,
            quit_requested: false,
            ever_had_window: false,
            first_frame_done: false,
            last_visible: None,
            last_library_busy: false,
            last_save_failed: false,
            crash_guard_path: None,
        }
    }

    pub fn navigate(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            clashlite::session::set_page(page);
            #[cfg(target_os = "macos")]
            {
                let vis = clashlite::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed);
                clashlite::mac_lite::client_visible(vis, page);
            }
            #[cfg(any(windows, target_os = "linux"))]
            if clashlite::session::is_helper() {
                let vis = clashlite::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed);
                clashlite::desktop_agent::client_visible(vis, page);
            }
            clashlite::session::send(Message::Set(Change::Open(page)));
        }
    }

    pub fn notify(&mut self, level: toast::ToastLevel, message: impl Into<String>) {
        // Mirror NSH `Inputs::notify`: keep only the latest toast, replacing
        // the previous one in place instead of stacking multiple banners.
        self.toasts.clear();
        self.toasts
            .push(toast::Toast::new(level, message, Instant::now()));
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }

    fn sync_status(&mut self) {
        let status = clashlite::session::status();
        if !Arc::ptr_eq(&status, &self.status) {
            let lang_changed = status.prefs.language != self.status.prefs.language;
            let library_started = status.library.busy
                && status.library.refreshing.is_none()
                && !self.last_library_busy
                && !status.library.automatic
                && !self.preview;
            let save_failed_now = status.save_failed && !self.last_save_failed;
            self.last_library_busy = status.library.busy;
            self.last_save_failed = status.save_failed;
            self.status = status;
            if lang_changed {
                apply_language(self.status.prefs.language);
            }
            if library_started {
                self.notify(toast::ToastLevel::Info, clashlite::i18n::t().files.applying);
            } else if save_failed_now {
                self.notify(
                    toast::ToastLevel::Error,
                    clashlite::i18n::t().shell.settings_save_failed,
                );
            }
            self.rev = self.rev.wrapping_add(1);
        }
        if let Some((level, message)) = clashlite::session::take_toast_event() {
            let level = match level {
                clashlite::session::ToastLevel::Success => toast::ToastLevel::Success,
                clashlite::session::ToastLevel::Warn => toast::ToastLevel::Warn,
                clashlite::session::ToastLevel::Error => toast::ToastLevel::Error,
                _ => toast::ToastLevel::Info,
            };
            self.notify(level, message);
        }
    }

    fn apply_shortcut(
        &mut self,
        action: clashlite::preferences::ShortcutAction,
        app: &mut AppControl<'_>,
    ) {
        use clashlite::preferences::ShortcutAction;
        match action {
            ShortcutAction::Show => show_main_window(app, &self.status),
            ShortcutAction::System => toggle_command("system", &self.status.clone()),
            ShortcutAction::Tun => toggle_command("tun", &self.status.clone()),
            ShortcutAction::NextMode => {
                let modes = clashlite::proxy::ProxyMode::ALL;
                let next = modes
                    .iter()
                    .position(|m| *m == self.status.mode)
                    .map(|i| modes[(i + 1) % modes.len()]);
                if let Some(mode) = next {
                    clashlite::session::send(Message::Proxy(clashlite::proxy::Request::Mode(mode)));
                }
            }
        }
    }
}

fn system_locales() -> Vec<String> {
    let mut system = Vec::new();
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.split('.').next().unwrap_or("").replace('_', "-");
            if !trimmed.is_empty() && trimmed != "C" && trimmed != "POSIX" {
                system.push(trimmed);
            }
        }
    }
    #[cfg(target_os = "windows")]
    if system.is_empty() {
        // Windows does not populate POSIX locale env vars; query the user UI locale directly.
        unsafe extern "system" {
            fn GetUserDefaultLocaleName(name: *mut u16, len: i32) -> i32;
        }
        let mut buf = [0u16; 85];
        // SAFETY: `buf` is a writable 85-unit UTF-16 buffer matching `LOCALE_NAME_MAX_LENGTH`.
        let written = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if written > 1 {
            let tag = String::from_utf16_lossy(&buf[..(written as usize - 1)]);
            if !tag.is_empty() {
                system.push(tag);
            }
        }
    }
    #[cfg(target_os = "macos")]
    if system.is_empty() {
        let langs = objc2_foundation::NSLocale::preferredLanguages();
        for lang in langs.iter() {
            let tag = lang.to_string();
            if !tag.is_empty() {
                system.push(tag);
            }
        }
    }
    system
}

fn apply_language(lang: clashlite::i18n::Language) {
    let system = system_locales();
    let _ = clashlite::i18n::apply(lang, system.iter().map(String::as_str));
}

pub(crate) fn toggle_command(key: &str, status: &Status) {
    if let Some(msg) = commands::command(key, status) {
        clashlite::session::send(msg);
    }
}

fn show_main_window(app: &mut AppControl<'_>, status: &Status) {
    if app.windows().contains(&Window::MAIN) {
        app.show_window(Window::MAIN);
        app.focus_window(Window::MAIN);
    } else {
        app.open_window(
            Window::MAIN,
            window_options(status.prefs.dark, status.prefs.accent, true),
        );
    }
}

impl App for CpuiApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.hide_requested {
            self.hide_requested = false;
            ui.hide_window();
            return;
        }
        toast::prune(&mut self.toasts, Instant::now());
        let current = ui.theme();
        let palette =
            theme::Palette::from_prefs(&current, self.status.prefs.dark, self.status.prefs.accent);
        shell::render(ui, self, &palette);
        if !self.first_frame_done {
            self.first_frame_done = true;
            if let Some(path) = self.crash_guard_path.take() {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if self.waker.is_none() {
            let waker = app.waker();
            clashlite::session::set_ui_waker({
                let waker = waker.clone();
                move || waker.wake()
            });
            self.waker = Some(waker);
        }
        if !app.windows().is_empty() {
            self.ever_had_window = true;
        }
        let is_visible = !app.windows().is_empty();
        if self.last_visible != Some(is_visible) {
            self.last_visible = Some(is_visible);
            clashlite::session::VISIBLE.store(is_visible, std::sync::atomic::Ordering::Relaxed);
            #[cfg(target_os = "macos")]
            clashlite::mac_lite::client_visible(is_visible, self.page);
            #[cfg(any(windows, target_os = "linux"))]
            if clashlite::session::is_helper() {
                clashlite::desktop_agent::client_visible(is_visible, self.page);
            }
            if !is_visible {
                self.assets = components::IconCache::default();
                crate::ui_shared::raster::clear_cache();
                clashlite::session::release_ui_caches();
            }
        }
        self.sync_status();
        if app.reopened() {
            show_main_window(app, &self.status.clone());
        }
        // Tray (Windows/Linux) and global shortcuts.
        self.tray.sync(app, &self.status.clone());
        let tray_quit = self.tray.handle_events(app, &self.status.clone());
        if let Some(page) = self.tray.take_page() {
            self.navigate(page);
        }
        if let Some((is_error, message)) = self.tray.take_notify() {
            let level = if is_error {
                toast::ToastLevel::Error
            } else {
                toast::ToastLevel::Info
            };
            self.notify(level, message);
        }
        if tray_quit {
            self.quit_requested = true;
            if !self.helper_mode {
                clashlite::session::send(Message::Quit);
            }
            app.quit();
            return;
        }
        if let Some(waker) = self.waker.clone() {
            let prefs = self.status.prefs;
            self.shortcuts.sync(&prefs, &waker);
        }
        for action in self.shortcuts.take_actions() {
            self.apply_shortcut(action, app);
        }
        if clashlite::session::quit_requested() {
            self.quit_requested = true;
            app.quit();
            return;
        }
        if clashlite::session::take_local_quit() {
            self.quit_requested = true;
            if !self.helper_mode {
                clashlite::session::send(Message::Quit);
            }
            app.quit();
            return;
        }
        // No windows and no tray to raise one from: nothing keeps us alive.
        // On Wayland the window is destroyed on close while the tray keeps
        // the app resident, which is exactly the `tray.is_some()` case.
        if app.windows().is_empty()
            && self.ever_had_window
            && !self.tray.is_some()
            && !self.helper_mode
        {
            app.quit();
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        if self.helper_mode {
            // macOS helper: exiting frees the window memory; the agent and
            // its tray keep the service running.
            self.quit_requested = true;
            return true;
        }
        if self.tray.is_some() {
            self.tray.set_main_visible(false);
            self.hide_requested = true;
            false
        } else {
            true
        }
    }
}

pub fn window_options(dark: Option<bool>, accent: Option<u32>, visible: bool) -> Options {
    Options {
        title: "Clash Lite".to_owned(),
        size: (1100.0, 720.0),
        min_size: Some((
            crate::ui_shared::tokens::MIN_WINDOW_WIDTH,
            crate::ui_shared::tokens::MIN_WINDOW_HEIGHT,
        )),
        decorations: !cfg!(target_os = "windows"),
        integrated_title_bar: cfg!(target_os = "macos"),
        appearance: theme::appearance(dark),
        themes: theme::build_themes(accent),
        fonts: theme::fonts(),
        app_id: Some(APP_ID.to_owned()),
        visible,
        ..Options::new("Clash Lite")
    }
}

/// Runs the CPUI event loop. Returns an error string for `main` to print.
pub fn run(dir: PathBuf, page: Page, visible: bool) -> Result<(), String> {
    let mut app = CpuiApp::new(dir.clone(), page, visible);
    if app.status.prefs.ui_backend == UiBackend::Cpui {
        // Crash guard: a leftover marker at next launch means this frontend
        // died before its first frame; `main` falls back to NSH then.
        let marker = dir.join("cpui-pending");
        let _ = std::fs::write(&marker, b"1");
        app.crash_guard_path = Some(marker);
    }
    let options = window_options(app.status.prefs.dark, app.status.prefs.accent, visible);
    let result = if visible {
        cpui::run(options, app)
    } else {
        cpui::run_in_background(options, app)
    };
    result.map_err(|e| format!("cpui: {e}"))
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn status_phase_running_detected() {
        let status = Status {
            phase: clashlite::service::Phase::Running,
            ..Status::default()
        };
        let app = CpuiApp::for_test_with_status(Arc::new(status));
        assert_eq!(app.status.phase, clashlite::service::Phase::Running);
        assert_eq!(app.drafts.ui_engine_index, 0);
    }

    #[test]
    fn cpui_preference_selects_engine_index() {
        let mut status = Status::default();
        status.prefs.ui_backend = UiBackend::Cpui;
        let app = CpuiApp::for_test_with_status(Arc::new(status));
        assert_eq!(app.drafts.ui_engine_index, 1);
    }
}
