#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOC: clashlite::platform::macos_alloc::RustZoneAllocator =
    clashlite::platform::macos_alloc::RustZoneAllocator;

use clashlite::{cli, delay_cache, features, network, platform, portable, service, session};

#[cfg(feature = "ui")]
mod ui;
#[cfg(feature = "ui-cpui")]
mod ui_cpui;
mod ui_shared;
#[cfg(target_os = "macos")]
use clashlite::{mac_agent_tray, mac_lite};
use std::path::PathBuf;

#[cfg(all(feature = "ui", target_os = "linux"))]
use nsh_platform_linux as nsh_platform;
#[cfg(all(feature = "ui", target_os = "macos"))]
use nsh_platform_macos as nsh_platform;
#[cfg(all(feature = "ui", target_os = "windows"))]
use nsh_platform_windows as nsh_platform;

/// Crash-guard marker: written when switching to (or starting) CPUI,
/// cleared by the CPUI frontend after its first frame. A leftover marker
/// at startup means the previous CPUI run died before first frame.
const CPUI_PENDING_FILE: &str = "cpui-pending";

fn cpui_pending_path(dir: &std::path::Path) -> PathBuf {
    dir.join(CPUI_PENDING_FILE)
}

/// Precedence: `--ui` override > crash-guard fallback > saved preference,
/// then availability in this build (a frontend that was not compiled in
/// can never be selected).
fn resolve_backend(
    dir: &std::path::Path,
    override_backend: Option<clashlite::preferences::UiBackend>,
) -> clashlite::preferences::UiBackend {
    use clashlite::preferences::UiBackend;
    let wanted = if let Some(backend) = override_backend {
        if backend == UiBackend::Cpui {
            // Forced choice bypasses a stale guard marker.
            let _ = std::fs::remove_file(cpui_pending_path(dir));
        }
        backend
    } else if cpui_pending_path(dir).exists() {
        let _ = std::fs::remove_file(cpui_pending_path(dir));
        UiBackend::Nsh
    } else {
        service::saved_prefs(dir)
            .map(|prefs| prefs.ui_backend)
            .unwrap_or_default()
    };
    match wanted {
        UiBackend::Cpui if !cfg!(feature = "ui-cpui") => UiBackend::Nsh,
        UiBackend::Nsh if !cfg!(feature = "ui") && cfg!(feature = "ui-cpui") => UiBackend::Cpui,
        backend => backend,
    }
}

/// Waits (bounded) for `pid` to exit; used by frontend-switch relaunches so
/// the new process can take the single-instance lock the old one held.
fn wait_for_pid(pid: u32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if !pid_alive(pid) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    // SAFETY: kill(pid, 0) only probes existence; no signal is delivered.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;
    // SAFETY: OpenProcess with query-only rights; handle closed on all paths.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0u32;
        let alive = GetExitCodeProcess(handle, &mut code).is_ok() && code == STILL_ACTIVE;
        let _ = CloseHandle(handle);
        alive
    }
}

#[cfg(not(any(unix, windows)))]
fn pid_alive(_pid: u32) -> bool {
    false
}

/// Controlled frontend switch: starts the other frontend and ends this
/// one. The service/agent (and therefore core, system proxy and TUN) is
/// untouched on macOS; on Windows/Linux the new process waits for this
/// pid, then the service is asked to quit gracefully before exit.
pub(crate) fn relaunch_with_backend(
    dir: PathBuf,
    backend: clashlite::preferences::UiBackend,
    page: clashlite::preferences::Page,
) {
    #[cfg(not(target_os = "macos"))]
    let _ = page;
    use clashlite::preferences::UiBackend;
    if backend == UiBackend::Cpui {
        let _ = std::fs::write(cpui_pending_path(&dir), b"1");
    } else {
        let _ = std::fs::remove_file(cpui_pending_path(&dir));
    }
    // Under `cargo dev` (`--watch-pipe`), let the watcher relaunch the host
    // with the new backend so it keeps the dev agent alive instead of killing
    // it when this old host exits.
    if std::env::args_os().any(|arg| arg == "--watch-pipe") {
        let marker = dir.join("dev-relaunch");
        let _ = std::fs::write(&marker, backend.id().as_bytes());
        session::request_local_quit();
        return;
    }
    let exe = std::env::current_exe().ok();
    if let Some(exe) = exe {
        let mut command = std::process::Command::new(&exe);
        command
            .args(["--ui", backend.id(), "--relaunch-wait-pid"])
            .arg(std::process::id().to_string());
        if cfg!(debug_assertions) && std::env::var_os("CLASH_LITE_DATA_DIR").is_none() {
            // Dev launches keep their isolated directory via --dev-host in
            // the watcher; a plain switch carries the explicit data dir.
        }
        command.args(["--data-dir"]).arg(&dir);
        #[cfg(target_os = "macos")]
        {
            let page_value = serde_json::to_value(page)
                .ok()
                .and_then(|v| v.as_str().map(ToOwned::to_owned));
            command.env("CLASH_LITE_ROLE", "helper");
            command.env("CLASH_LITE_DATA_DIR", &dir);
            if let Some(page_value) = page_value {
                command.env("CLASH_LITE_PAGE", page_value);
            }
        }
        #[cfg(any(windows, target_os = "linux"))]
        if session::is_helper() {
            command.env("CLASH_LITE_ROLE", "helper");
            command.env("CLASH_LITE_DATA_DIR", &dir);
        }
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let _ = command.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        // Every macOS window process attaches to `clashlite-agent` as a helper;
        // only this window exits so the agent, core, system proxy and TUN stay up.
        session::request_local_quit();
    }
    #[cfg(not(target_os = "macos"))]
    {
        if session::is_helper() {
            // Agent-client mode: only this window process exits; the agent
            // keeps the core, system proxy and TUN running.
            session::request_local_quit();
        } else {
            // Single-process fallback: graceful service quit releases the
            // lock the relaunched process is waiting on.
            session::send(service::Message::Quit);
        }
    }
}

#[allow(unreachable_code)]
fn main() {
    #[cfg(feature = "ui-preview")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--preview")) {
        let args: Vec<String> = std::env::args().collect();
        let want_cpui = args.iter().any(|a| a == "--ui=cpui")
            || args.windows(2).any(|w| w[0] == "--ui" && w[1] == "cpui");
        let result: Result<(), String> = {
            #[cfg(all(feature = "ui-cpui", feature = "ui"))]
            {
                if want_cpui {
                    ui_cpui::preview::run()
                } else {
                    ui::preview::run()
                }
            }
            #[cfg(all(feature = "ui-cpui", not(feature = "ui")))]
            {
                let _ = want_cpui;
                ui_cpui::preview::run()
            }
            #[cfg(all(feature = "ui", not(feature = "ui-cpui")))]
            {
                let _ = want_cpui;
                ui::preview::run()
            }
            #[cfg(not(any(feature = "ui", feature = "ui-cpui")))]
            {
                let _ = want_cpui;
                Err("--preview needs a frontend feature (ui or ui-cpui)".to_owned())
            }
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(2);
        }
        return;
    }
    // Worker modes must run before single-instance setup or any UI.
    features::enhance::worker_boot();
    clashlite::subscriptions::worker_boot();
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
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let local_data = dirs::data_local_dir().expect("local data");
    let dir = portable::resolve_data_dir(
        std::env::var_os("CLASH_LITE_DATA_DIR").map(PathBuf::from),
        opts.data_dir.clone(),
        dev,
        exe_dir.as_deref(),
        &local_data,
    );
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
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
    let backend = resolve_backend(&dir, opts.ui_backend);
    if let Some(pid) = opts.relaunch_wait_pid {
        wait_for_pid(pid);
    }
    delay_cache::init(&dir);
    let watched = opts.watch_pipe;
    let reloading = opts.reload;
    let startup_t0 = std::time::Instant::now();
    let trace_startup = std::env::var_os("CLASH_LITE_STARTUP_TRACE").is_some();
    let saved_prefs = service::saved_prefs(&dir);
    let visible = if reloading {
        std::fs::read(dir.join("dev-visible")).map_or(!silent, |state| state == b"1")
    } else {
        !opts.start_hidden(saved_prefs.as_ref().is_some_and(|p| p.silent_start))
    };
    #[cfg(target_os = "macos")]
    let visible = if mac_lite::is_helper_process() {
        true
    } else {
        visible
    };
    #[cfg(any(windows, target_os = "linux"))]
    let visible = if clashlite::desktop_agent::is_helper_process() {
        true
    } else {
        visible
    };
    if trace_startup {
        eprintln!(
            "startup: prefs_and_visibility={}us",
            startup_t0.elapsed().as_micros()
        );
    }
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
            .or_else(|| saved_prefs.as_ref().map(|prefs| prefs.page))
            .unwrap_or_default();
        if trace_startup {
            eprintln!(
                "startup: lock_and_page={}us",
                startup_t0.elapsed().as_micros()
            );
        }
        session::install_helper(dir.clone(), local_once && !reloading, visible, page);
        if mac_lite::initial_checks() {
            session::request_checks();
        }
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
        #[cfg(feature = "ui-cpui")]
        if backend == clashlite::preferences::UiBackend::Cpui {
            if let Err(error) = ui_cpui::run(dir.clone(), page, true) {
                eprintln!("{error}");
                std::process::exit(2);
            }
            return;
        }
        #[cfg(not(feature = "ui"))]
        {
            let _ = backend;
            eprintln!("no frontend compiled in (enable ui or ui-cpui)");
            std::process::exit(2);
        }
        #[cfg(feature = "ui")]
        {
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
        }
        return;
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        let agent_mode = clashlite::desktop_agent::standalone_agent_exe().is_some()
            || clashlite::desktop_agent::agent_available(&dir);
        if agent_mode {
            if clashlite::desktop_agent::is_agent_process()
                && clashlite::desktop_agent::standalone_agent_exe().is_some()
            {
                clashlite::desktop_agent::spawn_agent(&dir);
                return;
            }
            // A hidden launch is the tray-only agent itself. A non-silent
            // launch with a running agent opens a window attached to it.
            let open_window =
                visible || (!silent && clashlite::desktop_agent::agent_available(&dir));
            if !open_window {
                clashlite::desktop_agent::spawn_agent(&dir);
                return;
            }
            let lock_dir = clashlite::desktop_agent::helper_dir(&dir);
            std::fs::create_dir_all(&lock_dir).expect("window lock directory");
            if !platform::primary(&lock_dir, silent, session::ask_show).expect("window instance") {
                return;
            }
            let page = opts
                .page
                .or_else(clashlite::desktop_agent::initial_page)
                .or_else(|| saved_prefs.as_ref().map(|prefs| prefs.page))
                .unwrap_or_default();
            session::install_helper(dir.clone(), local_once && !reloading, visible, page);
            if clashlite::desktop_agent::initial_checks() {
                session::request_checks();
            }
            if clashlite::desktop_agent::connect(&dir).is_err() {
                return;
            }
            if dev && watched {
                std::thread::spawn(|| {
                    wait_watch_pipe_eof(std::io::stdin(), session::request_local_quit);
                });
            }
            #[cfg(feature = "ui-cpui")]
            if backend == clashlite::preferences::UiBackend::Cpui {
                if let Err(error) = ui_cpui::run(dir.clone(), page, true) {
                    eprintln!("{error}");
                    std::process::exit(2);
                }
                // Client mode: exiting the UI must not stop the agent.
                return;
            }
            #[cfg(not(feature = "ui"))]
            {
                let _ = backend;
                eprintln!("no frontend compiled in (enable ui or ui-cpui)");
                std::process::exit(2);
            }
            #[cfg(feature = "ui")]
            {
                #[cfg(windows)]
                let windows_assets = ui::windows_asset_dir();
                #[cfg(windows)]
                nsh_platform::set_ui_sets(vec![ui::desktop_widget_registry(
                    windows_assets.as_deref(),
                )]);
                #[cfg(not(windows))]
                nsh_platform::set_ui_sets(vec![ui::widget_registry()]);
                #[cfg(target_os = "linux")]
                platform::hint_ui_text();
                #[cfg_attr(not(windows), allow(unused_mut))]
                let mut options = nsh_platform::AppOptions {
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
                };
                #[cfg(windows)]
                {
                    options.asset_base = windows_assets.map(nsh_platform::AssetBase::Directory);
                }
                let _ = nsh_platform::run_app(
                    nsh_platform::AppSource::Rust(nsh_platform::Root::of::<ui::App>()),
                    options,
                );
            }
            return;
        }
    }
    #[cfg(windows)]
    if let Some(pid) = opts.relaunch_wait {
        platform::wait_pid(pid, std::time::Duration::from_secs(5));
    }
    if !platform::primary(&dir, silent || opts.login, session::ask_show).expect("instance") {
        return;
    }
    // A watched reload resumes saved controls after the initial local-only launch.
    session::install(dir.clone(), local_once && !reloading, visible);
    let page = service::saved_prefs(&dir)
        .map(|prefs| prefs.page)
        .unwrap_or_default();
    let tx = service::start(
        dir.clone(),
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
    let mut ran_frontend = false;
    #[cfg(feature = "ui-cpui")]
    if backend == clashlite::preferences::UiBackend::Cpui {
        if let Err(error) = ui_cpui::run(dir.clone(), page, visible) {
            eprintln!("{error}");
            std::process::exit(2);
        }
        ran_frontend = true;
    }
    #[cfg(feature = "ui")]
    if !ran_frontend {
        #[cfg(windows)]
        let windows_assets = ui::windows_asset_dir();
        #[cfg(windows)]
        nsh_platform::set_ui_sets(vec![ui::desktop_widget_registry(windows_assets.as_deref())]);
        #[cfg(not(windows))]
        nsh_platform::set_ui_sets(vec![ui::widget_registry()]);
        #[cfg(target_os = "linux")]
        platform::hint_ui_text();
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut options = nsh_platform::AppOptions {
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
        };
        #[cfg(windows)]
        {
            options.asset_base = windows_assets.map(nsh_platform::AssetBase::Directory);
        }
        let _ = nsh_platform::run_app(
            nsh_platform::AppSource::Rust(nsh_platform::Root::of::<ui::App>()),
            options,
        );
        ran_frontend = true;
    }
    let _ = ran_frontend;
    #[cfg(not(any(feature = "ui", feature = "ui-cpui")))]
    {
        let _ = (backend, page, visible);
        eprintln!("no frontend compiled in (enable ui or ui-cpui)");
        std::process::exit(2);
    }
    // The UI loop can end without the tray's Quit, for example when the display
    // goes away. Let the service stop the core and restore the network first.
    if !session::quit_requested() {
        session::send(service::Message::Quit);
        session::wait_quit(std::time::Duration::from_secs(30));
    }
    #[cfg(windows)]
    if session::relaunch_requested()
        && let Ok(exe) = std::env::current_exe()
    {
        let _ = std::process::Command::new(exe)
            .arg(format!("--relaunch-wait={}", std::process::id()))
            .spawn();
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
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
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
