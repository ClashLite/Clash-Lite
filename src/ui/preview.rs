//! Synthetic desktop surface. Never mount App: it owns the tray, shortcuts,
//! service event loop and other integration with the user's desktop.
use super::*;
use crate::nsh_platform;
use clashlite::{core, i18n, network, proxy, service, subscriptions, traffic};
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug)]
struct Options {
    page: Page,
    width: i32,
    dark: bool,
    language: String,
    fixture: String,
    duration: u64,
    settings_tab: usize,
    state: String,
    scroll_bottom: bool,
}

pub(crate) fn enabled() -> bool {
    OPTIONS.get().is_some()
}

pub(crate) fn scroll_bottom() -> bool {
    OPTIONS.get().is_some_and(|o| o.scroll_bottom)
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self {
            page: Page::Home,
            width: 1100,
            dark: false,
            language: "zh-CN".into(),
            fixture: "normal".into(),
            duration: 15000,
            settings_tab: 0,
            state: String::new(),
            scroll_bottom: false,
        };
        while let Some(key) = args.next() {
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {key}"))?;
            match key.as_str() {
                "--page" => {
                    options.page =
                        serde_json::from_value(value.into()).map_err(|e| e.to_string())?
                }
                "--width" => {
                    options.width = value
                        .parse()
                        .ok()
                        .filter(|v| (640..=2560).contains(v))
                        .ok_or("width must be 640..2560")?
                }
                "--theme" if matches!(value.as_str(), "light" | "dark") => {
                    options.dark = value == "dark"
                }
                "--language" if i18n::Language::fixed(&value).tag().is_some() => {
                    options.language = value
                }
                "--fixture"
                    if matches!(
                        value.as_str(),
                        "normal" | "large" | "empty" | "long-text" | "loading" | "error" | "dialog"
                    ) =>
                {
                    options.fixture = value
                }
                "--state"
                    if matches!(
                        value.as_str(),
                        "dns-follow"
                            | "dns-secure"
                            | "dns-modified"
                            | "policy-structured"
                            | "policy-batch"
                            | "policy-error"
                            | "filter-modal"
                            | "network-edit"
                            | "groups-list"
                    ) =>
                {
                    options.state = value
                }
                "--scroll-bottom" => {
                    options.scroll_bottom = value == "true";
                }
                "--settings-tab" => {
                    options.settings_tab = value
                        .parse()
                        .ok()
                        .filter(|v| (0..=5).contains(v))
                        .ok_or("settings tab must be 0..5")?;
                }
                "--duration-ms" => {
                    options.duration = value
                        .parse()
                        .ok()
                        .filter(|v| (100..=60000).contains(v))
                        .ok_or("duration must be 100..60000 ms")?;
                }
                _ => return Err(format!("invalid preview option {key} {value}")),
            }
        }
        Ok(options)
    }
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

fn fixture(dir: &Path, options: &Options) -> Result<service::Status, String> {
    let mut state = service::Status::default();
    state.prefs.dark = Some(options.dark);
    state.prefs.page = options.page;
    state.prefs.language = i18n::Language::fixed(&options.language);
    state.available = true;
    state.phase = Phase::Idle;
    match options.fixture.as_str() {
        "empty" => return Ok(state),
        "error" => {
            state.error = Some("demo.yaml: invalid proxy group".into());
            return Ok(state);
        }
        "loading" => {
            state.phase = Phase::Starting;
            return Ok(state);
        }
        "dialog" => {
            state.update_prompt = true;
            state.update = Box::new(clashlite::updater::State::Checking);
        }
        _ => {}
    }
    let cities = ["Hong Kong", "Tokyo", "Singapore", "Los Angeles", "London"];
    let count = if options.fixture == "large" {
        1000
    } else {
        cities.len()
    };
    let suffix = if options.fixture == "long-text" {
        " · International Transit".repeat(5)
    } else {
        String::new()
    };
    let names: Vec<_> = (0..count)
        .map(|n| format!("{} {:02}{suffix}", cities[n % cities.len()], n + 1))
        .collect();
    let proxies: Vec<_> = names
        .iter()
        .map(|name| {
            serde_json::json!({
                "name":name,"type":"socks5","server":"127.0.0.1","port":9
            })
        })
        .collect();
    let path = dir.join("demo.yaml");
    let profile = serde_json::json!({
        "proxies":proxies, "proxy-groups":[{"name":"PROXY","type":"select","proxies":names}],
        "rules":["DOMAIN,example.org,DIRECT","MATCH,PROXY"]
    });
    std::fs::write(&path, profile.to_string()).map_err(|e| e.to_string())?;
    state.phase = Phase::Running;
    state.started_at = subscriptions::now().saturating_sub(180);
    state.yaml = "demo.yaml".into();
    state.network = network::Mode::System;
    state.http_port = Some(17890);
    state.endpoint = "HTTP 127.0.0.1:17890".into();
    state.version = env!("CONCORD_VERSION").into();
    state.library.cards.push(
        serde_json::from_value(serde_json::json!({
            "id":1,"name":format!("demo{suffix}.yaml"),"origin":"demo.yaml","remote":false,
            "active":true,"updated":state.started_at,"nodes":count,"local":path
        }))
        .map_err(|e| e.to_string())?,
    );
    if options.page == Page::Files {
        let now = subscriptions::now();
        let gib = 1024_u64 * 1024 * 1024;
        let long_name = if options.fixture == "long-text" {
            "Pacific Cloud · International Premium Network Extended Backup Line"
        } else {
            "Pacific Cloud"
        };
        let cards = match options.state.as_str() {
            "single" => vec![serde_json::json!({
                "id": 1, "name": "Alpine Network", "origin": "https://example.invalid/alpine",
                "remote": true, "active": true, "updated": now.saturating_sub(36 * 60),
                "nodes": 48, "interval": 1440, "local": path,
                "usage": { "upload": 45 * gib, "download": 80 * gib, "total": 512 * gib, "expire": now + 90 * 86_400 }
            })],
            "no-quota" => vec![
                serde_json::json!({
                    "id": 1, "name": "Alpine Network", "origin": "https://example.invalid/alpine",
                    "remote": true, "active": true, "updated": now.saturating_sub(36 * 60),
                    "nodes": 48, "interval": 1440, "local": path,
                    "usage": { "upload": 45 * gib, "download": 80 * gib, "total": 512 * gib, "expire": now + 90 * 86_400 }
                }),
                serde_json::json!({
                    "id": 2, "name": "Merged Backup", "origin": "merged.yaml",
                    "remote": false, "active": false, "updated": now.saturating_sub(12 * 60),
                    "nodes": 144, "local": path
                }),
            ],
            _ => vec![
                serde_json::json!({
                    "id": 1, "name": "Alpine Network", "origin": "https://example.invalid/alpine",
                    "remote": true, "active": true, "updated": now.saturating_sub(36 * 60),
                    "nodes": 48, "interval": 1440, "local": path,
                    "usage": { "upload": 45 * gib, "download": 80 * gib, "total": 512 * gib, "expire": now + 90 * 86_400 }
                }),
                serde_json::json!({
                    "id": 2, "name": long_name, "origin": "https://example.invalid/pacific",
                    "remote": true, "active": false, "updated": now.saturating_sub(42 * 60),
                    "nodes": 96, "local": path,
                    "usage": { "upload": 48 * gib, "download": 90 * gib, "total": 200 * gib, "expire": now + 123 * 86_400 }
                }),
            ],
        };
        state.library.cards = cards
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        if options.state == "updating" {
            state.library.busy = true;
            state.library.refreshing = Some(2);
        }
    }
    state.samples = std::sync::Arc::new(
        (0..61)
            .map(|n| (200 + n * 377 % 6200, 80 + n * 113 % 2200))
            .collect(),
    );
    state.rate = state
        .samples
        .back()
        .map(|&(down, up)| core::Rate { down, up });
    if options.page == Page::Settings && options.state == "dns-follow" {
        state.dns = clashlite::dns::Settings::default();
    } else if options.page == Page::Settings && options.state == "dns-secure" {
        state.prefs.secure_dns = true;
        state.dns = clashlite::dns::Settings::default();
    } else if options.page == Page::Settings {
        state.bypass = vec![
            "*.corp.example".into(),
            "192.168.*".into(),
            "printer.local".into(),
        ];
        state.dns = clashlite::dns::Settings {
            custom: true,
            explicit_mode: false,
            nameserver: vec![
                "https://1.1.1.1/dns-query".into(),
                "tls://1.0.0.1:853".into(),
            ],
            fallback: vec!["223.5.5.5".into()],
            policy: vec![
                ("+.corp.example".into(), vec!["192.0.2.1".into()]),
                (
                    "geosite:cn".into(),
                    vec!["223.5.5.5".into(), "119.29.29.29".into()],
                ),
            ],
            fake_ip: true,
            fake_ip_filter: Vec::new(),
            advanced: None,
        };
    }
    state.traffic = std::sync::Arc::new(traffic::Summary {
        today: (4_000_000_000, 1_720_000_000),
        month: (12_700_000_000, 4_060_000_000),
        days: vec![],
    });
    Ok(state)
}

#[component]
fn PreviewWindow() -> impl IntoElement {
    let options = OPTIONS.get().expect("preview initialized");
    set_color_scheme(appearance(Some(options.dark)));
    let mut attrs = main_window_attributes();
    attrs.min_size = Some(None);
    attrs.focusable = Some(false);
    attrs.activate = Some(false);
    attrs.close_on_press = Some(true);
    window()
        .id("clash-lite-preview")
        .default_size(nsh_core::Size::new(px(options.width as f32), px(720.)))
        .title("Clash Lite Preview")
        .restore_bounds(false)
        .attributes(attrs)
        .content(move || {
            register_bundled_fonts();
            set_timeout(
                std::time::Duration::from_millis(options.duration),
                desktop::quit,
            );
            let mut inputs = Inputs::new();
            inputs.settings_tab.set(options.settings_tab);
            match options.state.as_str() {
                "dns-modified" => {
                    inputs.dns_mode_draft.set(Some(2));
                    inputs
                        .dns_main
                        .set("223.5.5.5\n119.29.29.29\nhttps://dns.example/dns-query".into());
                }
                "policy-structured" | "policy-batch" | "policy-error" => {
                    *inputs.dns_policy_rows.get().borrow_mut() = vec![
                        ("+.corp.example".into(), "192.0.2.1".into()),
                        ("geosite:cn".into(), "223.5.5.5, 119.29.29.29".into()),
                    ];
                    inputs
                        .dns_policy_batch
                        .set(options.state != "policy-structured");
                    if options.state == "policy-error" {
                        inputs
                            .dns_policy
                            .set("+.corp.example=192.0.2.1\nbad entry here".into());
                        let err = clashlite::dns::parse_policy("bad entry here")
                            .unwrap_err()
                            .to_owned();
                        inputs.dns_policy_error.set(format!("2 · {err}"));
                    } else {
                        inputs.dns_policy.set(
                            "+.corp.example=192.0.2.1\ngeosite:cn=223.5.5.5, 119.29.29.29".into(),
                        );
                    }
                    inputs.dns_policy_modal.set(true);
                }
                "filter-modal" => {
                    inputs
                        .dns_filter_draft
                        .set(clashlite::dns::FAKE_IP_FILTER.join("\n"));
                    inputs.dns_filter_modal.set(true);
                }
                "groups-list" => {
                    inputs.node_list_view.set(true);
                }
                "network-edit" => {
                    inputs.bypass.set(format!(
                        "{}\nproxy.example.com",
                        inputs.bypass.get_untracked()
                    ));
                    inputs.port_custom_draft.set(Some(true));
                    inputs.port.set("7891".into());
                }
                _ => {}
            }
            inputs.ip.fetch = |_| {
                Ok(clashlite::ipinfo::IpInfo {
                    ip: "203.0.113.4".parse().unwrap(),
                    city: "Shanghai".into(),
                    country: "CN".into(),
                    map_point: None,
                    hosting: None,
                    mobile: false,
                    risk: None,
                })
            };
            view()
                .flex_1()
                .pointer_events(PointerEvents::None)
                .child(shell(
                    signal(true),
                    inputs.page,
                    signal(0),
                    signal((options.width as f32) < NARROW_WINDOW),
                    inputs,
                ))
        })
}

pub(crate) fn run() -> Result<(), String> {
    let options = Options::parse(std::env::args().skip(2))?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let state = fixture(dir.path(), &options)?;
    i18n::apply(state.prefs.language, []);
    session::install(dir.path().to_owned(), true, true);
    // A disconnected sender drops commands without queuing or dispatching them.
    session::bind_commands(std::sync::mpsc::channel().0);
    let populated = !state.yaml.is_empty();
    session::note_status(state);
    if populated && options.page == Page::Logs {
        use clashlite::logs::{Entry, Level};
        let count = if options.fixture == "large" { 1000 } else { 32 };
        let suffix = if options.fixture == "long-text" {
            " via International Transit".repeat(8)
        } else {
            String::new()
        };
        session::note_core_logs(
            (0..count)
                .map(|n| Entry {
                    time: 1_700_000_000 + n,
                    level: match n % 8 {
                        0 => Level::Error,
                        4 => Level::Warning,
                        _ => Level::Info,
                    },
                    text: format!("[TCP] demo-{}.example.test:443 → Tokyo{suffix}", n / 2),
                })
                .collect(),
        );
    }
    if populated {
        let path = dir.path().join("demo.yaml");
        let mut snapshot = proxy::read_profile(&path, false)?;
        for (index, node) in snapshot.nodes.values_mut().enumerate() {
            node.delay = Some(24 + (index as u64 * 37) % 210);
        }
        if let Some(group) = snapshot.groups.first_mut() {
            group.now = group.members[0].clone();
        }
        session::note_groups(Ok(snapshot));
        session::note_groups(proxy::read_profile(&path, true));
    }
    #[cfg(windows)]
    let assets = windows_asset_dir();
    let app = nsh_platform::AppOptions {
        #[cfg(windows)]
        asset_base: assets.clone().map(nsh_platform::AssetBase::Directory),
        title: "Clash Lite Preview".into(),
        app_id: format!("app.clashlite.preview.p{}", std::process::id()),
        size: (options.width, 720),
        ..Default::default()
    };
    OPTIONS.set(options).expect("one preview per process");
    #[cfg(windows)]
    nsh_platform::set_ui_sets(vec![desktop_widget_registry(assets.as_deref())]);
    #[cfg(not(windows))]
    nsh_platform::set_ui_sets(vec![widget_registry()]);
    #[cfg(target_os = "linux")]
    clashlite::platform::hint_ui_text();
    let _ = nsh_platform::run_app(
        nsh_platform::AppSource::Rust(nsh_platform::Root::of::<PreviewWindow>()),
        app,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(s: &str) -> Result<Options, String> {
        Options::parse(s.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn refuses_client_arguments_and_invalid_preview_inputs() {
        for s in [
            "--data-dir /",
            "--page Other",
            "--width 0",
            "--fixture real",
            "--theme system",
            "--duration-ms 0",
            "--language bogus",
            "--state bogus",
            "--page",
        ] {
            assert!(options(s).is_err(), "{s}");
        }
    }

    #[test]
    fn demo_profiles_have_expected_sizes_and_loopback_only_endpoints() {
        for (kind, count) in [("normal", 5), ("long-text", 5), ("large", 1000)] {
            let tmp = tempfile::tempdir().unwrap();
            let cfg = options(&format!(
                "--page Proxy --width 640 --theme dark --language en --fixture {kind}"
            ))
            .unwrap();
            let state = fixture(tmp.path(), &cfg).unwrap();
            assert_eq!(state.prefs.dark, Some(true));
            assert_eq!(state.prefs.page, Page::Proxy);
            let file = tmp.path().join("demo.yaml");
            let snapshot = proxy::read_profile(&file, false).unwrap();
            assert_eq!(snapshot.groups[0].members.len(), count);
            assert_eq!(
                snapshot.groups[0].members[0].len() > 60,
                kind == "long-text"
            );
            let doc: serde_json::Value =
                serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            assert!(
                doc["proxies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|p| p["server"] == "127.0.0.1" && p["port"] == 9)
            );
        }
    }

    #[test]
    fn settings_states_select_dns_fixture_modes() {
        let dir = tempfile::tempdir().unwrap();
        let follow = options("--page Settings --state dns-follow").unwrap();
        let state = fixture(dir.path(), &follow).unwrap();
        assert!(!state.dns.custom && !state.prefs.secure_dns);
        let secure = options("--page Settings --state dns-secure").unwrap();
        let state = fixture(dir.path(), &secure).unwrap();
        assert!(!state.dns.custom && state.prefs.secure_dns);
        let custom = options("--page Settings --state dns-modified --scroll-bottom true").unwrap();
        assert!(custom.scroll_bottom);
        let state = fixture(dir.path(), &custom).unwrap();
        assert!(state.dns.custom);
        assert_eq!(state.dns.nameserver.len(), 2);
    }

    #[test]
    fn populated_fixture_is_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = options("--page Home --width 640 --fixture normal").unwrap();
        let state = fixture(dir.path(), &cfg).unwrap();
        assert_eq!(state.samples.len(), 61);
        let (down, up) = state.samples.back().copied().unwrap();
        assert_eq!(
            (
                state.rate.as_ref().map(|r| r.down),
                state.rate.map(|r| r.up)
            ),
            (Some(down), Some(up))
        );
        assert_eq!(state.traffic.today, (4_000_000_000, 1_720_000_000));
        assert_eq!(state.http_port, Some(17890));
        assert_eq!(state.endpoint, "HTTP 127.0.0.1:17890");
        assert!(state.error.is_none() && state.phase == Phase::Running);
        assert_eq!(state.library.cards[0].name, "demo.yaml");
    }

    #[test]
    fn transient_fixtures_are_distinct() {
        for name in ["empty", "loading", "error", "dialog"] {
            let dir = tempfile::tempdir().unwrap();
            let s = fixture(dir.path(), &options(&format!("--fixture {name}")).unwrap()).unwrap();
            assert_eq!(s.phase == Phase::Starting, name == "loading");
            assert_eq!(s.error.is_some(), name == "error");
            assert_eq!(s.update_prompt, name == "dialog");
            assert_eq!(s.library.cards.is_empty(), name != "dialog");
        }
    }
}
