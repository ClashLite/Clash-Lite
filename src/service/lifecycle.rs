//! Pure start/stop/restart intents. Profile-file checks and platform
//! support queries stay in the service loop, in their original order.

use super::{Action, Status};
use crate::core::Files;
use crate::network::Mode;

/// Updating the inactive Geo slot must not replace an Android VPN in use.
/// The local core can outlive the tunnel, so remember exactly which core
/// still has the old files open.
#[derive(Default)]
pub(super) struct GeoActivation(Option<u64>);

impl GeoActivation {
    pub fn installed(&mut self, mobile: bool, scheduled: bool, core: Option<u64>) -> bool {
        self.0 = core.filter(|_| mobile && scheduled);
        core.is_some() && self.0.is_none()
    }

    pub fn reconnect(&self, generation: u64, active: Mode, next: Mode) -> bool {
        self.0 == Some(generation) && !active.tun() && next.tun()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Stop,
    Skip,
    Pending,
    Start,
}

/// Original arm order: Stop, already-running Start, the Startup guard
/// (reading `view.yaml`, never `files.yaml`), then a pending Start.
pub(super) fn decide(
    action: Action,
    view: &Status,
    files: &Files,
    running: bool,
    pending: bool,
) -> Decision {
    match action {
        Action::Stop => Decision::Stop,
        Action::Start if running => Decision::Skip,
        Action::Startup
            if !files.prefs.startup_running
                || running
                || !view.available
                || view.yaml.is_empty() =>
        {
            Decision::Skip
        }
        Action::Start if pending => Decision::Pending,
        Action::Start | Action::Restart | Action::Startup => Decision::Start,
    }
}

/// The claimed system proxy is kept while a dead core restarts fail-closed.
pub(super) fn protecting(files: &Files, running: bool, active: Mode) -> bool {
    !running && active.system() && files.prefs.fail_closed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Restore {
    Protecting,
    Startup,
    None,
}

/// Android must not re-request VPN permission from the background, or
/// recreate a stale per-app selection after a crash or permission revocation.
pub(super) fn restore_after_start(
    action: Action,
    protecting: bool,
    retry: bool,
    manual: bool,
    local_recovery: bool,
) -> Restore {
    if local_recovery {
        Restore::None
    } else {
        restore(action, protecting, retry, manual)
    }
}

/// Network resume intent after a successful start; probes stay at the call site.
pub(super) fn restore(action: Action, protecting: bool, retry: bool, manual: bool) -> Restore {
    if protecting && (matches!(action, Action::Startup) || retry) {
        Restore::Protecting
    } else if matches!(action, Action::Startup) || manual || retry {
        Restore::Startup
    } else {
        Restore::None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn scheduled_geo_waits_for_the_next_mobile_connection_only() {
        let mut geo = super::GeoActivation::default();
        use crate::network::Mode::{Local, Tun};
        assert!(!geo.installed(true, true, Some(7)));
        assert!(!geo.reconnect(7, Tun, Tun));
        assert!(!geo.reconnect(7, Tun, Local));
        assert!(geo.reconnect(7, Local, Tun));
        assert!(!geo.reconnect(8, Local, Tun));
        assert!(geo.installed(true, false, Some(7)));
        assert!(!geo.reconnect(7, Local, Tun));
        assert!(geo.installed(false, true, Some(7)));
        assert!(!geo.installed(true, true, None));
        assert!(!geo.reconnect(7, Local, Tun));
    }

    use super::*;

    #[test]
    fn mobile_recovery_never_reacquires_a_tunnel() {
        for (action, retry) in [(Action::Startup, false), (Action::Start, true)] {
            assert_eq!(
                restore_after_start(action, false, retry, false, true),
                Restore::None
            );
            assert_eq!(
                restore_after_start(action, false, retry, false, false),
                Restore::Startup
            );
        }
    }

    #[test]
    fn running_start_precedes_pending_and_restart_remains_explicit() {
        let view = Status::default();
        let files = Files::default();
        let request = |action, running, pending| decide(action, &view, &files, running, pending);
        assert_eq!(request(Action::Stop, true, true), Decision::Stop);
        assert_eq!(request(Action::Start, true, true), Decision::Skip);
        assert_eq!(request(Action::Start, false, true), Decision::Pending);
        assert_eq!(request(Action::Restart, false, true), Decision::Start);
        assert_eq!(request(Action::Start, false, false), Decision::Start);
    }

    #[test]
    fn startup_guard_reads_view_yaml_not_files_yaml() {
        let mut view = Status {
            available: true,
            ..Status::default()
        };
        let mut files = Files {
            yaml: "f.yaml".into(),
            ..Files::default()
        };
        files.prefs.startup_running = true;
        let startup = |view: &Status, files: &Files, running| {
            decide(Action::Startup, view, files, running, false)
        };
        assert_eq!(startup(&view, &files, false), Decision::Skip);
        view.yaml = "shown".into();
        files.yaml.clear();
        assert_eq!(startup(&view, &files, false), Decision::Start);
        assert_eq!(startup(&view, &files, true), Decision::Skip);
        view.available = false;
        assert_eq!(startup(&view, &files, false), Decision::Skip);
        view.available = true;
        files.prefs.startup_running = false;
        assert_eq!(startup(&view, &files, false), Decision::Skip);
    }

    #[test]
    fn protecting_needs_dead_core_system_proxy_and_fail_closed() {
        let mut closed = Files::default();
        closed.prefs.fail_closed = true;
        assert!(protecting(&closed, false, Mode::System));
        assert!(protecting(&closed, false, Mode::Both));
        assert!(!protecting(&closed, true, Mode::System));
        assert!(!protecting(&closed, false, Mode::Local));
        assert!(!protecting(&closed, false, Mode::Tun));
        assert!(!protecting(&Files::default(), false, Mode::System));
    }

    #[test]
    fn restore_intent_order() {
        use Action::*;
        use Restore::{None, Protecting};
        let cases = [
            (Startup, true, false, false, Protecting),
            (Start, true, true, false, Protecting),
            (Start, true, false, true, Restore::Startup),
            (Start, true, false, false, None),
            (Startup, false, false, false, Restore::Startup),
            (Start, false, true, false, Restore::Startup),
            (Start, false, false, true, Restore::Startup),
            (Restart, true, false, false, None),
            (Start, false, false, false, None),
        ];
        for (a, protecting, retry, manual, want) in cases {
            assert_eq!(restore(a, protecting, retry, manual), want);
        }
    }
}
