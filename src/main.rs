#![cfg_attr(windows, windows_subsystem = "windows")]
mod bandwidth;
mod commands;
mod connections;
mod core;
mod network;
mod platform;
mod preferences;
mod proxy;
mod routing;
mod service;
mod session;
mod subscriptions;
mod ui;
mod updater;

#[cfg(target_os = "linux")]
use nsh_platform_linux as nsh_platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as nsh_platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as nsh_platform;

fn main() {
    let local_once = std::env::args_os().any(|arg| arg == "--local-once");
    let silent = std::env::args_os().any(|arg| arg == "--tray");
    let dev = cfg!(debug_assertions) && std::env::args_os().any(|arg| arg == "--dev-host");
    let dir = dirs::data_local_dir().expect("local data").join(if dev {
        "app.clashlite.dev/core"
    } else {
        "app.clashlite.desktop/core"
    });
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--proxy-guard")) {
        network::guard_main(&dir);
        return;
    }
    std::fs::create_dir_all(&dir).expect("local storage");
    if !platform::primary(&dir, silent, session::ask_show).expect("instance") {
        return;
    }
    session::install(dir.clone(), local_once, !silent);
    let tx = service::start(
        dir,
        session::note_status,
        session::note_groups,
        session::note_flows,
        session::note_quit,
    );
    session::bind_commands(tx);
    nsh_platform::run_app(
        nsh_platform::AppSource::Rust(nsh_platform::Root::of::<ui::App>()),
        nsh_platform::AppOptions {
            title: "Clash Lite".to_owned(),
            app_id: "app.clashlite.desktop".to_owned(),
            size: (1100, 720),
            ..Default::default()
        },
    );
}
