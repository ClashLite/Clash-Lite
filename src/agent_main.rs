//! Standalone lightweight macOS tray/service agent binary.
//!
//! Built without the `ui` feature so it does not link NSH, image, resvg,
//! qrcode, rqrr, or arboard. The UI binary spawns this executable for
//! background tray operation and attaches to its private Unix socket on demand.

#![allow(dead_code, unused_imports)]

#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOC: clashlite::platform::macos_alloc::RustZoneAllocator =
    clashlite::platform::macos_alloc::RustZoneAllocator;

#[cfg(target_os = "macos")]
use clashlite::{
    cli, delay_cache, features, mac_agent_tray, mac_lite, network, platform, portable, service,
    session, subscriptions,
};

#[cfg(any(windows, target_os = "linux"))]
use clashlite::{
    cli, delay_cache, desktop_agent, features, network, platform, portable, service, session,
    subscriptions,
};

/// Unified native tray shared with both frontends. Compiled into the agent
/// only with `ui-common` (which pulls `image` via `qr` for the four tray
/// PNGs); headless `--no-default-features` builds skip the tray entirely
/// instead of breaking.
#[cfg(feature = "ui-common")]
mod ui_shared;

#[cfg(target_os = "macos")]
fn main() {
    use std::path::PathBuf;

    // Worker modes must run before single-instance setup or tray init.
    features::enhance::worker_boot();
    subscriptions::worker_boot();
    let opts = match cli::parse(std::env::args_os()) {
        cli::Outcome::Run(opts) => opts,
        cli::Outcome::Help(text) => {
            print!("{text}");
            return;
        }
        cli::Outcome::Error(msg) => {
            eprint!("{msg}");
            std::process::exit(2);
        }
    };
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let local_data = dirs::data_local_dir().expect("local data");
    let dir = portable::resolve_data_dir(
        std::env::var_os("CLASH_LITE_DATA_DIR").map(PathBuf::from),
        opts.data_dir,
        opts.dev_host,
        exe_dir.as_deref(),
        &local_data,
    );
    if opts.proxy_guard {
        network::guard_main(&dir);
        return;
    }
    std::fs::create_dir_all(&dir).expect("local storage");
    delay_cache::configure(&dir);

    let lock_dir = mac_lite::agent_dir(&dir);
    std::fs::create_dir_all(&lock_dir).expect("agent lock directory");
    if !platform::primary(&lock_dir, true, || {}).expect("agent instance") {
        return;
    }
    session::install(dir.clone(), opts.local_once, false);
    let tx = service::start(
        dir.clone(),
        session::note_status,
        session::note_groups,
        session::note_flows,
        session::note_core_logs,
        session::note_quit,
    );
    session::bind_commands(tx.clone());
    mac_lite::start_agent_server(dir, tx);
    mac_agent_tray::run();
    mac_lite::close_helpers();
    if !session::quit_requested() {
        session::send(service::Message::Quit);
        session::wait_quit(std::time::Duration::from_secs(30));
    }
}

/// Native tray loop for the Windows/Linux agent: the agent owns the single
/// tray icon, spawns/focuses the UI process on demand, and asks an attached
/// UI process to exit for lite mode (the service keeps running).
#[cfg(all(feature = "ui-common", any(windows, target_os = "linux")))]
fn run_desktop_tray(dir: &std::path::Path) {
    use ui_shared::tray::{NativeTray, TrayEvent, TrayHostEvent, build_spec, handle_action};
    let mut tray = match NativeTray::new() {
        Ok(tray) => tray,
        Err(error) => {
            eprintln!("clashlite-agent: tray unavailable ({error}); running headless");
            while !session::quit_requested() {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            return;
        }
    };
    loop {
        if session::quit_requested() {
            return;
        }
        let status = session::status();
        tray.sync(&build_spec(&status, desktop_agent::has_client()));
        for event in tray.poll_events() {
            let host = match event {
                TrayEvent::PrimaryClick => Some(TrayHostEvent::PrimaryClick),
                TrayEvent::Action(id) => handle_action(id, &status),
            };
            match host {
                Some(TrayHostEvent::PrimaryClick) => {
                    if desktop_agent::has_client() {
                        desktop_agent::show_helper(None, false);
                    } else {
                        desktop_agent::spawn_ui(dir, None);
                    }
                }
                Some(TrayHostEvent::ShowPage(page)) => {
                    desktop_agent::show_helper(Some(page), false);
                }
                Some(TrayHostEvent::ToggleLite) => {
                    if desktop_agent::has_client() {
                        desktop_agent::close_helpers();
                    } else {
                        desktop_agent::spawn_ui(dir, None);
                    }
                }
                Some(TrayHostEvent::Quit) => return,
                Some(TrayHostEvent::Notify { is_error, message }) => {
                    eprintln!(
                        "clashlite-agent: tray notify{}: {message}",
                        if is_error { " (error)" } else { "" }
                    );
                }
                None => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[cfg(not(all(feature = "ui-common", any(windows, target_os = "linux"))))]
fn run_desktop_tray(_dir: &std::path::Path) {
    while !clashlite::session::quit_requested() {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn main() {
    use std::path::PathBuf;

    features::enhance::worker_boot();
    subscriptions::worker_boot();
    let opts = match cli::parse(std::env::args_os()) {
        cli::Outcome::Run(opts) => opts,
        cli::Outcome::Help(text) => {
            print!("{text}");
            return;
        }
        cli::Outcome::Error(msg) => {
            eprint!("{msg}");
            std::process::exit(2);
        }
    };
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let local_data = dirs::data_local_dir().expect("local data");
    let dir = portable::resolve_data_dir(
        std::env::var_os("CLASH_LITE_DATA_DIR").map(PathBuf::from),
        opts.data_dir,
        opts.dev_host,
        exe_dir.as_deref(),
        &local_data,
    );
    if opts.proxy_guard {
        network::guard_main(&dir);
        return;
    }
    #[cfg(windows)]
    if opts.launch_proxy_guard {
        network::launch_guard(&dir);
        return;
    }
    std::fs::create_dir_all(&dir).expect("local storage");
    delay_cache::configure(&dir);

    let lock_dir = desktop_agent::agent_dir(&dir);
    std::fs::create_dir_all(&lock_dir).expect("agent lock directory");
    if !platform::primary(&lock_dir, true, || {}).expect("agent instance") {
        return;
    }
    session::install(dir.clone(), opts.local_once, false);
    let tx = service::start(
        dir.clone(),
        session::note_status,
        session::note_groups,
        session::note_flows,
        session::note_core_logs,
        session::note_quit,
    );
    session::bind_commands(tx.clone());
    desktop_agent::start_agent_server(dir.clone(), tx);
    run_desktop_tray(&dir);
    desktop_agent::close_helpers();
    if !session::quit_requested() {
        session::send(service::Message::Quit);
        session::wait_quit(std::time::Duration::from_secs(30));
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn main() {
    eprintln!("clashlite-agent is only supported on macOS, Windows and Linux");
    std::process::exit(1);
}
