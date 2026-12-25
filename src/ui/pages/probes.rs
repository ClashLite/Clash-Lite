use super::*;
pub(in crate::ui) const SITES: [(&str, &str); 8] = [
    ("Apple", "www.apple.com"),
    ("Microsoft", "www.microsoft.com"),
    ("Google", "www.google.com"),
    ("GitHub", "github.com"),
    ("YouTube", "www.youtube.com"),
    ("X", "x.com"),
    ("ChatGPT", "chatgpt.com"),
    ("Gemini", "gemini.google.com"),
];
#[derive(Debug, Clone, PartialEq)]
struct Measurement {
    code: u16,
    ms: u64,
}
impl Measurement {
    fn parse(text: &str) -> Result<Self, String> {
        let none = t().probes.no_response;
        let (code, secs) = text.trim().split_once(' ').ok_or(none)?;
        let code = code
            .parse()
            .ok()
            .filter(|n| (100..600).contains(n))
            .ok_or(none)?;
        let seconds = secs
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.)
            .ok_or(none)?;
        // A zero delay in the node UI means timeout. A completed request never does.
        Ok(Self {
            code,
            ms: ((seconds * 1000.).round() as u64).max(1),
        })
    }
}

fn run_diagnosis(input: clashlite::diagnose::Input) -> Vec<clashlite::diagnose::Check> {
    #[cfg(any(windows, target_os = "linux"))]
    let input = clashlite::diagnose::Input {
        system_proxy: clashlite::network::diagnostic_proxy(input.mode, input.port),
        ..input
    };
    clashlite::diagnose::run(
        &input,
        clashlite::diagnose::listening,
        clashlite::diagnose::resolve,
        |url, port| probe(url, clashlite::ipinfo::Route::Proxy(port)).map(|m| (m.code, m.ms)),
    )
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires the active Windows system proxy port in CLASHLITE_TEST_PROXY_PORT and public connectivity"]
fn live_windows_diagnostic() {
    use clashlite::diagnose::{Input, Level};
    let port = std::env::var("CLASHLITE_TEST_PROXY_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert_ne!(port, 0);
    let input = Input {
        running: true,
        version: env!("CONCORD_VERSION").into(),
        port: Some(port),
        mode: clashlite::network::Mode::System,
        system_proxy: None,
        app_error: false,
        core_errors: 0,
    };
    let checks = run_diagnosis(input);
    let text = clashlite::diagnose::report(
        &checks,
        env!("CARGO_PKG_VERSION"),
        clashlite::subscriptions::now(),
    );
    assert!(!text.contains("127.0.0.1"));
    assert!(!text.contains("www.gstatic.com"));
    assert!(checks.iter().all(|c| c.level == Level::Pass), "{text}");
}

/// curl proxy arguments for a route: `Local` bypasses every proxy (including
/// environment variables), `Proxy` forces the local mixed port.
fn proxy_args(route: clashlite::ipinfo::Route) -> (&'static str, String) {
    match route {
        clashlite::ipinfo::Route::Local => ("*", String::new()),
        clashlite::ipinfo::Route::Proxy(port) => ("", format!("http://127.0.0.1:{port}")),
    }
}
fn probe(url: &str, route: clashlite::ipinfo::Route) -> Result<Measurement, String> {
    request(url, route, None).map(|(m, _)| m)
}
fn request(
    url: &str,
    route: clashlite::ipinfo::Route,
    media: Option<&str>,
) -> Result<(Measurement, Option<String>), String> {
    let mut curl = clashlite::subscriptions::curl()?;
    curl.arg("-q");
    if media.is_some() {
        curl.args(["--location", "--max-redirs", "3", "--proto-redir", "=https"]);
    }
    let (bypass, proxy) = proxy_args(route);
    let output = curl
        .args([
            "--silent",
            "--head",
            "--noproxy",
            bypass,
            "--proxy",
            &proxy,
            "--connect-timeout",
            "5",
            "--max-time",
            "8",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code} %{time_total}\\n%{url_effective}",
            url,
        ])
        .output()
        .map_err(|_| t().probes.no_curl)?;
    if !output.status.success() {
        return Err(if output.status.code() == Some(28) {
            t().probes.timeout
        } else {
            t().probes.connect_failed
        }
        .into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (metrics, url) = text.split_once('\n').ok_or(t().probes.no_response)?;
    Ok((
        Measurement::parse(metrics)?,
        media.and_then(|host| site_locale(host, url)),
    ))
}
fn site_locale(host: &str, raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    let domain = host.strip_prefix("www.")?;
    if url.scheme() != "https" || !matches!(url.host_str(),Some(h) if h==domain || h==host) {
        return None;
    }
    let path = url.path_segments()?.next()?;
    let region = match (domain, path.split_once('-')) {
        ("netflix.com", None) => path,
        ("netflix.com", Some((country, _))) => country,
        ("disneyplus.com", Some((_, country))) => country,
        _ => return None,
    };
    (region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| region.to_ascii_uppercase())
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Checks {
    streams: Signal<[String; 2]>,
    owner: Owner,
    result: Signal<[Option<Result<Measurement, String>>; SITES.len()]>,
    busy: Signal<[bool; SITES.len()]>,
    all: Signal<bool>,
    generation: Signal<u64>,
    diagnosis: Signal<Option<Vec<clashlite::diagnose::Check>>>,
    diagnosing: Signal<bool>,
    compat_open: Signal<bool>,
    compat_busy: Signal<bool>,
    compat_request: Signal<String>,
    compat_report: Signal<Option<(u64, String, String)>>,
    compat_error: Signal<String>,
}
impl Checks {
    pub(in crate::ui) fn new() -> Self {
        Self {
            streams: signal(Default::default()),
            owner: Owner::current(),
            result: signal(Default::default()),
            busy: signal([false; SITES.len()]),
            all: signal(false),
            generation: signal(0),
            diagnosis: signal(None),
            diagnosing: signal(false),
            compat_open: signal(false),
            compat_busy: signal(false),
            compat_request: signal(String::new()),
            compat_report: signal(None),
            compat_error: signal(String::new()),
        }
    }
    pub(in crate::ui) fn reset(self) {
        self.streams.set(Default::default());
        self.result.set(Default::default());
        self.busy.set([false; SITES.len()]);
        self.all.set(false);
        self.generation
            .set(self.generation.get_untracked().wrapping_add(1));
        self.compat_open.set(false);
        self.compat_busy.set(false);
        self.compat_request.set(String::new());
        self.compat_report.set(None);
        self.compat_error.set(String::new());
    }
    fn run_compat(self, id: u64, name: String) {
        static COMPAT_REQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        if self.compat_busy.get_untracked() {
            return;
        }
        let request = format!(
            "diag-check-{}-{}",
            std::process::id(),
            COMPAT_REQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        self.compat_request.set(request.clone());
        self.compat_busy.set(true);
        self.compat_error.set(String::new());
        session::send(Message::Feature(
            clashlite::features::common::FeatureCommand::new(
                "config_check",
                "check",
                clashlite::features::common::RequestEnvelope::new(request.clone(), None, 0),
                serde_json::json!({ "id": id, "acknowledged": [] }),
            ),
        ));
        let started = std::time::Instant::now();
        self.owner.run(|| {
            set_timeout(std::time::Duration::from_millis(80), move || {
                self.poll_compat(request, id, name, started);
            });
        });
    }
    fn poll_compat(self, request: String, id: u64, name: String, started: std::time::Instant) {
        if self.compat_request.get_untracked() != request {
            return;
        }
        if let Some(outcome) = clashlite::features::compat::check::take(&request) {
            let report = clashlite::features::compat::check::redacted_report(&outcome);
            self.compat_report.set(Some((id, name, report)));
            self.compat_busy.set(false);
            return;
        }
        if started.elapsed() >= std::time::Duration::from_secs(45) {
            self.compat_busy.set(false);
            self.compat_error.set(t().files.check_timeout.into());
            return;
        }
        self.owner.run(|| {
            set_timeout(std::time::Duration::from_millis(80), move || {
                self.poll_compat(request, id, name, started);
            });
        });
    }
    fn media(self, index: usize, host: &'static str, port: u16) {
        let mut values = self.streams.get_untracked();
        values[index] = t().probes.detecting.into();
        self.streams.set(values);
        let generation = self.generation.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(request(
                &format!("https://{host}/"),
                clashlite::ipinfo::Route::Proxy(port),
                Some(host),
            ));
        });
        run_task(self.owner, async move {
            let result = rx
                .recv()
                .await
                .unwrap_or(Err(t().probes.detect_interrupted.into()));
            if generation == self.generation.get_untracked() {
                let mut items = self.streams.get_untracked();
                items[index] = match result {
                    Ok((m, Some(locale))) if (200..300).contains(&m.code) => {
                        t().probes.reachable_region(locale)
                    }
                    Ok((m, _)) => media_status(m.code).to_string(),
                    Err(err) => err,
                };
                self.streams.set(items);
            }
        });
    }
    fn diagnose(self) {
        if self.diagnosing.get_untracked() {
            return;
        }
        self.diagnosing.set(true);
        let s = session::status();
        let since = clashlite::subscriptions::now().saturating_sub(600);
        let input = clashlite::diagnose::Input {
            running: s.phase == Phase::Running,
            version: s.version.clone(),
            port: s.http_port,
            mode: s.network,
            system_proxy: s.system_proxy.clone(),
            app_error: s.error.is_some() || s.network_error.is_some(),
            core_errors: session::core_logs()
                .iter()
                .filter(|e| e.level == clashlite::logs::Level::Error && e.time >= since)
                .count(),
        };
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let checks = run_diagnosis(input);
            let _ = tx.send_blocking(checks);
        });
        run_task(self.owner, async move {
            if let Ok(checks) = rx.recv().await {
                self.diagnosis.set(Some(checks));
            }
            self.diagnosing.set(false);
        });
    }
    pub(in crate::ui) fn summary(self, index: usize) -> (String, AdaptiveColor) {
        if self.busy.get()[index] {
            return (t().probes.testing.into(), accent());
        }
        self.result.with(|items| match &items[index] {
            None => (t().probes.untested.into(), muted()),
            Some(Err(_)) => (t().common.failed.into(), danger_color()),
            Some(Ok(m)) if m.code >= 400 => (format!("HTTP {}", m.code), danger_color()),
            Some(Ok(m)) => (format!("{} ms", m.ms), latency(m.ms)),
        })
    }
    /// Route for the eight site tiles, mirroring the home IP card: direct
    /// when both system proxy and TUN are off, local proxy otherwise.
    /// `None` while takeover is pending so tiles never fall back to direct.
    fn route(self) -> Option<clashlite::ipinfo::Route> {
        clashlite::ipinfo::Route::current(&session::status())
    }
    pub(in crate::ui) fn can_run(self) -> bool {
        self.route().is_some()
    }
    pub(in crate::ui) fn run_all(self) {
        if self.busy.get_untracked().contains(&true) || self.route().is_none() {
            return;
        }
        self.all.set(true);
        for k in 0..SITES.len() {
            self.run(k);
        }
    }
    pub(in crate::ui) fn run(self, index: usize) {
        let Some(route) = self.route() else {
            return;
        };
        let mut busy = self.busy.get_untracked();
        if busy[index] {
            return;
        }
        busy[index] = true;
        self.busy.set(busy);
        let generation = self.generation.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(probe(&format!("https://{}/", SITES[index].1), route));
        });
        run_task(self.owner, async move {
            let response = rx
                .recv()
                .await
                .unwrap_or(Err(t().probes.test_interrupted.into()));
            if generation != self.generation.get_untracked() {
                return;
            }
            let mut results = self.result.get_untracked();
            results[index] = Some(response);
            self.result.set(results);
            let mut busy = self.busy.get_untracked();
            busy[index] = false;
            self.busy.set(busy);
            if !busy.contains(&true) {
                self.all.set(false);
            }
        });
    }
}
fn site_tile_slot() -> View {
    view().flex_1().min_w(px(0.))
}

pub(in crate::ui) fn site_columns(width: usize) -> usize {
    // 8 probe targets divide evenly into 1, 2, or 4 columns; skipping 3 avoids
    // leaving an empty trailing slot on the last row, while staying clear of the
    // 860px auto-collapse band (~630px <-> ~753px).
    if width >= 1020 {
        4
    } else if width >= 480 {
        2
    } else {
        1
    }
}
pub(in crate::ui) fn tests(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let checks = i.checks;
    let busy = checks.busy.get();
    let results = checks.result.get();
    let ready = checks.can_run();
    let p = &t().probes;
    let columns = i.probe_cols.get();
    let mut tiles = Vec::new();
    for (index, (name, host)) in SITES.iter().enumerate() {
        let (label, color) = if busy[index] {
            (p.testing.to_string(), accent())
        } else {
            match &results[index] {
                None => (p.untested.into(), muted()),
                Some(Err(e)) => (e.clone(), latency(0)),
                Some(Ok(m)) => (format!("HTTP {}   ·   {} ms", m.code, m.ms), latency(m.ms)),
            }
        };
        tiles.push(
            site_tile_slot()
                .test_id(&format!("site-tile-{index}"))
                .p_3()
                .gap_2()
                .rounded(px(SUBCARD_RADIUS))
                .bg(surface_alt())
                .border_1()
                .border_color(edge())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(icons::mark(i, "", "", host, 28.))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    text(*name)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(TEXT_TITLE))
                                        .number_of_lines(1),
                                )
                                .child(
                                    text(*host)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(muted())
                                        .number_of_lines(1),
                                ),
                        )
                        .child(task_action(p.test, ready, busy[index], false, move || {
                            checks.run(index)
                        })),
                )
                .child(view().flex_row().child(status_badge(
                    label,
                    color,
                    busy[index] || results[index].is_some(),
                ))),
        );
    }
    let mut grid = view().gap_3();
    let mut tiles = tiles.into_iter();
    while tiles.len() > 0 {
        let mut row = view().flex_row().gap_3();
        let mut placed = 0;
        for tile in tiles.by_ref().take(columns) {
            row = row.child(tile);
            placed += 1;
        }
        for _ in placed..columns {
            row = row.child(site_tile_slot());
        }
        grid = grid.child(row);
    }
    let sites = view()
        .gap_3()
        .child(section_header(
            p.sites,
            None,
            Some(
                task_action(
                    p.test_all,
                    ready && !busy.contains(&true),
                    checks.all.get() && busy.contains(&true),
                    true,
                    move || checks.run_all(),
                )
                .into_element(),
            ),
        ))
        .when(!ready, |v| v.child(empty(page, p.not_ready)))
        .child(grid);
    let groups = session::groups().unwrap_or_default();
    let choice = i.speed_group.get();
    let eligible: Vec<_> = groups
        .groups
        .iter()
        .filter(|g| !g.members.is_empty() && g.shown(s.mode))
        .collect();
    let current = eligible
        .iter()
        .find(|g| g.name == choice)
        .or_else(|| eligible.first());
    let mut rows = view().gap_3().child(section_header(
        p.speed_title,
        Some(p.speed_hint.into()),
        None,
    ));
    if let Some(group) = current {
        let mut buttons = view().flex_row().flex_wrap().items_center().gap_2().child(
            dropdown({
                let name = group.name.clone();
                move || name.clone()
            })
            .items(
                eligible
                    .iter()
                    .map(|g| nsh_base::SelectItem::new(g.name.clone(), g.name.clone()))
                    .collect::<Vec<_>>(),
            )
            .value(Some(SharedString::from(group.name.clone())))
            .on_change(move |v: &Option<SharedString>| {
                if let Some(name) = v {
                    i.speed_group.set(name.to_string())
                }
            })
            .disabled(s.bandwidth.running)
            .min_w(px(180.))
            .max_w(px(300.))
            .flex_1(),
        );
        for (label, auto) in [(p.speed_only, false), (p.speed_select, true)] {
            if auto && !group.selectable() {
                continue;
            }
            let name = group.name.clone();
            let enabled = s.phase == Phase::Running && !s.testing();
            let press = move || session::send(Message::Bandwidth(Some((name.clone(), auto))));
            buttons = buttons.child(task_action(
                label,
                enabled,
                s.bandwidth.running && s.bandwidth_auto == auto,
                auto,
                press,
            ));
        }
        rows = rows.child(buttons);
        if s.delay_group.is_some() {
            rows = rows.child(subtle(p.delay_running));
        }
    } else {
        rows = rows.child(subtle(p.no_groups));
    }
    rows = rows.when(
        s.bandwidth.running && !s.bandwidth.message.is_empty(),
        |v| v.child(subtle(s.bandwidth.message.clone())),
    );
    if s.bandwidth.running {
        rows = rows.child(danger_action(t().common.stop, true, || {
            session::send(Message::Bandwidth(None))
        }));
    }
    let mut rates: Vec<_> = s.bandwidth.rates.iter().collect();
    rates.sort_by_key(|(_, rate)| std::cmp::Reverse(**rate));
    for (name, rate) in rates {
        rows = rows.child(info_row(
            name.clone(),
            clashlite::bandwidth::speed(*rate),
            true,
        ));
    }
    let mut diagnostics = view()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(title(p.privacy_title))
        .child(
            text(p.scope)
                .w_full()
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
        .child(view().flex_row().child(action(p.webrtc, true, move || {
            if !open_diagnostics() {
                i.notify(t().probes.webrtc_failed);
            }
        })));
    for (index, (name, host)) in [
        ("Netflix", "www.netflix.com"),
        ("Disney+", "www.disneyplus.com"),
    ]
    .into_iter()
    .enumerate()
    {
        let result = &checks.streams.get()[index];
        diagnostics = diagnostics.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(text(name))
                .child(view().flex_1())
                .child(subtle(if result.is_empty() {
                    p.unverified
                } else {
                    result.as_str()
                }))
                .child(action(
                    p.detect,
                    ready && result != p.detecting,
                    move || {
                        if let Some(port) = session::status().http_port {
                            checks.media(index, host, port)
                        }
                    },
                ))
                .child(action(p.open_site, true, move || {
                    commands::open_url(&format!("https://{host}/"))
                })),
        );
    }
    diagnostics = diagnostics.child(
        text(p.media_hint)
            .w_full()
            .text_size(px(TEXT_SMALL))
            .text_color(muted()),
    );
    let local = card(
        view()
            .gap_3()
            .child(section_header(
                p.local_title,
                Some(p.local_hint.into()),
                None,
            ))
            .child(info_row(
                p.yaml,
                if s.yaml.is_empty() {
                    p.unselected
                } else {
                    p.selected
                },
                true,
            ))
            .child(info_row(p.service_status, commands::phase_label(&s), true))
            .child(info_row(
                p.traffic,
                if s.rate.is_some() {
                    p.received
                } else {
                    p.waiting
                },
                true,
            )),
    );
    let shown = i.test_view.get();
    let tabs = view().flex_row().child(sliding_segmented(
        "probes-tabs",
        [p.tab_sites, p.tab_speed, p.tab_diagnose]
            .into_iter()
            .enumerate()
            .map(|(k, label)| {
                SegmentSpec::new(label, k == shown, true, move || {
                    animate_next(false);
                    i.test_view.set(k)
                })
            })
            .collect(),
    ));
    let body = match shown {
        1 => card(rows).into_element(),
        2 => view()
            .gap_4()
            .child(local)
            .child(diagnosis(i))
            .into_element(),
        _ => view()
            .gap_4()
            .child(card(sites))
            .child(card(diagnostics))
            .into_element(),
    };
    view().gap_4().child(tabs).child(body)
}
fn media_status(code: u16) -> &'static str {
    let p = &t().probes;
    match code {
        200..=299 => p.reachable,
        300..=399 => p.redirected,
        403 => p.forbidden,
        451 => p.restricted,
        _ => p.unverified,
    }
}
#[test]
fn reachability_does_not_assert_playback() {
    assert_eq!(
        site_locale("www.netflix.com", "https://www.netflix.com/jp-en/").as_deref(),
        Some("JP")
    );
    assert_eq!(
        site_locale("www.disneyplus.com", "https://www.disneyplus.com/en-gb").as_deref(),
        Some("GB")
    );
    assert_eq!(
        site_locale("www.netflix.com", "https://example.test/us/"),
        None
    );
    let p = &t().probes;
    assert_eq!(media_status(200), p.reachable);
    assert_eq!(media_status(403), p.forbidden);
    assert_eq!(media_status(500), p.unverified);
}
fn open_diagnostics() -> bool {
    let dir = session::data_dir();
    let Ok(mut tmp) = tempfile::NamedTempFile::new_in(&dir) else {
        return false;
    };
    use std::io::Write;
    let path = dir.join("webrtc-check.html");
    if tmp
        .write_all(include_bytes!("../../../assets/webrtc-check.html"))
        .is_err()
        || tmp.persist(&path).is_err()
    {
        return false;
    }
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener).arg(path).spawn().is_ok()
}
#[test]
fn route_args_match_verge_switch_semantics() {
    assert_eq!(
        proxy_args(clashlite::ipinfo::Route::Local),
        ("*", String::new())
    );
    assert_eq!(
        proxy_args(clashlite::ipinfo::Route::Proxy(7890)),
        ("", "http://127.0.0.1:7890".to_string())
    );
}
#[test]
fn http_latency() {
    let m = Measurement::parse("200 0.328").unwrap();
    assert_eq!(m.ms, 328);
    assert!(Measurement::parse("000 1").is_err());
}

/// Compact environment row showing platform, core version, and an optional
/// toggle to inspect the active configuration's redacted compatibility report.
fn capability_line(i: Inputs, status: &clashlite::service::Status) -> impl IntoElement {
    let c = i.checks;
    let d = &t().diagnose;
    let active = status
        .library
        .cards
        .iter()
        .find(|card| card.active)
        .map(|card| (card.id, card.name.clone()));
    let open = c.compat_open.get();
    let busy = c.compat_busy.get();
    let report = c.compat_report.get();
    let error = c.compat_error.get();
    view()
        .flex_col()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(d.capabilities)
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted()),
                        )
                        .child(
                            text(d.capability_line(
                                clashlite::features::compat::check::host_platform(),
                                &status.version,
                            ))
                            .text_size(px(TEXT_SMALL))
                            .text_color(ink()),
                        ),
                )
                .when_some(active.clone(), |v, (id, name)| {
                    v.child(compact(
                        if open {
                            d.compat_details_hide
                        } else {
                            d.compat_details_show
                        },
                        true,
                        move || {
                            let next = !c.compat_open.get_untracked();
                            c.compat_open.set(next);
                            if next
                                && !c
                                    .compat_report
                                    .get_untracked()
                                    .is_some_and(|(rid, _, _)| rid == id)
                            {
                                c.run_compat(id, name.clone());
                            }
                        },
                    ))
                }),
        )
        .when(open && active.is_some(), |v| {
            let (id, name) = active.unwrap();
            let matched = report.filter(|(rid, _, _)| *rid == id);
            v.child(
                view()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(surface_alt())
                    .border_1()
                    .border_color(edge())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                text(d.compat_details_title(&name))
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink()),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .when_some(matched.clone(), |row, (_, _, text_out)| {
                                        row.child(compact(t().files.check_copy, true, move || {
                                            let payload = text_out.clone();
                                            run_task(i.owner, async move {
                                                let written =
                                                    nsh_core::element::set_clipboard_text(payload)
                                                        .await;
                                                i.notify(
                                                    if matches!(
                                                        written,
                                                        nsh_core::element::ClipboardWrite::Failed
                                                    ) {
                                                        t().files.check_copy_failed
                                                    } else {
                                                        t().files.check_copied
                                                    },
                                                );
                                            });
                                        }))
                                    })
                                    .child(compact(
                                        if busy {
                                            t().files.check_running
                                        } else {
                                            d.compat_details_refresh
                                        },
                                        !busy,
                                        move || c.run_compat(id, name.clone()),
                                    )),
                            ),
                    )
                    .when(busy, |box_v| box_v.child(subtle(t().files.check_running)))
                    .when(!busy && !error.is_empty(), |box_v| {
                        box_v.child(warning(error.clone()))
                    })
                    .when_some(
                        (!busy).then_some(matched).flatten(),
                        |box_v, (_, _, report_text)| {
                            box_v.child(
                                scroll().max_h(px(220.)).w_full().child(
                                    text(report_text)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(muted()),
                                ),
                            )
                        },
                    ),
            )
        })
}

fn diagnosis(i: Inputs) -> impl IntoElement {
    use clashlite::diagnose::Level;
    use clashlite::service::RepairBlock;
    let c = i.checks;
    let d = &t().diagnose;
    let busy = c.diagnosing.get();
    let result = c.diagnosis.get();
    let status = session::status();
    let plan = commands::repair_plan(&status);
    let mut body = view()
        .gap_3()
        .child(section_header(
            d.title,
            Some(d.hint.into()),
            Some(
                view()
                    .flex_row()
                    .gap_2()
                    .when_some(result.clone(), |v, checks| {
                        v.child(compact(d.copy, true, move || {
                            let text = clashlite::diagnose::report(
                                &checks,
                                env!("CARGO_PKG_VERSION"),
                                clashlite::subscriptions::now(),
                            );
                            run_task(i.owner, async move {
                                let result = nsh_core::element::set_clipboard_text(text).await;
                                i.notify(
                                    if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                                        t().files.copy_failed
                                    } else {
                                        t().diagnose.copied
                                    },
                                );
                            });
                        }))
                    })
                    .child(action(
                        d.repair,
                        !busy && plan.blocked.is_none(),
                        move || i.confirm_repair.set(true),
                    ))
                    .child(primary_action(
                        if busy { d.running } else { d.run },
                        !busy,
                        move || c.diagnose(),
                    ))
                    .into_element(),
            ),
        ))
        // Nothing to repair is stated beside the button instead of failing after the fact.
        .when_some(plan.blocked, |v, block| {
            let reason = match block {
                RepairBlock::NoConfig => d.repair_blocked_config,
                RepairBlock::NoKernel => d.repair_blocked_kernel,
            };
            v.child(subtle(reason))
        })
        // What this client can run, as one line. The table describes support, not a test.
        .child(capability_line(i, &status))
        .when(i.confirm_repair.get(), |v| {
            v.child(
                view()
                    .gap_2()
                    .p_3()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(surface_alt())
                    .border_1()
                    .border_color(edge())
                    .child(text(d.repair_confirm).text_color(ink()))
                    .child(
                        view()
                            .flex_col()
                            .gap_1()
                            .child(subtle(if plan.dns {
                                d.repair_line_dns
                            } else {
                                d.repair_line_dns_default
                            }))
                            .child(subtle(if plan.proxy {
                                d.repair_line_proxy
                            } else {
                                d.repair_line_proxy_off
                            }))
                            .child(subtle(if plan.restart {
                                d.repair_line_restart
                            } else {
                                d.repair_line_start
                            })),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .justify_end()
                            .child(action(t().common.cancel, true, move || {
                                i.confirm_repair.set(false)
                            }))
                            .child(danger_action(d.repair_action, true, move || {
                                i.confirm_repair.set(false);
                                session::send(Message::QuickRepair);
                            })),
                    ),
            )
        })
        // Only a run that stopped halfway keeps a visible record.
        .when_some(
            status.repair.as_ref().filter(|report| report.failed()),
            |v, report| {
                v.child(
                    view()
                        .gap_2()
                        .child(
                            text(d.repair_result_failed)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(warn_color()),
                        )
                        .children(report.steps.iter().map(|step| {
                            let failed = step.result.is_err();
                            let (label, color) = if failed {
                                (d.fail, danger_color())
                            } else {
                                (d.pass, mint())
                            };
                            view()
                                .flex_row()
                                .items_start()
                                .gap_3()
                                .child(status_badge(label.into(), color, true))
                                .child(
                                    view()
                                        .flex_1()
                                        .child(text(step.step.label()))
                                        .when_some(step.result.as_ref().err(), |v, e| {
                                            v.child(subtle(e.clone()))
                                        }),
                                )
                        })),
                )
            },
        );
    for check in result.unwrap_or_default() {
        let (label, color) = match check.level {
            Level::Pass => (d.pass, mint()),
            Level::Warn => (d.warn, warn_color()),
            Level::Fail => (d.fail, danger_color()),
        };
        body = body.child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(status_badge(label.into(), color, true))
                .child(
                    view()
                        .flex_1()
                        .child(text(check.name).font_weight(FontWeight::SEMIBOLD))
                        .child(subtle(check.detail)),
                ),
        );
    }
    card(body)
}
