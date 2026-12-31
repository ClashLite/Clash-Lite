//! Android `VpnService` session coordination.
//!
//! Android passes its TUN to embedded Concord or the hev fallback.
//! This module coordinates the synchronous wait between `Backend::tun(true)`
//! and the Java callback confirming `establish()` + tunnel startup.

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
        st.generation = st.generation.wrapping_add(1).max(1);
        st.result = None;
        self.changed.notify_all();
        st.generation
    }

    // External teardown also invalidates a success not yet read by wait().
    // A failed startup already has its own recovery path.
    fn stop(&self, generation: u64, reason: &str) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if generation == 0 || generation != st.generation || matches!(st.result, Some(Err(_))) {
            return false;
        }
        st.result = Some(Err(reason.to_owned()));
        self.changed.notify_all();
        true
    }

    fn current(&self, generation: u64) -> bool {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        generation != 0 && st.generation == generation
    }

    fn live_generation(&self) -> Option<u64> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.generation != 0 && matches!(st.result, Some(Ok(())))).then_some(st.generation)
    }

    fn complete(&self, generation: u64, result: Result<(), String>) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Preserve the first failure when teardown immediately follows it.
        if generation != st.generation {
            return false;
        }
        if st.result.is_none() {
            st.result = Some(result);
            self.changed.notify_all();
        }
        true
    }

    fn wait(&self, generation: u64, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if st.generation != generation {
                return Err("VPN start cancelled".into());
            }
            if let Some(res) = st.result.clone() {
                return res;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let timeout = Err("VPN service start timed out".into());
                st.result = Some(timeout.clone());
                return timeout;
            }
            st = self
                .changed
                .wait_timeout(st, remaining)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

static WAITER: OnceLock<VpnWaiter> = OnceLock::new();
static PERM_WAITER: OnceLock<VpnWaiter> = OnceLock::new();
// Match the acknowledgement to its own intent. A global "stop pending"
// flag can swallow a subsequent user disconnect when the service was idle.
fn expected_stop(reason: &str) -> bool {
    reason == "backend_stop"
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
pub fn on_vpn_permission_result(generation: u64, granted: bool) {
    perm_waiter().complete(
        generation,
        if granted {
            Ok(())
        } else {
            Err("VPN permission denied".into())
        },
    );
}

/// CONNECT is idempotent. RECONNECT must not send a disconnect that
/// races with the replacement TUN. Restart keeps the active network mode.
pub fn connect_command(active: bool, reconnect: bool) -> Option<crate::service::Message> {
    use crate::service::{Action, Message};
    match (active, reconnect) {
        (false, _) => Some(Message::Network(super::Mode::Tun)),
        (true, true) => Some(Message::Run(Action::Restart)),
        (true, false) => None,
    }
}

// Check again on the service thread. A replacement can start while the
// disconnect is queued behind a subscription switch.
pub(crate) fn current_vpn(generation: u64) -> bool {
    waiter().current(generation)
}

/// Invoked from JNI when `ClashLiteVpnService` finishes starting (or fails).
pub fn on_vpn_started(generation: u64, ok: bool, error: String) {
    waiter().complete(generation, if ok { Ok(()) } else { Err(error) });
}

/// Invoked from JNI when `ClashLiteVpnService` stops or is revoked externally.
pub fn on_vpn_stopped(generation: u64, reason: &str) {
    if !expected_stop(reason) && waiter().stop(generation, reason) {
        crate::session::send(crate::service::Message::AndroidVpnStopped(generation));
    }
}

#[cfg(target_os = "android")]
fn mixed_port(core: &Core) -> Option<u16> {
    core.http_port
}

/// Keep the service's original descriptor until Builder.establish replaces it.
/// On failure (including an early return) release the obsolete VPN.
#[cfg(target_os = "android")]
pub(crate) struct Handoff {
    pub accepted: bool,
}

#[cfg(target_os = "android")]
impl Handoff {
    pub(crate) fn begin(session: &mut super::Session<'_>) -> Option<Self> {
        if session.mode != super::Mode::Tun {
            return None;
        }
        session.mode = super::Mode::Local;
        Some(Self { accepted: false })
    }
}

#[cfg(target_os = "android")]
impl Drop for Handoff {
    fn drop(&mut self) {
        if !self.accepted {
            let _ = android::stop_vpn_service();
        }
    }
}

/// The framework owns a second descriptor even if the engine is gone.
/// Do not issue an unscoped stop intent or consume an external revocation.
#[cfg(target_os = "android")]
pub(super) fn release_failed_tun() -> Result<(), &'static str> {
    let Some(generation) = waiter().live_generation() else {
        return Ok(());
    };
    android::stop_failed_vpn(generation).map_err(|_| crate::i18n::t().network.retry)
}

/// Starts or stops `ClashLiteVpnService` for the active `core`.
#[cfg(target_os = "android")]
pub fn set_tun(core: &Core, enable: bool) -> Result<(), &'static str> {
    if !enable {
        return android::stop_vpn_service().map_err(|_| crate::i18n::t().network.retry);
    }
    if !android::vpn_prepared() {
        return Err(crate::i18n::t().home.vpn_denied);
    }
    let port = mixed_port(core).ok_or(crate::i18n::t().network.not_running)?;
    let saved = android::data_dir()
        .and_then(|dir| android::read_vpn_settings(dir).ok())
        .ok_or(crate::i18n::t().settings.android_vpn.scope_invalid)?;
    if saved.per_app_enable && saved.per_app_whitelist && saved.per_app_packages.is_empty() {
        return Err(crate::i18n::t().settings.android_vpn.empty_allowlist);
    }
    let cfg = VpnConfig {
        mixed_port: port,
        mtu: saved.clamped_mtu(),
        ipv6: core.tun_ipv6,
        per_app_enable: saved.per_app_enable,
        per_app_whitelist: saved.per_app_whitelist,
        per_app_packages: saved.per_app_packages,
    };
    let generation = waiter().begin();
    if android::start_vpn_service(&cfg, generation).is_err() {
        waiter().complete(generation, Err("startService failed".into()));
        return Err(crate::i18n::t().settings.android_vpn.start_failed);
    }
    waiter()
        .wait(generation, START_TIMEOUT)
        .map_err(|reason| match reason.as_str() {
            "empty_allowlist" => crate::i18n::t().settings.android_vpn.empty_allowlist,
            "VPN service start timed out" => {
                // A late native success must not leave a tunnel running after failure.
                let _ = android::stop_vpn_service();
                crate::i18n::t().settings.android_vpn.start_timeout
            }
            "revoked" | "VpnService.establish returned null" | "establish failed" => {
                crate::i18n::t().home.vpn_denied
            }
            "hev-socks5-tunnel unavailable" | "tun2socks failed" | "tunnel failed" => {
                crate::i18n::t().settings.android_vpn.forward_failed
            }
            _ => crate::i18n::t().settings.android_vpn.start_failed,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn automation_never_toggles_an_active_vpn_off() {
        use crate::service::{Action, Message};
        assert!(connect_command(true, false).is_none());
        assert!(matches!(
            connect_command(true, true),
            Some(Message::Run(Action::Restart))
        ));
        for reconnect in [true, false] {
            assert!(matches!(
                connect_command(false, reconnect),
                Some(Message::Network(crate::network::Mode::Tun))
            ));
        }
    }

    #[test]
    fn failed_core_only_targets_an_established_non_revoked_vpn() {
        let waiter = VpnWaiter::new();
        assert_eq!(waiter.live_generation(), None);
        let first = waiter.begin();
        assert_eq!(waiter.live_generation(), None);
        assert!(waiter.complete(first, Ok(())));
        let owner = waiter.live_generation();
        assert_eq!(owner, Some(first));
        assert!(waiter.stop(first, "revoked"));
        assert_eq!(waiter.live_generation(), None);
        let failed = waiter.begin();
        assert!(waiter.complete(failed, Err("failed".into())));
        assert_eq!(waiter.live_generation(), None);
        let next = waiter.begin();
        assert!(waiter.complete(next, Ok(())));
        assert!(!waiter.stop(owner.unwrap(), "late"));
        assert_eq!(waiter.live_generation(), Some(next));
    }

    #[test]
    fn only_backend_stop_is_ignored_during_profile_restart() {
        assert!(expected_stop("backend_stop"));
        for reason in ["stopped", "revoked", "destroyed"] {
            assert!(!expected_stop(reason));
        }
    }

    #[test]
    fn late_stop_cannot_overwrite_failure_or_complete_replacement() {
        let w = VpnWaiter::new();
        let old = w.begin();
        w.complete(old, Err("empty_allowlist".into()));
        w.complete(old, Err("destroyed".into()));
        assert_eq!(w.wait(old, Duration::ZERO).unwrap_err(), "empty_allowlist");
        let new = w.begin();
        assert!(w.wait(old, Duration::ZERO).is_err());
        assert!(!w.complete(old, Err("destroyed".into())));
        w.complete(new, Ok(()));
        assert!(w.wait(new, Duration::ZERO).is_ok());
    }

    #[test]
    fn revoke_after_start_invalidates_unread_success_but_not_retry() {
        let w = VpnWaiter::new();
        assert!(!w.stop(0, "destroyed"));
        let old = w.begin();
        assert!(w.complete(old, Ok(())));
        assert!(w.stop(old, "revoked"));
        assert!(w.current(old));
        assert!(!w.stop(old, "destroyed"));
        assert_eq!(w.wait(old, Duration::ZERO).unwrap_err(), "revoked");
        let retry = w.begin();
        assert!(!w.current(old));
        assert!(!w.stop(old, "stopped"));
        assert!(w.complete(retry, Ok(())));
        assert!(w.wait(retry, Duration::ZERO).is_ok());
        assert!(w.stop(retry, "stopped"));
        assert!(w.current(retry));
    }

    #[test]
    fn revoke_during_start_wins_over_late_success() {
        let w = VpnWaiter::new();
        let g = w.begin();
        assert!(w.stop(g, "revoked"));
        w.complete(g, Ok(()));
        assert_eq!(w.wait(g, Duration::ZERO).unwrap_err(), "revoked");
        let g = w.begin();
        w.complete(g, Err("tunnel failed".into()));
        assert!(!w.stop(g, "destroyed"));
        assert_eq!(w.wait(g, Duration::ZERO).unwrap_err(), "tunnel failed");
    }

    #[test]
    fn late_consent_cannot_grant_or_deny_a_retry() {
        let w = VpnWaiter::new();
        let expired = w.begin();
        let timeout = w.wait(expired, Duration::ZERO);
        assert!(timeout.is_err());
        w.complete(expired, Ok(()));
        assert_eq!(w.wait(expired, Duration::ZERO), timeout);
        let retry = w.begin();
        assert!(!w.complete(expired, Ok(())));
        assert!(!w.complete(expired, Err("denied".into())));
        assert!(w.complete(retry, Err("retry denied".into())));
        assert_eq!(w.wait(retry, Duration::ZERO).unwrap_err(), "retry denied");
    }

    #[test]
    fn waiter_handles_success_failure_and_timeout() {
        let w = Arc::new(VpnWaiter::new());

        let g1 = w.begin();
        let w_ok = Arc::clone(&w);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            w_ok.complete(g1, Ok(()));
        });
        assert!(w.wait(g1, Duration::from_secs(1)).is_ok());

        let g2 = w.begin();
        let w_err = Arc::clone(&w);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            w_err.complete(g2, Err("revoked".into()));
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
