//! Android `VpnService` session coordination.
//!
//! Concord itself runs only a local mixed port on Android; system traffic is
//! captured by `ClashLiteVpnService` and forwarded via `hev-socks5-tunnel`.
//! This module coordinates the synchronous wait between `Backend::tun(true)`
//! and the Java callback confirming `establish()` + tunnel startup.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "android")]
use crate::core::Core;
#[cfg(target_os = "android")]
use crate::platform::android::{self, VpnConfig};

#[cfg(target_os = "android")]
const START_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Default)]
struct WaitState {
    generation: u64,
    result: Option<Result<(), String>>,
}

struct VpnWaiter {
    state: Mutex<WaitState>,
    changed: Condvar,
}

impl VpnWaiter {
    fn new() -> Self {
        Self {
            state: Mutex::new(WaitState::default()),
            changed: Condvar::new(),
        }
    }

    fn begin(&self) -> u64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.generation = st.generation.wrapping_add(1);
        st.result = None;
        st.generation
    }

    fn complete(&self, result: Result<(), String>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.result = Some(result);
        self.changed.notify_all();
    }

    fn wait(&self, generation: u64, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if st.generation != generation {
                return Err("VPN start cancelled".into());
            }
            if let Some(res) = st.result.take() {
                return res;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("VPN service start timed out".into());
            }
            let (guard, timed_out) = self
                .changed
                .wait_timeout(st, remaining)
                .unwrap_or_else(|e| e.into_inner());
            st = guard;
            if timed_out.timed_out() && st.result.is_none() {
                return Err("VPN service start timed out".into());
            }
        }
    }
}

type StopCallback = Box<dyn Fn(&str) + Send + Sync>;

static WAITER: OnceLock<VpnWaiter> = OnceLock::new();
static PERM_WAITER: OnceLock<VpnWaiter> = OnceLock::new();
static ON_STOP: OnceLock<StopCallback> = OnceLock::new();
// The service serializes stop and start intents. An acknowledged stop during
// a profile restart must not queue Mode::Local after the new tunnel starts.
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

fn expected_stop(flag: &AtomicBool, reason: &str) -> bool {
    flag.swap(false, Ordering::AcqRel) && reason == "stopped"
}

fn waiter() -> &'static VpnWaiter {
    WAITER.get_or_init(VpnWaiter::new)
}

fn perm_waiter() -> &'static VpnWaiter {
    PERM_WAITER.get_or_init(VpnWaiter::new)
}

/// Begins waiting for the Android VPN consent dialog triggered by
/// `VpnPermissionActivity`.
pub fn begin_vpn_permission() -> u64 {
    perm_waiter().begin()
}

/// Waits up to `timeout` for the user to respond to the VPN consent dialog.
pub fn wait_vpn_permission(generation: u64, timeout: Duration) -> Result<(), String> {
    perm_waiter().wait(generation, timeout)
}

/// Invoked from JNI when `VpnPermissionActivity` finishes.
pub fn on_vpn_permission_result(granted: bool) {
    perm_waiter().complete(if granted {
        Ok(())
    } else {
        Err("VPN permission denied".into())
    });
}

/// Registers a callback fired when Android revokes or stops the VPN outside the
/// service loop (e.g. notification Disconnect button, Quick Settings tile, or
/// another VPN app taking over).
pub fn register_stop_callback(f: impl Fn(&str) + Send + Sync + 'static) {
    let _ = ON_STOP.set(Box::new(f));
}

/// Invoked from JNI when `ClashLiteVpnService` finishes starting (or fails).
pub fn on_vpn_started(ok: bool, error: String) {
    STOP_REQUESTED.store(false, Ordering::Release);
    waiter().complete(if ok { Ok(()) } else { Err(error) });
}

/// Invoked from JNI when `ClashLiteVpnService` stops or is revoked externally.
pub fn on_vpn_stopped(reason: &str) {
    if expected_stop(&STOP_REQUESTED, reason) {
        return;
    }
    waiter().complete(Err(reason.to_owned()));
    if let Some(cb) = ON_STOP.get() {
        cb(reason);
    }
}

#[cfg(target_os = "android")]
fn mixed_port(core: &Core) -> Option<u16> {
    core.http_port
}

/// Starts or stops `ClashLiteVpnService` for the active `core`.
#[cfg(target_os = "android")]
pub fn set_tun(core: &Core, enable: bool) -> Result<(), &'static str> {
    if !enable {
        STOP_REQUESTED.store(true, Ordering::Release);
        if android::stop_vpn_service().is_err() {
            STOP_REQUESTED.store(false, Ordering::Release);
            return Err(crate::i18n::t().network.retry);
        }
        return Ok(());
    }
    if !android::vpn_prepared() {
        return Err(crate::i18n::t().network.unsupported);
    }
    let port = mixed_port(core).ok_or(crate::i18n::t().network.not_running)?;
    let saved = android::data_dir()
        .map(android::load_vpn_settings)
        .unwrap_or_default();
    let cfg = VpnConfig {
        mixed_port: port,
        mtu: saved.clamped_mtu(),
        per_app_enable: saved.per_app_enable,
        per_app_whitelist: saved.per_app_whitelist,
        per_app_packages: saved.per_app_packages,
    };
    let generation = waiter().begin();
    if android::start_vpn_service(&cfg).is_err() {
        waiter().complete(Err("startService failed".into()));
        return Err(crate::i18n::t().network.retry);
    }
    waiter()
        .wait(generation, START_TIMEOUT)
        .map_err(|reason| match reason.as_str() {
            "empty_allowlist" => crate::i18n::t().settings.android_vpn.empty_allowlist,
            _ => crate::i18n::t().network.retry,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn only_requested_stop_is_consumed_once() {
        let flag = AtomicBool::new(true);
        assert!(expected_stop(&flag, "stopped"));
        assert!(!expected_stop(&flag, "stopped"));
        flag.store(true, Ordering::Release);
        assert!(!expected_stop(&flag, "revoked"));
        assert!(!expected_stop(&flag, "stopped"));
    }

    #[test]
    fn waiter_handles_success_failure_and_timeout() {
        let w = Arc::new(VpnWaiter::new());

        let g1 = w.begin();
        let w_ok = Arc::clone(&w);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            w_ok.complete(Ok(()));
        });
        assert!(w.wait(g1, Duration::from_secs(1)).is_ok());

        let g2 = w.begin();
        let w_err = Arc::clone(&w);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            w_err.complete(Err("revoked".into()));
        });
        assert_eq!(w.wait(g2, Duration::from_secs(1)).unwrap_err(), "revoked");

        let g3 = w.begin();
        assert!(
            w.wait(g3, Duration::from_millis(40))
                .unwrap_err()
                .contains("timed out")
        );
    }
}
