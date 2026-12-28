use super::*;
use crate::ui::icons::{ICON_ARROW_UP_RIGHT as ICON_EXTERNAL_UP, ICON_CHEVRON};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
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
    let env_proxy = clashlite::network::diagnostic_env_proxy(
        input.port.filter(|_| input.running),
        clashlite::diagnose::listening,
    );
    #[cfg(any(windows, target_os = "linux"))]
    let input = clashlite::diagnose::Input {
        system_proxy: clashlite::network::diagnostic_proxy(input.mode, input.port),
        env_proxy,
        ..input
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let input = clashlite::diagnose::Input { env_proxy, ..input };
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
        version: clashlite::CONCORD_VERSION.into(),
        port: Some(port),
        mode: clashlite::network::Mode::System,
        system_proxy: None,
        env_proxy: clashlite::diagnose::EnvProxyState::None,
        app_error: false,
        core_errors: 0,
    };
    let checks = run_diagnosis(input);
    let text = clashlite::diagnose::report(
        &checks,
        clashlite::DISPLAY_VERSION,
        clashlite::subscriptions::now(),
    );
    assert!(!text.contains("127.0.0.1"));
    assert!(!text.contains("www.gstatic.com"));
    assert!(checks.iter().all(|c| c.level == Level::Pass), "{text}");
}

/// curl proxy arguments for a route: `Local` bypasses every proxy (including
/// environment variables), `Proxy` forces the local mixed port.
#[cfg(any(not(target_os = "android"), test))]
fn proxy_args(route: clashlite::ipinfo::Route) -> (&'static str, String) {
    match route {
        clashlite::ipinfo::Route::Local => ("*", String::new()),
        clashlite::ipinfo::Route::Proxy(port) => ("", format!("http://127.0.0.1:{port}")),
    }
}
fn probe(url: &str, route: clashlite::ipinfo::Route) -> Result<Measurement, String> {
    request(url, route, None, &AtomicBool::new(false)).map(|(m, _)| m)
}
#[cfg(target_os = "android")]
fn request(
    url: &str,
    route: clashlite::ipinfo::Route,
    media: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(Measurement, Option<String>), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(t().probes.test_interrupted.into());
    }
    let port = match route {
        clashlite::ipinfo::Route::Local => None,
        clashlite::ipinfo::Route::Proxy(port) => Some(port),
    };
    let metrics = clashlite::platform::android::probe_http(url, port, media.is_some(), 0, cancel)?;
    let (text, effective) = metrics.split_once('\n').ok_or(t().probes.no_response)?;
    Ok((
        Measurement::parse(text)?,
        media.and_then(|host| site_locale(host, effective)),
    ))
}

#[cfg(not(target_os = "android"))]
fn request(
    url: &str,
    route: clashlite::ipinfo::Route,
    media: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(Measurement, Option<String>), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(t().probes.test_interrupted.into());
    }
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

const ICON_PLAY: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="M6 4.7q0-1.7 1.5-.8l12 7.3q1.3.8 0 1.6l-12 7.3Q6 21 6 19.3Z"/></svg>"#;
const ICON_AGAIN: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="M20 10a8 8 0 1 0-.8 6M20 4v6h-6"/></svg>"#;
const ICON_BADGE_OK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linejoin="round" stroke-linecap="round"><path d="M4 12l5 5L20 6"/></svg>"#;
const ICON_BADGE_FAIL: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linejoin="round" stroke-linecap="round"><path d="M5 5l14 14M19 5 5 19"/></svg>"#;
const ICON_BADGE_WARN: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linejoin="round" stroke-linecap="round"><path d="M12 5v9m0 4v1"/></svg>"#;
const ICON_TOOL_DOWNLOAD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4"/></svg>"#;
const ICON_TOOL_DIAGNOSE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="M2 12h5l3-9 4 18 3-9h5"/></svg>"#;
const ICON_TOOL_STREAM: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="M3 7q0-3 3-3h12q3 0 3 3v10q0 3-3 3H6q-3 0-3-3ZM10 9v6l5-3Z"/></svg>"#;
const ICON_TOOL_PRIVACY: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="M12 2 3 6v6q1 7 9 10 8-3 9-10V6Z M8 12l3 3 5-6"/></svg>"#;
const ICON_WARN_TRIANGLE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round" stroke-linecap="round"><path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/><path d="M12 9v4M12 17h.01"/></svg>"#;
const ICON_OK_CIRCLE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="m8.5 12.5 2.4 2.4 4.6-5.2"/></svg>"#;
const ICON_BROWSER: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18M7 6.5h.01M10 6.5h.01"/></svg>"#;
const ICON_NETFLIX: &str = r##"<svg viewBox="0 0 32 32" fill="none"><path d="M7 3h5.5l7 16.5V3H25v26h-5.2L12.5 11.8V29H7V3Z" fill="#e50914"/></svg>"##;
const ICON_DISNEY: &str = r##"<svg viewBox="0 0 48 28" fill="none"><path d="M5 17C9 7 25 3 41 11" stroke="#113ccf" stroke-width="2" stroke-linecap="round"/><text x="24" y="23" text-anchor="middle" font-size="11" font-weight="700" font-family="sans-serif" fill="#113ccf">Disney+</text></svg>"##;

fn rate_ratio(rate: u64, max_rate: u64) -> f32 {
    if max_rate == 0 {
        0.0
    } else {
        (rate as f32 / max_rate as f32).clamp(0.0, 1.0)
    }
}

fn panel_card(is_dark: bool, child: impl IntoElement) -> View {
    let border = tone(0x383e47, 0xdee2e8);
    view()
        .w_full()
        .p_4()
        .rounded(px(CARD_RADIUS))
        .border_1()
        .border_color(border)
        .bg(if is_dark { surface_alt() } else { surface() })
        .shadow_sm()
        .child(child)
}

fn dark_action_btn(
    test_id: &'static str,
    label: impl Into<String>,
    trailing_icon: Option<&'static str>,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let fg = inverse_fg();
    button()
        .test_id(test_id)
        .h(px(33.))
        .px(px(14.))
        .rounded(px(SUBCARD_RADIUS))
        .border_1()
        .border_color(inverse_edge())
        .bg(inverse_fill())
        .text_color(fg)
        .shadow_sm()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .disabled(!enabled)
        .transition()
        .duration(120.)
        .when(enabled, move |b| {
            b.cursor_pointer()
                .hover(move |st| st.bg(inverse_fill_hover()))
                .active(|st| st.translate_y(px(1.)))
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .on_press(press)
        .child(
            text(label.into())
                .text_size(px(TEXT_SMALL))
                .font_weight(crate::ui::components::weight_semibold())
                .number_of_lines(1),
        )
        .when_some(trailing_icon, |b, icon| b.child(symbol(icon, 14., fg)))
}

#[derive(Clone)]
enum SiteOutcome {
    Untested,
    Working,
    Pass { ms: u64, code: u16 },
    Refused { code: u16 },
    Fail { reason: String },
}

impl SiteOutcome {
    fn from_state(busy: bool, result: Option<&Result<Measurement, String>>) -> Self {
        if busy {
            return Self::Working;
        }
        match result {
            None => Self::Untested,
            Some(Err(reason)) => Self::Fail {
                reason: reason.clone(),
            },
            Some(Ok(m)) if m.code >= 400 => Self::Refused { code: m.code },
            Some(Ok(m)) => Self::Pass {
                ms: m.ms,
                code: m.code,
            },
        }
    }
    fn is_ok(&self) -> bool {
        matches!(self, Self::Pass { .. })
    }
    fn is_err(&self) -> bool {
        matches!(self, Self::Refused { .. } | Self::Fail { .. })
    }
    fn is_done(&self) -> bool {
        self.is_ok() || self.is_err()
    }
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Checks {
    streams: Signal<[String; 2]>,
    owner: Owner,
    result: Signal<[Option<Result<Measurement, String>>; SITES.len()]>,
    busy: Signal<[bool; SITES.len()]>,
    all: Signal<bool>,
    tools_open: Signal<[bool; 4]>,
    sites_cancel: Signal<Arc<AtomicBool>>,
    media_cancel: Signal<Arc<AtomicBool>>,
    diagnosis: Signal<Option<Vec<clashlite::diagnose::Check>>>,
    diagnosing: Signal<bool>,
    diag_details_open: Signal<bool>,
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
            tools_open: signal([false; 4]),
            sites_cancel: signal_with(
                Default::default(),
                nsh_core::element::reactive::SignalEquals::Never,
            ),
            media_cancel: signal_with(
                Default::default(),
                nsh_core::element::reactive::SignalEquals::Never,
            ),
            diagnosis: signal(None),
            diagnosing: signal(false),
            diag_details_open: signal(false),
            compat_open: signal(false),
            compat_busy: signal(false),
            compat_request: signal(String::new()),
            compat_report: signal(None),
            compat_error: signal(String::new()),
        }
    }
    fn cancel_sites(self) {
        self.sites_cancel
            .get_untracked()
            .store(true, Ordering::Relaxed);
        self.sites_cancel.set(Default::default());
        self.busy.set([false; SITES.len()]);
        self.all.set(false);
    }
    pub(in crate::ui) fn clear_probes(self) {
        self.cancel_sites();
        self.media_cancel
            .get_untracked()
            .store(true, Ordering::Relaxed);
        self.media_cancel.set(Default::default());
        self.streams.set(Default::default());
        self.result.set(Default::default());
    }
    pub(in crate::ui) fn reset(self) {
        self.clear_probes();
        self.compat_open.set(false);
        self.compat_busy.set(false);
        self.compat_request.set(String::new());
        self.compat_report.set(None);
        self.compat_error.set(String::new());
    }
    fn toggle_tool(self, index: usize) {
        let mut open = self.tools_open.get_untracked();
        if index < open.len() {
            open[index] = !open[index];
            self.tools_open.set(open);
        }
    }
    fn run_failed(self) {
        if self.busy.get_untracked().contains(&true) || self.route().is_none() {
            return;
        }
        let results = self.result.get_untracked();
        let failed: Vec<usize> = (0..SITES.len())
            .filter(|&k| SiteOutcome::from_state(false, results[k].as_ref()).is_err())
            .collect();
        if failed.is_empty() {
            return;
        }
        for k in failed {
            self.run(k);
        }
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
        let cancel = self.media_cancel.get_untracked();
        let worker = cancel.clone();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(request(
                &format!("https://{host}/"),
                clashlite::ipinfo::Route::Proxy(port),
                Some(host),
                &worker,
            ));
        });
        run_task(self.owner, async move {
            let result = rx
                .recv()
                .await
                .unwrap_or(Err(t().probes.detect_interrupted.into()));
            if !cancel.load(Ordering::Relaxed) {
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
            env_proxy: clashlite::diagnose::EnvProxyState::None,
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
        let cancel = self.sites_cancel.get_untracked();
        let worker = cancel.clone();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(
                request(
                    &format!("https://{}/", SITES[index].1),
                    route,
                    None,
                    &worker,
                )
                .map(|(m, _)| m),
            );
        });
        run_task(self.owner, async move {
            let response = rx
                .recv()
                .await
                .unwrap_or(Err(t().probes.test_interrupted.into()));
            if cancel.load(Ordering::Relaxed) {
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
    // 8 probe targets divide evenly into 1, 2, or 4 columns; 4 columns down to
    // standard desktop panes keeps the 4x2 keycap grid balanced without orphans.
    if width >= 580 {
        4
    } else if width >= 360 || (cfg!(target_os = "android") && width >= 288) {
        2
    } else {
        1
    }
}

fn tool_row(
    test_id: &'static str,
    icon_markup: &'static str,
    heading: &'static str,
    summary_text: String,
    open: bool,
    on_toggle: impl Fn() + 'static,
    body: AnyElement,
) -> impl IntoElement {
    view()
        .border_t_1()
        .border_color(edge())
        .child(
            button()
                .test_id(test_id)
                .w_full()
                .h(px(49.))
                .flex_row()
                .items_center()
                .gap(px(12.))
                .cursor_pointer()
                .text_color(if open { accent() } else { ink() })
                .hover(|s| s.text_color(accent()))
                .on_press(on_toggle)
                .child(symbol(
                    icon_markup,
                    16.,
                    if open { accent() } else { muted() },
                ))
                .child(
                    text(heading)
                        .text_size(px(TEXT_BODY))
                        .font_weight(crate::ui::components::weight_semibold())
                        .number_of_lines(1),
                )
                .child(view().flex_1().min_w(px(0.)))
                .child(
                    text(summary_text)
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .child(
                    view()
                        .rotate(nsh_core::geometry::deg(if open { 90. } else { 0. }))
                        .transition_transform()
                        .duration(140.)
                        .child(symbol(ICON_CHEVRON, 15., muted())),
                ),
        )
        .when(open, |v| v.child(view().pb_4().pt_1().gap_3().child(body)))
}

pub(in crate::ui) fn tests(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    probe_page(i, page, cfg!(target_os = "android"))
}

fn probe_page(i: Inputs, page: Signal<Page>, mobile: bool) -> impl IntoElement {
    let s = session::status();
    let checks = i.checks;
    let busy = checks.busy.get();
    let results = checks.result.get();
    let route = checks.route();
    let ready = route.is_some();
    let is_dark = dark();
    let p = &t().probes;
    let columns = i.probe_cols.get();
    let open_tools = checks.tools_open.get();

    let outcomes: Vec<SiteOutcome> = (0..SITES.len())
        .map(|k| SiteOutcome::from_state(busy[k], results[k].as_ref()))
        .collect();
    let any_busy = busy.contains(&true);
    let done_count = outcomes.iter().filter(|o| o.is_done()).count();
    let err_count = outcomes.iter().filter(|o| o.is_err()).count();

    let scope_label = match route {
        Some(clashlite::ipinfo::Route::Local) => p.route_local,
        Some(clashlite::ipinfo::Route::Proxy(_)) => p.route_proxy,
        None => p.route_unavailable,
    };

    let can_cancel = mobile && any_busy;
    let run_all_enabled = can_cancel || (ready && !any_busy);
    let run_all_label = if can_cancel {
        t().common.cancel
    } else if any_busy {
        p.testing
    } else if done_count > 0 {
        p.retest_all
    } else {
        p.test_all
    };
    let run_all_icon = if done_count > 0 {
        ICON_AGAIN
    } else {
        ICON_PLAY
    };
    let run_all_fg = inverse_fg();
    let run_all_btn = button()
        .test_id("probes-run-all")
        .h(px(33.))
        .px(px(12.))
        .rounded(px(SUBCARD_RADIUS))
        .border_1()
        .border_color(inverse_edge())
        .bg(inverse_fill())
        .text_color(run_all_fg)
        .shadow_sm()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .disabled(!run_all_enabled)
        .transition()
        .duration(120.)
        .when(run_all_enabled, move |b| {
            b.cursor_pointer()
                .hover(move |st| st.bg(inverse_fill_hover()))
                .active(|st| st.translate_y(px(1.)))
        })
        .when(!run_all_enabled, |b| b.opacity(DISABLED_OPACITY))
        .on_press(move || {
            if can_cancel {
                checks.cancel_sites();
            } else {
                checks.run_all();
            }
        })
        .when(!any_busy, |b| {
            b.child(symbol(run_all_icon, 14., run_all_fg))
        })
        .child(
            text(run_all_label)
                .text_size(px(TEXT_SMALL))
                .font_weight(crate::ui::components::weight_semibold())
                .number_of_lines(1),
        );

    let title = text(p.sites)
        .font_weight(crate::ui::components::weight_semibold())
        .text_size(px(if mobile { TEXT_BODY } else { TEXT_PAGE }))
        .text_color(ink())
        .number_of_lines(1);
    let scope = text(scope_label)
        .text_size(px(TEXT_SMALL))
        .text_color(muted())
        .number_of_lines(1);
    let header = view()
        .flex_row()
        .items_center()
        .w_full()
        .gap(px(12.))
        .pt_3()
        .pb_2()
        .min_h(px(52.));
    let header = if mobile {
        header.child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap_1()
                .child(title)
                .child(scope),
        )
    } else {
        header
            .child(title)
            .child(view().w(px(1.)).h(px(14.)).bg(edge()))
            .child(scope)
            .child(view().flex_1().min_w(px(0.)))
    }
    .child(run_all_btn);

    // Thin segmented status strip across the full content width.
    let mut strip = view()
        .test_id("probes-strip")
        .flex_row()
        .items_center()
        .gap(px(4.))
        .h(px(12.))
        .w_full();
    for (index, (name, _)) in SITES.iter().enumerate() {
        let working = matches!(outcomes[index], SiteOutcome::Working);
        let seg_color = match &outcomes[index] {
            SiteOutcome::Untested => edge(),
            SiteOutcome::Working => accent(),
            SiteOutcome::Pass { .. } => mint(),
            SiteOutcome::Fail { .. } => danger_color(),
            SiteOutcome::Refused { .. } => warn_color(),
        };
        let bar_motion = working.then(|| {
            let m = nsh_core::element::motion();
            m.play(crate::ui::motion::probe_strip_wave_spec(index));
            m
        });
        strip = strip.child(
            button()
                .group()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(icon_tooltip((*name).to_string()))
                .on_press(move || {
                    checks.run(index);
                })
                .child(
                    view()
                        .test_id(&format!("probes-strip-bar-{index}"))
                        .w_full()
                        .h(px(4.))
                        .rounded(px(2.))
                        .bg(seg_color)
                        .when_some(bar_motion, |v, m| v.bind_motion(&m))
                        .transition()
                        .duration(140.)
                        .group_hover(|s| s.h(px(7.))),
                ),
        );
    }

    // Site count summary + right-aligned "重试异常".
    let summary_bar = view()
        .flex_row()
        .items_center()
        .gap(px(20.))
        .h(px(40.))
        .px(px(1.))
        .child(
            text(p.filter_all(SITES.len()))
                .test_id("probes-filter-all")
                .text_size(px(TEXT_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted())
                .number_of_lines(1),
        )
        .child(view().flex_1().min_w(px(0.)))
        .when(!any_busy && err_count > 0, |v| {
            v.child(
                button()
                    .test_id("probes-retry-failed")
                    .h(px(28.))
                    .px(px(4.))
                    .justify_center()
                    .cursor_pointer()
                    .text_color(accent())
                    .hover(|s| s.opacity(PRESSED_OPACITY))
                    .on_press(move || checks.run_failed())
                    .child(
                        text(p.retry_failed)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::MEDIUM),
                    ),
            )
        });

    // Site keycap tiles.
    let cap_edge_normal = tone(0x383e47, 0xdee2e8);
    let cap_edge_fail = tone(0x784846, 0xedc6c3);
    let cap_edge_refused = tone(0x745939, 0xedd5b0);
    let cap_edge_hover = tone(0x739ac6, 0x7d9fc8);
    let cap_lip_bg = tone(0x101316, 0xe5e8ed);
    let cap_lip_edge = tone(0x101316, 0xdce0e7);
    let badge_ring = tone(0x282c33, 0xffffff);

    let mut tiles = Vec::with_capacity(SITES.len());
    for index in 0..SITES.len() {
        let (name, host) = SITES[index];
        let outcome = &outcomes[index];
        let (status_label, status_color, border_color, badge_spec) = match outcome {
            SiteOutcome::Untested => (
                if ready {
                    t().dashboard.tap_test
                } else {
                    p.untested
                }
                .to_string(),
                muted(),
                cap_edge_normal,
                None,
            ),
            SiteOutcome::Working => (p.testing.to_string(), accent(), cap_edge_normal, None),
            SiteOutcome::Pass { ms, .. } => (
                format!("{ms} ms"),
                latency(*ms),
                cap_edge_normal,
                Some((mint(), ICON_BADGE_OK)),
            ),
            SiteOutcome::Refused { code } => (
                format!("HTTP {code}"),
                warn_color(),
                cap_edge_refused,
                Some((warn_color(), ICON_BADGE_WARN)),
            ),
            SiteOutcome::Fail { reason } => (
                reason.clone(),
                danger_color(),
                cap_edge_fail,
                Some((danger_color(), ICON_BADGE_FAIL)),
            ),
        };
        let tip = match outcome {
            SiteOutcome::Pass { code, .. } | SiteOutcome::Refused { code } => {
                p.tile_tip_http(host, code)
            }
            _ => p.tile_tip(host),
        };
        let logo = if let Some(src) = site_icons::lookup_adaptive(host, is_dark) {
            let size = if mobile { 23. } else { 31. };
            image(src).w(px(size)).h(px(size)).into_element()
        } else {
            text(&name[..name.len().min(2)])
                .text_size(px(TEXT_TITLE))
                .font_weight(crate::ui::components::weight_semibold())
                .text_color(muted())
                .into_element()
        };
        let brand = view()
            .w(px(34.))
            .h(px(if mobile { 25. } else { 34. }))
            .mb(px(if mobile { 0. } else { 4. }))
            .items_center()
            .justify_center()
            .child(logo)
            .when_some(badge_spec, |v, (bg_color, badge_icon)| {
                v.child(
                    view()
                        .absolute()
                        .right(px(-5.))
                        .bottom(px(-3.))
                        .w(px(16.))
                        .h(px(16.))
                        .rounded(px(CONTROL_RADIUS))
                        .bg(bg_color)
                        .border_2()
                        .border_color(badge_ring)
                        .items_center()
                        .justify_center()
                        .child(symbol(badge_icon, 9., on_primary())),
                )
            });

        let tile_enabled = ready && !busy[index];
        let cap_face = button()
            .test_id(&format!("site-tile-{index}"))
            .w_full()
            .h(px(if mobile { 88. } else { 117. }))
            .rounded(px(CARD_RADIUS))
            .border_1()
            .border_color(border_color)
            .bg(if is_dark { surface_alt() } else { surface() })
            .items_center()
            .justify_center()
            .gap(px(4.))
            .px_2()
            .tooltip(icon_tooltip(tip))
            .disabled(!tile_enabled)
            .transition()
            .duration(130.)
            .when(tile_enabled, move |b| {
                b.cursor_pointer()
                    .hover(move |st| st.border_color(cap_edge_hover).translate_y(px(-1.)))
                    .active(|st| st.translate_y(px(2.)))
            })
            .when(!tile_enabled && !busy[index], |b| b.opacity(0.75))
            .on_press(move || checks.run(index))
            .child(brand)
            .child(
                text(name)
                    .text_size(px(TEXT_BODY))
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_color(ink())
                    .number_of_lines(1),
            )
            .child(
                text(status_label)
                    .text_size(px(TEXT_SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(status_color)
                    .number_of_lines(1),
            );

        tiles.push(
            site_tile_slot()
                .h(px(if mobile { 91. } else { 120. }))
                // Bottom ~2px solid keycap thickness layer underneath the cap face.
                .child(
                    view()
                        .absolute()
                        .left(px(0.))
                        .right(px(0.))
                        .top(px(3.))
                        .bottom(px(0.))
                        .rounded(px(CARD_RADIUS))
                        .bg(cap_lip_bg)
                        .border_1()
                        .border_color(cap_lip_edge)
                        .pointer_events(PointerEvents::None),
                )
                .child(cap_face),
        );
    }

    let mut grid = view().gap(px(12.)).pt(px(4.)).pb(px(6.));
    let mut tiles = tiles.into_iter();
    while tiles.len() > 0 {
        let mut row = view().flex_row().gap(px(12.));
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

    // Tool 1: Download speed test.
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
    let mut rates: Vec<_> = s.bandwidth.rates.iter().collect();
    rates.sort_by_key(|(_, rate)| std::cmp::Reverse(**rate));
    let max_rate = rates.first().map(|(_, r)| **r).unwrap_or(0);
    let speed_summary = if open_tools[0] {
        "Cloudflare".to_string()
    } else {
        rates
            .first()
            .map(|(name, rate)| format!("{name} · {}", clashlite::bandwidth::speed(**rate)))
            .unwrap_or_else(|| "Cloudflare".to_string())
    };
    let mut speed_content = view().w_full().gap_3();
    if !rates.is_empty() {
        let mut bars = view().w_full().gap(px(10.));
        for (name, rate) in &rates {
            let ratio = rate_ratio(**rate, max_rate);
            bars = bars.child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        text((*name).clone())
                            .w(px(140.))
                            .flex_shrink(0.)
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink())
                            .tooltip(icon_tooltip((*name).clone())),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(60.))
                            .h(px(6.))
                            .rounded(px(PILL_RADIUS))
                            .bg(tone(0x353b45, 0xe8ebf0))
                            .overflow_hidden()
                            .when(ratio > 0.0, |track| {
                                track.child(
                                    view()
                                        .h_full()
                                        .w(relative(ratio))
                                        .rounded(px(PILL_RADIUS))
                                        .bg(accent()),
                                )
                            }),
                    )
                    .child(
                        view().min_w(px(84.)).flex_row().justify_end().child(
                            text(clashlite::bandwidth::speed(**rate))
                                .text_size(px(TEXT_SMALL))
                                .font_weight(crate::ui::components::weight_semibold())
                                .text_color(ink())
                                .number_of_lines(1),
                        ),
                    ),
            );
        }
        speed_content = speed_content.child(bars);
    } else if current.is_none() {
        speed_content = speed_content.child(subtle(p.no_groups));
    } else if s.delay_group.is_some() {
        speed_content = speed_content.child(subtle(p.delay_running));
    }
    if s.bandwidth.running && !s.bandwidth.message.is_empty() {
        speed_content = speed_content.child(subtle(s.bandwidth.message.clone()));
    }
    let speed_footer = if let Some(group) = current {
        let group_name = group.name.clone();
        let auto_name = group.name.clone();
        let can_select = group.selectable();
        let can_test = s.phase == Phase::Running && !s.testing();
        let primary_btn = if s.bandwidth.running {
            danger_action(t().common.stop, true, || {
                session::send(Message::Bandwidth(None))
            })
            .into_element()
        } else {
            dark_action_btn(
                "probes-speed-run",
                if rates.is_empty() {
                    p.speed_start
                } else {
                    p.speed_retest
                },
                None,
                can_test,
                move || session::send(Message::Bandwidth(Some((group_name.clone(), false)))),
            )
            .into_element()
        };
        let group_select = dropdown({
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
        .min_w(px(120.))
        .max_w(px(200.));
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(
                text(p.speed_quota_hint)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(view().flex_1().min_w(px(8.)))
            .child(group_select)
            .when(can_select && !s.bandwidth.running, |v| {
                v.child(compact(p.speed_select, can_test, move || {
                    session::send(Message::Bandwidth(Some((auto_name.clone(), true))))
                }))
            })
            .child(primary_btn)
            .into_element()
    } else {
        view()
            .w_full()
            .child(
                text(p.speed_quota_hint)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .into_element()
    };
    let has_speed_content = !rates.is_empty()
        || current.is_none()
        || s.delay_group.is_some()
        || (s.bandwidth.running && !s.bandwidth.message.is_empty());
    let speed_body = if has_speed_content {
        speed_content
            .child(divider())
            .child(speed_footer)
            .into_element()
    } else {
        view().w_full().child(speed_footer).into_element()
    };
    let speed_rows = panel_card(is_dark, speed_body);

    // Tool 2: Network diagnosis (compact summary card + expandable detailed report).
    let diagnose_summary = if checks.diagnosis.get().is_some() {
        p.diagnose_done.to_string()
    } else {
        p.diagnose_summary.to_string()
    };
    let diagnose_body = panel_card(is_dark, diagnosis_body(i)).into_element();

    // Tool 3: Streaming (Netflix & Disney+ equal-width horizontal cards).
    let stream_cols = if columns >= 2 { 2 } else { 1 };
    let stream_cards: Vec<AnyElement> = [
        ("Netflix", "www.netflix.com", ICON_NETFLIX),
        ("Disney+", "www.disneyplus.com", ICON_DISNEY),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (name, host, brand_svg))| {
        let result = &checks.streams.get()[index];
        let busy = result == p.detecting;
        let status_text = if result.is_empty() {
            p.unverified.to_owned()
        } else {
            result.clone()
        };
        let status_color = if result.contains(p.reachable) {
            mint()
        } else if result.contains(p.forbidden) || result.contains(p.restricted) {
            danger_color()
        } else {
            muted()
        };
        panel_card(
            is_dark,
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(
                    button()
                        .test_id(&format!("probes-stream-open-{index}"))
                        .flex_1()
                        .min_w(px(0.))
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .cursor_pointer()
                        .tooltip(icon_tooltip(format!("{} · {}", p.open_site, p.media_hint)))
                        .hover(|s| s.opacity(PRESSED_OPACITY))
                        .on_press(move || commands::open_url(&format!("https://{host}/")))
                        .child(
                            view()
                                .w(px(50.))
                                .h(px(32.))
                                .flex_shrink(0.)
                                .items_center()
                                .justify_center()
                                .child(
                                    svg(nsh_core::element::ImageSrc::svg_markup(brand_svg))
                                        .w(px(44.))
                                        .h(px(28.)),
                                ),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(2.))
                                .child(
                                    text(name)
                                        .text_size(px(TEXT_BODY))
                                        .font_weight(crate::ui::components::weight_semibold())
                                        .text_color(ink())
                                        .number_of_lines(1),
                                )
                                .child(
                                    text(status_text)
                                        .text_size(px(TEXT_SMALL))
                                        .text_color(status_color)
                                        .number_of_lines(1),
                                ),
                        ),
                )
                .child(
                    icon_button(
                        REFRESH,
                        32.,
                        16.,
                        ready && !busy,
                        false,
                        busy,
                        p.detect,
                        move || {
                            if let Some(port) = session::status().http_port {
                                checks.media(index, host, port)
                            }
                        },
                    )
                    .test_id(&format!("probes-stream-refresh-{index}"))
                    .tooltip(icon_tooltip(p.detect)),
                ),
        )
        .flex_1()
        .min_w(px(0.))
        .into_element()
    })
    .collect();
    let stream_body: AnyElement = if stream_cols == 2 {
        let mut iter = stream_cards.into_iter();
        view()
            .w_full()
            .flex_row()
            .items_stretch()
            .gap(px(12.))
            .child(iter.next().unwrap())
            .child(iter.next().unwrap())
            .into_element()
    } else {
        let mut col = view().w_full().gap(px(12.));
        for card in stream_cards {
            col = col.child(card);
        }
        col.into_element()
    };

    // Tool 4: Browser privacy (WebRTC & public IP).
    let privacy_body = panel_card(
        is_dark,
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(180.))
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .tooltip(icon_tooltip(p.scope))
                    .child(symbol(ICON_BROWSER, 19., muted()))
                    .child(
                        text(p.privacy_check_label)
                            .text_size(px(TEXT_BODY))
                            .text_color(ink())
                            .number_of_lines(1),
                    ),
            )
            .child(dark_action_btn(
                "probes-privacy-start",
                p.privacy_start,
                Some(ICON_EXTERNAL_UP),
                true,
                move || {
                    if !open_diagnostics() {
                        i.notify_error(t().probes.webrtc_failed);
                    }
                },
            )),
    );

    let tools = view()
        .mt(px(20.))
        .px(px(2.))
        .child(tool_row(
            "probes-tool-speed",
            ICON_TOOL_DOWNLOAD,
            p.speed_title,
            speed_summary,
            open_tools[0],
            move || checks.toggle_tool(0),
            speed_rows.into_element(),
        ))
        .child(tool_row(
            "probes-tool-diagnose",
            ICON_TOOL_DIAGNOSE,
            p.diagnose_row_title,
            diagnose_summary,
            open_tools[1],
            move || checks.toggle_tool(1),
            diagnose_body,
        ))
        .child(tool_row(
            "probes-tool-stream",
            ICON_TOOL_STREAM,
            p.streaming_title,
            "Netflix · Disney+".to_string(),
            open_tools[2],
            move || checks.toggle_tool(2),
            stream_body,
        ))
        .child(tool_row(
            "probes-tool-privacy",
            ICON_TOOL_PRIVACY,
            p.privacy_row_title,
            p.privacy_summary.to_string(),
            open_tools[3],
            move || checks.toggle_tool(3),
            privacy_body.into_element(),
        ));

    view()
        .child(header)
        .child(strip)
        .child(summary_bar)
        .when(!ready, |v| {
            v.child(view().pb_2().child(empty(page, p.not_ready)))
        })
        .child(grid)
        .child(tools)
}
#[test]
fn mobile_cancel_stops_site_workers_and_route_change_stops_media() {
    let _guard = crate::ui::tests::preview_session();
    crate::ui::tests::install_demo_session();
    #[component]
    fn MobileChecks() -> impl IntoElement {
        let i = Inputs::new();
        let page = signal(Page::Home);
        let checks = i.checks;
        checks.busy.set([true; SITES.len()]);
        checks.all.set(true);
        let site = checks.sites_cancel.get_untracked();
        let media = checks.media_cancel.get_untracked();
        view()
            .w_full()
            .h_full()
            .child(action("change route", true, move || checks.clear_probes()))
            .child(dynamic(move || {
                let busy = checks.busy.get();
                let fresh = checks.sites_cancel.get();
                let _ = checks.media_cancel.get();
                if !busy.contains(&true) {
                    assert!(site.load(Ordering::Relaxed));
                    assert!(!checks.all.get_untracked());
                    assert!(!fresh.load(Ordering::Relaxed));
                    return text(if media.load(Ordering::Relaxed) {
                        "route cleared"
                    } else {
                        "sites cancelled"
                    })
                    .into_element();
                }
                probe_page(i, page, true).into_element()
            }))
    }
    let config = nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(360.), px(800.)),
        ui_sets: vec![crate::ui::widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MobileChecks>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for(t().common.cancel).unwrap();
    app.press("id:probes-run-all").unwrap();
    app.wait_for("sites cancelled").unwrap();
    app.press("change route").unwrap();
    app.wait_for("route cleared").unwrap();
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
                                    .font_weight(crate::ui::components::weight_semibold())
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
                                                if matches!(
                                                    written,
                                                    nsh_core::element::ClipboardWrite::Failed
                                                ) {
                                                    i.notify_error(t().files.check_copy_failed);
                                                } else {
                                                    i.notify_info(t().files.check_copied);
                                                }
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

#[test]
fn probes_icons_parse_cleanly() {
    for icon in [
        ICON_PLAY,
        ICON_AGAIN,
        ICON_BADGE_OK,
        ICON_BADGE_FAIL,
        ICON_BADGE_WARN,
        ICON_TOOL_DOWNLOAD,
        ICON_TOOL_DIAGNOSE,
        ICON_TOOL_STREAM,
        ICON_TOOL_PRIVACY,
        ICON_CHEVRON,
        ICON_WARN_TRIANGLE,
        ICON_OK_CIRCLE,
        ICON_BROWSER,
        ICON_EXTERNAL_UP,
        ICON_NETFLIX,
        ICON_DISNEY,
    ] {
        assert!(nsh_core::svg::drawing(icon).is_ok());
    }
}

#[test]
fn rate_ratio_normalizes_and_handles_zero_max() {
    assert_eq!(rate_ratio(0, 0), 0.0);
    assert_eq!(rate_ratio(50, 0), 0.0);
    assert_eq!(rate_ratio(0, 100), 0.0);
    assert!((rate_ratio(32, 64) - 0.5).abs() < 0.001);
    assert_eq!(rate_ratio(120, 100), 1.0);
}

fn diagnosis_body(i: Inputs) -> impl IntoElement {
    use clashlite::diagnose::Level;
    use clashlite::service::RepairBlock;
    let c = i.checks;
    let d = &t().diagnose;
    let p = &t().probes;
    let busy = c.diagnosing.get();
    let result = c.diagnosis.get();
    let details_open = c.diag_details_open.get();
    let status = session::status();
    let plan = commands::repair_plan(&status);

    let (status_icon, headline, headline_color) = if busy {
        (
            svg(nsh_core::element::ImageSrc::svg_markup(LOADER))
                .w(px(20.))
                .h(px(20.))
                .text_color(accent())
                .animate_spin()
                .into_element(),
            d.running.to_owned(),
            ink(),
        )
    } else if let Some(ref checks) = result {
        let issues: Vec<_> = checks
            .iter()
            .filter(|ck| matches!(ck.level, Level::Fail | Level::Warn))
            .collect();
        if let Some(first) = issues
            .iter()
            .find(|ck| ck.level == Level::Fail)
            .or(issues.first())
        {
            let text_out = if issues.len() > 1 {
                format!(
                    "{} · {}",
                    first.name,
                    p.diagnose_more_issues(issues.len() - 1)
                )
            } else {
                first.name.to_owned()
            };
            let color = if first.level == Level::Fail {
                danger_color()
            } else {
                warn_color()
            };
            (
                symbol(ICON_WARN_TRIANGLE, 20., color).into_element(),
                text_out,
                ink(),
            )
        } else {
            (
                symbol(ICON_OK_CIRCLE, 20., mint()).into_element(),
                p.diagnose_all_ok.to_owned(),
                ink(),
            )
        }
    } else if let Some(block) = plan.blocked {
        let reason = match block {
            RepairBlock::NoConfig => d.repair_blocked_config,
            RepairBlock::NoKernel => d.repair_blocked_kernel,
        };
        (
            symbol(ICON_WARN_TRIANGLE, 20., warn_color()).into_element(),
            reason.to_owned(),
            ink(),
        )
    } else {
        (
            symbol(ICON_TOOL_DIAGNOSE, 20., muted()).into_element(),
            p.diagnose_idle_hint.to_owned(),
            ink(),
        )
    };

    let summary_row = view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(
            view()
                .flex_1()
                .min_w(px(180.))
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(status_icon)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(2.))
                        .child(
                            text(headline)
                                .text_size(px(TEXT_BODY))
                                .font_weight(crate::ui::components::weight_semibold())
                                .text_color(headline_color)
                                .number_of_lines(2),
                        )
                        .child(
                            button()
                                .test_id("probes-diagnose-toggle-details")
                                .self_start()
                                .flex_row()
                                .items_center()
                                .gap(px(2.))
                                .cursor_pointer()
                                .hover(|s| s.opacity(PRESSED_OPACITY))
                                .on_press(move || c.diag_details_open.set(!details_open))
                                .child(
                                    text(if details_open {
                                        p.diagnose_hide_report
                                    } else {
                                        p.diagnose_view_report
                                    })
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(crate::ui::components::weight_semibold())
                                    .text_color(accent()),
                                )
                                .child(symbol(CHEVRON_RIGHT, 12., accent())),
                        ),
                ),
        )
        .child(dark_action_btn(
            "probes-diagnose-run",
            if busy {
                d.running
            } else if result.is_some() {
                p.diagnose_rerun
            } else {
                d.run
            },
            None,
            !busy,
            move || c.diagnose(),
        ));

    let mut body = view().w_full().gap_3().child(summary_row);

    if details_open {
        let local_checks = view()
            .gap_2()
            .child(info_row(
                p.yaml,
                if status.yaml.is_empty() {
                    p.unselected
                } else {
                    p.selected
                },
                true,
            ))
            .child(info_row(
                p.service_status,
                commands::phase_label(&status),
                true,
            ))
            .child(info_row(
                p.traffic,
                if status.rate.is_some() {
                    p.received
                } else {
                    p.waiting
                },
                true,
            ));
        let actions_row = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .when_some(result.clone(), |v, checks| {
                v.child(compact(d.copy, true, move || {
                    let text = clashlite::diagnose::report(
                        &checks,
                        clashlite::DISPLAY_VERSION,
                        clashlite::subscriptions::now(),
                    );
                    run_task(i.owner, async move {
                        let result = nsh_core::element::set_clipboard_text(text).await;
                        if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                            i.notify_error(t().files.copy_failed);
                        } else {
                            i.notify_info(t().diagnose.copied);
                        }
                    });
                }))
            })
            .when(plan.blocked.is_none(), |v| {
                v.child(action(d.repair, !busy, move || i.confirm_repair.set(true)))
            });
        body = body
            .child(divider())
            .child(local_checks)
            .child(capability_line(i, &status))
            .child(actions_row)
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
            .when_some(
                status.repair.as_ref().filter(|report| report.failed()),
                |v, report| {
                    v.child(
                        view()
                            .gap_2()
                            .child(
                                text(d.repair_result_failed)
                                    .font_weight(FontWeight::MEDIUM)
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
                            .child(
                                text(check.name)
                                    .font_weight(crate::ui::components::weight_semibold()),
                            )
                            .child(subtle(check.detail)),
                    ),
            );
        }
    }
    body
}
