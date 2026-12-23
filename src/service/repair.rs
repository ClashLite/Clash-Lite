//! One-click repair. The plan is fixed and every promised step records its own
//! outcome, so a run that stops halfway is never reported as a success.
use crate::i18n::t;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairStep {
    Dns,
    ProxyOff,
    Core,
    ProxyOn,
    Save,
}

impl RepairStep {
    pub(crate) fn label(self) -> &'static str {
        let d = &t().diagnose;
        match self {
            Self::Dns => d.repair_step_dns,
            Self::ProxyOff => d.repair_step_proxy_off,
            Self::Core => d.repair_step_core,
            Self::ProxyOn => d.repair_step_proxy_on,
            Self::Save => d.repair_step_save,
        }
    }
}

/// Why a repair changes nothing. Settings stay exactly as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairBlock {
    NoConfig,
    NoKernel,
}

/// What a repair will do. Built only from values the window can read as well, so
/// the confirmation the user accepts is the plan the service executes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepairPlan {
    /// DNS differs from the defaults and is reset.
    pub dns: bool,
    /// The system proxy is on, or its restore is pending, and is released first.
    pub proxy: bool,
    /// A running service is restarted.
    pub restart: bool,
    /// A stopped service is started. Stated up front because the user may have stopped it.
    pub start: bool,
    pub blocked: Option<RepairBlock>,
}

impl RepairPlan {
    pub(crate) fn new(
        dns_reset: bool,
        proxy_held: bool,
        running: bool,
        config_ready: bool,
        kernel_ready: bool,
    ) -> Self {
        let ready = config_ready && kernel_ready;
        Self {
            dns: dns_reset,
            proxy: proxy_held,
            restart: running && ready,
            start: !running && ready,
            blocked: if !config_ready {
                Some(RepairBlock::NoConfig)
            } else if !kernel_ready {
                Some(RepairBlock::NoKernel)
            } else {
                None
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepOutcome {
    pub step: RepairStep,
    pub result: Result<(), String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairReport {
    pub blocked: Option<RepairBlock>,
    pub steps: Vec<StepOutcome>,
}

impl RepairReport {
    pub fn failed(&self) -> bool {
        self.steps.iter().any(|s| s.result.is_err())
    }
    /// The first error in execution order. Later steps keep their own errors.
    pub fn first_error(&self) -> Option<&str> {
        self.steps
            .iter()
            .find_map(|s| s.result.as_ref().err().map(String::as_str))
    }
}

/// The system changes a repair makes. Injected so every failure point runs against a mock
/// instead of the host's proxy settings, kernel and data directory.
pub(crate) trait RepairOps {
    fn set_system_proxy(&mut self, on: bool) -> Result<(), String>;
    /// Verify the kernel and start it with the repaired settings.
    fn start_core(&mut self) -> Result<(), String>;
    fn persist(&mut self) -> Result<(), String>;
}

fn outcome(step: RepairStep, result: Result<(), String>) -> StepOutcome {
    StepOutcome { step, result }
}

/// Runs the plan in order and records every step. A failed release does not stop
/// the restart, but the proxy is only re-enabled behind a live core: pointing the
/// system at a dead port is worse than leaving it off and saying so.
pub(crate) fn run(plan: &RepairPlan, ops: &mut dyn RepairOps) -> RepairReport {
    let mut steps = Vec::new();
    if plan.blocked.is_some() {
        return RepairReport {
            blocked: plan.blocked,
            steps,
        };
    }
    // In memory only; the Save step is what makes it durable.
    steps.push(outcome(RepairStep::Dns, Ok(())));
    if plan.proxy {
        steps.push(outcome(RepairStep::ProxyOff, ops.set_system_proxy(false)));
    }
    let core = ops.start_core();
    let running = core.is_ok();
    steps.push(outcome(RepairStep::Core, core));
    if plan.proxy && running {
        steps.push(outcome(RepairStep::ProxyOn, ops.set_system_proxy(true)));
    }
    steps.push(outcome(RepairStep::Save, ops.persist()));
    RepairReport {
        blocked: None,
        steps,
    }
}

/// The one message the user sees for a run. Success only when every promised step succeeded.
pub(crate) fn notice(report: &RepairReport) -> String {
    let s = &t().service;
    if report.blocked == Some(RepairBlock::NoConfig) {
        return s.repair_blocked_config.into();
    }
    if report.blocked == Some(RepairBlock::NoKernel) {
        return s.repair_blocked_kernel.into();
    }
    match report
        .steps
        .iter()
        .find(|s| s.result.is_err())
        .map(|s| s.step)
    {
        Some(step) => s.repair_failed(step.label()),
        None => s.quick_repair_done.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails the listed steps and records the order it was asked to run.
    #[derive(Default)]
    struct Mock {
        fail: Vec<RepairStep>,
        calls: Vec<RepairStep>,
    }
    impl RepairOps for Mock {
        fn set_system_proxy(&mut self, on: bool) -> Result<(), String> {
            let step = if on {
                RepairStep::ProxyOn
            } else {
                RepairStep::ProxyOff
            };
            self.fail_step(step, "proxy refused")
        }
        fn start_core(&mut self) -> Result<(), String> {
            self.fail_step(RepairStep::Core, "kernel rejected the configuration")
        }
        fn persist(&mut self) -> Result<(), String> {
            self.fail_step(RepairStep::Save, "disk full")
        }
    }
    impl Mock {
        fn failing(steps: &[RepairStep]) -> Self {
            Self {
                fail: steps.to_vec(),
                ..Default::default()
            }
        }
        fn fail_step(&mut self, step: RepairStep, text: &str) -> Result<(), String> {
            self.calls.push(step);
            if self.fail.contains(&step) {
                Err(text.into())
            } else {
                Ok(())
            }
        }
        fn touched(&self) -> &[RepairStep] {
            &self.calls
        }
    }

    fn running_plan() -> RepairPlan {
        RepairPlan::new(true, true, true, true, true)
    }

    fn steps_of(report: &RepairReport) -> Vec<RepairStep> {
        report.steps.iter().map(|s| s.step).collect()
    }

    #[test]
    fn plan_states_every_change_the_confirmation_promises() {
        let plan = running_plan();
        assert!(plan.dns && plan.proxy && plan.restart && !plan.start);
        assert_eq!(plan.blocked, None);
        let stopped = RepairPlan::new(false, false, false, true, true);
        assert!(stopped.start && !stopped.restart && !stopped.proxy);
        assert_eq!(
            RepairPlan::new(false, true, true, false, true).blocked,
            Some(RepairBlock::NoConfig)
        );
        assert_eq!(
            RepairPlan::new(false, true, true, true, false).blocked,
            Some(RepairBlock::NoKernel)
        );
        // Nothing to run means neither restart nor start is promised.
        let blocked = RepairPlan::new(false, false, false, false, false);
        assert!(!blocked.restart && !blocked.start);
    }

    #[test]
    fn all_steps_succeed_reports_done_in_order() {
        let mut ops = Mock::default();
        let report = run(&running_plan(), &mut ops);
        assert!(!report.failed());
        assert_eq!(report.first_error(), None);
        assert_eq!(
            steps_of(&report),
            [
                RepairStep::Dns,
                RepairStep::ProxyOff,
                RepairStep::Core,
                RepairStep::ProxyOn,
                RepairStep::Save
            ]
        );
        assert_eq!(
            ops.touched(),
            [
                RepairStep::ProxyOff,
                RepairStep::Core,
                RepairStep::ProxyOn,
                RepairStep::Save
            ]
        );
        assert_eq!(notice(&report), t().service.quick_repair_done);
    }

    #[test]
    fn first_release_failure_is_reported_and_later_steps_still_run() {
        let mut ops = Mock::failing(&[RepairStep::ProxyOff]);
        let plan = running_plan();
        let report = run(&plan, &mut ops);
        assert!(report.failed());
        assert_eq!(report.first_error(), Some("proxy refused"));
        assert_eq!(
            steps_of(&report),
            [
                RepairStep::Dns,
                RepairStep::ProxyOff,
                RepairStep::Core,
                RepairStep::ProxyOn,
                RepairStep::Save
            ]
        );
        assert_eq!(
            notice(&report),
            t().service.repair_failed(RepairStep::ProxyOff.label())
        );
        assert_ne!(notice(&report), t().service.quick_repair_done);
    }

    #[test]
    fn blocked_plan_changes_nothing_and_says_why() {
        for (config, kernel, block, message) in [
            (
                false,
                true,
                RepairBlock::NoConfig,
                t().service.repair_blocked_config,
            ),
            (
                true,
                false,
                RepairBlock::NoKernel,
                t().service.repair_blocked_kernel,
            ),
        ] {
            let plan = RepairPlan::new(true, true, true, config, kernel);
            let mut ops = Mock::default();
            let report = run(&plan, &mut ops);
            assert_eq!(report.blocked, Some(block));
            assert!(report.steps.is_empty());
            assert!(ops.touched().is_empty(), "{block:?}");
            assert_eq!(notice(&report), message);
        }
    }

    #[test]
    fn core_start_failure_keeps_the_proxy_off_and_names_the_step() {
        let mut ops = Mock::failing(&[RepairStep::Core]);
        let plan = running_plan();
        let report = run(&plan, &mut ops);
        assert_eq!(
            steps_of(&report),
            [
                RepairStep::Dns,
                RepairStep::ProxyOff,
                RepairStep::Core,
                RepairStep::Save
            ]
        );
        assert_eq!(
            report.first_error(),
            Some("kernel rejected the configuration")
        );
        // The system must not be pointed at a core that is not running.
        assert!(!ops.touched().contains(&RepairStep::ProxyOn));
        assert_eq!(
            notice(&report),
            t().service.repair_failed(RepairStep::Core.label())
        );
    }

    #[test]
    fn reattach_and_persist_failures_are_each_reported() {
        for (step, error) in [
            (RepairStep::ProxyOn, "proxy refused"),
            (RepairStep::Save, "disk full"),
        ] {
            let mut ops = Mock::failing(&[step]);
            let plan = running_plan();
            let report = run(&plan, &mut ops);
            assert_eq!(report.first_error(), Some(error), "{step:?}");
            assert_eq!(notice(&report), t().service.repair_failed(step.label()));
        }
    }

    #[test]
    fn stopped_service_is_started_without_proxy_steps() {
        let plan = RepairPlan::new(false, false, false, true, true);
        let mut ops = Mock::default();
        let report = run(&plan, &mut ops);
        assert_eq!(
            steps_of(&report),
            [RepairStep::Dns, RepairStep::Core, RepairStep::Save]
        );
        assert!(!report.failed());
    }
}
