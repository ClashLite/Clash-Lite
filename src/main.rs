#![cfg_attr(windows, windows_subsystem = "windows")]
mod backup;
mod bandwidth;
mod commands;
mod connections;
mod core;
mod diagnose;
mod dns;
mod features;
mod geo;
mod i18n;
mod ipinfo;
mod logs;
#[cfg(test)]
#[global_allocator]
static ALLOC: session::alloc_probe::Counting = session::alloc_probe::Counting;
mod network;
mod platform;
mod preferences;
mod proxy;
mod routing;
mod service;
mod session;
mod smart;
mod subscriptions;
mod traffic;
mod ui;
mod updater;

#[cfg(target_os = "linux")]
use nsh_platform_linux as nsh_platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as nsh_platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as nsh_platform;

const DEV_DIR: &str = "app.clashlite.nsh.dev/core";

fn main() {
    // Enhancer worker mode must run before single-instance setup or any UI.
    features::enhance::worker_boot();
    let local_once = std::env::args_os().any(|arg| arg == "--local-once");
    let silent = std::env::args_os().any(|arg| arg == "--tray");
    let dev = cfg!(debug_assertions) && std::env::args_os().any(|arg| arg == "--dev-host");
    // Automated desktop checks use a fresh, explicitly named directory. Keeping
    // the override on the command line avoids mutating profile-wide known folders
    // and makes it impossible for a test run to fall back to the user's data.
    let test_dir = std::env::args_os().skip(1).find_map(|arg| {
        arg.to_str()
            .and_then(|s| s.strip_prefix("--data-dir="))
            .map(std::path::PathBuf::from)
    });
    let dir = test_dir.unwrap_or_else(|| {
        dirs::data_local_dir().expect("local data").join(if dev {
            DEV_DIR
        } else {
            "app.clashlite.desktop/core"
        })
    });
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--proxy-guard")) {
        network::guard_main(&dir);
        return;
    }
    std::fs::create_dir_all(&dir).expect("local storage");
    if !platform::primary(&dir, silent, session::ask_show).expect("instance") {
        return;
    }
    let watched = dev && std::env::args_os().any(|arg| arg == "--watch-pipe");
    let reloading = watched && std::env::args_os().any(|arg| arg == "--reload");
    let visible = if reloading {
        std::fs::read(dir.join("dev-visible")).map_or(!silent, |state| state == b"1")
    } else {
        !silent && !service::saved_prefs(&dir).is_some_and(|p| p.silent_start)
    };
    // A watched reload resumes saved controls after the initial local-only launch.
    session::install(dir.clone(), local_once && !reloading, visible);
    // Let startup distinguish a first-run window from a tray-only launch.
    crate::features::set_window_open(visible);
    let tx = service::start(
        dir,
        session::note_status,
        session::note_groups,
        session::note_flows,
        session::note_core_logs,
        session::note_quit,
    );
    if watched {
        // The watcher owns the only writer. EOF requests the normal network teardown.
        let quit = tx.clone();
        std::thread::spawn(move || {
            use std::io::Read;
            let _ = std::io::stdin().read_exact(&mut [0]);
            let _ = quit.send(service::Message::Quit);
        });
    }
    session::bind_commands(tx);
    nsh_platform::set_ui_sets(vec![ui::widget_registry()]);
    #[cfg(target_os = "linux")]
    platform::hint_ui_text();
    let _ = nsh_platform::run_app(
        nsh_platform::AppSource::Rust(nsh_platform::Root::of::<ui::App>()),
        nsh_platform::AppOptions {
            login_item: true,
            title: "Clash Lite".to_owned(),
            app_id: if dev {
                "app.clashlite.nsh.dev"
            } else {
                "app.clashlite.desktop"
            }
            .to_owned(),
            size: (1100, 720),
            ..Default::default()
        },
    );
    // The UI loop can end without the tray's Quit, for example when the display
    // goes away. Let the service stop the core and restore the network first.
    if !session::quit_requested() {
        session::send(service::Message::Quit);
        session::wait_quit(std::time::Duration::from_secs(30));
    }
}
