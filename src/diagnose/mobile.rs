//! Android's VPN process is deliberately outside its own tunnel. An OS lookup
//! here would test the wrong resolver. Both remote checks stay inside Concord.
use super::{Check, Input, Level, inspect, listening};
use crate::{
    i18n::t,
    ipinfo::Route,
    proxy::Controller,
    service::{Phase, Status},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::SyncSender,
};

#[derive(Clone, Copy)]
pub(super) struct Path {
    pub(super) online: bool,
    vpn: Option<i32>,
}

impl Path {
    pub(super) fn takeover(self, enabled: bool) -> Check {
        let d = &t().diagnose;
        // Bits 0 and 1 describe the live interface and forwarder. Higher bits
        // contain the *previous* stop reason, which is not a current failure.
        let (level, detail) = match self.vpn.filter(|v| (0..=27).contains(v)).map(|v| v & 3) {
            None => (Level::Warn, t().phase.takeover_unknown),
            Some(0) if !enabled => (Level::Warn, d.mobile_vpn_off),
            Some(3) if enabled => (Level::Pass, d.mobile_vpn_ready),
            _ => (Level::Fail, d.mobile_vpn_mismatch),
        };
        Check {
            name: d.mobile_vpn,
            level,
            detail: detail.into(),
        }
    }
}

/// No controller handle, secret, test URL or OS socket crosses the mobile IPC.
#[derive(Clone, PartialEq)]
pub struct Owner {
    phase: Phase,
    core: u64,
    profile: Option<u64>,
    vpn: crate::network::Mode,
    mode: crate::proxy::ProxyMode,
    port: Option<u16>,
}

impl Owner {
    pub fn current(s: &Status) -> Option<Self> {
        if !matches!(s.phase, Phase::Running | Phase::Idle)
            || s.tun_authorizing
            || s.proxy_authorizing
            || s.recovery
        {
            return None;
        }
        Some(Self {
            phase: s.phase,
            core: s.core_generation,
            profile: s.library.cards.iter().find(|c| c.active).map(|c| c.id),
            vpn: s.network,
            mode: s.mode,
            port: s.http_port,
        })
    }
}

pub struct Job {
    pub owner: Owner,
    pub online: bool,
    pub cancelled: Arc<AtomicBool>,
    pub reply: SyncSender<Vec<Check>>,
}

impl Job {
    fn valid(&self, s: &Status) -> bool {
        !self.cancelled.load(Ordering::Acquire) && Owner::current(s).as_ref() == Some(&self.owner)
    }

    pub(crate) fn start(self, s: &Status, controller: Option<&Controller>) {
        if !self.valid(s) || (s.phase == Phase::Running && controller.is_none()) {
            return;
        }
        let mut input = Input::from_status(s);
        input.version = format!("Concord {}", crate::CONCORD_VERSION);
        let controller = controller.cloned();
        // Never block VPN shutdown or a node switch on a network timeout.
        let _ = std::thread::Builder::new()
            .name("mobile-diagnosis".into())
            .spawn(move || {
                let valid = || self.valid(&crate::session::status());
                if !valid() {
                    return;
                }
                let path = Path {
                    online: self.online,
                    #[cfg(target_os = "android")]
                    vpn: crate::platform::android::vpn_diagnostic(),
                    #[cfg(not(target_os = "android"))]
                    vpn: None,
                };
                let rows = inspect(
                    &input,
                    Some(path),
                    |port| valid() && listening(port),
                    |host| {
                        if !valid() {
                            return None;
                        }
                        let query = format!("/dns/query?name={host}&type=A");
                        let data = controller.as_ref()?.call("GET", &query, None).ok()?;
                        data["Answer"]
                            .as_array()?
                            .iter()
                            .find_map(|r| r["data"].as_str()?.parse().ok())
                    },
                    |url, port| {
                        if !valid() {
                            return Err(t().probes.test_interrupted.into());
                        }
                        crate::probes::request(url, Route::Proxy(port), None, &self.cancelled)
                            .map(|(m, _)| (m.code, m.ms))
                    },
                );
                if valid() {
                    let _ = self.reply.try_send(rows);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Mode;

    fn sample() -> Input {
        Input {
            running: true,
            version: "Concord".into(),
            port: Some(7890),
            mode: Mode::Tun,
            system_proxy: None,
            env_proxy: super::super::EnvProxyState::OtherDead,
            app_error: false,
            core_errors: 0,
        }
    }

    #[test]
    fn reports_only_our_vpn_and_no_ambient_proxy_or_private_details() {
        let options = Some(Path {
            online: true,
            vpn: Some(3),
        });
        let checks = inspect(
            &sample(),
            options,
            |port| port == 7890,
            |host| {
                assert_eq!(host, "www.gstatic.com");
                Some("198.18.10.25".parse().unwrap())
            },
            |url, port| {
                assert_eq!(url, "https://www.gstatic.com/generate_204");
                assert_eq!(port, 7890);
                Ok((204, 32))
            },
        );
        assert_eq!(checks.len(), 6);
        assert_eq!(checks[3].detail, t().diagnose.dns_fake);
        assert!(checks.iter().all(|c| c.level == Level::Pass));
        let mut input = sample();
        input.app_error = true;
        input.core_errors = 5;
        let failure = inspect(
            &input,
            options,
            |_| true,
            |_| None,
            |_, _| Err("secret@192.0.2.5:443".into()),
        );
        assert_eq!(failure[3].level, Level::Fail);
        assert_eq!(failure[4].level, Level::Fail);
        assert_eq!(failure[5].level, Level::Warn);
        for rows in [checks, failure] {
            let report = super::super::report(&rows, "Dev", 0);
            for name in [
                "www.gstatic.com",
                "secret",
                "192.0.2.5",
                "198.18.10.25",
                t().diagnose.env_proxy,
            ] {
                assert!(!report.contains(name));
            }
        }
    }

    #[test]
    fn no_network_does_not_mean_a_broken_proxy() {
        for (running, online) in [(true, false), (false, true), (false, false)] {
            let mut input = sample();
            input.running = running;
            let result = inspect(
                &input,
                Some(Path { online, vpn: None }),
                |_| {
                    assert!(running);
                    true
                },
                |_| unreachable!(),
                |_, _| unreachable!(),
            );
            assert_eq!(result[3].level, Level::Skipped);
            assert_eq!(result[4].level, Level::Skipped);
            assert_eq!(
                result[3].detail,
                if running {
                    t().diagnose.no_network
                } else {
                    t().diagnose.skipped
                }
            );
        }
        for port in [None, Some(7890)] {
            let mut input = sample();
            input.port = port;
            let result = inspect(
                &input,
                Some(Path {
                    online: true,
                    vpn: Some(3),
                }),
                |_| false,
                |_| Some("192.0.2.15".parse().unwrap()),
                |_, _| unreachable!(),
            );
            assert_eq!(
                result[1].level,
                if port.is_some() {
                    Level::Fail
                } else {
                    Level::Skipped
                }
            );
            assert_eq!(result[3].level, Level::Pass);
            assert_eq!(result[4].level, Level::Skipped);
        }
    }

    #[test]
    fn cross_checks_interface_forwarder_and_intended_state() {
        for (vpn, enabled, level) in [
            (None, true, Level::Warn),
            (Some(28), true, Level::Warn),
            (Some(-1), false, Level::Warn),
            (Some(3), true, Level::Pass),
            (Some(27), true, Level::Pass),
            (Some(0), false, Level::Warn),
            (Some(1), true, Level::Fail),
            (Some(2), true, Level::Fail),
            (Some(3), false, Level::Fail),
            (Some(0), true, Level::Fail),
        ] {
            assert_eq!(Path { online: true, vpn }.takeover(enabled).level, level);
        }
    }

    #[test]
    fn queued_command_cannot_reach_a_replaced_core() {
        let mut s = Status {
            phase: Phase::Running,
            core_generation: 1,
            ..Status::default()
        };
        let (reply, _recv) = std::sync::mpsc::sync_channel(1);
        let job = Job {
            owner: Owner::current(&s).unwrap(),
            online: true,
            cancelled: Arc::default(),
            reply,
        };
        assert!(job.valid(&s));
        s.core_generation = 2;
        assert!(!job.valid(&s));
        s.core_generation = 1;
        s.tun_authorizing = true;
        assert!(!job.valid(&s));
        s.tun_authorizing = false;
        s.network = Mode::Tun;
        assert!(!job.valid(&s));
        s.network = Mode::Local;
        assert!(job.valid(&s));
        job.cancelled.store(true, Ordering::Release);
        assert!(!job.valid(&s));
    }
}
