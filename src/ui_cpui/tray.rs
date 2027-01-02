//! Tray for the CPUI frontend, driven by the shared spec in
//! `crate::ui_shared::tray` so the icon, menu, tooltip and actions match the
//! NSH frontend exactly.
//!
//! - Windows and Linux: the shared standalone `NativeTray` (Win32 on
//!   Windows, `zbus` StatusNotifierItem on Linux; no `cpui_desktop::Tray`,
//!   no second icon).
//! - macOS: no-op; the `clashlite-agent` process owns the menu bar tray.

#[cfg(not(target_os = "macos"))]
use crate::ui_shared::tray::{TrayHostEvent, build_spec, handle_action};
use clashlite::preferences::Page;
use clashlite::service::Status;

#[cfg(not(target_os = "macos"))]
fn apply_host_event(
    event: TrayHostEvent,
    app: &mut cpui::AppControl<'_>,
    status: &Status,
    state: &mut HostState,
) -> bool {
    match event {
        TrayHostEvent::PrimaryClick => {
            show_main(app, status);
            state.main_visible = true;
        }
        TrayHostEvent::ShowPage(page) => {
            state.page = Some(page);
            show_main(app, status);
            state.main_visible = true;
        }
        TrayHostEvent::ToggleLite => {
            if clashlite::session::is_helper() {
                // Agent-client mode: exit only this UI process (no
                // Message::Quit reaches the agent's service).
                state.quit = true;
                return true;
            } else if state.main_visible {
                // `hide_window` keeps MAIN in `app.windows()`, so track
                // visibility explicitly instead of probing the window list.
                app.hide_window(cpui::Window::MAIN);
                state.main_visible = false;
            } else {
                show_main(app, status);
                state.main_visible = true;
            }
        }
        TrayHostEvent::Quit => {
            state.quit = true;
            return true;
        }
        TrayHostEvent::Notify { is_error, message } => {
            state.notify = Some((is_error, message));
        }
    }
    false
}

#[cfg(not(target_os = "macos"))]
struct HostState {
    quit: bool,
    page: Option<Page>,
    notify: Option<(bool, String)>,
    main_visible: bool,
}

#[cfg(not(target_os = "macos"))]
impl Default for HostState {
    fn default() -> Self {
        Self {
            quit: false,
            page: None,
            notify: None,
            main_visible: true,
        }
    }
}

/// Small wake adapter: a `cpui::Waker` behind the std `Wake` trait so the
/// shared `NativeTray::set_waker(std::task::Waker)` can call it.
#[cfg(not(target_os = "macos"))]
struct WakeCpui(cpui::Waker);
#[cfg(not(target_os = "macos"))]
impl std::task::Wake for WakeCpui {
    fn wake(self: std::sync::Arc<Self>) {
        self.0.wake();
    }
    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        self.0.wake();
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;
    use crate::ui_shared::tray::{NativeTray, TrayEvent};
    use cpui::{AppControl, Window};

    #[derive(Default)]
    pub struct TrayState {
        native: Option<NativeTray>,
        host: HostState,
    }

    impl TrayState {
        pub fn is_some(&self) -> bool {
            self.native.is_some()
        }

        pub fn set_main_visible(&mut self, visible: bool) {
            self.host.main_visible = visible;
        }

        pub fn take_page(&mut self) -> Option<Page> {
            self.host.page.take()
        }

        pub fn take_notify(&mut self) -> Option<(bool, String)> {
            self.host.notify.take()
        }

        pub fn sync(&mut self, app: &mut AppControl<'_>, status: &Status) {
            if clashlite::session::is_helper() {
                // The agent process owns the single native tray icon.
                return;
            }
            if self.native.is_none() {
                match NativeTray::new() {
                    Ok(mut native) => {
                        native.set_waker(std::task::Waker::from(std::sync::Arc::new(WakeCpui(
                            app.waker(),
                        ))));
                        self.native = Some(native);
                    }
                    Err(_) => {
                        if !app.windows().contains(&Window::MAIN) {
                            app.open_window(Window::MAIN, super::main_options(status));
                        }
                        return;
                    }
                }
            }
            let spec = build_spec(status, app.windows().contains(&Window::MAIN));
            if let Some(native) = &mut self.native {
                native.sync(&spec);
            }
        }

        pub fn handle_events(&mut self, app: &mut AppControl<'_>, status: &Status) -> bool {
            let events = self
                .native
                .as_mut()
                .map(|n| n.poll_events())
                .unwrap_or_default();
            for event in events {
                let host = match event {
                    TrayEvent::PrimaryClick => Some(TrayHostEvent::PrimaryClick),
                    TrayEvent::Action(id) => handle_action(id, status),
                };
                if let Some(host) = host
                    && apply_host_event(host, app, status, &mut self.host)
                {
                    return true;
                }
            }
            self.host.quit
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub use imp::TrayState;

#[cfg(target_os = "macos")]
pub struct TrayState;

#[cfg(target_os = "macos")]
impl Default for TrayState {
    fn default() -> Self {
        Self
    }
}

#[cfg(target_os = "macos")]
impl TrayState {
    pub fn is_some(&self) -> bool {
        false
    }
    pub fn set_main_visible(&mut self, _visible: bool) {}
    pub fn take_page(&mut self) -> Option<Page> {
        None
    }
    pub fn take_notify(&mut self) -> Option<(bool, String)> {
        None
    }
    pub fn sync(&mut self, _app: &mut cpui::AppControl<'_>, _status: &Status) {}
    pub fn handle_events(&mut self, _app: &mut cpui::AppControl<'_>, _status: &Status) -> bool {
        false
    }
}

#[cfg(not(target_os = "macos"))]
fn show_main(app: &mut cpui::AppControl<'_>, status: &Status) {
    if app.windows().contains(&cpui::Window::MAIN) {
        app.show_window(cpui::Window::MAIN);
        app.focus_window(cpui::Window::MAIN);
    } else {
        app.open_window(cpui::Window::MAIN, main_options(status));
    }
}

#[cfg(not(target_os = "macos"))]
fn main_options(status: &Status) -> cpui::Options {
    crate::ui_cpui::window_options(status.prefs.dark, status.prefs.accent, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_hash_changes_with_network_state() {
        let mut status = Status::default();
        let before = crate::ui_shared::tray::build_spec(&status, true).hash;
        status.network = clashlite::network::Mode::System;
        assert_ne!(
            before,
            crate::ui_shared::tray::build_spec(&status, true).hash
        );
    }
}
