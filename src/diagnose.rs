//! One-click checks of the local proxy path. The copied report carries states and counts only:
//! never subscription links, keys, node names or addresses, nor raw error text that may hold them.
pub mod mobile;
use crate::i18n::t;
use crate::network::{Mode, ProxyOwner, SystemProxy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Pass,
    Warn,
    Fail,
    Skipped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnvProxyState {
    #[default]
    None,
    Ours,
    OtherListening,
    OtherDead,
}

/// A snapshot of service state. The probes are injected so tests need no network.
pub struct Input {
    pub running: bool,
    pub version: String,
    pub port: Option<u16>,
    pub mode: Mode,
    pub system_proxy: Option<SystemProxy>,
    pub env_proxy: EnvProxyState,
    pub app_error: bool,
    /// Core log entries at error level from the last ten minutes.
    pub core_errors: usize,
}

impl Input {
    pub fn from_status(s: &crate::service::Status) -> Self {
        let since = crate::subscriptions::now().saturating_sub(600);
        Self {
            running: s.phase == crate::service::Phase::Running,
            version: s.version.clone(),
            port: s.http_port,
            mode: s.network,
            system_proxy: s.system_proxy.clone(),
            env_proxy: EnvProxyState::None,
            app_error: s.error.is_some() || s.network_error.is_some(),
            core_errors: crate::session::core_logs()
                .iter()
                .filter(|e| e.level == crate::logs::Level::Error && e.time >= since)
                .count(),
        }
    }
}

pub fn run(
    input: &Input,
    listening: impl Fn(u16) -> bool,
    resolve: impl Fn(&str) -> Option<std::net::IpAddr>,
    fetch: impl Fn(&str, u16) -> Result<(u16, u64), String>,
) -> Vec<Check> {
    inspect(input, None, listening, resolve, fetch)
}

fn inspect(
    input: &Input,
    mobile: Option<mobile::Path>,
    listening: impl Fn(u16) -> bool,
    resolve: impl Fn(&str) -> Option<std::net::IpAddr>,
    fetch: impl Fn(&str, u16) -> Result<(u16, u64), String>,
) -> Vec<Check> {
    let d = &t().diagnose;
    let check = |name, level, detail: String| Check {
        name,
        level,
        detail,
    };
    let mut out = vec![if input.running {
        check(d.core, Level::Pass, d.core_running(&input.version))
    } else {
        check(d.core, Level::Fail, d.core_stopped.into())
    }];
    let port = input.port.filter(|_| input.running);
    let listening = port.is_some_and(listening);
    out.push(match port {
        Some(p) if listening => check(d.port, Level::Pass, d.port_open(p)),
        Some(p) => check(d.port, Level::Fail, d.port_closed(p)),
        None if mobile.is_some() => check(
            d.port,
            Level::Skipped,
            if input.running {
                d.no_http_listener
            } else {
                d.skipped
            }
            .into(),
        ),
        None => check(d.port, Level::Fail, d.skipped.into()),
    });
    if let Some(path) = mobile {
        out.push(path.takeover(input.mode.tun()));
    } else {
        let ours = input
            .system_proxy
            .as_ref()
            .is_some_and(|s| s.active && s.owner == ProxyOwner::Ours);
        let other = input
            .system_proxy
            .as_ref()
            .is_some_and(|s| s.active && s.owner == ProxyOwner::External);
        out.push(match (input.mode.system(), input.mode.tun()) {
            (_, true) if !input.mode.system() => check(d.takeover, Level::Pass, d.tun_on.into()),
            (true, tun) if ours => check(
                d.takeover,
                Level::Pass,
                if tun { d.both_on } else { d.proxy_on }.into(),
            ),
            (true, _)
                if input
                    .system_proxy
                    .as_ref()
                    .is_none_or(|s| s.owner == ProxyOwner::Unknown) =>
            {
                check(d.takeover, Level::Warn, t().phase.takeover_unknown.into())
            }
            (true, _) => check(d.takeover, Level::Warn, d.proxy_mismatch.into()),
            (false, _) if other => check(d.takeover, Level::Warn, d.proxy_other.into()),
            _ => check(d.takeover, Level::Warn, d.takeover_off.into()),
        });
        out.push(match input.env_proxy {
            EnvProxyState::None => check(d.env_proxy, Level::Pass, d.env_proxy_none.into()),
            EnvProxyState::Ours => check(d.env_proxy, Level::Pass, d.env_proxy_ours.into()),
            EnvProxyState::OtherListening => {
                check(d.env_proxy, Level::Warn, d.env_proxy_other.into())
            }
            EnvProxyState::OtherDead => check(d.env_proxy, Level::Fail, d.env_proxy_dead.into()),
        });
    }
    let dns_title = if mobile.is_some() { d.core_dns } else { d.dns };
    let skip = mobile.and_then(|path| {
        if !input.running {
            Some(d.skipped)
        } else if !path.online {
            Some(d.no_network)
        } else {
            None
        }
    });
    out.push(if let Some(reason) = skip {
        check(dns_title, Level::Skipped, reason.into())
    } else {
        match resolve("www.gstatic.com") {
            Some(ip) if fake_ip(ip) => check(dns_title, Level::Pass, d.dns_fake.into()),
            Some(_) => check(dns_title, Level::Pass, d.dns_ok.into()),
            None => check(dns_title, Level::Fail, d.dns_failed.into()),
        }
    });
    out.push(if let Some(reason) = skip {
        check(d.reach, Level::Skipped, reason.into())
    } else if mobile.is_some() && !listening {
        check(d.reach, Level::Skipped, d.no_http_listener.into())
    } else {
        match port {
            Some(p) => match fetch(crate::proxy::ProbeTarget::Google.url(), p) {
                Ok((code, ms)) if (200..400).contains(&code) => {
                    check(d.reach, Level::Pass, d.reach_ok(code, ms))
                }
                Ok((code, _)) => check(d.reach, Level::Warn, d.reach_http(code)),
                Err(_) => check(d.reach, Level::Fail, d.reach_failed.into()),
            },
            None => check(d.reach, Level::Fail, d.skipped.into()),
        }
    });
    out.push(match (input.app_error, input.core_errors) {
        (false, 0) => check(d.errors, Level::Pass, d.errors_none.into()),
        (app, n) => check(
            d.errors,
            Level::Warn,
            d.errors_found(if app { d.yes } else { d.no }, n),
        ),
    });
    out
}

/// Fake-IP answers mean the core's DNS is in the path, as with TUN.
fn fake_ip(ip: std::net::IpAddr) -> bool {
    matches!(ip, std::net::IpAddr::V4(v4) if v4.octets()[0] == 198 && (v4.octets()[1] & 0xfe) == 18)
}

pub fn report(checks: &[Check], app: &str, now: u64) -> String {
    let d = &t().diagnose;
    let (y, m, day) = crate::logs::civil((now / 86400) as i64);
    let mut out = format!(
        "{}\nClash Lite {app} · {} {} · {y}-{m:02}-{day:02} UTC\n",
        d.report_title,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    for c in checks {
        let level = match c.level {
            Level::Pass => d.pass,
            Level::Warn => d.warn,
            Level::Fail => d.fail,
            Level::Skipped => d.not_run,
        };
        out.push_str(&format!("[{level}] {}: {}\n", c.name, c.detail));
    }
    out
}

/// Probes used by the app; kept here so the interface only starts a thread.
pub fn listening(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &(std::net::Ipv4Addr::LOCALHOST, port).into(),
        std::time::Duration::from_secs(2),
    )
    .is_ok()
}

pub fn resolve(host: &str) -> Option<std::net::IpAddr> {
    use std::net::ToSocketAddrs;
    (host, 443).to_socket_addrs().ok()?.next().map(|a| a.ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input {
            running: true,
            version: "v1.2.3".into(),
            port: Some(7890),
            mode: Mode::System,
            system_proxy: Some(SystemProxy {
                active: true,
                owner: ProxyOwner::Ours,
                endpoints: vec!["127.0.0.1:7890".into()],
                ..Default::default()
            }),
            env_proxy: EnvProxyState::None,
            app_error: false,
            core_errors: 0,
        }
    }

    #[test]
    fn healthy_path_passes_and_report_hides_details() {
        let checks = run(
            &input(),
            |_| true,
            |_| Some("198.18.0.5".parse().unwrap()),
            |url, _| {
                assert_eq!(url, "https://www.gstatic.com/generate_204");
                Ok((204, 120))
            },
        );
        assert!(checks.iter().all(|c| c.level == Level::Pass), "{checks:?}");
        let text = report(&checks, "0.4.2", 1709164805);
        assert!(text.contains("2024-02-29 UTC"));
        assert!(!text.contains("198.18"));
        assert_eq!(text.lines().count(), 2 + checks.len());
    }

    #[test]
    fn unreadable_settings_do_not_imply_a_mismatched_proxy() {
        let mut state = input();
        for (proxy, expected) in [
            (None, t().phase.takeover_unknown),
            (Some(SystemProxy::default()), t().diagnose.proxy_mismatch),
        ] {
            state.system_proxy = proxy;
            let checks = run(&state, |_| true, |_| None, |_, _| Ok((204, 1)));
            assert_eq!(checks[2].level, Level::Warn);
            assert_eq!(checks[2].detail, expected);
        }
    }

    #[test]
    fn stopped_core_and_foreign_proxy_are_flagged() {
        let mut i = input();
        i.running = false;
        i.mode = Mode::Local;
        i.system_proxy.as_mut().unwrap().owner = ProxyOwner::External;
        i.app_error = true;
        i.core_errors = 3;
        let checks = run(&i, |_| true, |_| None, |_, _| Ok((204, 1)));
        let levels: Vec<_> = checks.iter().map(|c| c.level).collect();
        assert_eq!(
            levels,
            [
                Level::Fail,
                Level::Fail,
                Level::Warn,
                Level::Pass,
                Level::Fail,
                Level::Fail,
                Level::Warn
            ]
        );
        assert_eq!(checks[2].detail, t().diagnose.proxy_other);
    }

    #[test]
    fn env_proxy_states_are_reported_without_addresses() {
        let cases = [
            (
                EnvProxyState::None,
                Level::Pass,
                t().diagnose.env_proxy_none,
            ),
            (
                EnvProxyState::Ours,
                Level::Pass,
                t().diagnose.env_proxy_ours,
            ),
            (
                EnvProxyState::OtherListening,
                Level::Warn,
                t().diagnose.env_proxy_other,
            ),
            (
                EnvProxyState::OtherDead,
                Level::Fail,
                t().diagnose.env_proxy_dead,
            ),
        ];
        for (state, expected_level, expected_detail) in cases {
            let mut i = input();
            i.env_proxy = state;
            let checks = run(
                &i,
                |_| true,
                |_| Some("198.18.0.5".parse().unwrap()),
                |_, _| Ok((204, 1)),
            );
            assert_eq!(checks[3].name, t().diagnose.env_proxy);
            assert_eq!(checks[3].level, expected_level);
            assert_eq!(checks[3].detail, expected_detail);
            assert!(!checks[3].detail.contains("127.0.0.1"));
        }
    }
}
