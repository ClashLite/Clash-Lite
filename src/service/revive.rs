//! Restarts a core that exited on its own, a few times, so one crash doesn't leave the user offline.
use std::time::{Duration, Instant};

/// Waits before each attempt inside one window. A core that keeps failing is left stopped.
const DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(15),
];
const WINDOW: Duration = Duration::from_secs(300);

/// Consecutive controller timeouts before a still-running core is treated as unresponsive.
const UNRESPONSIVE_LIMIT: u8 = 3;

#[derive(Default)]
pub(super) struct Revive {
    crashes: Vec<Instant>,
    due: Option<Instant>,
    unresponsive_strikes: u8,
}

impl Revive {
    /// Records an unexpected exit or unresponsive fault and returns the delay before the next start, if any remain.
    pub(super) fn crashed(&mut self, now: Instant) -> Option<Duration> {
        self.unresponsive_strikes = 0;
        self.crashes
            .retain(|at| now.saturating_duration_since(*at) < WINDOW);
        let delay = DELAYS.get(self.crashes.len()).copied();
        self.crashes.push(now);
        self.due = delay.map(|d| now + d);
        delay
    }
    /// Marks a successful controller interaction, clearing any prior timeout streak.
    pub(super) fn healthy(&mut self) {
        self.unresponsive_strikes = 0;
    }
    /// Records a controller timeout while the core process is still alive.
    /// Returns `true` once the consecutive failure threshold is reached.
    pub(super) fn controller_timeout(&mut self) -> bool {
        self.unresponsive_strikes = self.unresponsive_strikes.saturating_add(1);
        self.unresponsive_strikes >= UNRESPONSIVE_LIMIT
    }
    /// A user start, stop or quit takes over from any pending restart.
    pub(super) fn cancel(&mut self) {
        self.due = None;
        self.unresponsive_strikes = 0;
    }
    pub(super) fn wait(&self, now: Instant) -> Option<Duration> {
        self.due.map(|at| at.saturating_duration_since(now))
    }
    /// Whether a restart is due now; it is consumed when it is.
    pub(super) fn take_due(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|at| at <= now) {
            self.due = None;
            return true;
        }
        false
    }
}

#[test]
fn restarts_back_off_and_stop_after_three_in_five_minutes() {
    let start = Instant::now();
    let mut r = Revive::default();
    assert_eq!(r.crashed(start), Some(Duration::from_secs(1)));
    assert!(!r.take_due(start));
    assert!(r.take_due(start + Duration::from_secs(1)));
    assert!(!r.take_due(start + Duration::from_secs(2)));
    assert_eq!(
        r.crashed(start + Duration::from_secs(10)),
        Some(Duration::from_secs(5))
    );
    assert_eq!(
        r.crashed(start + Duration::from_secs(20)),
        Some(Duration::from_secs(15))
    );
    assert_eq!(r.crashed(start + Duration::from_secs(40)), None);
    assert_eq!(r.wait(start + Duration::from_secs(40)), None);
    // Old crashes age out of the window.
    assert_eq!(
        r.crashed(start + Duration::from_secs(400)),
        Some(Duration::from_secs(1))
    );
    r.cancel();
    assert!(!r.take_due(start + Duration::from_secs(500)));
}

#[test]
fn consecutive_controller_timeouts_trigger_unresponsive_fault() {
    let mut r = Revive::default();
    assert!(!r.controller_timeout());
    assert!(!r.controller_timeout());
    r.healthy();
    assert!(!r.controller_timeout());
    assert!(!r.controller_timeout());
    assert!(r.controller_timeout());
    r.cancel();
    assert!(!r.controller_timeout());
}
