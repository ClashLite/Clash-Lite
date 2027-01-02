//! CPUI home page: static counterpart of NSH `ui/pages/home.rs` +
//! `ui/dashboard.rs`. Hero status card with the three `ProxySwitchStyle`
//! switch presentations and the large mode capsule, live traffic chart,
//! exit-IP lookup, subscription usage ring, group preview and quick site
//! tests. All motion is instant; async lookups poll their channels once
//! per frame and wake the app when a result lands.

use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::{CpuiApp, toast::ToastLevel};
use crate::ui_shared::tokens;
use clashlite::commands;
use clashlite::preferences::{Change, Dashboard, Page, ProxySwitchStyle};
use clashlite::service::{Action, Message, Phase, Status};
use cpui::{Color, FillRule, LineCap, Path, Rect, Sizing, StrokeStyle, Style, Ui};
use std::cell::RefCell;
use std::sync::Arc;

const CHART_HEIGHT: f32 = 112.0;
/// Content width at/above which the four bottom cards form two columns,
/// mirroring NSH `dashboard::TWO_COLUMNS` (520) plus CPUI card padding.
const TWO_COLUMN_MIN: f32 = 560.0;

const SITES: [(&str, &str); 8] = [
    ("Apple", "www.apple.com"),
    ("Microsoft", "www.microsoft.com"),
    ("Google", "www.google.com"),
    ("GitHub", "github.com"),
    ("YouTube", "www.youtube.com"),
    ("X", "x.com"),
    ("ChatGPT", "chatgpt.com"),
    ("Gemini", "gemini.google.com"),
];

// ---------------------------------------------------------------------------
// Page-local state (NSH keeps these in signals; CPUI keeps them here so
// `state.rs` stays untouched, per the Wave 2 file ownership rules).
// ---------------------------------------------------------------------------

type SiteSnapshot = (bool, Option<Result<(u16, u64), String>>);

#[derive(Default)]
struct SiteState {
    busy: bool,
    result: Option<Result<(u16, u64), String>>,
    rx: Option<async_channel::Receiver<Result<(u16, u64), String>>>,
}

struct HomeState {
    window_secs: usize,
    history: bool,
    editor_open: bool,
    ip_masked: bool,
    ip_key: Option<String>,
    ip_result: Option<Result<clashlite::ipinfo::IpInfo, String>>,
    ip_busy: bool,
    ip_retried: bool,
    ip_rx: Option<async_channel::Receiver<Result<clashlite::ipinfo::IpInfo, String>>>,
    sites: Vec<SiteState>,
    /// Live card-layout draft while the editor is open; cleared on close so
    /// the persisted `prefs.dashboard` takes over again.
    dashboard_draft: Option<Dashboard>,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            window_secs: 60,
            history: false,
            editor_open: false,
            ip_masked: true,
            ip_key: None,
            ip_result: None,
            ip_busy: false,
            ip_retried: false,
            ip_rx: None,
            sites: (0..SITES.len()).map(|_| SiteState::default()).collect(),
            dashboard_draft: None,
        }
    }
}

thread_local! {
    static HOME: RefCell<HomeState> = RefCell::new(HomeState::default());
}

fn with_home<R>(f: impl FnOnce(&mut HomeState) -> R) -> R {
    HOME.with(|state| f(&mut state.borrow_mut()))
}

#[cfg(test)]
fn reset_for_test() {
    with_home(|s| *s = HomeState::default());
}

// ---------------------------------------------------------------------------
// Shared formatting / lookup helpers (ported from the NSH modules).
// ---------------------------------------------------------------------------

pub(crate) fn latency_color(pal: &Palette, ms: u64) -> Color {
    match ms {
        1..=99 => pal.mint,
        100..=299 => pal.accent,
        300..=500 => pal.warn,
        _ => pal.danger,
    }
}

fn bytes_fmt(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MiB", n as f64 / 1024. / 1024.)
    } else {
        format!("{:.2} GiB", n as f64 / 1024. / 1024. / 1024.)
    }
}

fn rate_fmt(value: u64) -> String {
    if value < 1024 {
        format!("{value} B/s")
    } else {
        clashlite::bandwidth::speed(value)
    }
}

fn split_metric(formatted: &str) -> (String, String) {
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (formatted.to_owned(), String::new()),
    }
}

fn age(time: u64) -> String {
    let f = &clashlite::i18n::t().files;
    if time == 0 {
        return f.never_updated.into();
    }
    match clashlite::subscriptions::now().saturating_sub(time) {
        0..60 => f.just_updated.into(),
        v @ 60..3600 => f.minutes_ago(v / 60),
        v @ 3600..86400 => f.hours_ago(v / 3600),
        v => f.days_ago(v / 86400),
    }
}

fn usage_line(u: &clashlite::subscriptions::Usage, now: u64) -> String {
    let f = &clashlite::i18n::t().files;
    let mut parts = Vec::new();
    if u.total > 0 {
        parts.push(f.usage(bytes_fmt(u.used()), bytes_fmt(u.total)));
    } else if u.used() > 0 {
        parts.push(f.used(bytes_fmt(u.used())));
    }
    if let Some(expire) = u.expire {
        let (y, m, d) = clashlite::logs::civil((expire / 86400) as i64);
        let date = format!("{y}-{m:02}-{d:02}");
        parts.push(if expire <= now {
            f.expired(date)
        } else {
            f.expires(date)
        });
    }
    parts.join("  ·  ")
}

/// Follows the selection from the first visible group down to the exit node.
pub(crate) fn exit_node(
    snapshot: &clashlite::proxy::Snapshot,
    mode: clashlite::proxy::ProxyMode,
) -> Option<(Vec<String>, String)> {
    let first = snapshot.groups.iter().find(|g| g.shown(mode))?;
    let mut path = vec![first.name.clone()];
    let mut now = first.now.clone();
    while let Some(next) = snapshot.groups.iter().find(|g| g.name == now) {
        if path.len() > 8 || path.contains(&next.name) {
            break;
        }
        path.push(next.name.clone());
        now = next.now.clone();
    }
    (!now.is_empty()).then_some((path, now))
}

pub(crate) fn node_region_code(name: &str, kind: Option<&str>) -> Option<String> {
    clashlite::regions::node_region(name, kind).map(|c| c.to_owned())
}

pub(crate) fn flag_emoji(code: &str) -> String {
    if code.is_empty() {
        return "🌐".to_owned();
    }
    let code = if code.eq_ignore_ascii_case("TW") {
        "CN"
    } else {
        code
    };
    code.chars()
        .map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32)).unwrap_or(c))
        .collect()
}

pub(crate) fn node_flag(name: &str, kind: Option<&str>) -> Option<String> {
    node_region_code(name, kind).map(|code| flag_emoji(&code))
}

pub(crate) fn country_flag(code: &str) -> Option<String> {
    (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then(|| flag_emoji(code))
}

pub(crate) fn without_flag(name: &str) -> &str {
    let flag = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(a), Some(b)) if flag(a) && flag(b) => chars.as_str().trim_start(),
        _ => name,
    }
}

fn mask_ip(ip: std::net::IpAddr) -> String {
    match ip.to_canonical() {
        std::net::IpAddr::V4(addr) => {
            let [a, b, ..] = addr.octets();
            format!("{a}.{b}.•••.•••")
        }
        std::net::IpAddr::V6(addr) => {
            let [a, b, c, d, e, f, ..] = addr.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}:{e:x}:{f:x}:••••:••••")
        }
    }
}

fn sleeping_cat_svg(is_dark: bool) -> String {
    let (pen, wire, cat, shade, line) = if is_dark {
        ("#9bb0cb", "#738aa9", "#303f54", "#3c506b", "#393e46")
    } else {
        ("#6783a6", "#849cba", "#f7faff", "#dce6f3", "#e3e6eb")
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 244 106" fill="none" stroke="{pen}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
<ellipse cx="145" cy="87" rx="85" ry="4" fill="{shade}" stroke="none"/>
<path d="M232 85H101M86 85H20" stroke="{line}" stroke-width="1.2"/>
<path d="M136 77C139 35 173 26 197 43C213 54 217 78 198 82H135Z" fill="{cat}"/>
<path d="M194 68C218 74 222 52 215 43C209 35 219 28 225 36C241 57 228 85 195 85H151Q140 84 143 76C146 68 174 69 194 68Z" fill="{shade}"/>
<path d="M220 56l10-1m-14 9 10 4m-20 0 6 10" stroke="{wire}" stroke-width="3"/>
<path d="M105 57Q102 42 108 28Q110 24 114 27L130 39Q142 36 153 39L169 27Q173 25 174 30Q179 44 176 56C194 78 166 85 142 85C112 85 90 77 105 57Z" fill="{cat}"/>
<path d="M111 43l1-9 8 7m42 0 8-7 1 9" fill="{shade}" stroke="none"/>
<path d="M119 61q4 5 9 0m23 0q4 5 9 0" stroke-width="2.6"/>
<path d="M137 67h5l-2.5 2.4Z" fill="{pen}"/>
<path d="M110 66l-12-2m12 6-10 2m69-6 12-2m-12 6 10 2" stroke-width="1.3"/>
<path d="M126 85H97C89 85 91 75 100 75h15m41 10h-11c-11 0-9-10 1-10h9" fill="{cat}"/>
<path d="M100 81l-1 3m6-3-1 3m41-3-1 3m6-3-1 3" stroke-width="1.25"/>
<path d="M98 84H56C27 84 29 59 44 61C57 63 51 81 32 81H17" stroke="{wire}" stroke-width="2.5"/>
<g transform="translate(20 76) rotate(-12)"><rect x="-12" y="0" width="13" height="9" rx="2" fill="{pen}" stroke="none"/><path d="M-13 2h-4m4 5h-4" stroke="{wire}"/></g>
<path d="M81 45h6l-6 7h6m-17-23h8l-8 9h8" stroke="{wire}" stroke-width="1.6"/>
</svg>"##
    )
}

// 96x48 equirectangular world land mask ('#' = land), same sampling as the
// NSH hero map, drawn as dots on a CPUI canvas.
const WORLD_W: usize = 96;
const WORLD_H: usize = 48;
pub(crate) const WORLD_MASK: [&str; WORLD_H] = [
    "................................................................................................",
    "..................................########......................................................",
    "....................####........###########.....................................................",
    "...............###########.....###########.........######.......########################........",
    "............###############....##########.......###########..###############################....",
    "..........##################....########......################################################..",
    ".........####################....######......#################################################..",
    "........######################....####......##################################################..",
    ".........#####################.............##################################################...",
    "...........###################............##################################################....",
    "...........###################...........###################################################....",
    "............#################...........###################################################.....",
    "............################...........###################################################......",
    ".............##############............##################################################.......",
    ".............#############............######.###########################################........",
    "..............###########.............#####..##########################################.........",
    "...............##########.............####...#########################################..##......",
    "...............#########.............#####...########################################...##......",
    "................########..............####..########################################...##.......",
    ".................#######..............#############################################...##........",
    "..................######.............#############################################...#..........",
    "...................#####............#############################################...............",
    "....................####...........#############################################................",
    ".....................###..........############################################..................",
    "......................##.........###########################################....................",
    ".......................#.........#########################################......................",
    "........................##.......#######################################..#.....................",
    ".........................####....########################.######..#####...##....................",
    "..........................######.######################...#####....###....##....................",
    "..........................############################....####.....##.....#.....................",
    "...........................##########################.....###......#............................",
    "...........................#########################.......#.......##....##.....................",
    "............................#######################................##...###.....................",
    "............................######################..................##.###...##.................",
    ".............................#####################.....................##...####................",
    "..............................###################...........................#####...............",
    "...............................#################...........................#######..............",
    "................................###############...........................########..............",
    ".................................#############............................#########.............",
    "..................................###########.............................#########.............",
    "...................................#########...............................#######..............",
    "....................................#######.................................#####.....#.........",
    ".....................................#####...........................................##.........",
    "......................................###...........................................##..........",
    ".......................................##.......................................................",
    "................................................................................................",
    "................................................................................................",
    "................................................................................................",
];

/// Major-hub coordinates (lon, lat) for the hero-map pin; full ISO coverage
/// stays with the NSH region map.
const HUBS: [(&str, f32, f32); 24] = [
    ("HK", 114.17, 22.32),
    ("TW", 121.56, 25.03),
    ("CN", 116.40, 39.90),
    ("JP", 139.69, 35.69),
    ("KR", 126.98, 37.57),
    ("SG", 103.82, 1.35),
    ("MY", 101.69, 3.139),
    ("TH", 100.50, 13.76),
    ("VN", 106.66, 10.82),
    ("PH", 120.98, 14.60),
    ("ID", 106.85, -6.21),
    ("IN", 72.88, 19.08),
    ("AE", 55.30, 25.27),
    ("TR", 28.98, 41.01),
    ("GB", -0.13, 51.51),
    ("DE", 13.40, 52.52),
    ("FR", 2.35, 48.86),
    ("NL", 4.90, 52.37),
    ("SE", 18.07, 59.33),
    ("CH", 8.54, 47.38),
    ("RU", 37.62, 55.75),
    ("US", -74.01, 40.71),
    ("CA", -79.38, 43.65),
    ("AU", 151.21, -33.87),
];

// ---------------------------------------------------------------------------
// Async polling: exit-IP lookup + site probes.
// ---------------------------------------------------------------------------

fn spawn_ip(route: clashlite::ipinfo::Route, retry_delay: bool) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        if retry_delay {
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        let _ = tx.send_blocking(clashlite::ipinfo::lookup(route));
    });
    with_home(|s| {
        s.ip_rx = Some(rx);
        s.ip_busy = true;
    });
}

/// Polls pending channels; returns true when a result landed this frame.
fn poll_async() -> bool {
    let mut landed = false;
    with_home(|s| {
        if let Some(rx) = &s.ip_rx {
            match rx.try_recv() {
                Ok(result) => {
                    landed = true;
                    s.ip_rx = None;
                    s.ip_busy = false;
                    s.ip_result = Some(result);
                }
                Err(async_channel::TryRecvError::Closed) => {
                    landed = true;
                    s.ip_rx = None;
                    s.ip_busy = false;
                    s.ip_result = Some(Err(clashlite::i18n::t().probes.test_interrupted.into()));
                }
                Err(async_channel::TryRecvError::Empty) => {}
            }
        }
        for site in &mut s.sites {
            if let Some(rx) = &site.rx {
                match rx.try_recv() {
                    Ok(result) => {
                        landed = true;
                        site.rx = None;
                        site.busy = false;
                        site.result = Some(result);
                    }
                    Err(async_channel::TryRecvError::Closed) => {
                        landed = true;
                        site.rx = None;
                        site.busy = false;
                        site.result =
                            Some(Err(clashlite::i18n::t().probes.test_interrupted.into()));
                    }
                    Err(async_channel::TryRecvError::Empty) => {}
                }
            }
        }
    });
    landed
}

fn wake(app: &CpuiApp) {
    if let Some(waker) = &app.waker {
        waker.wake();
    }
}

/// Preview-only: seed the IP result (and its sync key) so the offline
/// preview renders the same synthetic IP card as the NSH preview, whose
/// fetch closure returns fixed data. Key format must mirror `sync_ip`.
#[cfg(feature = "ui-preview")]
pub fn seed_preview_ip(s: &Status) {
    use clashlite::ipinfo::Route;
    let key = Route::current(s).map(|route| match route {
        Route::Local => format!("local|{:?}|{:?}", s.phase, s.network),
        Route::Proxy(port) => format!(
            "{port}|{:?}|{}|{}|{:?}|{:?}",
            s.network,
            s.started_at,
            s.yaml,
            s.mode,
            clashlite::session::groups()
                .and_then(|g| exit_node(&g, s.mode))
                .map(|(_, node)| node)
        ),
    });
    with_home(|state| {
        state.ip_key = key;
        state.ip_retried = true;
        state.ip_result = Some(Ok(clashlite::ipinfo::IpInfo {
            map_point: None,
            ip: "203.0.113.4".parse().expect("static ip"),
            city: "Shanghai".to_owned(),
            country: "CN".to_owned(),
            hosting: None,
            mobile: false,
            risk: None,
        }));
    });
}

/// Keeps the IP lookup keyed to the current route (NSH `sync_ip`): a key
/// change drops the old result and starts a fresh lookup for the new route.
fn sync_ip(app: &CpuiApp, s: &Status) -> Option<clashlite::ipinfo::Route> {
    use clashlite::ipinfo::Route;
    let route = Route::current(s);
    let key = route.map(|route| match route {
        Route::Local => format!("local|{:?}|{:?}", s.phase, s.network),
        Route::Proxy(port) => format!(
            "{port}|{:?}|{}|{}|{:?}|{:?}",
            s.network,
            s.started_at,
            s.yaml,
            s.mode,
            clashlite::session::groups()
                .and_then(|g| exit_node(&g, s.mode))
                .map(|(_, node)| node)
        ),
    });
    let changed = with_home(|state| {
        if state.ip_key != key {
            state.ip_key = key;
            state.ip_result = None;
            state.ip_rx = None;
            state.ip_busy = false;
            state.ip_retried = false;
            true
        } else {
            false
        }
    });
    if changed {
        if let Some(route) = route {
            spawn_ip(route, false);
            wake(app);
        }
    } else if let Some(route) = route {
        // Retry once after a short settle delay when the first lookup failed
        // right after a toggle/switch (NSH parity).
        let should_retry = with_home(|state| {
            !state.ip_retried
                && !state.ip_busy
                && state.ip_rx.is_none()
                && matches!(state.ip_result, Some(Err(_)))
        });
        if should_retry {
            with_home(|state| {
                state.ip_retried = true;
                state.ip_result = None;
            });
            spawn_ip(route, true);
            wake(app);
        }
    }
    route
}

fn run_site(index: usize, route: clashlite::ipinfo::Route) {
    let url = format!("https://{}/", SITES[index].1);
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(probe_site(&url, route));
    });
    with_home(|s| {
        s.sites[index].busy = true;
        s.sites[index].rx = Some(rx);
    });
}

fn probe_site(url: &str, route: clashlite::ipinfo::Route) -> Result<(u16, u64), String> {
    use clashlite::ipinfo::Route;
    let t = clashlite::i18n::t();
    let (bypass, proxy) = match route {
        Route::Local => ("*", String::new()),
        Route::Proxy(port) => ("", format!("http://127.0.0.1:{port}")),
    };
    let output = clashlite::subscriptions::curl()
        .map_err(|_| t.probes.no_curl.to_owned())?
        .args([
            "-q",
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
            "%{http_code} %{time_total}\n",
            url,
        ])
        .output()
        .map_err(|_| t.probes.no_curl.to_owned())?;
    if !output.status.success() {
        return Err(if output.status.code() == Some(28) {
            t.probes.timeout.to_owned()
        } else {
            t.probes.connect_failed.to_owned()
        });
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (code, secs) = text
        .trim()
        .split_once(' ')
        .ok_or_else(|| t.probes.no_response.to_owned())?;
    let code: u16 = code
        .parse()
        .ok()
        .filter(|c| (100..600).contains(c))
        .ok_or_else(|| t.probes.no_response.to_owned())?;
    let seconds: f64 = secs
        .trim()
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite() && *v >= 0.)
        .ok_or_else(|| t.probes.no_response.to_owned())?;
    Ok((code, ((seconds * 1000.).round() as u64).max(1)))
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    poll_async();
    let s: Arc<Status> = app.status.clone();
    let dashboard = with_home(|state| state.dashboard_draft).unwrap_or(s.prefs.dashboard);
    let strings = clashlite::i18n::t();

    // Header row: page title + card-editor toggle (NSH has no start/stop here).
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .h(c::PAGE_HEADER_H)
            .items_center()
            .gap(8.0),
    )
    .children(|ui| {
        c::page_title(ui, pal, strings.pages.home);
        ui.spacer();
        let editor_open = with_home(|state| state.editor_open);
        if c::ghost_icon_action(
            ui,
            pal,
            &mut app.assets,
            "sliders-horizontal",
            include_str!("../../../assets/ui/sliders-horizontal.svg"),
            strings.shell.edit_cards,
            true,
        ) {
            with_home(|state| {
                state.editor_open = !state.editor_open;
                state.dashboard_draft = if state.editor_open {
                    Some(s.prefs.dashboard)
                } else {
                    None
                };
            });
            let _ = editor_open;
        }
    });

    if with_home(|state| state.editor_open) {
        card_editor(ui, app, pal, dashboard);
    }

    let empty = s.yaml.is_empty();
    let empty_jump = empty && s.phase == Phase::Idle && !s.library.busy;
    let warning = commands::takeover_warning(&s);
    let show_proxy_warn = warning.is_some()
        || s.system_proxy.as_ref().is_some_and(|p| {
            matches!(
                p.owner,
                clashlite::network::ProxyOwner::External | clashlite::network::ProxyOwner::Unknown
            ) || (s.network.system() && p.owner == clashlite::network::ProxyOwner::None)
        });

    if empty_jump {
        empty_jump_card(ui, app, pal, &s, show_proxy_warn);
    } else {
        c::card(ui, pal, |ui| {
            hero(ui, app, pal, &s, dashboard, show_proxy_warn);
        });
    }

    if dashboard.traffic {
        c::card(ui, pal, |ui| {
            traffic_card(ui, app, pal, &s);
        });
    }

    bottom_grid(ui, app, pal, &s, dashboard);
}

fn card_editor(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, current: Dashboard) {
    let d = &clashlite::i18n::t().dashboard;
    let current = with_home(|state| state.dashboard_draft).unwrap_or(current);
    c::card(ui, pal, |ui| {
        ui.text(d.customize.to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_semibold()
            .text_color(pal.ink);
        ui.text(d.customize_hint.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        let mut layout = current;
        for (label, key) in [
            (d.traffic, 0usize),
            (d.ip, 1),
            (d.subscription, 2),
            (d.groups, 3),
            (d.sites, 4),
        ] {
            let mut on = match key {
                0 => layout.traffic,
                1 => layout.ip,
                2 => layout.subscription,
                3 => layout.groups,
                _ => layout.sites,
            };
            if c::switch_tile(ui, pal, label, "", &mut on, true) {
                match key {
                    0 => layout.traffic = on,
                    1 => layout.ip = on,
                    2 => layout.subscription = on,
                    3 => layout.groups = on,
                    _ => layout.sites = on,
                }
                with_home(|state| state.dashboard_draft = Some(layout));
                clashlite::session::send(Message::Set(Change::Dashboard(layout)));
            }
        }
        ui.text(d.proxy_switch_style.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .font_semibold()
            .text_color(pal.ink);
        let styles = [
            ProxySwitchStyle::Standard,
            ProxySwitchStyle::Compact,
            ProxySwitchStyle::Detailed,
        ];
        let style_labels = [
            d.proxy_switch_standard,
            d.proxy_switch_compact,
            d.proxy_switch_detailed,
        ];
        let mut style_idx = styles
            .iter()
            .position(|st| *st == layout.proxy_switch_style)
            .unwrap_or(1);
        if c::segmented_bar(ui, pal, d.proxy_switch_style, &mut style_idx, &style_labels) {
            layout.proxy_switch_style = styles[style_idx];
            with_home(|state| state.dashboard_draft = Some(layout));
            clashlite::session::send(Message::Set(Change::Dashboard(layout)));
        }
        ui.row().gap(8.0).items_center().children(|ui| {
            if c::action(ui, d.reset, true) {
                with_home(|state| state.dashboard_draft = Some(Dashboard::default()));
                clashlite::session::send(Message::Set(Change::Dashboard(Dashboard::default())));
            }
            ui.spacer();
            if c::primary_action(ui, clashlite::i18n::t().common.close, true) {
                with_home(|state| {
                    state.editor_open = false;
                    state.dashboard_draft = None;
                });
            }
        });
    });
    let _ = app;
}

fn empty_jump_card(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    s: &Status,
    show_proxy_warn: bool,
) {
    let strings = clashlite::i18n::t();
    // NSH `empty_subscription_jump_card`: 112px tinted hero, whole-card
    // button to Subscriptions, accent import prompt with arrow, cat right.
    let jump_bg = if pal.dark {
        Color::hex(0x242e3e)
    } else {
        Color::hex(0xedf2f9)
    };
    let jump_hover = if pal.dark {
        Color::hex(0x2a364a)
    } else {
        Color::hex(0xe4edf8)
    };
    let mut clicked = false;
    c::hover_look(
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .h(112.0)
                .px(24.0)
                .rounded(tokens::CARD_RADIUS)
                .bg(jump_bg)
                .items_center()
                .justify_between()
                .gap(16.0),
        ),
        jump_hover,
        Some(tokens::PRESSED_OPACITY),
    )
    .children(|ui| {
        ui.container(Style::column().fill().justify_center().gap(10.0))
            .children(|ui| {
                ui.text(strings.groups.empty_title.to_owned())
                    .text_size(tokens::TEXT_TITLE)
                    .font_semibold()
                    .text_color(pal.ink);
                ui.row().gap(6.0).items_center().children(|ui| {
                    ui.text(strings.common.import_subscription.to_owned())
                        .text_size(tokens::TEXT_BODY)
                        .font_medium()
                        .text_color(pal.accent);
                    if let Some(bitmap) = app.assets.bitmap(
                        "arrow-right",
                        include_str!("../../../assets/ui/arrow-right.svg"),
                        30,
                        Some(pal.accent),
                    ) {
                        ui.image(&bitmap).size(15.0, 15.0).alt("›".to_owned());
                    }
                });
            });
        let svg = sleeping_cat_svg(pal.dark);
        if let Some(bitmap) = app.assets.bitmap_rect("home-cat", &svg, 356, 152, None) {
            ui.image(&bitmap).size(178.0, 76.0).alt(String::new());
        }
        clicked = c::overlay_click(ui, strings.common.import_subscription, true);
    });
    if clicked {
        app.navigate(Page::Files);
    }
    if show_proxy_warn {
        use clashlite::network::ProxyOwner;
        let (label, endpoint) = match s.system_proxy.as_ref() {
            None => (strings.system_proxy.unknown, String::new()),
            Some(proxy) => {
                let label = match proxy.owner {
                    ProxyOwner::External => strings.system_proxy.external_app,
                    ProxyOwner::Unknown => strings.system_proxy.owner_unknown,
                    ProxyOwner::None => strings.system_proxy.inactive,
                    ProxyOwner::Ours => strings.system_proxy.managed,
                };
                let endpoint = proxy.endpoints.join(strings.common.list_separator);
                (label, endpoint)
            }
        };
        ui.row().gap(8.0).items_center().px(6.0).children(|ui| {
            c::status_dot(ui, pal.warn, 7.0);
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
            ui.spacer();
            if !endpoint.is_empty() {
                ui.text(endpoint)
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
            }
        });
    }
    if s.recovery {
        ui.text(strings.home.note.recovery.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.warn);
    }
}

fn hero(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    s: &Status,
    dashboard: Dashboard,
    show_proxy_warn: bool,
) {
    let strings = clashlite::i18n::t();
    let running = s.phase == Phase::Running;
    let proxy_active = running && s.network.active();
    let empty = s.yaml.is_empty();
    let phase = match s.phase {
        Phase::Running if proxy_active => strings.home.service,
        Phase::Running => strings.home.ready,
        Phase::Starting => strings.home.starting,
        Phase::Idle if s.library.busy => strings.phase.processing,
        Phase::Idle if empty => strings.phase.no_profile,
        Phase::Idle if s.error.is_some() => strings.phase.stopped,
        Phase::Idle if s.available && !empty => strings.home.ready,
        Phase::Idle => strings.home.idle,
        Phase::Connecting => strings.home.connecting,
    };
    let hint: String = if running {
        strings.home.hint_running(s.mode.label(), &s.endpoint)
    } else if s.phase == Phase::Starting {
        strings.home.hint_starting.into()
    } else if s.library.busy {
        strings.home.hint_processing.into()
    } else if empty {
        strings.home.hint_empty.into()
    } else {
        s.prefs.mixed_port.map_or_else(
            || strings.home.profile_ports.to_string(),
            |p| strings.home.mixed_port(p),
        )
    };
    let hero_color = if s.error.is_some() || s.network_error.is_some() {
        pal.danger
    } else if proxy_active {
        pal.mint
    } else {
        pal.muted
    };
    let snapshot = if running {
        clashlite::session::groups()
    } else {
        None
    };
    let active_node = snapshot.as_ref().and_then(|snap| {
        exit_node(snap, s.mode).map(|(_, name)| {
            let node = snap.nodes.get(&name);
            let kind = node.map(|n| n.kind.as_str());
            let flag = node_flag(&name, kind);
            let delay = node.and_then(|n| n.delay);
            (name, flag, delay)
        })
    });
    let pin_code = if s.mode == clashlite::proxy::ProxyMode::Direct {
        None
    } else {
        with_home(|state| state.ip_result.clone())
            .and_then(|r| r.ok())
            .map(|info| info.country)
            .filter(|c| !c.is_empty())
            .or_else(|| {
                active_node.as_ref().and_then(|(name, _, _)| {
                    let kind = snapshot
                        .as_ref()
                        .and_then(|snap| snap.nodes.get(name))
                        .map(|n| n.kind.as_str());
                    node_region_code(name, kind).filter(|c| !c.is_empty())
                })
            })
    };

    ui.container(Style::row().w(Sizing::FILL).items_center().gap(12.0))
        .children(|ui| {
            ui.container(Style::column().fill().min_h(MAP_H).justify_center().gap(6.0))
                .children(|ui| {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        c::status_dot(ui, hero_color, 8.0);
                        ui.text(phase.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .font_semibold()
                            .text_color(pal.ink);
                        if proxy_active && s.proxy_started_at != 0 {
                            let time =
                                clashlite::subscriptions::now().saturating_sub(s.proxy_started_at);
                            ui.text(format!(
                                "{:02}:{:02}:{:02}",
                                time / 3600,
                                time / 60 % 60,
                                time % 60
                            ))
                            .text_size(tokens::TEXT_SMALL)
                            .font_medium()
                            .text_color(pal.muted);
                        }
                    });
                    match &active_node {
                        Some((node_name, flag, delay)) => {
                            let display = without_flag(node_name).to_owned();
                            let node_testing = s.delay_node.as_deref() == Some(node_name.as_str());
                            let can_test = running && !s.testing();
                            c::hover_fill_look(
                                ui.container(
                                    Style::row()
                                        .items_center()
                                        .gap(8.0)
                                        .px(4.0)
                                        .mx(-4.0)
                                        .rounded(tokens::CONTROL_RADIUS),
                                ),
                                pal,
                            )
                            .children(|ui| {
                                if let Some(flag) = flag {
                                    ui.text(flag.clone()).text_size(20.0);
                                }
                                ui.text(display.clone())
                                    .text_size(tokens::TEXT_PAGE)
                                    .text_color(pal.ink)
                                    .font_bold();
                                if let Some(bitmap) = app.assets.bitmap(
                                    "chevron-down",
                                    include_str!("../../../assets/ui/chevron-down.svg"),
                                    32,
                                    Some(pal.muted),
                                ) {
                                    ui.image(&bitmap).size(16.0, 16.0).alt(display.clone());
                                }
                                if c::overlay_click(ui, &display, true) {
                                    app.navigate(Page::Proxy);
                                }
                            });
                            ui.row().gap(8.0).items_center().children(|ui| {
                                delay_control(
                                    ui,
                                    app,
                                    pal,
                                    node_name,
                                    *delay,
                                    node_testing,
                                    can_test,
                                );
                                if ui.window_size().0 >= 940.0 {
                                    ui.container(Style::column().w(1.0).h(12.0).bg(pal.edge))
                                        .children(|_| {});
                                }
                                port_control(ui, pal, app, s.http_port);
                            });
                        }
                        None => {
                            let hint_text =
                                if running && (s.http_port.is_some() || s.endpoint.is_empty()) {
                                    s.mode.label().to_owned()
                                } else {
                                    hint.clone()
                                };
                            ui.text(hint_text)
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                            if running {
                                port_control(ui, pal, app, s.http_port);
                            }
                        }
                    }
                });
            world_map(ui, pal, pin_code.as_deref());
            if empty && s.phase == Phase::Idle {
                let r = ui
                    .button(strings.common.import_subscription.to_owned())
                    .primary()
                    .aria_label(strings.common.import_subscription.to_owned())
                    .response();
                c::pointer_cursor(ui, &r, true);
                if r.clicked() {
                    app.navigate(Page::Files);
                }
            }
        });

    c::divider(ui, pal);

    // Controls row: proxy/TUN switches (left), large mode capsule (right).
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .items_center()
            .gap(8.0)
            .flex_wrap(),
    )
    .children(|ui| {
        for (key, glyph, label, active) in [
            (
                "system",
                include_str!("../../../assets/ui/link.svg"),
                strings.common.system_proxy,
                s.network.system(),
            ),
            (
                "tun",
                include_str!("../../../assets/ui/route.svg"),
                strings.common.tun_mode,
                s.network.tun(),
            ),
        ] {
            if key == "tun" && !clashlite::network::tun_supported() {
                continue;
            }
            let enabled = commands::can_toggle(s, key, active);
            let authorizing =
                (key == "tun" && s.tun_authorizing) || (key == "system" && s.proxy_authorizing);
            let warning = commands::takeover_warning(s);
            let detail_owned: String = if authorizing {
                strings.home.waiting_auth.into()
            } else if key == "system" && cfg!(target_os = "macos") {
                if active {
                    warning
                        .map(|w| w.to_owned())
                        .unwrap_or_else(|| strings.home.takeover_active.into())
                } else {
                    strings.home.takeover_off.into()
                }
            } else if active {
                strings.common.on.into()
            } else {
                strings.common.off.into()
            };
            let note: Option<String> = if authorizing {
                Some(strings.home.waiting_auth.into())
            } else if key == "system" {
                warning.map(|w| w.to_owned())
            } else {
                None
            };
            let mut on = active;
            if proxy_switch(
                ui,
                app,
                pal,
                dashboard.proxy_switch_style,
                glyph,
                label,
                &detail_owned,
                note.as_deref(),
                &mut on,
                enabled,
            ) && on != active
                && let Some(msg) = commands::command(key, s)
            {
                clashlite::session::send(msg);
            }
        }
        ui.spacer();
        mode_bar(ui, app, pal, s, running);
    });

    if s.restart_exhausted {
        ui.row().children(|ui| {
            if c::action(ui, strings.home.retry_now, commands::can_start(s)) {
                clashlite::session::send(Message::Run(Action::Start));
            }
        });
    }
    if show_proxy_warn {
        system_proxy_status(ui, pal, s);
    }
    if s.recovery {
        ui.text(strings.home.note.recovery.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.warn);
    }
}

fn region_label(code: &str) -> Option<&'static str> {
    // Region names matching the shared region data (data, not UI copy).
    Some(match code {
        "CN" => "中国",       // l10n: data
        "HK" => "中国香港",   // l10n: data
        "TW" => "台湾",       // l10n: data
        "JP" => "日本",       // l10n: data
        "KR" => "韩国",       // l10n: data
        "SG" => "新加坡",     // l10n: data
        "MY" => "马来西亚",   // l10n: data
        "TH" => "泰国",       // l10n: data
        "VN" => "越南",       // l10n: data
        "PH" => "菲律宾",     // l10n: data
        "ID" => "印度尼西亚", // l10n: data
        "IN" => "印度",       // l10n: data
        "AE" => "阿联酋",     // l10n: data
        "TR" => "土耳其",     // l10n: data
        "GB" => "英国",       // l10n: data
        "DE" => "德国",       // l10n: data
        "FR" => "法国",       // l10n: data
        "NL" => "荷兰",       // l10n: data
        "SE" => "瑞典",       // l10n: data
        "CH" => "瑞士",       // l10n: data
        "RU" => "俄罗斯",     // l10n: data
        "US" => "美国",       // l10n: data
        "CA" => "加拿大",     // l10n: data
        "AU" => "澳大利亚",   // l10n: data
        _ => return None,
    })
}

const WORLD_LAT_MAX: f32 = 80.0;
const WORLD_LAT_MIN: f32 = -60.0;
/// NSH regional map viewport (`region_map::MAP_W`/`MAP_H`).
const MAP_W: f32 = 240.0;
const MAP_H: f32 = 108.0;

fn is_land(lon: f32, lat: f32) -> bool {
    if !(WORLD_LAT_MIN..=WORLD_LAT_MAX).contains(&lat) {
        return false;
    }
    let wrapped = ((lon + 180.0).rem_euclid(360.0)) / 360.0;
    let col = ((wrapped * WORLD_W as f32).floor() as usize).min(WORLD_W - 1);
    let row_f = (WORLD_LAT_MAX - lat) / (WORLD_LAT_MAX - WORLD_LAT_MIN) * WORLD_H as f32;
    let row = (row_f.floor().max(0.0) as usize).min(WORLD_H - 1);
    WORLD_MASK[row].as_bytes().get(col) == Some(&b'#')
}

fn world_map(ui: &mut Ui<'_>, pal: &Palette, pin_code: Option<&str>) {
    let pin = pin_code.and_then(|code| {
        HUBS.iter()
            .find(|(c, _, _)| c.eq_ignore_ascii_case(code))
            .map(|(_, lon, lat)| (*lon, *lat))
    });
    let accent = pal.accent;
    let label = pin_code.and_then(region_label);
    if let Some((lon, lat)) = pin {
        // NSH `region_map_view`: zoomed regional dot crop (86°×42°) centered
        // on the hub, fading at the edges, glowing pin, label right of pin.
        let span_lon = 86.0_f32;
        let span_lat = 42.0_f32;
        let lon_min = lon - span_lon * 0.48;
        let lat_max = (lat + span_lat * 0.60).clamp(WORLD_LAT_MIN + span_lat, WORLD_LAT_MAX);
        let pin_x = ((lon - lon_min) / span_lon * MAP_W).clamp(24.0, MAP_W - 72.0);
        let pin_y = ((lat_max - lat) / span_lat * MAP_H).clamp(18.0, MAP_H - 18.0);
        let ring = if pal.dark {
            Color::hex(0x1d1f23)
        } else {
            Color::hex(0xffffff)
        };
        ui.container(Style::default().w(MAP_W).h(MAP_H))
            .children(|ui| {
                ui.canvas(MAP_W, MAP_H).paint(move |p| {
                    let (w, h) = p.size();
                    if w <= 0.0 || h <= 0.0 {
                        return;
                    }
                    let step = 5.5_f32;
                    let cols = (w / step).floor() as usize;
                    let rows = (h / step).floor() as usize;
                    for r in 0..rows {
                        let y = (r as f32 + 0.5) * step;
                        let v = y / h;
                        let fade_y = (v / 0.14).min(1.0).min(((1.0 - v) / 0.14).min(1.0));
                        let plat = lat_max - v * span_lat;
                        for cix in 0..cols {
                            let x = (cix as f32 + 0.5) * step;
                            let u = x / w;
                            let fade_x = ((u - 0.04) / 0.34).clamp(0.0, 1.0)
                                * (((1.0 - u) / 0.08).clamp(0.0, 1.0));
                            if fade_x <= 0.04 {
                                continue;
                            }
                            let plon = lon_min + u * span_lon;
                            if !is_land(plon, plat) {
                                continue;
                            }
                            let alpha = (0.44 * fade_x * fade_y).clamp(0.04, 0.46);
                            p.rounded(
                                Rect::new(x - 1.4, y - 1.4, 2.8, 2.8),
                                1.4,
                                accent.alpha(alpha),
                            );
                        }
                    }
                    for (radius, color) in [
                        (17.0_f32, accent.alpha(0.11)),
                        (9.5, accent.alpha(0.22)),
                        (5.2, ring),
                        (3.6, accent),
                    ] {
                        p.rounded(
                            Rect::new(pin_x - radius, pin_y - radius, radius * 2.0, radius * 2.0),
                            radius,
                            color,
                        );
                    }
                });
                if let Some(name) = label {
                    ui.container(
                        Style::default()
                            .absolute()
                            .left(pin_x + 12.0)
                            .top((pin_y - 9.0).max(4.0)),
                    )
                    .children(|ui| {
                        ui.text(name.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .font_semibold()
                            .text_color(accent);
                    });
                }
            });
        return;
    }
    // No pin: plain whole-world dot view (NSH `world_view`, 168×84) centered
    // inside the fixed MAP_W×MAP_H slot so toggling status never jumps the hero.
    let dot = pal.muted.alpha(0.55);
    ui.container(
        Style::column()
            .w(MAP_W)
            .h(MAP_H)
            .items_center()
            .justify_center(),
    )
    .children(|ui| {
        ui.canvas(168.0, 84.0).paint(move |p| {
            let (w, h) = p.size();
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let step_x = w / WORLD_W as f32;
            let step_y = h / WORLD_H as f32;
            for (row, line) in WORLD_MASK.iter().enumerate() {
                for (col, ch) in line.chars().enumerate() {
                    if ch != '#' {
                        continue;
                    }
                    let cx = (col as f32 + 0.5) * step_x;
                    let cy = (row as f32 + 0.5) * step_y;
                    let r = step_x.min(step_y) * 0.32;
                    p.rounded(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), r, dot);
                }
            }
        });
    });
}

fn mode_bar(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, s: &Status, running: bool) {
    use clashlite::proxy::ProxyMode;
    let mut idx = ProxyMode::ALL
        .iter()
        .position(|m| *m == s.mode)
        .unwrap_or(0);
    // NSH `mode_bar_wide`: Rule = route glyph, Global = wifi glyph (the
    // Proxy page glyph), Direct = arrow-right; 44px hero pill, equal stops.
    let items: [(&str, Option<(&str, &str)>); 3] = [
        (
            ProxyMode::Rule.label(),
            Some(("route", include_str!("../../../assets/ui/route.svg"))),
        ),
        (
            ProxyMode::Global.label(),
            Some(("wifi", include_str!("../../../assets/ui/wifi.svg"))),
        ),
        (
            ProxyMode::Direct.label(),
            Some((
                "arrow-right",
                include_str!("../../../assets/ui/arrow-right.svg"),
            )),
        ),
    ];
    if c::segmented_bar_icons(
        ui,
        pal,
        &mut app.assets,
        clashlite::i18n::t().mode.title,
        &mut idx,
        &items,
        c::SEGMENTED_BAR_H_HERO,
    ) && running
    {
        clashlite::session::send(Message::Proxy(clashlite::proxy::Request::Mode(
            ProxyMode::ALL[idx],
        )));
    }
}

fn delay_control(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    node_name: &str,
    delay: Option<u64>,
    node_testing: bool,
    can_test: bool,
) {
    let h = &clashlite::i18n::t().home;
    let enabled = can_test && !node_testing;
    let (label, color) = if node_testing {
        (h.testing_delay.to_owned(), pal.muted)
    } else if let Some(ms) = delay.filter(|&ms| ms > 0) {
        (format!("{ms} ms"), latency_color(pal, ms))
    } else if delay == Some(0) {
        (h.delay_failed.to_owned(), pal.warn)
    } else {
        (h.click_test_delay.to_owned(), pal.muted)
    };
    let tip = if node_testing {
        h.testing_delay
    } else if delay.is_some() {
        h.retest_delay
    } else {
        h.click_test_delay
    };
    let probe = |ui: &mut Ui<'_>| {
        clashlite::session::send(Message::Proxy(clashlite::proxy::Request::NodeDelay(
            node_name.to_owned(),
        )));
        let _ = ui;
    };
    let container = ui.container(
        Style::row()
            .items_center()
            .gap(6.0)
            .px(4.0)
            .mx(-4.0)
            .rounded(tokens::CONTROL_RADIUS),
    );
    let container = if enabled {
        c::hover_fill_look(container, pal)
    } else {
        container
    };
    container.children(|ui| {
        if let Some(bitmap) = app.assets.bitmap(
            "zap",
            include_str!("../../../assets/ui/zap.svg"),
            32,
            Some(color),
        ) {
            ui.image(&bitmap).size(15.0, 15.0).alt(tip.to_owned());
        }
        ui.text(label)
            .text_size(tokens::TEXT_SMALL)
            .text_color(color)
            .font_medium()
            .tabular_nums(true);
        if c::overlay_response(ui, tip, enabled, Some(tip.to_owned())).clicked() {
            probe(ui);
        }
        if let Some(bitmap) = app.assets.bitmap(
            "refresh",
            include_str!("../../../assets/ui/refresh.svg"),
            32,
            Some(pal.muted),
        ) {
            let r = ui
                .button(tip.to_owned())
                .ghost()
                .small()
                .icon(&bitmap)
                .icon_only()
                .disabled(!enabled)
                .aria_label(tip.to_owned())
                .tooltip(tip.to_owned())
                .response();
            c::pointer_cursor(ui, &r, enabled);
            if r.clicked() {
                probe(ui);
            }
        }
    });
}

fn port_control(ui: &mut Ui<'_>, pal: &Palette, app: &mut CpuiApp, port: Option<u16>) {
    let h = &clashlite::i18n::t().home;
    match port {
        Some(p) => {
            ui.row().gap(6.0).items_center().children(|ui| {
                ui.text(format!("{} {p}", h.proxy_port))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted)
                    .tabular_nums(true);
                if let Some(bitmap) = app.assets.bitmap(
                    "copy",
                    include_str!("../../../assets/ui/copy.svg"),
                    32,
                    Some(pal.muted),
                ) {
                    let r = ui
                        .button(h.copy_port.to_owned())
                        .ghost()
                        .small()
                        .icon(&bitmap)
                        .icon_only()
                        .aria_label(h.copy_port.to_owned())
                        .tooltip(h.copy_port.to_owned())
                        .response();
                    c::pointer_cursor(ui, &r, true);
                    if r.clicked() {
                        ui.copy_text(p.to_string());
                        app.notify(ToastLevel::Info, h.port_copied(p));
                    }
                }
            });
        }
        None => {
            ui.text(format!("{} —", h.proxy_port))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
    }
}

/// The three `ProxySwitchStyle` presentations (NSH `proxy_switch` parity).
#[allow(clippy::too_many_arguments)]
fn proxy_switch(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    style: ProxySwitchStyle,
    svg: &str,
    label: &str,
    detail: &str,
    note: Option<&str>,
    on: &mut bool,
    enabled: bool,
) -> bool {
    // Mirrors the NSH `proxy_switch` arms (components.rs).
    let icon_color = if *on { pal.accent } else { pal.muted };
    let key = if label == clashlite::i18n::t().common.tun_mode {
        "route"
    } else {
        "link"
    };
    let icon = app.assets.bitmap(key, svg, 36, Some(icon_color));
    let mut changed = false;
    let overlay = |ui: &mut Ui<'_>, changed: &mut bool, on: &mut bool| {
        if c::overlay_click(ui, label, enabled) {
            *on = !*on;
            *changed = true;
        }
    };
    match style {
        ProxySwitchStyle::Standard => {
            let container = ui.container(
                Style::row()
                    .min_h(36.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(12.0)
                    .items_center()
                    .justify_between()
                    .rounded(tokens::CONTROL_RADIUS),
            );
            let container = if enabled {
                c::hover_fill_look(container, pal)
            } else {
                container
            };
            container.children(|ui| {
                ui.column().gap(1.0).children(|ui| {
                    ui.text(label.to_owned())
                        .text_size(tokens::TEXT_BODY)
                        .font_semibold()
                        .text_color(pal.ink);
                    if let Some(note) = note {
                        ui.text(note.to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.muted);
                    }
                });
                changed = c::switch(ui, pal, label, on, enabled);
            });
            changed
        }
        ProxySwitchStyle::Compact => {
            // NSH compact: on-state hovers at 0.92 opacity; off-state
            // hovers with `hover_fill`.
            let container = ui.container(
                Style::column()
                    .min_h(46.0)
                    .py(6.0)
                    .px(12.0)
                    .gap(2.0)
                    .items_center()
                    .justify_center()
                    .rounded(tokens::CONTROL_RADIUS)
                    .border(1.0, if *on { pal.selected_edge } else { pal.edge })
                    .bg(if *on {
                        pal.selected_fill
                    } else {
                        pal.surface_alt
                    }),
            );
            let container = if !enabled {
                container
            } else if *on {
                container
                    .hover(|s| s.opacity(0.92))
                    .active(|s| s.opacity(tokens::PRESSED_OPACITY))
            } else {
                c::hover_fill_look(container, pal)
            };
            container.children(|ui| {
                ui.row().gap(8.0).items_center().children(|ui| {
                    if let Some(bitmap) = &icon {
                        ui.image(bitmap).size(16.0, 16.0).alt(label.to_owned());
                    }
                    ui.text(label.to_owned())
                        .text_size(tokens::TEXT_BODY)
                        .font_semibold()
                        .text_color(if *on { pal.accent } else { pal.ink });
                    ui.container(Style::row().w(14.0).items_center())
                        .children(|ui| {
                            if *on {
                                ui.text("✓".to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.accent)
                                    .font_bold();
                            }
                        });
                });
                if let Some(note) = note {
                    ui.text(note.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(icon_color);
                }
                overlay(ui, &mut changed, on);
            });
            changed
        }
        ProxySwitchStyle::Detailed => {
            let container = ui.container(
                Style::row()
                    .min_w(136.0)
                    .min_h(44.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(12.0)
                    .items_center()
                    .rounded(tokens::CONTROL_RADIUS),
            );
            let container = if enabled {
                c::hover_fill_look(container, pal)
            } else {
                container
            };
            container.children(|ui| {
                if let Some(bitmap) = &icon {
                    ui.image(bitmap).size(18.0, 18.0).alt(label.to_owned());
                }
                ui.column().gap(1.0).children(|ui| {
                    ui.text(label.to_owned())
                        .text_size(tokens::TEXT_BODY)
                        .font_semibold()
                        .text_color(pal.ink);
                    ui.text(detail.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(icon_color);
                });
                overlay(ui, &mut changed, on);
            });
            changed
        }
    }
}

fn system_proxy_detail(proxy: &clashlite::network::SystemProxy) -> String {
    let strings = clashlite::i18n::t();
    let mut parts = Vec::new();
    if !proxy.endpoints.is_empty() {
        parts.push(
            strings
                .system_proxy
                .current(proxy.endpoints.join(strings.common.list_separator)),
        );
    }
    if proxy.automatic {
        parts.push(strings.system_proxy.automatic.into());
    }
    if proxy.incomplete {
        parts.push(strings.system_proxy.incomplete.into());
    }
    if parts.is_empty() {
        strings.system_proxy.no_address.into()
    } else {
        parts.join(" · ")
    }
}

fn system_proxy_status(ui: &mut Ui<'_>, pal: &Palette, s: &Status) {
    use clashlite::network::ProxyOwner;
    let strings = clashlite::i18n::t();
    let takeover_on = s.network.system();
    let (warn, color, label, detail): (bool, Color, &str, String) = match s.system_proxy.as_ref() {
        None => (
            true,
            pal.warn,
            strings.system_proxy.unknown,
            strings.system_proxy.unknown_detail.to_string(),
        ),
        Some(proxy) => match proxy.owner {
            ProxyOwner::None if takeover_on => (
                true,
                pal.warn,
                strings.system_proxy.inactive,
                strings.system_proxy.inactive_detail.to_string(),
            ),
            ProxyOwner::None => (
                false,
                pal.muted,
                strings.system_proxy.off,
                strings.system_proxy.mac_none.to_string(),
            ),
            ProxyOwner::Ours => (
                false,
                pal.accent,
                strings.system_proxy.managed,
                system_proxy_detail(proxy),
            ),
            ProxyOwner::Unknown => (
                true,
                pal.warn,
                strings.system_proxy.owner_unknown,
                strings
                    .system_proxy
                    .owner_unknown_detail(system_proxy_detail(proxy)),
            ),
            ProxyOwner::External => (
                true,
                pal.warn,
                strings.system_proxy.external_app,
                system_proxy_detail(proxy),
            ),
        },
    };
    let bg = if warn {
        if pal.dark {
            Color::hex(0x342f25)
        } else {
            Color::hex(0xfff7e5)
        }
    } else {
        pal.surface_alt
    };
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_start()
            .p(12.0)
            .rounded(tokens::SUBCARD_RADIUS)
            .bg(bg),
    )
    .children(|ui| {
        c::status_dot(ui, color, 8.0);
        ui.container(Style::column().fill().gap(2.0))
            .children(|ui| {
                ui.text(label.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .font_medium()
                    .text_color(if warn { pal.warn } else { pal.ink });
                ui.text(detail)
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
            });
    });
}

// ---------------------------------------------------------------------------
// Traffic card
// ---------------------------------------------------------------------------

fn traffic_card(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, s: &Status) {
    let d = &clashlite::i18n::t().dashboard;
    let history = with_home(|state| state.history);
    if history {
        traffic_history(ui, pal, s);
        return;
    }
    let secs = with_home(|state| state.window_secs);
    ui.row()
        .w(Sizing::FILL)
        .gap(12.0)
        .items_center()
        .children(|ui| {
            // NSH `title_link`: TEXT_TITLE SemiBold ink + muted chevron.
            let mut clicked = false;
            c::hover_fill_look(
                ui.container(
                    Style::row()
                        .items_center()
                        .gap(4.0)
                        .h(28.0)
                        .px(4.0)
                        .ml(-4.0)
                        .rounded(tokens::CONTROL_RADIUS),
                ),
                pal,
            )
            .children(|ui| {
                c::card_title(ui, pal, d.traffic);
                if let Some(bitmap) = app.assets.bitmap(
                    "chevron-right",
                    include_str!("../../../assets/ui/chevron-right.svg"),
                    26,
                    Some(pal.muted),
                ) {
                    ui.image(&bitmap).size(13.0, 13.0).alt("›".to_owned());
                }
                clicked = c::overlay_click(ui, d.traffic, true);
            });
            if clicked {
                with_home(|state| state.history = true);
            }
            ui.spacer();
            let mut idx = if secs >= 300 { 1 } else { 0 };
            if c::segmented_bar(ui, pal, d.traffic, &mut idx, &[d.window_1m, d.window_5m]) {
                with_home(|state| {
                    state.window_secs = if idx == 1 { 300 } else { 60 };
                });
            }
        });

    let samples: Vec<(u64, u64)> = s.samples.iter().copied().collect();
    let rate = s.rate;
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .items_center()
            .gap(16.0)
            .flex_wrap(),
    )
    .children(|ui| {
        // Live rate readouts.
        ui.container(Style::column().w(138.0).gap(12.0))
            .children(|ui| {
                live_metric(
                    ui,
                    app,
                    pal,
                    true,
                    d.live_down,
                    rate.map(|r| r.down),
                    pal.primary_fill,
                );
                live_metric(ui, app, pal, false, d.live_up, rate.map(|r| r.up), pal.mint);
            });
        // Chart + axis.
        ui.container(Style::column().fill().gap(8.0))
            .children(|ui| {
                traffic_chart(ui, pal, &samples, secs);
                ui.row().w(Sizing::FILL).justify_between().children(|ui| {
                    for label in [d.ago(secs), d.ago(secs / 2), d.now.to_owned()] {
                        ui.text(label)
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.muted);
                    }
                });
            });
    });

    c::divider(ui, pal);

    let summary = &s.traffic;
    let known = summary.is_computed();
    ui.row()
        .w(Sizing::FILL)
        .gap(12.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .children(|ui| {
            period_inline(ui, app, pal, d.today, known.then_some(summary.today));
            period_inline(ui, app, pal, d.month, known.then_some(summary.month));
        });
}

fn metric_arrow(ui: &mut Ui<'_>, app: &mut CpuiApp, down: bool, color: Color) {
    // NSH live/period arrows: chevron-down (download) / arrow-up (upload)
    // SVG glyphs at 12px in the series color.
    let (key, svg) = if down {
        (
            "chevron-down",
            include_str!("../../../assets/ui/chevron-down.svg"),
        )
    } else {
        ("arrow-up", include_str!("../../../assets/ui/arrow-up.svg"))
    };
    match app.assets.bitmap(key, svg, 24, Some(color)) {
        Some(bitmap) => {
            ui.image(&bitmap).size(12.0, 12.0).alt(if down {
                "↓".to_owned()
            } else {
                "↑".to_owned()
            });
        }
        None => {
            ui.text(if down { "↓" } else { "↑" }.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(color);
        }
    }
}

fn live_metric(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    down: bool,
    label: &str,
    value: Option<u64>,
    color: Color,
) {
    ui.column().gap(2.0).children(|ui| {
        ui.row().gap(4.0).items_center().children(|ui| {
            metric_arrow(ui, app, down, color);
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .font_medium()
                .text_color(color);
        });
        let (num, unit) = value
            .map(|v| split_metric(&rate_fmt(v)))
            .unwrap_or_else(|| ("—".to_owned(), String::new()));
        ui.row().gap(4.0).items_end().children(|ui| {
            ui.text(num)
                .text_size(tokens::TEXT_PAGE)
                .font_bold()
                .tabular_nums(true)
                .text_color(if value.is_some() { pal.ink } else { pal.muted });
            if !unit.is_empty() {
                ui.text(unit)
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn period_metric(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    down: bool,
    color: Color,
    value: Option<u64>,
) {
    ui.row().gap(4.0).items_center().children(|ui| {
        metric_arrow(ui, app, down, color);
        ui.text(value.map_or_else(|| "—".to_owned(), bytes_fmt))
            .text_size(tokens::TEXT_SMALL)
            .tabular_nums(true)
            .text_color(if value.is_some() { pal.ink } else { pal.muted });
    });
}

fn period_inline(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    label: &str,
    totals: Option<(u64, u64)>,
) {
    ui.row().gap(12.0).items_center().children(|ui| {
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
        period_metric(ui, app, pal, true, pal.primary_fill, totals.map(|t| t.0));
        period_metric(ui, app, pal, false, pal.mint, totals.map(|t| t.1));
    });
}

fn traffic_chart(ui: &mut Ui<'_>, pal: &Palette, samples: &[(u64, u64)], secs: usize) {
    let down_color = pal.primary_fill;
    let up_color = pal.mint;
    let grid = pal.edge;
    let visible: Vec<(u64, u64)> = samples
        .iter()
        .rev()
        .take(secs.max(1) + 1)
        .copied()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    ui.canvas(Sizing::FILL, CHART_HEIGHT).paint(move |p| {
        let (w, h) = p.size();
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        // Dashed grid lines at 16.5/120 and 64.5/120, solid baseline.
        for frac in [16.5 / 120.0, 64.5 / 120.0] {
            let y = h * frac;
            let mut x = 0.0;
            while x < w {
                let end = (x + 3.0 * w / 600.0).min(w);
                p.line((x, y), (end, y), 1.0, grid.alpha(0.7));
                x = end + 5.0 * w / 600.0;
            }
        }
        p.line((0.0, h - 0.5), (w, h - 0.5), 1.0, grid);
        if visible.is_empty() {
            return;
        }
        let peak = visible
            .iter()
            .map(|(d, u)| (*d).max(*u))
            .max()
            .unwrap_or(0)
            .max(1) as f64;
        let window = secs.max(1) as f32;
        let bottom = h * (117.0 / 120.0);
        let top_span = h * (101.0 / 120.0);
        let point = |idx_from_newest: usize, v: u64| {
            let x = w - idx_from_newest as f32 * (w / window);
            let y = bottom - top_span * (v as f64 / peak) as f32;
            (x, y)
        };
        let total = visible.len();
        // Upload first so download (usually larger) stays on top.
        for (down, color, fill_alpha) in [(false, up_color, 0.12f32), (true, down_color, 0.22f32)] {
            let mut points: Vec<(f32, f32)> = (0..total)
                .map(|i| {
                    let sample = visible[total - 1 - i];
                    point(i, if down { sample.0 } else { sample.1 })
                })
                .collect();
            if let Some(&(last_x, _)) = points.last()
                && last_x > 0.0
            {
                points.push(((last_x - w / window).max(0.0), bottom));
            }
            if points.len() < 2 {
                continue;
            }
            let (left, right) = (points[points.len() - 1].0, points[0].0);
            // NSH `smooth_path_ops`: midpoint quadratic spline from the
            // oldest sample — Q with the previous sample as control and
            // the midpoint as end — ending in a straight line to the
            // newest point, so one-second steps read as a flow, not a
            // sawtooth. (Points here are newest-first; walk reversed.)
            let mut fill = Path::new();
            let mut stroke = Path::new();
            let oldest = points[points.len() - 1];
            fill.move_to(oldest.0, oldest.1);
            stroke.move_to(oldest.0, oldest.1);
            let mut last = oldest;
            for &(x, y) in points.iter().rev().skip(1) {
                let mid = ((last.0 + x) / 2.0, (last.1 + y) / 2.0);
                fill.quad_to(last.0, last.1, mid.0, mid.1);
                stroke.quad_to(last.0, last.1, mid.0, mid.1);
                last = (x, y);
            }
            fill.line_to(last.0, last.1);
            stroke.line_to(last.0, last.1);
            fill.line_to(right, h);
            fill.line_to(left, h);
            fill.close();
            p.fill_path(&fill, FillRule::NonZero, color.alpha(fill_alpha));
            p.stroke_path(&stroke, StrokeStyle::new(2.0).cap(LineCap::Round), color);
            let newest = points[0];
            p.rounded(
                Rect::new(newest.0 - 5.0, newest.1 - 5.0, 10.0, 10.0),
                5.0,
                color.alpha(0.28),
            );
            p.rounded(
                Rect::new(newest.0 - 2.6, newest.1 - 2.6, 5.2, 5.2),
                2.6,
                color,
            );
        }
    });
}

fn traffic_history(ui: &mut Ui<'_>, pal: &Palette, s: &Status) {
    let d = &clashlite::i18n::t().dashboard;
    let days = &s.traffic.days;
    let total = days
        .iter()
        .fold((0u64, 0u64), |a, (_, down, up)| (a.0 + down, a.1 + up));
    let label = |day: i64| {
        let (_, m, dd) = clashlite::logs::civil(day);
        format!("{m}/{dd}")
    };
    ui.row().items_center().gap(8.0).children(|ui| {
        ui.text(d.history_title.to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_semibold()
            .text_color(pal.ink);
        ui.text(d.history_total(bytes_fmt(total.0), bytes_fmt(total.1)))
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.spacer();
        if c::ghost_action(ui, clashlite::i18n::t().studio.back, true) {
            with_home(|state| state.history = false);
        }
    });
    if total == (0, 0) {
        ui.text(d.history_empty.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    } else {
        let days_snapshot: Vec<(i64, u64, u64)> = days.clone();
        let down_color = pal.primary_fill;
        let up_color = pal.mint;
        let grid = pal.edge;
        ui.canvas(Sizing::FILL, 96.0).paint(move |p| {
            let (w, h) = p.size();
            if w <= 0.0 || h <= 0.0 || days_snapshot.is_empty() {
                return;
            }
            p.line((0.0, h - 0.5), (w, h - 0.5), 1.0, grid);
            let peak = days_snapshot
                .iter()
                .map(|(_, down, up)| (*down).max(*up))
                .max()
                .unwrap_or(1)
                .max(1) as f64;
            let slot = w / days_snapshot.len() as f32;
            let bar_w = (slot * 0.32).max(1.0);
            for (i, (_, down, up)) in days_snapshot.iter().enumerate() {
                let cx = slot * i as f32 + slot / 2.0;
                for (offset, value, color) in [
                    (-bar_w * 0.6, *down, down_color),
                    (bar_w * 0.6, *up, up_color),
                ] {
                    let bh = (value as f64 / peak) as f32 * (h - 6.0);
                    if bh > 0.0 {
                        p.rounded(
                            Rect::new(cx + offset - bar_w / 2.0, h - bh, bar_w, bh),
                            1.5,
                            color,
                        );
                    }
                }
            }
        });
    }
    ui.row().justify_between().children(|ui| {
        let first = days.first().map_or(String::new(), |d| label(d.0));
        let last = days.last().map_or(String::new(), |d| label(d.0));
        for text in [first, d.history_hint.to_owned(), last] {
            ui.text(text)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
    });
}

// ---------------------------------------------------------------------------
// Bottom grid: IP + subscription (left), groups preview + sites (right)
// ---------------------------------------------------------------------------

fn bottom_grid(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    s: &Status,
    dashboard: Dashboard,
) {
    let running = s.phase == Phase::Running;
    let mut left: Vec<&str> = Vec::new();
    let mut right: Vec<&str> = Vec::new();
    if dashboard.ip {
        left.push("ip");
    }
    if dashboard.subscription {
        left.push("subscription");
    }
    if dashboard.groups {
        right.push("groups");
    }
    if dashboard.sites {
        right.push("sites");
    }
    let (win_w, _) = ui.window_size();
    let sidebar_w = if app.sidebar_collapsed || win_w < tokens::NARROW_WINDOW {
        tokens::SIDEBAR_COLLAPSED_WIDTH
    } else {
        tokens::SIDEBAR_WIDTH
    };
    let two_col =
        win_w - sidebar_w - 32.0 >= TWO_COLUMN_MIN && !left.is_empty() && !right.is_empty();
    if two_col {
        ui.container(Style::row().w(Sizing::FILL).gap(16.0).items_start())
            .children(|ui| {
                ui.container(Style::column().fill().gap(16.0))
                    .children(|ui| {
                        for kind in &left {
                            bottom_card(ui, app, pal, s, kind, running);
                        }
                    });
                ui.container(Style::column().fill().gap(16.0))
                    .children(|ui| {
                        for kind in &right {
                            bottom_card(ui, app, pal, s, kind, running);
                        }
                    });
            });
    } else {
        for kind in left.iter().chain(right.iter()) {
            bottom_card(ui, app, pal, s, kind, running);
        }
    }
}

fn bottom_card(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    s: &Status,
    kind: &str,
    running: bool,
) {
    match kind {
        "ip" => c::card(ui, pal, |ui| ip_card(ui, app, pal, s)),
        "subscription" => c::card(ui, pal, |ui| subscription_card(ui, app, pal, s)),
        "groups" => c::card(ui, pal, |ui| groups_card(ui, app, pal, s, running)),
        _ => c::card(ui, pal, |ui| sites_card(ui, app, pal, s)),
    }
}

fn ip_card(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, s: &Status) {
    use clashlite::ipinfo::Route;
    let strings = clashlite::i18n::t();
    let it = &strings.exit_ip;
    let route = sync_ip(app, s);
    let (result, busy, masked) =
        with_home(|state| (state.ip_result.clone(), state.ip_busy, state.ip_masked));
    let has_ip = matches!(result, Some(Ok(_)));
    ui.row().gap(8.0).items_center().children(|ui| {
        c::card_title(ui, pal, strings.dashboard.ip);
        if route == Some(Route::Local) {
            ui.text(it.local.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        ui.spacer();
        if !has_ip && let Some(route) = route {
            ip_refresh_button(ui, app, pal, busy, route);
        }
    });
    match (route, &result) {
        (None, _) => {
            ui.text(it.unavailable.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        (Some(Route::Local), None) => {
            ui.text(it.local_hint.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        (Some(_), None) => {
            ui.text(it.hint.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        (_, Some(Err(e))) => {
            ui.text(e.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.danger);
        }
        (_, Some(Ok(info))) => {
            let kind = if info.hosting == Some(true) {
                Some(it.hosting)
            } else if info.mobile {
                Some(it.mobile)
            } else {
                None
            };
            let location = info.location(clashlite::i18n::current_tag() == "zh-CN");
            let meta = match kind {
                Some(k) if !location.is_empty() => format!("{location} · {k}"),
                Some(k) => k.to_owned(),
                None => location,
            };
            let ip_text = if masked {
                mask_ip(info.ip)
            } else {
                info.ip.to_string()
            };
            ui.column().gap(6.0).children(|ui| {
                ui.row().gap(4.0).items_center().flex_wrap().children(|ui| {
                    ui.text(ip_text)
                        .text_size(tokens::TEXT_TITLE)
                        .font_bold()
                        .text_color(pal.ink);
                    let (eye_key, eye_svg) = if masked {
                        ("eye-off", include_str!("../../../assets/ui/eye-off.svg"))
                    } else {
                        ("eye", include_str!("../../../assets/ui/eye.svg"))
                    };
                    let mut eye_clicked = false;
                    c::hover_fill_look(
                        ui.container(
                            Style::row()
                                .w(28.0)
                                .h(28.0)
                                .rounded(tokens::CONTROL_RADIUS)
                                .items_center()
                                .justify_center(),
                        ),
                        pal,
                    )
                    .children(|ui| {
                        if let Some(bitmap) =
                            app.assets.bitmap(eye_key, eye_svg, 28, Some(pal.muted))
                        {
                            ui.image(&bitmap).size(16.0, 16.0).alt(eye_key.to_owned());
                        }
                        eye_clicked = c::overlay_click(ui, "", true);
                    });
                    if eye_clicked {
                        with_home(|state| state.ip_masked = !state.ip_masked);
                    }
                    if let Some(route) = route {
                        ip_refresh_button(ui, app, pal, busy, route);
                    }
                });
                ui.row().gap(6.0).items_center().children(|ui| {
                    if let Some(flag) = country_flag(&info.country) {
                        ui.text(flag).text_size(tokens::TEXT_BODY);
                    }
                    ui.text(meta)
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                });
                ip_risk(ui, pal, info.risk);
            });
        }
    }
}

fn ip_refresh_button(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    busy: bool,
    route: clashlite::ipinfo::Route,
) {
    let tip = clashlite::i18n::t().exit_ip.refresh_tooltip;
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .w(28.0)
                .h(28.0)
                .rounded(tokens::CONTROL_RADIUS)
                .items_center()
                .justify_center(),
        ),
        pal,
    )
    .children(|ui| {
        if let Some(bitmap) = app.assets.bitmap(
            "refresh",
            include_str!("../../../assets/ui/refresh.svg"),
            28,
            Some(pal.muted),
        ) {
            ui.image(&bitmap).size(16.0, 16.0).alt(tip.to_owned());
        }
        clicked = c::overlay_response(ui, tip, !busy, Some(tip.to_owned())).clicked();
    });
    if clicked {
        with_home(|state| {
            state.ip_result = None;
            state.ip_retried = false;
        });
        spawn_ip(route, false);
        wake(app);
    }
}

fn ip_risk(ui: &mut Ui<'_>, pal: &Palette, score: Option<u8>) {
    let it = &clashlite::i18n::t().exit_ip;
    let (val, color) = match score {
        Some(n) => {
            let color = match n {
                0..=24 => pal.mint,
                25..=49 => pal.warn,
                50..=74 => {
                    if pal.dark {
                        Color::hex(0xffa16e)
                    } else {
                        Color::hex(0xb85012)
                    }
                }
                _ => pal.danger,
            };
            (format!("{n} / 100"), color)
        }
        None => (it.unknown.to_owned(), pal.muted),
    };
    ui.row().gap(6.0).items_center().children(|ui| {
        ui.text(it.risk.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
        ui.text(val)
            .text_size(tokens::TEXT_CAPTION)
            .font_semibold()
            .text_color(color);
    });
}

fn subscription_card(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, s: &Status) {
    let d = &clashlite::i18n::t().dashboard;
    let current = s.library.cards.iter().find(|c| c.active);
    let name = if s.yaml.is_empty() {
        d.not_imported.to_string()
    } else {
        s.yaml.clone()
    };
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .rounded(tokens::CONTROL_RADIUS)
                .px(4.0)
                .ml(-4.0)
                .h(28.0),
        ),
        pal,
    )
    .children(|ui| {
        if let Some(bitmap) = app.assets.bitmap(
            "home-sub-rss",
            include_str!("../../../assets/ui/rss.svg"),
            36,
            Some(pal.accent),
        ) {
            ui.image(&bitmap).size(18.0, 18.0).alt(name.clone());
        }
        ui.text(name.clone())
            .text_size(tokens::TEXT_TITLE)
            .font_bold()
            .text_color(pal.ink)
            .truncate();
        clicked = c::overlay_click(ui, &name, true);
    });
    if clicked {
        app.navigate(Page::Files);
    }
    match current {
        Some(card) => {
            let source = if card.remote { d.remote } else { d.local };
            let nodes_text = card.nodes.map_or(String::new(), |n| d.nodes(n));
            ui.row().gap(4.0).items_center().flex_wrap().children(|ui| {
                ui.text(format!("{source}{nodes_text}  ·  {}", age(card.updated)))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                if card.remote {
                    let refreshing = s.library.refreshing == Some(card.id);
                    let ready = !s.library.busy && s.phase != Phase::Starting;
                    let tip = clashlite::i18n::t().home.refresh_profile;
                    let mut refresh_clicked = false;
                    c::hover_fill_look(
                        ui.container(
                            Style::row()
                                .w(28.0)
                                .h(28.0)
                                .rounded(tokens::CONTROL_RADIUS)
                                .items_center()
                                .justify_center(),
                        ),
                        pal,
                    )
                    .children(|ui| {
                        if let Some(bitmap) = app.assets.bitmap(
                            "refresh",
                            include_str!("../../../assets/ui/refresh.svg"),
                            28,
                            Some(if refreshing { pal.accent } else { pal.muted }),
                        ) {
                            ui.image(&bitmap).size(16.0, 16.0).alt(tip.to_owned());
                        }
                        refresh_clicked =
                            c::overlay_response(ui, tip, ready, Some(tip.to_owned())).clicked();
                    });
                    if refresh_clicked {
                        clashlite::session::send(Message::Subscription(
                            clashlite::subscriptions::Operation::Update(card.id),
                        ));
                    }
                }
            });
            if let Some(u) = card.usage.filter(|u| u.total > 0) {
                let used = u.upload.saturating_add(u.download);
                let remaining = u.total.saturating_sub(used);
                let pct = ((used as f64 / u.total as f64) * 100.)
                    .round()
                    .clamp(0., 100.) as u8;
                let (rem_num, rem_unit) = split_metric(&bytes_fmt(remaining));
                let accent = pal.accent;
                let edge = pal.edge;
                let pct_text = format!("{pct}%");
                let used_label = clashlite::i18n::t().files.used_short.to_owned();
                let remaining_label = clashlite::i18n::t().files.remaining_traffic.to_owned();
                let expire_note = u.expire.filter(|&e| e > 0).map(|exp| {
                    let now = clashlite::subscriptions::now();
                    if exp <= now {
                        d.expired_short.into()
                    } else {
                        let days = exp.saturating_sub(now).div_ceil(86_400);
                        d.expires_in_days(days)
                    }
                });
                ui.row().gap(16.0).items_center().pt(8.0).children(|ui| {
                    ui.container(Style::stack().w(88.0).h(88.0)).children(|ui| {
                        ui.canvas(88.0, 88.0).paint(move |p| {
                            let (w, h) = p.size();
                            if w <= 0.0 {
                                return;
                            }
                            let total_ticks = 36usize;
                            let lit = ((f32::from(pct) / 100. * total_ticks as f32).round()
                                as usize)
                                .min(total_ticks);
                            let (cx, cy) = (w / 2.0, h / 2.0);
                            let (r_in, r_out) = (31.0 * w / 88.0, 40.0 * w / 88.0);
                            for idx in 0..total_ticks {
                                let angle = (idx as f32 / total_ticks as f32)
                                    * std::f32::consts::TAU
                                    - std::f32::consts::FRAC_PI_2;
                                let (sin, cos) = angle.sin_cos();
                                let color = if idx < lit {
                                    accent.alpha(0.92)
                                } else {
                                    edge.alpha(0.72)
                                };
                                p.line(
                                    (cx + r_in * cos, cy + r_in * sin),
                                    (cx + r_out * cos, cy + r_out * sin),
                                    2.4,
                                    color,
                                );
                            }
                        });
                        ui.container(
                            Style::column()
                                .w(88.0)
                                .h(88.0)
                                .items_center()
                                .justify_center()
                                .gap(2.0),
                        )
                        .children(|ui| {
                            ui.text(pct_text)
                                .text_size(tokens::TEXT_TITLE)
                                .font_bold()
                                .text_color(pal.ink);
                            ui.text(used_label)
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.muted);
                        });
                    });
                    ui.container(Style::column().fill().gap(4.0))
                        .children(|ui| {
                            ui.text(remaining_label)
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.muted);
                            ui.row().gap(4.0).items_end().children(|ui| {
                                ui.text(rem_num)
                                    .text_size(tokens::TEXT_PAGE)
                                    .font_bold()
                                    .text_color(pal.ink);
                                ui.text(format!("{rem_unit} / {}", bytes_fmt(u.total)))
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.muted);
                            });
                            if let Some(note) = expire_note {
                                ui.text(note)
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.muted);
                            }
                        });
                });
            } else if let Some(line) = card
                .usage
                .map(|u| usage_line(&u, clashlite::subscriptions::now()))
                .filter(|line| !line.is_empty())
            {
                ui.text(line)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        }
        None => {
            ui.text(d.manage_hint.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
    }
}

fn groups_card(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, s: &Status, running: bool) {
    let d = &clashlite::i18n::t().dashboard;
    // NSH `title_link`: TEXT_TITLE SemiBold ink + muted chevron to Proxy.
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .items_center()
                .gap(4.0)
                .h(28.0)
                .px(4.0)
                .ml(-4.0)
                .rounded(tokens::CONTROL_RADIUS),
        ),
        pal,
    )
    .children(|ui| {
        c::card_title(ui, pal, d.groups);
        if let Some(bitmap) = app.assets.bitmap(
            "chevron-right",
            include_str!("../../../assets/ui/chevron-right.svg"),
            26,
            Some(pal.muted),
        ) {
            ui.image(&bitmap).size(13.0, 13.0).alt("›".to_owned());
        }
        clicked = c::overlay_click(ui, d.groups, true);
    });
    if clicked {
        app.navigate(Page::Proxy);
    }
    let snapshot = if running {
        clashlite::session::groups()
    } else {
        None
    };
    if let Some(snap) = &snapshot
        && let Some((path, name)) = exit_node(snap, s.mode)
    {
        let node = snap.nodes.get(&name);
        let flag = node_flag(&name, node.map(|n| n.kind.as_str()));
        let delay = node.and_then(|n| n.delay).filter(|&ms| ms > 0);
        ui.column().gap(2.0).children(|ui| {
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.container(Style::row().w(12.0).items_center().justify_center())
                    .children(|ui| {
                        ui.canvas(7.0, 7.0).paint(|p| {
                            p.rounded(Rect::new(0.0, 0.0, 7.0, 7.0), 3.5, pal.muted);
                        });
                    });
                ui.text(path.join(" → "))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            });
            ui.row().children(|ui| {
                ui.container(Style::column().w(12.0).items_center())
                    .children(|ui| {
                        ui.container(Style::column().w(1.0).h(12.0).bg(pal.edge))
                            .children(|_| {});
                    });
            });
            ui.row().gap(8.0).items_center().children(|ui| {
                c::status_dot(ui, pal.accent, 6.0);
                if let Some(flag) = flag {
                    ui.text(flag).text_size(tokens::TEXT_TITLE);
                }
                ui.text(without_flag(&name).to_owned())
                    .text_size(tokens::TEXT_TITLE)
                    .font_bold()
                    .text_color(pal.ink);
                if let Some(ms) = delay {
                    ui.text(format!("{ms} ms"))
                        .text_size(tokens::TEXT_SMALL)
                        .font_medium()
                        .text_color(latency_color(pal, ms));
                }
            });
        });
    }
    let groups = if running {
        clashlite::session::group_preview()
    } else {
        Vec::new()
    };
    if groups.is_empty() {
        ui.text(if running { d.no_groups } else { d.groups_idle }.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    } else {
        for (name, node) in groups {
            let flag = snapshot.as_ref().and_then(|snap| {
                let kind = snap.nodes.get(&node).map(|n| n.kind.as_str());
                node_flag(&node, kind)
            });
            let display = if node.is_empty() {
                d.auto.to_owned()
            } else {
                without_flag(&node).to_owned()
            };
            c::divider(ui, pal);
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text(name)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.spacer();
                if let Some(flag) = flag {
                    ui.text(flag).text_size(tokens::TEXT_SMALL);
                }
                ui.text(display)
                    .text_size(tokens::TEXT_SMALL)
                    .font_semibold()
                    .text_color(pal.ink);
            });
        }
    }
}

fn site_mark(host: &str) -> Option<&'static str> {
    match host {
        "www.apple.com" => Some(include_str!("../../../assets/marks/apple.svg")),
        "www.google.com" => Some(include_str!("../../../assets/marks/google.svg")),
        "github.com" => Some(include_str!("../../../assets/marks/github.svg")),
        _ => None,
    }
}

fn sites_card(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, s: &Status) {
    let strings = clashlite::i18n::t();
    let d = &strings.dashboard;
    let route = clashlite::ipinfo::Route::current(s);
    let ready = route.is_some();
    let states: Vec<SiteSnapshot> = with_home(|state| {
        state
            .sites
            .iter()
            .map(|site| (site.busy, site.result.clone()))
            .collect()
    });
    let any_busy = states.iter().any(|(busy, _)| *busy);
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .justify_between()
        .children(|ui| {
            let mut title_clicked = false;
            c::hover_fill_look(
                ui.container(
                    Style::row()
                        .items_center()
                        .h(28.0)
                        .px(4.0)
                        .ml(-4.0)
                        .rounded(tokens::CONTROL_RADIUS),
                ),
                pal,
            )
            .children(|ui| {
                c::card_title(ui, pal, d.sites);
                title_clicked = c::overlay_click(ui, d.sites, true);
            });
            if title_clicked {
                app.navigate(Page::Test);
            }
            let can_all = ready && !any_busy;
            let mut all_clicked = false;
            let all_container = ui.container(
                Style::row()
                    .h(28.0)
                    .px(8.0)
                    .gap(6.0)
                    .items_center()
                    .rounded(tokens::CONTROL_RADIUS)
                    .opacity(if can_all {
                        1.0
                    } else {
                        tokens::DISABLED_OPACITY
                    }),
            );
            let all_container = if can_all {
                c::hover_fill_look(all_container, pal)
            } else {
                all_container
            };
            all_container.children(|ui| {
                if let Some(bitmap) = app.assets.bitmap(
                    "home-sites-play",
                    include_str!("../../../assets/ui/media-play.svg"),
                    28,
                    Some(pal.muted),
                ) {
                    ui.image(&bitmap)
                        .size(14.0, 14.0)
                        .alt(d.test_all.to_owned());
                }
                ui.text(d.test_all.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .font_medium()
                    .text_color(pal.muted);
                all_clicked = c::overlay_click(ui, d.test_all, can_all);
            });
            if all_clicked && let Some(route) = route {
                for index in [3, 2, 0] {
                    run_site(index, route);
                }
                wake(app);
            }
        });
    ui.row().w(Sizing::FILL).gap(8.0).children(|ui| {
        for index in [3, 2, 0] {
            let (name, host) = SITES[index];
            let (busy, result) = &states[index];
            let (label, color) = if *busy {
                (strings.probes.testing.to_owned(), pal.accent)
            } else {
                match result {
                    None => (
                        if ready {
                            d.tap_test.to_owned()
                        } else {
                            strings.probes.untested.to_owned()
                        },
                        pal.muted,
                    ),
                    Some(Err(_)) => (strings.common.failed.to_owned(), pal.danger),
                    Some(Ok((code, _))) if *code >= 400 => (format!("HTTP {code}"), pal.danger),
                    Some(Ok((_, ms))) => (format!("{ms} ms"), latency_color(pal, *ms)),
                }
            };
            let enabled = ready && !*busy;
            let mono_dark = pal.dark && matches!(host, "www.apple.com" | "github.com");
            let tile_tint = if mono_dark { Some(pal.ink) } else { None };
            let tile_style = Style::column()
                .fill()
                .gap(6.0)
                .items_center()
                .justify_center()
                .py(12.0)
                .px(8.0)
                .rounded(tokens::SUBCARD_RADIUS)
                .opacity(if ready { 1.0 } else { tokens::DISABLED_OPACITY });
            let tile = ui.container(tile_style);
            let tile = if enabled {
                c::hover_fill_look(tile, pal)
            } else {
                tile
            };
            let mut tile_clicked = false;
            tile.children(|ui| {
                if let Some(svg) = site_mark(host) {
                    c::svg_icon(ui, &mut app.assets, host, svg, 26, tile_tint);
                }
                ui.text(name.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .font_semibold()
                    .text_color(pal.ink);
                ui.text(label)
                    .text_size(tokens::TEXT_CAPTION)
                    .tabular_nums(true)
                    .text_color(color);
                tile_clicked = c::overlay_click(ui, name, enabled);
            });
            if tile_clicked && let Some(route) = route {
                run_site(index, route);
                wake(app);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::preferences::Preferences;
    use clashlite::proxy::{Group, Snapshot};
    use cpui_test::{Harness, Role};

    fn status(mut prefs: Preferences) -> Arc<Status> {
        let mut s = Status {
            phase: Phase::Running,
            yaml: "test.yaml".into(),
            available: true,
            version: "test".into(),
            endpoint: "127.0.0.1:7890".into(),
            ..Status::default()
        };
        s.prefs = std::mem::take(&mut prefs);
        Arc::new(s)
    }

    fn snap() -> Snapshot {
        use std::collections::BTreeMap;
        let mut nodes = BTreeMap::new();
        for (name, delay) in [
            ("HK 01", Some(42u64)),
            ("SG 01", Some(180)),
            ("US 01", Some(0)),
        ] {
            nodes.insert(
                name.to_owned(),
                clashlite::proxy::Node {
                    kind: "Shadowsocks".into(),
                    udp: true,
                    delay,
                },
            );
        }
        Snapshot {
            groups: vec![Group {
                name: "Proxy".into(),
                kind: "Selector".into(),
                now: "HK 01".into(),
                members: vec!["HK 01".into(), "SG 01".into(), "US 01".into()],
                ..Group::default()
            }],
            nodes,
            mode: clashlite::proxy::ProxyMode::Rule,
            ..Snapshot::default()
        }
    }

    #[test]
    fn helpers_match_nsh_semantics() {
        assert_eq!(mask_ip("192.0.2.1".parse().unwrap()), "192.0.•••.•••");
        assert_eq!(
            mask_ip("2001:db8::abcd:ef01".parse().unwrap()),
            "2001:db8:0:0:0:0:••••:••••"
        );
        assert_eq!(without_flag("🇯🇵 东京 01"), "东京 01");
        let pal = Palette::new(false, None);
        assert_eq!(latency_color(&pal, 42), pal.mint);
        assert_eq!(latency_color(&pal, 180), pal.accent);
        assert_eq!(latency_color(&pal, 400), pal.warn);
        assert_eq!(latency_color(&pal, 900), pal.danger);
        match exit_node(&snap(), clashlite::proxy::ProxyMode::Rule) {
            Some((path, node)) => {
                assert_eq!(path, ["Proxy"]);
                assert_eq!(node, "HK 01");
            }
            None => panic!("exit node expected"),
        }
    }

    #[test]
    fn home_mode_switch_and_toggles_render() {
        reset_for_test();
        let prefs = Preferences::default();
        let mut harness = Harness::new(CpuiApp::for_test_with_status(status(prefs)));
        harness.resize(1200, 900);
        let strings = clashlite::i18n::t();
        // Hero + cards are present (traffic title is a button, IP title a label).
        assert!(
            harness
                .find(Role::Button, strings.dashboard.traffic)
                .is_some()
        );
        assert!(harness.find(Role::Label, strings.dashboard.ip).is_some());
        // Mode capsule (large segmented): clicking Direct selects it.
        harness.click(Role::RadioButton, strings.mode.direct);
        harness.frame();
        // System proxy + TUN tiles render in the hero (compact style tiles
        // are whole-button targets named by their labels).
        assert!(
            harness
                .find(Role::Button, strings.common.system_proxy)
                .is_some()
        );
        harness.click(Role::Button, strings.common.system_proxy);
        harness.frame();
        // Edit-cards toggle opens the editor with the three switch styles.
        harness.click(Role::Button, strings.shell.edit_cards);
        assert!(
            harness
                .find(Role::Label, strings.dashboard.proxy_switch_style)
                .is_some()
        );
        assert!(
            harness
                .find(Role::RadioButton, strings.dashboard.proxy_switch_standard)
                .is_some()
        );
        harness.click(Role::RadioButton, strings.dashboard.proxy_switch_detailed);
        harness.frame();
    }

    #[test]
    fn home_card_editor_hides_traffic_card() {
        reset_for_test();
        let mut harness = Harness::new(CpuiApp::for_test_with_status(status(
            Preferences::default(),
        )));
        harness.resize(1200, 900);
        let strings = clashlite::i18n::t();
        assert!(
            harness
                .find(Role::Button, strings.dashboard.traffic)
                .is_some()
        );
        harness.click(Role::Button, strings.shell.edit_cards);
        // First switch in the editor card toggles the traffic card off; the
        // local draft hides it immediately.
        assert!(harness.all(Role::Switch).len() >= 5);
        let traffic_switch = harness.all(Role::Switch)[0].center();
        harness.click_at(traffic_switch);
        harness.frame();
        assert!(
            harness
                .find(Role::Button, strings.dashboard.traffic)
                .is_none()
        );
    }
}
