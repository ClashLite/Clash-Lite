//! Centralized command-line argument parser with `--help` and unknown-flag diagnostics.
use std::ffi::OsString;
use std::path::PathBuf;

/// Read-only CLI subcommands that query the running agent without opening a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliQuery {
    Status,
    Diagnose,
    Groups,
}

/// Parsed launch options.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub local_once: bool,
    pub silent: bool,
    pub login: bool,
    pub dev_host: bool,
    pub watch_pipe: bool,
    pub reload: bool,
    pub proxy_guard: bool,
    /// `--tun-helper`: run the privileged TUN helper service loop.
    pub tun_helper: bool,
    /// Optional read-only inspection subcommand (`status` | `diagnose` | `groups`).
    pub query: Option<CliQuery>,
    #[cfg(windows)]
    pub launch_proxy_guard: bool,
    #[cfg(windows)]
    pub relaunch_wait: Option<u32>,
    pub data_dir: Option<PathBuf>,
    /// `--page <id>` window to open at launch (agent tray navigation).
    pub page: Option<crate::preferences::Page>,
    /// `--ui <nsh|cpui>` override; wins over the saved preference.
    pub ui_backend: Option<crate::preferences::UiBackend>,
    /// `--relaunch-wait-pid <pid>`: wait for that pid to exit before
    /// taking the single-instance lock (frontend switch on Windows/Linux).
    pub relaunch_wait_pid: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Run(Options),
    Help(String),
    Error(String),
}

impl Options {
    pub fn start_hidden(&self, tray_preference: bool) -> bool {
        self.silent || tray_preference
    }
}

pub fn usage() -> String {
    let mut text = String::from(
        "Usage: clashlite [COMMAND] [OPTIONS]\n\n\
         Commands (read-only agent queries):\n  \
         status                Print redacted service status\n  \
         diagnose              Run redacted local proxy diagnostics\n  \
         groups                List proxy groups and active selections\n\n\
         Options:\n  \
         -h, --help            Show this help message and exit\n  \
         --tray                Start minimized to the system tray\n  \
         --local-once          Keep existing network settings for this launch\n  \
         --data-dir=<PATH>     Use a custom data directory\n  \
         --ui <nsh|cpui>       Renderer frontend for this launch\n  \
         --page <id>           Page to open at launch\n  \
         --relaunch-wait-pid <PID>  Wait for PID to exit before starting\n  \
         --proxy-guard         Run internal system-proxy watchdog helper\n  \
         --tun-helper          Run privileged TUN helper service loop\n",
    );
    if cfg!(debug_assertions) {
        text.push_str(
            "  --dev-host            Use isolated dev data directory (debug builds)\n  \
             --watch-pipe          Exit when stdin closes (with --dev-host)\n  \
             --reload              Restore previous window visibility (with --watch-pipe)\n",
        );
    }
    text
}

pub fn parse<I, S>(args: I) -> Outcome
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut opts = Options::default();
    let mut iter = args.into_iter().skip(1);
    while let Some(raw) = iter.next() {
        let os: OsString = raw.into();
        let Some(s) = os.to_str() else {
            return Outcome::Error(format!(
                "Unknown option: {}\n\n{}",
                os.to_string_lossy(),
                usage()
            ));
        };
        match s {
            "-h" | "--help" => return Outcome::Help(usage()),
            "--tray" => opts.silent = true,
            "--login" => opts.login = true,
            "--local-once" => opts.local_once = true,
            "--proxy-guard" => opts.proxy_guard = true,
            "--tun-helper" => opts.tun_helper = true,
            "status" if opts.query.is_none() => opts.query = Some(CliQuery::Status),
            "diagnose" if opts.query.is_none() => opts.query = Some(CliQuery::Diagnose),
            "groups" if opts.query.is_none() => opts.query = Some(CliQuery::Groups),
            #[cfg(windows)]
            "--launch-proxy-guard" => opts.launch_proxy_guard = true,
            #[cfg(windows)]
            _ if s.starts_with("--relaunch-wait=") => {
                let value = &s["--relaunch-wait=".len()..];
                let Ok(pid) = value.parse::<u32>() else {
                    return Outcome::Error(format!(
                        "Invalid PID for --relaunch-wait=<PID>: {value}\n\n{}",
                        usage()
                    ));
                };
                opts.relaunch_wait = Some(pid);
            }
            "--dev-host" if cfg!(debug_assertions) => opts.dev_host = true,
            "--watch-pipe" if cfg!(debug_assertions) => opts.watch_pipe = true,
            "--reload" if cfg!(debug_assertions) => opts.reload = true,
            // Finder / LaunchServices on macOS may pass a Process Serial Number flag.
            _ if cfg!(target_os = "macos") && s.starts_with("-psn_") => {}
            "--page" => {
                let Some(value) = iter.next().map(Into::<OsString>::into) else {
                    return Outcome::Error(format!("Missing value for --page.\n\n{}", usage()));
                };
                let Some(value) = value.to_str() else {
                    return Outcome::Error(format!("Invalid value for --page.\n\n{}", usage()));
                };
                match serde_json::from_value::<crate::preferences::Page>(serde_json::Value::String(
                    value.to_owned(),
                )) {
                    Ok(page) => opts.page = Some(page),
                    Err(_) => {
                        return Outcome::Error(format!(
                            "Unknown --page value: {value}.\n\n{}",
                            usage()
                        ));
                    }
                }
            }
            "--ui" | "--relaunch-wait-pid" => {
                let flag = s.to_owned();
                let Some(value) = iter.next().map(Into::<OsString>::into) else {
                    return Outcome::Error(format!("Missing value for {flag}.\n\n{}", usage()));
                };
                let Some(value) = value.to_str() else {
                    return Outcome::Error(format!("Invalid value for {flag}.\n\n{}", usage()));
                };
                if flag == "--ui" {
                    match crate::preferences::UiBackend::from_id(value) {
                        Some(backend) => opts.ui_backend = Some(backend),
                        None => {
                            return Outcome::Error(format!(
                                "Unknown --ui value: {value} (expected nsh or cpui).\n\n{}",
                                usage()
                            ));
                        }
                    }
                } else {
                    match value.parse::<u32>() {
                        Ok(pid) => opts.relaunch_wait_pid = Some(pid),
                        Err(_) => {
                            return Outcome::Error(format!(
                                "Invalid --relaunch-wait-pid value: {value}.\n\n{}",
                                usage()
                            ));
                        }
                    }
                }
            }
            _ if s.starts_with("--page=") => {
                let value = &s["--page=".len()..];
                match serde_json::from_value::<crate::preferences::Page>(serde_json::Value::String(
                    value.to_owned(),
                )) {
                    Ok(page) => opts.page = Some(page),
                    Err(_) => {
                        return Outcome::Error(format!(
                            "Unknown --page value: {value}.\n\n{}",
                            usage()
                        ));
                    }
                }
            }
            _ if s.starts_with("--ui=") => {
                let value = &s["--ui=".len()..];
                match crate::preferences::UiBackend::from_id(value) {
                    Some(backend) => opts.ui_backend = Some(backend),
                    None => {
                        return Outcome::Error(format!(
                            "Unknown --ui value: {value} (expected nsh or cpui).\n\n{}",
                            usage()
                        ));
                    }
                }
            }
            _ if s.starts_with("--relaunch-wait-pid=") => {
                let value = &s["--relaunch-wait-pid=".len()..];
                match value.parse::<u32>() {
                    Ok(pid) => opts.relaunch_wait_pid = Some(pid),
                    Err(_) => {
                        return Outcome::Error(format!(
                            "Invalid --relaunch-wait-pid value: {value}.\n\n{}",
                            usage()
                        ));
                    }
                }
            }
            "--data-dir" => match iter.next().map(Into::into) {
                Some(path) if !path.is_empty() => {
                    opts.data_dir = Some(PathBuf::from(path));
                }
                _ => {
                    return Outcome::Error(format!(
                        "Missing path for --data-dir=<PATH>.\n\n{}",
                        usage()
                    ));
                }
            },
            _ if s.starts_with("--data-dir=") => {
                let value = &s["--data-dir=".len()..];
                if value.is_empty() {
                    return Outcome::Error(format!(
                        "Empty path for --data-dir=<PATH>.\n\n{}",
                        usage()
                    ));
                }
                opts.data_dir = Some(PathBuf::from(value));
            }
            _ => {
                return Outcome::Error(format!("Unknown option: {s}\n\n{}", usage()));
            }
        }
    }
    if !opts.dev_host {
        opts.watch_pipe = false;
        opts.reload = false;
    } else if !opts.watch_pipe {
        opts.reload = false;
    }
    Outcome::Run(opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_guard_launcher_and_worker_are_distinct() {
        for (flag, launch) in [("--launch-proxy-guard", true), ("--proxy-guard", false)] {
            assert_eq!(
                parse(["clashlite", flag, "--data-dir", "test dir"]),
                Outcome::Run(Options {
                    launch_proxy_guard: launch,
                    proxy_guard: !launch,
                    data_dir: Some("test dir".into()),
                    ..Default::default()
                })
            );
        }
    }

    #[test]
    fn start_hidden_respects_tray_preference_and_flags() {
        let Outcome::Run(login) = parse(["clashlite", "--login"]) else {
            panic!()
        };
        assert!(login.start_hidden(true));
        assert!(!login.start_hidden(false));
        assert!(Options::default().start_hidden(true));
        assert!(!Options::default().start_hidden(false));
        assert!(
            Options {
                silent: true,
                ..Default::default()
            }
            .start_hidden(false)
        );
    }

    #[test]
    fn parses_known_flags_help_and_rejects_unknown_options() {
        assert_eq!(parse(["clashlite"]), Outcome::Run(Options::default()));
        assert_eq!(
            parse(["clashlite", "--tray", "--local-once", "--data-dir=/tmp/cl"]),
            Outcome::Run(Options {
                silent: true,
                local_once: true,
                data_dir: Some(PathBuf::from("/tmp/cl")),
                ..Default::default()
            })
        );
        assert!(matches!(parse(["clashlite", "--help"]), Outcome::Help(t) if t.contains("--tray")));
        assert!(matches!(parse(["clashlite", "-h"]), Outcome::Help(_)));
        assert!(matches!(
            parse(["clashlite", "--bogus"]),
            Outcome::Error(msg) if msg.contains("--bogus") && msg.contains("Usage:")
        ));
        assert!(matches!(
            parse(["clashlite", "--data-dir="]),
            Outcome::Error(_)
        ));
    }

    #[test]
    fn parses_tun_helper_and_readonly_query_commands() {
        assert_eq!(
            parse(["clashlite", "--tun-helper"]),
            Outcome::Run(Options {
                tun_helper: true,
                ..Default::default()
            })
        );
        assert_eq!(
            parse(["clashlite", "status"]),
            Outcome::Run(Options {
                query: Some(CliQuery::Status),
                ..Default::default()
            })
        );
        assert_eq!(
            parse(["clashlite", "diagnose", "--data-dir=/tmp/d"]),
            Outcome::Run(Options {
                query: Some(CliQuery::Diagnose),
                data_dir: Some(PathBuf::from("/tmp/d")),
                ..Default::default()
            })
        );
        assert_eq!(
            parse(["clashlite", "groups"]),
            Outcome::Run(Options {
                query: Some(CliQuery::Groups),
                ..Default::default()
            })
        );
    }
}
