#![cfg_attr(windows, windows_subsystem = "windows")]
mod backup;
mod bandwidth;
mod cli;
mod commands;
mod connections;
mod core;
mod delay_cache;
mod diagnose;
mod dns;
mod features;
mod geo;
mod i18n;
mod ipinfo;
mod legacy_store;
mod logs;
#[cfg(target_os = "macos")]
mod mac_agent_tray;
#[cfg(target_os = "macos")]
mod mac_lite;
#[cfg(test)]
#[global_allocator]
static ALLOC: session::alloc_probe::Counting = session::alloc_probe::Counting;
mod network;
mod platform;
mod preferences;
mod proxy;
mod qr;
mod regions;
mod routing;
mod service;
mod session;
mod smart;
mod subscriptions;
mod traffic;
mod ui;
mod updater;
use std::path::PathBuf;

#[cfg(target_os = "linux")]
use nsh_platform_linux as nsh_platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as nsh_platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as nsh_platform;

const DEV_DIR: &str = "app.clashlite.nsh.dev/core";

#[allow(unreachable_code)]
fn main() {
    // Enhancer worker mode must run before single-instance setup or any UI.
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
    let local_once = opts.local_once;
    let silent = opts.silent;
    let dev = opts.dev_host;
    // Automated desktop checks use a fresh, explicitly named directory. Keeping
    // the override on the command line avoids mutating profile-wide known folders
    // and makes it impossible for a test run to fall back to the user's data.
    let dir = std::env::var_os("CLASH_LITE_DATA_DIR")
        .map(PathBuf::from)
        .or(opts.data_dir)
        .unwrap_or_else(|| {
            dirs::data_local_dir().expect("local data").join(if dev {
                DEV_DIR
            } else {
                "app.clashlite.desktop/core"
            })
        });
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if opts.proxy_guard {
        network::guard_main(&dir);
        return;
    }
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--launch-proxy-guard")) {
        network::launch_guard(dev);
        return;
    }
    std::fs::create_dir_all(&dir).expect("local storage");
    delay_cache::init(&dir);
    let watched = opts.watch_pipe;
    let reloading = opts.reload;
    let visible = if reloading {
        std::fs::read(dir.join("dev-visible")).map_or(!silent, |state| state == b"1")
    } else {
        !silent && !service::saved_prefs(&dir).is_some_and(|p| p.silent_start)
    };
    #[cfg(target_os = "macos")]
    let visible = if mac_lite::is_helper_process() {
        true
    } else {
        visible
    };
    let _ = watched;
    #[cfg(target_os = "macos")]
    {
        if mac_lite::is_agent_process() {
            if mac_lite::standalone_agent_exe().is_some() {
                mac_lite::spawn_agent(&dir);
                return;
            }
            run_agent_process(dir.clone(), local_once);
            return;
        }
        // A hidden launch is the tray-only agent itself. A non-silent second
        // launch with a hidden agent means the user opened the app again; the
        // old process opened its window in that case, so attach a helper now.
        let open_window = visible || (!silent && mac_lite::agent_available(&dir));
        if !open_window {
            if mac_lite::standalone_agent_exe().is_some() {
                mac_lite::spawn_agent(&dir);
                return;
            }
            run_agent_process(dir.clone(), local_once);
            return;
        }
        let lock_dir = mac_lite::helper_dir(&dir);
        std::fs::create_dir_all(&lock_dir).expect("window lock directory");
        if !platform::primary(&lock_dir, silent, session::ask_show).expect("window instance") {
            return;
        }
        let page = mac_lite::initial_page()
            .or_else(|| service::saved_prefs(&dir).map(|prefs| prefs.page))
            .unwrap_or_default();
        session::install_helper(dir.clone(), local_once && !reloading, visible, page);
        if mac_lite::initial_checks() {
            session::request_checks();
        }
        features::set_window_open(true);
        if mac_lite::connect(&dir).is_err() {
            return;
        }
        if dev && watched {
            // Dev watcher restart closes this pipe; exiting the local helper
            // lets it relaunch us. The agent process is left running.
            std::thread::spawn(|| {
                wait_watch_pipe_eof(std::io::stdin(), session::request_local_quit);
            });
        }
        nsh_platform::set_ui_sets(vec![ui::widget_registry()]);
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
        return;
    }
    if !platform::primary(&dir, silent, session::ask_show).expect("instance") {
        return;
    }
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

/// Runs the macOS process that owns the service, kernel, tray and agent IPC.
/// It never installs a window; helper processes attach to its socket.
#[cfg(target_os = "macos")]
fn run_agent_process(dir: std::path::PathBuf, local_once: bool) {
    let lock_dir = mac_lite::agent_dir(&dir);
    std::fs::create_dir_all(&lock_dir).expect("agent lock directory");
    if !platform::primary(&lock_dir, true, || {}).expect("agent instance") {
        return;
    }
    session::install(dir.clone(), local_once, false);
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
    mac_lite::start_agent_server(dir.clone(), tx);
    mac_agent_tray::run();
    mac_lite::close_helpers();
    if !session::quit_requested() {
        session::send(service::Message::Quit);
        session::wait_quit(std::time::Duration::from_secs(30));
    }
}

/// Blocks until the watch pipe reaches EOF, then runs `on_eof`. The watcher
/// holds the pipe open without writing, so EOF means it exited or is about to
/// restart this process. A read failure is treated like EOF: the pipe is gone
/// either way and waiting longer cannot recover it.
#[cfg(target_os = "macos")]
fn wait_watch_pipe_eof<R: std::io::Read>(mut pipe: R, on_eof: impl FnOnce()) {
    let mut buf = [0u8; 1];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    on_eof();
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::os::unix::net::UnixStream;

    fn spawn_watcher() -> (
        UnixStream,
        std::thread::JoinHandle<()>,
        std::sync::mpsc::Receiver<()>,
    ) {
        let (writer, reader) = UnixStream::pair().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            wait_watch_pipe_eof(reader, move || {
                let _ = tx.send(());
            });
        });
        (writer, handle, rx)
    }

    #[test]
    fn watch_pipe_eof_fires_when_watcher_closes_pipe() {
        let (writer, handle, rx) = spawn_watcher();
        drop(writer);
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        handle.join().unwrap();
    }

    #[test]
    fn watch_pipe_eof_fires_after_buffered_byte_then_close() {
        let (mut writer, handle, rx) = spawn_watcher();
        writer.write_all(&[7]).unwrap();
        assert!(matches!(
            rx.recv_timeout(std::time::Duration::from_millis(50)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        drop(writer);
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        handle.join().unwrap();
    }
}
