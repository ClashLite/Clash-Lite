//! Windows/Linux tray via `cpui_desktop::Tray`, mirroring the NSH tray menu
//! (`src/ui/tray.rs`). On macOS the `clashlite-agent` process owns the menu
//! bar tray, so the CPUI helper keeps no tray of its own.

use clashlite::service::Status;
use std::hash::{DefaultHasher, Hash, Hasher};

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;
    use cpui::{AppControl, Bitmap, Window};
    use cpui_desktop::{Tray, TrayEvent, TrayItem, TrayMenu};

    pub struct TrayState {
        pub tray: Option<Tray>,
        pub hash: u64,
        pub quit: bool,
    }

    impl Default for TrayState {
        fn default() -> Self {
            Self {
                tray: None,
                hash: 0,
                quit: false,
            }
        }
    }

    impl TrayState {
        pub fn is_some(&self) -> bool {
            self.tray.is_some()
        }

        fn icon() -> Bitmap {
            // 32x32 solid glyph; the desktop scales it to its tray size.
            Bitmap::from_rgba(32, 32, vec![128, 128, 128, 255].repeat(32 * 32))
                .unwrap_or_else(|| Bitmap::from_rgba(1, 1, vec![0, 0, 0, 255]).expect("1px"))
        }

        pub fn sync(&mut self, app: &mut AppControl<'_>, status: &Status) {
            if self.tray.is_none() {
                match Tray::new("app.clashlite.desktop", &Self::icon()) {
                    Ok(tray) => {
                        tray.wake_with(app.waker());
                        self.tray = Some(tray);
                    }
                    Err(_) => {
                        // No tray area: make sure a window exists instead.
                        if !app.windows().contains(&Window::MAIN) {
                            app.open_window(Window::MAIN, super::main_options(status));
                        }
                        return;
                    }
                }
            }
            let hash = menu_hash(status);
            if hash != self.hash {
                self.hash = hash;
                if let Some(tray) = &self.tray {
                    tray.set_menu(&build_menu(status));
                }
            }
        }

        /// Handles tray events; returns true when the app should quit.
        pub fn handle_events(&mut self, app: &mut AppControl<'_>, status: &Status) -> bool {
            let events: Vec<TrayEvent> = self
                .tray
                .as_ref()
                .map(|t| t.events().collect())
                .unwrap_or_default();
            for event in events {
                match event {
                    TrayEvent::Clicked => super::show_main(app, status),
                    TrayEvent::Menu(id) => match id.as_str() {
                        "open" => super::show_main(app, status),
                        "quit" => {
                            self.quit = true;
                            return true;
                        }
                        "system" => super::toggle_command("system", status),
                        "tun" => super::toggle_command("tun", status),
                        "copy_env" => super::copy_env(status),
                        other => {
                            if let Some(mode) = other
                                .strip_prefix("mode-")
                                .and_then(|i| i.parse::<usize>().ok())
                                .and_then(|i| clashlite::proxy::ProxyMode::ALL.get(i).copied())
                            {
                                clashlite::session::send(clashlite::service::Message::Proxy(
                                    clashlite::proxy::Request::Mode(mode),
                                ));
                            }
                        }
                    },
                    _ => {}
                }
            }
            false
        }
    }

    pub fn build_menu(status: &Status) -> TrayMenu {
        let strings = clashlite::i18n::t();
        let t = &strings.tray;
        let running = status.phase == clashlite::service::Phase::Running;
        let mode_menu = clashlite::proxy::ProxyMode::ALL.iter().enumerate().fold(
            TrayMenu::new(),
            |menu, (i, mode)| {
                menu.item(
                    TrayItem::new(format!("mode-{i}"), mode.label())
                        .checked(running && status.mode == *mode)
                        .disabled(!running),
                )
            },
        );
        let mode_title = if running {
            t.mode(status.mode.label())
        } else {
            strings.mode.title.to_owned()
        };
        TrayMenu::new()
            .item(TrayItem::new("open", t.open_app))
            .submenu(mode_title, mode_menu)
            .item(
                TrayItem::new("system", strings.common.system_proxy)
                    .checked(status.network.system()),
            )
            .item(TrayItem::new("tun", strings.common.tun_mode).checked(status.network.tun()))
            .separator()
            .item(
                TrayItem::new("copy_env", t.copy_env)
                    .disabled(!running || status.http_port.is_none()),
            )
            .item(TrayItem::new("quit", t.quit))
    }
}

#[cfg(not(target_os = "macos"))]
pub use imp::{TrayState, build_menu};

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
    pub fn sync(&mut self, _app: &mut cpui::AppControl<'_>, _status: &Status) {}
    pub fn handle_events(&mut self, _app: &mut cpui::AppControl<'_>, _status: &Status) -> bool {
        false
    }
}

pub fn menu_hash(status: &Status) -> u64 {
    let mut hasher = DefaultHasher::new();
    format!(
        "{:?}|{}|{}|{}|{}|{:?}",
        status.phase,
        status.network.system(),
        status.network.tun(),
        status.mode.label(),
        status.yaml,
        status.http_port
    )
    .hash(&mut hasher);
    hasher.finish()
}

fn toggle_command(key: &str, status: &Status) {
    if let Some(msg) = clashlite::commands::command(key, status) {
        clashlite::session::send(msg);
    }
}

/// Mirrors the NSH tray's "copy proxy environment variables" item; on macOS
/// the agent tray owns this action (`mac_agent_tray::AgentAction::CopyEnv`).
#[cfg(not(target_os = "macos"))]
fn copy_env(status: &Status) {
    let Some(port) = (status.phase == clashlite::service::Phase::Running)
        .then_some(status.http_port)
        .flatten()
    else {
        return;
    };
    let text = clashlite::commands::proxy_env_command(port, status.prefs.env_type);
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        let _ = clipboard.set_text(text);
    }
}

#[cfg(not(target_os = "macos"))]
fn show_main(app: &mut cpui::AppControl<'_>, status: &Status) {
    if app.windows().contains(&cpui::Window::MAIN) {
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
    fn menu_hash_changes_with_network_state() {
        let mut status = Status::default();
        let before = menu_hash(&status);
        status.network = clashlite::network::Mode::System;
        assert_ne!(before, menu_hash(&status));
    }
}
