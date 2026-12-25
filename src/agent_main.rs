//! Standalone lightweight macOS tray/service agent binary.
//!
//! Built without the `ui` feature so it does not link NSH, image, resvg,
//! qrcode, rqrr, or arboard. The UI binary spawns this executable for
//! background tray operation and attaches to its private Unix socket on demand.

#![allow(dead_code, unused_imports)]

#[cfg(target_os = "macos")]
use clashlite::{
    DEV_DIR, cli, delay_cache, features, mac_agent_tray, mac_lite, network, platform, service,
    session,
};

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
