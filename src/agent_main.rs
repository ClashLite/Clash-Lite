//! Standalone lightweight macOS tray/service agent binary.
//!
//! Built without the `ui` feature so it does not link NSH, image, resvg,
//! qrcode, rqrr, or arboard. The UI binary spawns this executable for
//! background tray operation and attaches to its private Unix socket on demand.

#![allow(dead_code, unused_imports)]

#[cfg(target_os = "macos")]
mod rust_zone {
    use std::alloc::{GlobalAlloc, Layout};
    use std::ffi::{c_char, c_void};
    use std::ptr;
    use std::sync::atomic::{AtomicPtr, Ordering};

    unsafe extern "C" {
        fn malloc_create_zone(start_size: usize, flags: u32) -> *mut c_void;
        fn malloc_destroy_zone(zone: *mut c_void);
        fn malloc_set_zone_name(zone: *mut c_void, name: *const c_char);
        fn malloc_zone_malloc(zone: *mut c_void, size: usize) -> *mut c_void;
        fn malloc_zone_calloc(zone: *mut c_void, num_items: usize, size: usize) -> *mut c_void;
        fn malloc_zone_memalign(zone: *mut c_void, alignment: usize, size: usize) -> *mut c_void;
        fn malloc_zone_realloc(zone: *mut c_void, ptr: *mut c_void, size: usize) -> *mut c_void;
        fn malloc_zone_free(zone: *mut c_void, ptr: *mut c_void);
    }

    /// Isolates Rust allocations in their own macOS `malloc_zone_t` so short-lived
    /// Rust heap bursts do not share 16 KiB pages with long-lived AppKit/ObjC objects
    /// and can be returned to the OS via `malloc_zone_pressure_relief(NULL, 0)`.
    pub(crate) struct RustZoneAllocator;

    static ZONE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

    // macOS ARM64/x86_64 libmalloc guarantees at least 16-byte alignment for malloc/calloc/realloc.
    const MIN_ALIGN: usize = 16;

    #[inline]
    fn zone() -> *mut c_void {
        let p = ZONE.load(Ordering::Acquire);
        if !p.is_null() {
            return p;
        }
        // SAFETY: `malloc_create_zone` allocates metadata outside this Rust global allocator
        // and returns a valid non-null zone pointer; on concurrent first-use races, the losing
        // thread destroys its redundant zone and adopts the winner's pointer.
        unsafe {
            let created = malloc_create_zone(0, 0);
            if created.is_null() {
                return ptr::null_mut();
            }
            malloc_set_zone_name(created, c"ClashLiteRustZone".as_ptr());
            match ZONE.compare_exchange(
                ptr::null_mut(),
                created,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => created,
                Err(existing) => {
                    malloc_destroy_zone(created);
                    existing
                }
            }
        }
    }

    // SAFETY: All allocation methods delegate to libmalloc's thread-safe zone primitives
    // respecting `layout.align()` and `layout.size()`, and `dealloc` frees pointers
    // allocated from the same zone.
    unsafe impl GlobalAlloc for RustZoneAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let z = zone();
            if z.is_null() {
                return ptr::null_mut();
            }
            // SAFETY: `z` is a valid zone pointer initialized by `malloc_create_zone`;
            // for alignments > 16, `layout.align()` is a power of two >= 32 (multiple of sizeof(void*)).
            unsafe {
                if layout.align() <= MIN_ALIGN {
                    malloc_zone_malloc(z, layout.size()).cast::<u8>()
                } else {
                    malloc_zone_memalign(z, layout.align(), layout.size()).cast::<u8>()
                }
            }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let z = zone();
            if z.is_null() {
                return ptr::null_mut();
            }
            if layout.align() <= MIN_ALIGN {
                // SAFETY: `z` is a valid zone pointer and `malloc_zone_calloc` returns zeroed memory
                // aligned to at least 16 bytes.
                unsafe { malloc_zone_calloc(z, 1, layout.size()).cast::<u8>() }
            } else {
                // SAFETY: caller upholds `GlobalAlloc::alloc_zeroed` preconditions.
                unsafe {
                    let p = self.alloc(layout);
                    if !p.is_null() {
                        ptr::write_bytes(p, 0, layout.size());
                    }
                    p
                }
            }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let z = zone();
            if z.is_null() {
                return ptr::null_mut();
            }
            if layout.align() <= MIN_ALIGN {
                // SAFETY: `ptr` was allocated from `z` with alignment <= 16.
                unsafe { malloc_zone_realloc(z, ptr.cast::<c_void>(), new_size).cast::<u8>() }
            } else {
                // SAFETY: fallback allocates with required alignment, copies min(old, new) bytes,
                // and frees the previous block from the same zone.
                unsafe {
                    let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
                        return ptr::null_mut();
                    };
                    let new_ptr = self.alloc(new_layout);
                    if !new_ptr.is_null() {
                        ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size));
                        self.dealloc(ptr, layout);
                    }
                    new_ptr
                }
            }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
            let z = zone();
            if !z.is_null() {
                // SAFETY: `ptr` was allocated from `z` by this allocator.
                unsafe { malloc_zone_free(z, ptr.cast::<c_void>()) };
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOC: rust_zone::RustZoneAllocator = rust_zone::RustZoneAllocator;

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
