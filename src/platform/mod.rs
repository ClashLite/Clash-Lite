#[cfg(any(target_os = "android", test))]
pub mod android;
#[cfg(target_os = "linux")]
pub(crate) mod linux_tun;
#[cfg(target_os = "macos")]
pub(crate) mod macos_tun;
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
