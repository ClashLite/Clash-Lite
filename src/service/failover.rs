//! Application-layer Smart Failover state machine for `Selector` proxy groups.
//!
//! Uses dual-target probing to avoid single-endpoint false positives, selects the
//! lowest-latency cached candidate, verifies writes via a readback check, and
//! rolls back automatically on mismatch or probe failure. All state transitions
//! are pure and gated by `CoreEpoch` so stale async results cannot pollute the
//! active core or fight manual user selections.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Maximum retained failover events in memory (bounded ring buffer).
pub const MAX_HISTORY: usize = 50;

/// Cooldown applied to a candidate node that failed verification/readback.
const BAD_CANDIDATE_COOLDOWN: Duration = Duration::from_secs(180);

/// Persistent/runtime configuration for Smart Failover (opt-in, disabled by default).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailoverConfig {
    pub enabled: bool,
    pub groups: Vec<String>,
    pub probes: [String; 2],
    pub probe_interval_secs: u64,
    pub failure_threshold: u8,
    pub cooldown_secs: u64,
}

impl Default for FailoverConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            groups: Vec::new(),
            probes: [
                "https://www.gstatic.com/generate_204".into(),
                "https://cp.cloudflare.com/generate_204".into(),
            ],
            probe_interval_secs: 30,
            failure_threshold: 2,
            cooldown_secs: 120,
        }
    }
}

impl FailoverConfig {
    pub fn cooldown(&self) -> Duration {
        Duration::from_secs(self.cooldown_secs.max(1))
    }

    pub fn threshold(&self) -> u8 {
        self.failure_threshold.max(1)
    }

    pub fn watches_group(&self, group: &str) -> bool {
        self.enabled && self.groups.iter().any(|g| g == group)
    }
}

/// Result of probing two independent endpoints through the current group exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DualProbeResult {
    pub primary_ok: bool,
    pub secondary_ok: bool,
}

impl DualProbeResult {
    pub fn both_failed(self) -> bool {
        !self.primary_ok && !self.secondary_ok
    }
}

/// Candidate node metadata used to pick a replacement without re-probing every node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateNode {
    pub name: String,
    pub cached_delay_ms: Option<u16>,
    pub timed_out: bool,
}

/// Planned switch awaiting controller write + readback verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchPlan {
    pub epoch: u64,
    pub group: String,
    pub from: String,
    pub to: String,
}

/// Outcome of verifying a controller switch via readback and reachability check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// Stale epoch or superseded by manual action; caller should ignore.
    Stale,
    /// Switch confirmed and committed to history.
    Committed(FailoverEvent),
    /// Readback or candidate check failed; caller should restore `restore`.
    Rollback {
        group: String,
        restore: String,
        reason: String,
        event: FailoverEvent,
    },
}

/// Secret-free audit record of a failover transition (exposed to UI and read-only API).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailoverEvent {
    pub id: u64,
    pub at_ms: u64,
    pub group: String,
    pub from: String,
    pub to: String,
    pub reason: String,
    pub rolled_back: bool,
    pub reverted: bool,
}

#[derive(Default)]
struct GroupState {
    consecutive_failures: u8,
    cooldown_until: Option<Instant>,
    pending: Option<SwitchPlan>,
    bad_candidates: HashMap<String, Instant>,
}

/// Pure Smart Failover coordinator keyed by `CoreEpoch`.
pub struct Failover {
    config: FailoverConfig,
    epoch: u64,
    groups: HashMap<String, GroupState>,
    history: VecDeque<FailoverEvent>,
    next_event_id: u64,
}

impl Default for Failover {
    fn default() -> Self {
        Self::new(FailoverConfig::default())
    }
}

impl Failover {
    pub fn new(config: FailoverConfig) -> Self {
        Self {
            config,
            epoch: 0,
            groups: HashMap::new(),
            history: VecDeque::new(),
            next_event_id: 1,
        }
    }

    pub fn config(&self) -> &FailoverConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: FailoverConfig) {
        if !config.enabled {
            self.groups.clear();
        }
        self.config = config;
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Advances the active core epoch and discards all in-flight state from prior epochs.
    pub fn on_epoch_change(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.groups.clear();
    }

    /// User manually selected a node in `group`: cancel pending failover and enter cooldown.
    pub fn on_manual_select(&mut self, group: &str, now: Instant) {
        let state = self.groups.entry(group.to_owned()).or_default();
        state.consecutive_failures = 0;
        state.pending = None;
        state.cooldown_until = Some(now + self.config.cooldown());
    }

    /// Records one dual-target probe observation for `(epoch, group, current_node)`.
    /// Returns a [`SwitchPlan`] when the failure threshold is reached and a valid
    /// replacement candidate is available.
    pub fn record_probe(
        &mut self,
        epoch: u64,
        group: &str,
        current_node: &str,
        probe: DualProbeResult,
        candidates: &[CandidateNode],
        now: Instant,
    ) -> Option<SwitchPlan> {
        if epoch != self.epoch || !self.config.watches_group(group) {
            return None;
        }
        let threshold = self.config.threshold();
        let state = self.groups.entry(group.to_owned()).or_default();

        // Single-target jitter or healthy check resets failure streak immediately.
        if !probe.both_failed() {
            state.consecutive_failures = 0;
            return None;
        }

        // Do not pile up switches while one is in flight or cooling down.
        if state.pending.is_some() || state.cooldown_until.is_some_and(|until| now < until) {
            return None;
        }

        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        if state.consecutive_failures < threshold {
            return None;
        }

        // Prune expired candidate penalties before selecting the best replacement.
        state.bad_candidates.retain(|_, until| now < *until);
        let chosen = pick_candidate(current_node, candidates, &state.bad_candidates)?;

        let plan = SwitchPlan {
            epoch,
            group: group.to_owned(),
            from: current_node.to_owned(),
            to: chosen,
        };
        state.pending = Some(plan.clone());
        Some(plan)
    }

    /// Completes a pending [`SwitchPlan`] after writing to the core controller and
    /// reading back `readback_now` plus a quick reachability check.
    pub fn verify_readback(
        &mut self,
        plan: &SwitchPlan,
        readback_now: Option<&str>,
        candidate_reachable: bool,
        now: Instant,
        at_ms: u64,
    ) -> VerifyOutcome {
        if plan.epoch != self.epoch {
            return VerifyOutcome::Stale;
        }
        let Some(state) = self.groups.get_mut(&plan.group) else {
            return VerifyOutcome::Stale;
        };
        if state.pending.as_ref() != Some(plan) {
            return VerifyOutcome::Stale;
        }
        state.pending = None;
        state.consecutive_failures = 0;

        let readback_ok = readback_now == Some(plan.to.as_str());
        if readback_ok && candidate_reachable {
            state.cooldown_until = Some(now + self.config.cooldown());
            let event = self.push_event(
                at_ms,
                &plan.group,
                &plan.from,
                &plan.to,
                "dual_probe_failed",
                false,
            );
            VerifyOutcome::Committed(event)
        } else {
            state
                .bad_candidates
                .insert(plan.to.clone(), now + BAD_CANDIDATE_COOLDOWN);
            let reason = if !readback_ok {
                "readback_mismatch"
            } else {
                "candidate_unreachable"
            };
            let event = self.push_event(at_ms, &plan.group, &plan.from, &plan.to, reason, true);
            VerifyOutcome::Rollback {
                group: plan.group.clone(),
                restore: plan.from.clone(),
                reason: reason.to_owned(),
                event,
            }
        }
    }

    /// Marks a committed failover event as reverted and returns `(group, original_node)`
    /// for the caller to restore via the controller.
    pub fn revert_event(&mut self, event_id: u64, now: Instant) -> Option<(String, String)> {
        let ev = self
            .history
            .iter_mut()
            .find(|e| e.id == event_id && !e.rolled_back && !e.reverted)?;
        ev.reverted = true;
        let group = ev.group.clone();
        let original = ev.from.clone();
        let state = self.groups.entry(group.clone()).or_default();
        state.consecutive_failures = 0;
        state.pending = None;
        state.cooldown_until = Some(now + self.config.cooldown());
        Some((group, original))
    }

    /// Returns retained failover events from newest to oldest.
    pub fn history(&self) -> Vec<FailoverEvent> {
        self.history.iter().rev().cloned().collect()
    }

    fn push_event(
        &mut self,
        at_ms: u64,
        group: &str,
        from: &str,
        to: &str,
        reason: &str,
        rolled_back: bool,
    ) -> FailoverEvent {
        let event = FailoverEvent {
            id: self.next_event_id,
            at_ms,
            group: group.to_owned(),
            from: from.to_owned(),
            to: to.to_owned(),
            reason: reason.to_owned(),
            rolled_back,
            reverted: false,
        };
        self.next_event_id = self.next_event_id.saturating_add(1);
        if self.history.len() >= MAX_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(event.clone());
        event
    }
}

fn pick_candidate(
    current: &str,
    candidates: &[CandidateNode],
    bad: &HashMap<String, Instant>,
) -> Option<String> {
    let mut eligible: Vec<&CandidateNode> = candidates
        .iter()
        .filter(|c| c.name != current && !c.timed_out && !bad.contains_key(&c.name))
        .collect();
    // Prefer candidates with a known cached delay, ascending by delay, then by name.
    eligible.sort_by_key(|c| {
        (
            c.cached_delay_ms.is_none(),
            c.cached_delay_ms.unwrap_or(u16::MAX),
        )
    });
    eligible.first().map(|c| c.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> FailoverConfig {
        FailoverConfig {
            enabled: true,
            groups: vec!["Proxy".into()],
            failure_threshold: 2,
            cooldown_secs: 60,
            ..FailoverConfig::default()
        }
    }

    fn nodes() -> Vec<CandidateNode> {
        vec![
            CandidateNode {
                name: "HK-1".into(),
                cached_delay_ms: Some(40),
                timed_out: false,
            },
            CandidateNode {
                name: "JP-1".into(),
                cached_delay_ms: Some(85),
                timed_out: false,
            },
            CandidateNode {
                name: "SG-1".into(),
                cached_delay_ms: Some(55),
                timed_out: false,
            },
            CandidateNode {
                name: "US-dead".into(),
                cached_delay_ms: None,
                timed_out: true,
            },
        ]
    }

    #[test]
    fn single_probe_jitter_does_not_trigger_failover() {
        let now = Instant::now();
        let mut f = Failover::new(cfg());
        f.on_epoch_change(1);
        let list = nodes();

        let both_fail = DualProbeResult {
            primary_ok: false,
            secondary_ok: false,
        };
        let one_ok = DualProbeResult {
            primary_ok: true,
            secondary_ok: false,
        };

        assert!(
            f.record_probe(1, "Proxy", "HK-1", both_fail, &list, now)
                .is_none()
        );
        // Single-endpoint recovery resets streak.
        assert!(
            f.record_probe(1, "Proxy", "HK-1", one_ok, &list, now)
                .is_none()
        );
        assert!(
            f.record_probe(1, "Proxy", "HK-1", both_fail, &list, now)
                .is_none()
        );
        // Second consecutive dual failure picks lowest-latency healthy candidate (SG-1).
        let plan = f
            .record_probe(1, "Proxy", "HK-1", both_fail, &list, now)
            .expect("should produce switch plan");
        assert_eq!(plan.to, "SG-1");
    }

    #[test]
    fn verified_switch_commits_enters_cooldown_and_supports_revert() {
        let now = Instant::now();
        let mut f = Failover::new(cfg());
        f.on_epoch_change(3);
        let list = nodes();
        let fail = DualProbeResult {
            primary_ok: false,
            secondary_ok: false,
        };

        f.record_probe(3, "Proxy", "HK-1", fail, &list, now);
        let plan = f
            .record_probe(3, "Proxy", "HK-1", fail, &list, now)
            .unwrap();
        assert_eq!(plan.to, "SG-1");

        let outcome = f.verify_readback(&plan, Some("SG-1"), true, now, 1000);
        let ev = match outcome {
            VerifyOutcome::Committed(ev) => ev,
            other => panic!("expected Committed, got {other:?}"),
        };
        assert_eq!(ev.from, "HK-1");
        assert_eq!(ev.to, "SG-1");
        assert!(!ev.rolled_back);

        // Cooldown prevents immediate ping-pong.
        assert!(
            f.record_probe(
                3,
                "Proxy",
                "SG-1",
                fail,
                &list,
                now + Duration::from_secs(10)
            )
            .is_none()
        );
        assert!(
            f.record_probe(
                3,
                "Proxy",
                "SG-1",
                fail,
                &list,
                now + Duration::from_secs(20)
            )
            .is_none()
        );

        // User reverts the committed switch.
        let reverted = f
            .revert_event(ev.id, now + Duration::from_secs(25))
            .unwrap();
        assert_eq!(reverted, ("Proxy".into(), "HK-1".into()));
        assert!(f.history()[0].reverted);
        // Second revert on the same event is a no-op.
        assert!(
            f.revert_event(ev.id, now + Duration::from_secs(26))
                .is_none()
        );
    }

    #[test]
    fn readback_mismatch_rolls_back_and_penalizes_bad_candidate() {
        let now = Instant::now();
        let mut f = Failover::new(cfg());
        f.on_epoch_change(2);
        let list = nodes();
        let fail = DualProbeResult {
            primary_ok: false,
            secondary_ok: false,
        };

        f.record_probe(2, "Proxy", "HK-1", fail, &list, now);
        let plan = f
            .record_probe(2, "Proxy", "HK-1", fail, &list, now)
            .unwrap();
        assert_eq!(plan.to, "SG-1");

        match f.verify_readback(&plan, Some("HK-1"), true, now, 2000) {
            VerifyOutcome::Rollback {
                restore,
                reason,
                event,
                ..
            } => {
                assert_eq!(restore, "HK-1");
                assert_eq!(reason, "readback_mismatch");
                assert!(event.rolled_back);
            }
            other => panic!("expected Rollback, got {other:?}"),
        }

        // Next failover skips penalized SG-1 and picks JP-1.
        f.record_probe(
            2,
            "Proxy",
            "HK-1",
            fail,
            &list,
            now + Duration::from_secs(1),
        );
        let next = f
            .record_probe(
                2,
                "Proxy",
                "HK-1",
                fail,
                &list,
                now + Duration::from_secs(2),
            )
            .unwrap();
        assert_eq!(next.to, "JP-1");
    }

    #[test]
    fn manual_select_and_epoch_change_invalidate_pending_failover() {
        let now = Instant::now();
        let mut f = Failover::new(cfg());
        f.on_epoch_change(5);
        let list = nodes();
        let fail = DualProbeResult {
            primary_ok: false,
            secondary_ok: false,
        };

        f.record_probe(5, "Proxy", "HK-1", fail, &list, now);
        let plan = f
            .record_probe(5, "Proxy", "HK-1", fail, &list, now)
            .unwrap();

        // Manual override cancels pending verification.
        f.on_manual_select("Proxy", now);
        assert_eq!(
            f.verify_readback(&plan, Some("SG-1"), true, now, 3000),
            VerifyOutcome::Stale
        );

        // Stale epoch probe is ignored.
        f.on_epoch_change(6);
        assert!(
            f.record_probe(5, "Proxy", "HK-1", fail, &list, now)
                .is_none()
        );
    }

    #[test]
    fn history_is_bounded_to_max_history() {
        let mut now = Instant::now();
        let mut f = Failover::new(FailoverConfig {
            enabled: true,
            groups: vec!["Proxy".into()],
            failure_threshold: 1,
            cooldown_secs: 1,
            ..FailoverConfig::default()
        });
        f.on_epoch_change(1);
        let list = nodes();
        let fail = DualProbeResult {
            primary_ok: false,
            secondary_ok: false,
        };

        for i in 0..(MAX_HISTORY + 10) {
            now += Duration::from_secs(2);
            let plan = f
                .record_probe(1, "Proxy", "HK-1", fail, &list, now)
                .unwrap();
            f.verify_readback(&plan, Some(&plan.to), true, now, i as u64);
        }
        assert_eq!(f.history().len(), MAX_HISTORY);
    }
}
