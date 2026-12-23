//! Recording-only host boundary. NOTHING here calls an OS API: every DNS,
//! route or TUN mutation is a JSON value kept inside this module's state file.
//! The journal/reconcile contract is written so a privileged adapter can be
//! added later without changing the safety rules.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HostStep {
    pub key: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HostStepSpec {
    pub key: String,
    pub after: Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct HostSim {
    /// Observed (simulated) host state for DNS, TUN and exclusion routes.
    pub resources: BTreeMap<String, Value>,
    /// Values currently owned by this module's simulated takeover.
    pub owned: Vec<HostStep>,
    /// Written-but-not-committed changes; recovery rolls these back.
    pub pending: Vec<HostStep>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Faults {
    pub permission_denied: bool,
    pub failure_after: Option<usize>,
    pub rollback_failure: bool,
    pub crash_after: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ApplyFailure {
    PermissionDenied,
    ExternalConflict(Vec<String>),
    Partial { written: usize, rolled_back: bool },
    Interrupted { written: usize },
    NoSteps,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReconcileReport {
    pub restored: usize,
    pub reapplied: usize,
    pub already: usize,
    pub conflicts: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReleaseReport {
    pub restored: usize,
    pub conflicts: Vec<String>,
}

impl HostSim {
    pub fn current(&self, key: &str) -> Value {
        self.resources.get(key).cloned().unwrap_or(Value::Null)
    }
    pub fn pending_recovery(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn is_owning(&self) -> bool {
        !self.owned.is_empty()
    }

    /// Give each resource its previous value only when the current value is
    /// still ours. External changes are preserved and reported by key.
    fn undo(&mut self, steps: &[HostStep]) -> (usize, Vec<String>) {
        let mut restored = 0;
        let mut conflicts = Vec::new();
        for step in steps.iter().rev() {
            match self.current(&step.key) {
                v if v == step.after => {
                    if step.before.is_null() {
                        self.resources.remove(&step.key);
                    } else {
                        self.resources.insert(step.key.clone(), step.before.clone());
                    }
                    restored += 1;
                }
                v if v == step.before => {}
                _ => conflicts.push(step.key.clone()),
            }
        }
        (restored, conflicts)
    }

    /// Apply in order DNS -> exclusions -> TUN (enabling TUN last). If a
    /// previous sealed config is owned, the new write is layered over it;
    /// rollback restores that old applied state and success keeps the original
    /// pre-module baseline as the value to restore on release.
    pub fn apply_owned(
        &mut self,
        specs: Vec<HostStepSpec>,
        faults: &Faults,
    ) -> Result<Vec<HostStep>, ApplyFailure> {
        if self.pending_recovery() {
            return Err(ApplyFailure::Interrupted {
                written: self.pending.len(),
            });
        }
        let conflicts = self.owned_conflicts();
        if !conflicts.is_empty() {
            return Err(ApplyFailure::ExternalConflict(conflicts));
        }
        if specs.is_empty() {
            return Err(ApplyFailure::NoSteps);
        }
        if faults.permission_denied {
            return Err(ApplyFailure::PermissionDenied);
        }

        let mut written: Vec<HostStep> = Vec::new();
        for (i, spec) in specs.iter().enumerate() {
            if faults.crash_after.is_some_and(|n| i >= n) {
                break;
            }
            if faults.failure_after.is_some_and(|n| i >= n) {
                if faults.rollback_failure && !written.is_empty() {
                    // Model a rollback write that also fails: leave the
                    // uncommitted writes for startup recovery.
                    self.pending = written;
                    let n = self.pending.len();
                    return Err(ApplyFailure::Partial {
                        written: n,
                        rolled_back: false,
                    });
                }
                let _ = self.undo(&written);
                return Err(ApplyFailure::Partial {
                    written: written.len(),
                    rolled_back: true,
                });
            }
            let current = self.current(&spec.key);
            self.resources.insert(spec.key.clone(), spec.after.clone());
            written.push(HostStep {
                key: spec.key.clone(),
                before: current,
                after: spec.after.clone(),
            });
        }
        if faults.crash_after.is_some() {
            self.pending = written;
            let n = self.pending.len();
            return Err(ApplyFailure::Interrupted { written: n });
        }
        // All writes happened and none failed: commit. Overlapping resources
        // keep the baseline from the first application; obsolete old-owned
        // resources are restored to baseline now that the replacement exists.
        let old = std::mem::take(&mut self.owned);
        let mut new_owned = Vec::with_capacity(written.len());
        for step in &written {
            let baseline = old
                .iter()
                .find(|o| o.key == step.key)
                .map(|o| o.before.clone())
                .unwrap_or_else(|| step.before.clone());
            new_owned.push(HostStep {
                key: step.key.clone(),
                before: baseline,
                after: step.after.clone(),
            });
        }
        for o in &old {
            if !written.iter().any(|w| w.key == o.key) && self.current(&o.key) == o.after {
                if o.before.is_null() {
                    self.resources.remove(&o.key);
                } else {
                    self.resources.insert(o.key.clone(), o.before.clone());
                }
            }
        }
        self.owned = new_owned;
        Ok(written)
    }

    /// Startup/retry recovery for an interrupted apply. Verified against the
    /// current value, so an external change after the crash is not clobbered.
    pub fn recover_pending(&mut self) -> ReconcileReport {
        let pending = std::mem::take(&mut self.pending);
        if pending.is_empty() {
            return ReconcileReport::default();
        }
        let (restored, conflicts) = self.undo(&pending);
        ReconcileReport {
            restored,
            conflicts,
            ..Default::default()
        }
    }

    /// Release all simulated changes in reverse order. Calling it twice is a
    /// no-op. Conflicts stay external and are not written again.
    pub fn release(&mut self) -> ReleaseReport {
        let owned = std::mem::take(&mut self.owned);
        let (restored, conflicts) = self.undo(&owned);
        ReleaseReport {
            restored,
            conflicts,
        }
    }

    pub fn owned_conflicts(&self) -> Vec<String> {
        self.owned
            .iter()
            .filter(|s| self.current(&s.key) != s.after)
            .map(|s| s.key.clone())
            .collect()
    }

    /// After sleep or a temporary link loss, resources may have reverted to
    /// baseline. Re-apply only what is still ours or baseline; anything else
    /// is an external value and is released untouched.
    pub fn reconcile_owned(&mut self) -> ReconcileReport {
        let mut report = ReconcileReport::default();
        let mut keep = Vec::new();
        let owned = std::mem::take(&mut self.owned);
        for step in owned {
            let current = self.current(&step.key);
            if current == step.after {
                report.already += 1;
                keep.push(step);
            } else if current == step.before {
                self.resources.insert(step.key.clone(), step.after.clone());
                report.reapplied += 1;
                keep.push(step);
            } else {
                report.conflicts.push(step.key.clone());
            }
        }
        self.owned = keep;
        report
    }

    /// Simulated sleep drops owned resources back to their baseline.
    pub fn lose_owned_on_sleep(&mut self) {
        for step in &self.owned {
            if self.current(&step.key) == step.after {
                if step.before.is_null() {
                    self.resources.remove(&step.key);
                } else {
                    self.resources.insert(step.key.clone(), step.before.clone());
                }
            }
        }
    }

    pub fn external_change(&mut self, key: &str) {
        self.resources
            .insert(key.to_owned(), json!({"external": true, "changed": true}));
    }
}

/// Build the simulated host write plan from a planned candidate tree.
/// TUN enabling is represented as a host activation step, never in the
/// candidate tree itself.
pub fn host_steps(candidate: &Value) -> Result<Vec<HostStepSpec>, &'static str> {
    let tree = candidate
        .get("tree")
        .and_then(Value::as_object)
        .ok_or("candidate.tree_invalid")?;
    let dns = tree.get("dns").cloned().ok_or("candidate.tree_invalid")?;
    let tun = tree.get("tun").cloned().ok_or("candidate.tree_invalid")?;
    if dns.is_null() || tun.is_null() {
        return Err("candidate.tree_invalid");
    }
    let mut steps = vec![HostStepSpec {
        key: "dns".into(),
        after: dns,
    }];
    if let Some(routes) = tree
        .get("tun")
        .and_then(|t| t.get("route-exclude-address"))
        .and_then(Value::as_array)
    {
        for (i, cidr) in routes.iter().enumerate() {
            steps.push(HostStepSpec {
                key: format!("route:exclude:{i}"),
                after: cidr.clone(),
            });
        }
    }
    steps.push(HostStepSpec {
        key: "tun".into(),
        after: json!({"enabled": true, "config": tun, "ipv6": tree.get("ipv6").cloned().unwrap_or(Value::Bool(true))}),
    });
    Ok(steps)
}
