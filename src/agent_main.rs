//! Standalone lightweight macOS tray/service agent binary.
//!
//! Built without the `ui` feature so it does not link NSH, image, resvg,
//! qrcode, rqrr, or arboard. The UI binary spawns this executable for
//! background tray operation and attaches to its private Unix socket on demand.

#![allow(dead_code, unused_imports)]

#[cfg(target_os = "macos")]
mod backup;
#[cfg(target_os = "macos")]
mod bandwidth;
#[cfg(target_os = "macos")]
mod cli;
#[cfg(target_os = "macos")]
mod commands;
#[cfg(target_os = "macos")]
mod connections;
#[cfg(target_os = "macos")]
mod core;
#[cfg(target_os = "macos")]
mod delay_cache;
#[cfg(target_os = "macos")]
mod diagnose;
#[cfg(target_os = "macos")]
mod dns;
#[cfg(target_os = "macos")]
mod features;
#[cfg(target_os = "macos")]
mod geo;
#[cfg(target_os = "macos")]
mod i18n;
#[cfg(target_os = "macos")]
mod ipinfo;
#[cfg(target_os = "macos")]
mod legacy_store;
#[cfg(target_os = "macos")]
mod logs;
#[cfg(target_os = "macos")]
mod mac_agent_tray;
#[cfg(target_os = "macos")]
mod mac_lite;
#[cfg(target_os = "macos")]
mod network;
#[cfg(target_os = "macos")]
mod platform;
#[cfg(target_os = "macos")]
mod preferences;
#[cfg(target_os = "macos")]
mod proxy;
#[cfg(target_os = "macos")]
mod routing;
#[cfg(target_os = "macos")]
mod service;
#[cfg(target_os = "macos")]
mod session;
#[cfg(target_os = "macos")]
mod smart;
#[cfg(target_os = "macos")]
mod subscriptions;
#[cfg(target_os = "macos")]
mod traffic;
#[cfg(target_os = "macos")]
mod updater;

// Re-use the pure region matcher without compiling the UI crate tree.
#[cfg(target_os = "macos")]
mod ui {
    pub(crate) mod regions;
}

#[cfg(target_os = "macos")]
const DEV_DIR: &str = "app.clashlite.nsh.dev/core";

#[cfg(target_os = "macos")]
fn main() {
    use std::path::PathBuf;

    // Enhancer worker mode must run before single-instance setup or tray init.
    features::enhance::worker_boot();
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
    let dir = std::env::var_os("CLASH_LITE_DATA_DIR")
        .map(PathBuf::from)
        .or(opts.data_dir)
        .unwrap_or_else(|| {
            dirs::data_local_dir()
                .expect("local data")
                .join(if opts.dev_host {
                    DEV_DIR
                } else {
                    "app.clashlite.desktop/core"
                })
        });
    if opts.proxy_guard {
        network::guard_main(&dir);
        return;
    }
    std::fs::create_dir_all(&dir).expect("local storage");
    delay_cache::init(&dir);

    let lock_dir = mac_lite::agent_dir(&dir);
    std::fs::create_dir_all(&lock_dir).expect("agent lock directory");
    if !platform::primary(&lock_dir, true, || {}).expect("agent instance") {
        return;
    }
    session::install(dir.clone(), opts.local_once, false);
    features::set_window_open(false);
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

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("clashlite-agent is only supported on macOS");
    std::process::exit(1);
}
