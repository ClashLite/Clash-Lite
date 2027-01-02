#[cfg(any(target_os = "android", test))]
pub mod android;
#[cfg(target_os = "linux")]
pub(crate) mod linux_tun;
#[cfg(target_os = "macos")]
pub mod macos_alloc;
#[cfg(target_os = "macos")]
pub(crate) mod macos_tun;
pub mod windows_tun;
/// The platform's one-time TUN authorization, where TUN needs a separate core.
#[cfg(target_os = "linux")]
pub(crate) use linux_tun::Grant as TunGrant;
#[cfg(target_os = "macos")]
pub(crate) use macos_tun::Grant as TunGrant;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

/// Spawns a lightweight background thread with a bounded stack size, falling
/// back to the platform default if the OS rejects the custom stack size.
pub fn spawn_compact(name: &str, stack_bytes: usize, f: impl FnOnce() + Send + 'static) {
    let builder = std::thread::Builder::new()
        .name(name.into())
        .stack_size(stack_bytes);
    if let Err(err) = builder.spawn(f) {
        // Only possible under extreme resource exhaustion; nothing better to do.
        let _ = err;
    }
}

/// Asks the platform allocator to return unused cached pages to the OS.
pub fn trim_memory() {
    #[cfg(target_os = "android")]
    {
        // Bionic <malloc.h>, API 28+. Purge free pages after dropping UI caches.
        // Do not change the allocator's decay policy for ongoing VPN traffic.
        const M_PURGE: std::ffi::c_int = -101;
        unsafe extern "C" {
            fn mallopt(option: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        // SAFETY: M_PURGE ignores the integer value and takes no pointers.
        unsafe {
            mallopt(M_PURGE, 0);
        }
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: NULL relieves all malloc zones; goal 0 purges as much as possible.
        unsafe {
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `malloc_trim(0)` asks glibc to release all free top-of-heap and
        // arena pages back to the OS; it is thread-safe and requires no preconditions.
        unsafe {
            libc::malloc_trim(0);
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
        // SAFETY: `GetProcessHeap()` returns the process's default heap handle (checked
        // non-null before use), and `HeapCompact(..., 0)` coalesces free blocks and
        // decommits unused pages safely on the live heap.
        unsafe {
            let heap = GetProcessHeap();
            if !heap.is_null() {
                HeapCompact(heap, 0);
            }
        }
    }
}

/// Throttled variant of `trim_memory()` for active UI paths (page switches,
/// large snapshot replacements) so frequent actions never trigger allocator
/// sweeps more often than once every 10 seconds.
pub fn trim_memory_throttled() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    const MIN_INTERVAL_MS: u64 = 10_000;
    static LAST_TRIM_MS: AtomicU64 = AtomicU64::new(0);

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let last = LAST_TRIM_MS.load(Ordering::Relaxed);
    if now_ms != 0 && now_ms.saturating_sub(last) < MIN_INTERVAL_MS {
        return;
    }
    if LAST_TRIM_MS
        .compare_exchange(last, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        trim_memory();
    }
}
fn spawn_error(error: std::io::Error, fallback: &'static str) -> &'static str {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        crate::i18n::t().core.permission
    } else {
        fallback
    }
}

#[test]
fn denied_execution_is_distinct_from_other_spawn_failures() {
    use std::io::ErrorKind;
    assert_eq!(
        spawn_error(ErrorKind::PermissionDenied.into(), "fallback"),
        crate::i18n::t().core.permission
    );
    assert_eq!(spawn_error(ErrorKind::Other.into(), "fallback"), "fallback");
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if self.session.take().is_some() {
            // EOF asks the embedded core to release routes and DNS before exit.
            let start = std::time::Instant::now();
            while start.elapsed() < std::time::Duration::from_secs(4) {
                if self.child.try_wait().is_ok_and(|s| s.is_some()) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
