//! NSH window and tray. Closing the window hides it. Quit is explicit.
use clashlite::commands::{self, can_start};
use clashlite::i18n::t;
use clashlite::preferences::{Change, Page};
use clashlite::service::{Action, Message, Phase};
use clashlite::session;
use clashlite::subscriptions::{Operation, Source};
mod apps;
mod components;
mod dashboard;
#[cfg(windows)]
mod exe_icon;
mod features;
mod feedback;
mod flags;
mod icons;
#[cfg(target_os = "macos")]
mod macos_icon;
mod pages;
#[cfg(feature = "ui-preview")]
pub(crate) mod preview;
#[cfg(windows)]
mod windows_icons;
#[cfg(target_os = "macos")]
#[allow(unused_imports)]
pub(crate) use clashlite::mac_agent_tray as agent_tray;
#[cfg(any(target_os = "android", test))]
mod mobile_nav;
mod motion;
mod platform_io;
mod region_map;
pub(crate) mod regions;
mod shell;
#[cfg(target_os = "android")]
mod shell_mobile;
#[cfg(not(target_os = "android"))]
mod sidebar_status;
mod site_icons;
mod toast;
#[cfg(not(target_os = "android"))]
mod tray;
use components::*;
use nsh_base::button;
#[cfg(not(target_os = "android"))]
use nsh_base::title_bar;
#[cfg(any(windows, test))]
const WINDOWS_UI_FONT_REL: &str = "fonts/MiSansVF.ttf";

#[cfg(any(windows, test))]
const WINDOWS_UI_FONTS: [nsh_core::element::AssetFile; 1] = [nsh_core::element::AssetFile {
    uri: "asset:/fonts/MiSansVF.ttf",
    source: None,
    kind: nsh_core::element::AssetKind::Font,
}];

pub(crate) fn widget_registry() -> nsh_core::element::Registry {
    use nsh_base::parts;
    nsh_base::registry_of([
        parts::core as parts::Part,
        parts::menu,
        parts::overlays,
        parts::select,
        parts::editor,
    ])
}

/// Locates the `assets` directory containing the Windows CJK variable font so
/// DirectWrite and GDI can map it from disk instead of copying ~20 MB into
/// private process memory.
#[cfg(any(windows, test))]
pub(crate) fn resolve_windows_asset_dir(
    exe: Option<&std::path::Path>,
    dev_manifest: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    let exe_assets = exe
        .and_then(std::path::Path::parent)
        .map(|dir| dir.join("assets"));
    let manifest_assets = dev_manifest.map(|root| root.join("assets"));
    [exe_assets, manifest_assets]
        .into_iter()
        .flatten()
        .find(|dir| dir.join(WINDOWS_UI_FONT_REL).is_file())
}

#[cfg(windows)]
pub(crate) fn windows_asset_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok();
    let manifest = if cfg!(debug_assertions) {
        Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))
    } else {
        None
    };
    resolve_windows_asset_dir(exe.as_deref(), manifest)
}

#[cfg(any(windows, test))]
pub(crate) fn desktop_widget_registry(
    assets: Option<&std::path::Path>,
) -> nsh_core::element::Registry {
    let mut registry = widget_registry();
    if assets.is_some() {
        registry.assets_for(&[nsh_core::platform::Os::Windows], &WINDOWS_UI_FONTS);
    }
    registry
}

use pages::*;
#[cfg(not(target_os = "android"))]
use shell::shell;
type PolicyRows = std::rc::Rc<std::cell::RefCell<Vec<(String, String)>>>;

#[derive(Clone, Copy)]
struct Inputs {
    owner: Owner,
    #[cfg(any(windows, target_os = "macos"))]
    icon_rev: Signal<u64>,
    #[cfg(target_os = "android")]
    android_vpn: Signal<clashlite::platform::android::AndroidVpnSettings>,
    #[cfg(target_os = "android")]
    boot_request_pending: Signal<bool>,
    catalog: Signal<std::rc::Rc<Vec<apps::Application>>>,
    scanning: Signal<bool>,
    route_open: Signal<bool>,
    retarget: Signal<Option<clashlite::routing::Rule>>,
    url: Signal<String>,
    files: Editor,
    checks: Checks,
    ip: dashboard::IpLookup,
    proxy: Filter,
    home_tick: Signal<u64>,
    live_rate: Signal<Option<clashlite::core::Rate>>,
    flow_rev: Signal<u64>,
    flow_detail: Signal<Option<std::sync::Arc<clashlite::connections::Flow>>>,
    link_traffic: Signal<(Option<clashlite::core::Rate>, session::TrafficSamples)>,
    links: Filter,
    links_counts: Signal<(usize, usize)>,
    links_filtered: Signal<bool>,
    links_paused: Signal<bool>,
    links_close_confirm: Signal<bool>,
    rules: Filter,
    rules_view: Signal<usize>,
    smart_draft: Signal<Option<(u64, Option<clashlite::smart::Settings>)>>,
    custom: pages::CustomForm,
    logs: Filter,
    log_core: Signal<bool>,
    /// Multi-select level bitmask for Core logs (`DEBUG=1, INFO=2, WARN=4, ERROR=8`).
    /// Defaults to `INFO | WARN | ERROR` so `DEBUG` stays off until requested.
    log_core_levels: Signal<u8>,
    log_snapshot: Signal<Option<session::LogSnapshot>>,
    log_ascending: Signal<bool>,
    log_expanded: Signal<Option<u64>>,
    proxy_search_open: Signal<bool>,
    proxy_search_focus: Signal<u64>,
    selected_group: Signal<String>,
    group_sort: Signal<std::collections::HashSet<String>>,
    group_hide_timeouts: Signal<std::collections::HashSet<String>>,
    group_only_favorites: Signal<std::collections::HashSet<String>>,
    group_queries: Signal<std::collections::HashMap<String, String>>,
    group_regions: Signal<std::collections::HashMap<String, String>>,
    node_detail: Signal<Option<(String, String)>>,
    /// Which Nodes page secondary management modal is open: `Some(0)` = Chains,
    /// `Some(1)` = Custom Groups.
    proxy_modal: Signal<Option<u8>>,
    traffic_window: Signal<usize>,
    dns_main: Signal<String>,
    dns_fallback: Signal<String>,
    dns_policy: Signal<String>,
    dns_filter: Signal<String>,
    dns_error: Signal<String>,
    /// Draft resolution mode (0 follow, 1 secure, 2 custom); None = saved mode.
    dns_mode_draft: Signal<Option<u8>>,
    dns_fake_ip: Signal<bool>,
    dns_policy_modal: Signal<bool>,
    dns_policy_batch: Signal<bool>,
    dns_policy_rows: Signal<PolicyRows>,
    dns_policy_rev: Signal<u64>,
    dns_policy_error: Signal<String>,
    dns_filter_modal: Signal<bool>,
    dns_filter_draft: Signal<String>,
    dns_filter_error: Signal<String>,
    dns_saving: Signal<bool>,
    port_custom_draft: Signal<Option<bool>>,
    geo_site: Signal<String>,
    geo_mmdb: Signal<String>,
    more: Signal<std::collections::HashSet<String>>,
    columns: Signal<usize>,
    node_rows: Signal<usize>,
    /// Discrete layout breakpoints updated only when a threshold is crossed,
    /// so pages never rebuild on every pixel of a resize or sidebar glide.
    home_two_col: Signal<bool>,
    home_top_split: Signal<bool>,
    probe_cols: Signal<usize>,
    profile_cols: Signal<usize>,
    links_tier: Signal<u8>,
    rules_wide: Signal<bool>,
    narrow: Signal<bool>,
    dashboard: Signal<Option<clashlite::preferences::Dashboard>>,
    /// The page shown now; pages that need to navigate share this signal.
    page: Signal<Page>,
    /// Incremented when translations change, independently of service updates.
    locale_rev: Signal<u64>,
    /// Incremented only when the sidebar service-status card's inputs change.
    sidebar_status_rev: Signal<u64>,
    /// Incremented only when the update modal visibility or visible state changes.
    update_overlay_rev: Signal<u64>,
    expanded_update_note: Signal<Option<usize>>,
    /// Incremented only when structural proxy-page state (groups, providers,
    /// error, phase, mode, favorites, active custom lists) changes, so
    /// unrelated service updates and delay-progress ticks never rebuild the
    /// Proxy page tree or its node cards and context menus.
    proxy_rev: Signal<u64>,
    /// Incremented on delay-test start/progress/finish ticks so only latency
    /// badges and the test button update instead of the full node grid.
    proxy_delay_rev: Signal<u64>,
    /// Mirrors `Status::save_failed` so the settings page can stay mounted
    /// across service updates instead of waiting for `rev`.
    save_failed: Signal<bool>,
    settings_query: Signal<String>,
    /// Active top tab on the Settings page (0..6).
    settings_tab: Signal<usize>,
    /// Whether the Android two-level Settings UI is currently inside a category sub-page.
    settings_mobile_detail: Signal<bool>,
    /// Android home layout, independent of the dashboard card choices.
    #[cfg(target_os = "android")]
    minimal_home: Signal<bool>,
    #[cfg(any(target_os = "android", test))]
    accent_dialog: Signal<bool>,
    #[cfg(any(target_os = "android", test))]
    mobile_width: Signal<f32>,
    #[cfg(target_os = "android")]
    node_grid: Signal<bool>,
    settings_search_open: Signal<bool>,
    /// Bitmask of expanded Settings sections; persisted like the other choices.
    settings_open: Signal<u16>,
    /// `true` shows every settings group as an open card, like the home dashboard.
    settings_cards: Signal<bool>,
    /// `true` renders proxy nodes as full-width list rows instead of multi-column cards.
    node_list_view: Signal<bool>,
    /// Per-section revision: only the affected section body rebuilds when service
    /// data changes, keeping the rest of the page and its controls intact.
    settings_section_rev: [Signal<u64>; SETTINGS_SECTIONS],
    speed_group: Signal<String>,
    test_view: Signal<usize>,
    traffic_history: Signal<bool>,
    sort: Signal<(usize, bool)>,
    manual_route: Signal<bool>,
    site: Signal<bool>,
    toast: Signal<(u64, String)>,
    toast_state: Signal<Option<toast::ActiveToast>>,
    toast_progress: Signal<f32>,
    toast_dark: Signal<bool>,
    toast_ctrl: Signal<toast::ToastController>,
    toast_working_token: Signal<u64>,
    toast_content_seq: Signal<u64>,
    toast_anim_kind: Signal<u8>,
    feedback: feedback::ControlFeedback,
    #[cfg(unix)]
    vault_busy: Signal<bool>,
    #[cfg(unix)]
    vault_off: Signal<bool>,
    confirm_fail_open: Signal<bool>,
    confirm_reset: Signal<bool>,
    confirm_repair: Signal<bool>,
    generated_config: Signal<Option<String>>,
    #[cfg(windows)]
    loopback_busy: Signal<bool>,
    login: Signal<Option<bool>>,
    notice: Signal<String>,
    port_error: Signal<bool>,
    accent_hex: Signal<String>,
    accent_error: Signal<bool>,
    shortcut_recording: Signal<Option<clashlite::preferences::ShortcutAction>>,
    shortcut_failed: Signal<[bool; 4]>,
    bypass: Signal<String>,
    bypass_error: Signal<bool>,
    default_ua: Signal<String>,
    default_ua_error: Signal<bool>,
    process: Signal<String>,
    target: Signal<String>,
    port: Signal<String>,
}

#[cfg(not(any(target_os = "macos", target_os = "android")))]
use nsh_core::desktop::TitleBarControls;
#[cfg(not(target_os = "android"))]
use nsh_core::desktop::{QuitMode, TitleBarOptions, TitleBarStyle, WindowAttributes};
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
use nsh_core::element::desktop::set_tray;
#[cfg(not(target_os = "android"))]
use nsh_core::element::desktop::{self, MenuItem, set_quit_mode, tray, window};
use nsh_core::prelude::*;
/// Window geometry lives in `ui_shared::tokens` (single source of truth).
#[cfg(target_os = "macos")]
const MAC_TRAFFIC_LIGHTS_X: f32 = 14.;
#[cfg(target_os = "macos")]
const MAC_TRAFFIC_LIGHTS_Y: f32 = 14.;
use crate::ui_shared::tokens::{
    CONTENT_MAX_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, NARROW_WINDOW, SIDEBAR_COLLAPSED_WIDTH,
    SIDEBAR_WIDTH, TITLE_BAR_HEIGHT,
};
/// Sections on the Settings page: general, startup, network, security, DNS, geo,
/// advanced, folders, update and about. Shared with the persisted open mask.
pub(super) const SETTINGS_SECTIONS: usize = 10;

fn pages() -> [(Page, &'static str); 8] {
    let p = &t().pages;
    [
        (Page::Home, p.home),
        (Page::Proxy, p.proxy),
        (Page::Files, p.files),
        (Page::Links, p.links),
        (Page::Rules, p.rules),
        (Page::Logs, p.logs),
        (Page::Test, p.test),
        (Page::Settings, p.settings),
    ]
}

#[cfg(not(target_os = "android"))]
#[component]
pub fn App() -> impl IntoElement {
    set_quit_mode(QuitMode::Explicit);
    // Clash Lite only renders small icons and UI SVGs; cap NSH's shared cache
    // far below its 256 MiB desktop default so decoded surfaces evict promptly.
    nsh_core::image::budget().set_limit(8 << 20);
    let open = signal(session::start_open());
    let panel = signal(None::<desktop::WindowRef>);
    #[cfg(target_os = "macos")]
    let focus_requested = signal(false);
    let show_panel = move || {
        // Setting an already true signal won't restore a minimized or covered window.
        if open.get_untracked() {
            if let Some(window) = panel.get_untracked() {
                window.focus();
            }
        } else {
            open.set(true);
        }
        #[cfg(target_os = "macos")]
        focus_requested.set(true);
    };
    #[cfg(target_os = "macos")]
    {
        desktop::on_reopen(show_panel);
        desktop::on_quit_request(|| {
            if session::is_helper() {
                session::request_local_quit();
            } else {
                session::send(Message::Quit);
            }
        });
    }
    let inputs = Inputs::new();
    let page = inputs.page;
    let rev = signal(0u64);
    let collapsed = signal(false);
    let language = signal(session::status().prefs.language);
    #[cfg(target_os = "macos")]
    let keep_in_dock = signal(session::status().prefs.keep_in_dock);
    effect(move || {
        let system: Vec<String> = locale_settings()
            .languages
            .iter()
            .map(|l| l.as_str().to_owned())
            .collect();
        if clashlite::i18n::apply(language.get(), system.iter().map(String::as_str)) {
            rev.set(rev.get_untracked().wrapping_add(1));
            inputs
                .locale_rev
                .set(inputs.locale_rev.get_untracked().wrapping_add(1));
            if !session::is_helper() {
                tray::sync_tray(open, page, show_panel, inputs);
            }
        }
    });
    let shortcuts = signal(session::status().prefs.global_shortcuts);
    let shortcut_bindings = signal(session::status().prefs.shortcuts);
    let shortcut_gen = signal(0u64);
    effect(move || {
        let on = shortcuts.get();
        let bindings = shortcut_bindings.get();
        let recording = inputs.shortcut_recording.get().is_some();
        let generation = shortcut_gen.get_untracked().wrapping_add(1);
        shortcut_gen.set(generation);
        desktop::unregister_all_global_shortcuts();
        inputs.shortcut_failed.set([false; 4]);
        if !on || recording {
            return;
        }
        for action in clashlite::preferences::ShortcutAction::ALL {
            let key = bindings.get(action);
            if key.is_empty() {
                continue;
            }
            let answer = desktop::register_global_shortcut(key.as_str(), move || {
                if action == clashlite::preferences::ShortcutAction::Show {
                    show_panel();
                } else if let Some(msg) = commands::shortcut(action.id(), &session::status()) {
                    session::send(msg);
                }
            });
            let failed_sig = inputs.shortcut_failed;
            spawn(async move {
                let ok = answer.await;
                if !ok && shortcut_gen.get_untracked() == generation {
                    let mut flags = failed_sig.get_untracked();
                    flags[action.index()] = true;
                    failed_sig.set(flags);
                }
            });
        }
    });
    spawn(async move {
        inputs.login.set(Some(desktop::launch_at_login().await));
    });
    #[cfg(target_os = "macos")]
    effect(move || {
        let visible = open.get();
        let show_dock = if session::is_helper() {
            visible
        } else {
            should_show_in_dock(visible, keep_in_dock.get())
        };
        macos_icon::set_dock_visible(show_dock, visible);
    });
    effect(move || {
        let visible = open.get();
        session::VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
        session::set_page(page.get());
        #[cfg(target_os = "macos")]
        if visible {
            request_animation_frame(|_| {});
        }
        // App-icon scanning serves Connections and Rules pages.
        #[cfg(any(windows, target_os = "macos"))]
        {
            let needs_icons = visible && matches!(page.get(), Page::Links | Page::Rules);
            icons::set_native_active(needs_icons);
            if needs_icons {
                icons::init(inputs.owner, inputs.icon_rev);
            }
        }
        if session::is_helper() {
            #[cfg(target_os = "macos")]
            clashlite::mac_lite::client_visible(visible, page.get());
            #[cfg(any(windows, target_os = "linux"))]
            clashlite::desktop_agent::client_visible(visible, page.get());
        }
        inputs.on_page_change(page.get(), visible);
        if !session::is_helper() {
            tray::sync_tray(open, page, show_panel, inputs);
        }
        if visible {
            refresh(page.get());
            if page.get() == Page::Rules {
                inputs.scan_apps_if_stale();
            }
        } else {
            // Reopening after close or lightweight mode reuses the same window ID.
            panel.set(None);
            inputs.flow_detail.set(None);
            inputs.catalog.set(Default::default());
            inputs.files.release_if_clean();
            #[cfg(any(windows, target_os = "macos"))]
            icons::clear_native_cache();
            flags::clear_cache();
            region_map::clear_cache();
            crate::ui_shared::raster::clear_cache();
            session::release_ui_caches();
            // After the closed window finishes tearing down, evict unleased image/SVG caches.
            inputs.owner.run(|| {
                set_timeout(std::time::Duration::from_millis(400), move || {
                    if !open.get_untracked() {
                        nsh_core::image::budget().clear();
                    }
                });
            });
        }
    });
    let wake = session::take_wake();
    let open_task = open;
    set_color_scheme(appearance(session::status().prefs.dark));
    set_accent(session::status().prefs.accent);
    let page_task = page;
    let rev_task = rev;
    spawn(async move {
        let mut started = false;
        let mut previous: Option<(clashlite::preferences::Preferences, bool)> = None;
        let mut last_check = (String::new(), None);
        let mut last_exit = None;
        let mut last_dns = clashlite::dns::Settings::default();
        let mut last_secure = session::status().prefs.secure_dns;
        let mut last_port = None;
        let mut last_bypass = None;
        let mut last_default_ua: Option<Option<String>> = None;
        let mut last_dark = None;
        let mut last_accent = Some(session::status().prefs.accent);
        let mut last_sidebar_status = SidebarStatusSnapshot::from(&session::status());
        let mut last_update_overlay = UpdateOverlaySnapshot::from(&session::status());
        let mut last_proxy = ProxySnapshot::from_status(&session::status());
        let mut last_proxy_delay = ProxyDelaySnapshot::from_status(&session::status());
        let mut last_tray = TraySnapshot::from_status(&session::status());
        let mut last_settings: Option<SettingsSnapshot> = None;
        let mut last_library_busy = session::status().library.busy;
        let mut last_card_ids: Option<Vec<u64>> = None;
        let mut last_restart_exhausted = false;
        let mut last_batch_failed = false;
        let mut links_last_saturated = false;
        loop {
            if wake.recv().await.is_err() {
                break;
            }
            if session::is_helper() && session::take_local_quit() {
                #[cfg(target_os = "macos")]
                macos_icon::set_dock_visible(false, false);
                desktop::quit();
                break;
            }
            if session::quit_requested() {
                #[cfg(debug_assertions)]
                if session::data_dir().ends_with(clashlite::DEV_DIR) {
                    let visible = if open_task.get_untracked() {
                        b"1"
                    } else {
                        b"0"
                    };
                    let _ = std::fs::write(session::data_dir().join("dev-visible"), visible);
                }
                desktop::quit();
                break;
            }
            if session::take_show() {
                if let Some(target) = session::take_show_page() {
                    page_task.set(target);
                    started = true;
                    rev_task.set(rev_task.get_untracked().wrapping_add(1));
                }
                show_panel();
            }
            #[cfg(any(windows, target_os = "linux"))]
            tray::drain_native_tray(open_task, page_task, show_panel, inputs);
            if session::take_run_checks() {
                inputs.checks.run_all();
            }
            // The window is rebuilt when reopened, so hidden pages read fresh
            // session snapshots when they mount. Avoid invalidating detached
            // NSH signals for refreshes nobody can see. Always drain the flag.
            let flow_changed = session::take_flow_change();
            if flow_changed && session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed) {
                inputs
                    .flow_rev
                    .set(inputs.flow_rev.get_untracked().wrapping_add(1));
            }
            let sample = session::take_home_sample();
            if session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
                && page_task.get_untracked() == Page::Links
            {
                // Consecutive equal rates can still move a peak out of the chart,
                // so publish until the visible window is saturated all-zero;
                // after that one flat publish, identical ticks skip both signals.
                if !sample
                    || links_tick_should_publish(
                        &session::home_traffic().samples,
                        &mut links_last_saturated,
                    )
                {
                    inputs.sync_link_traffic();
                }
            }
            if !session::take_shell_change() {
                if sample && open_task.get_untracked() {
                    // `Signal<Option<Rate>>` checks equality, so repeated idle
                    // `0 B/s` samples never invalidate sidebar or dashboard rates.
                    inputs.live_rate.set(session::rate());
                    if page_task.get_untracked() == Page::Home {
                        inputs
                            .home_tick
                            .set(inputs.home_tick.get_untracked().wrapping_add(1));
                    }
                }
                if !session::is_helper()
                    && session::TRAY_SPEED.load(std::sync::atomic::Ordering::Relaxed)
                {
                    #[cfg(target_os = "macos")]
                    tray::sync_speed(&session::status(), false);
                    #[cfg(not(target_os = "macos"))]
                    {
                        let tray = TraySnapshot::from_status(&session::status());
                        if tray != last_tray {
                            last_tray = tray;
                            tray::sync_tray(open_task, page_task, show_panel, inputs);
                        }
                    }
                }
                continue;
            }
            if open_task.get_untracked() {
                inputs.live_rate.set(session::rate());
            }
            let status = session::status();
            if !started && session::INITIALIZED.load(std::sync::atomic::Ordering::Acquire) {
                started = true;
                if !session::is_helper() {
                    page_task.set(status.prefs.page);
                }
            }
            // A restored backup changes these outside the controls that normally edit them.
            if started && last_port != Some(status.prefs.mixed_port) {
                last_port = Some(status.prefs.mixed_port);
                inputs.port.set(
                    status
                        .prefs
                        .mixed_port
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                );
                inputs.port_custom_draft.set(None);
                inputs.port_error.set(false);
            }
            if started && last_bypass.as_ref() != Some(&status.bypass) {
                last_bypass = Some(status.bypass.clone());
                inputs.bypass.set(status.bypass.join("\n"));
                inputs.bypass_error.set(false);
            }
            if started && last_default_ua.as_ref() != Some(&status.library.default_user_agent) {
                last_default_ua = Some(status.library.default_user_agent.clone());
                inputs.default_ua.set(
                    status
                        .library
                        .default_user_agent
                        .clone()
                        .unwrap_or_default(),
                );
                inputs.default_ua_error.set(false);
            }
            if started && last_dark != Some(status.prefs.dark) {
                last_dark = Some(status.prefs.dark);
                set_color_scheme(appearance(status.prefs.dark));
                inputs.toast_dark.set(status.prefs.dark.unwrap_or(false));
                inputs
                    .sidebar_status_rev
                    .set(inputs.sidebar_status_rev.get_untracked().wrapping_add(1));
            }
            if started && last_accent != Some(status.prefs.accent) {
                last_accent = Some(status.prefs.accent);
                set_accent(status.prefs.accent);
                inputs.accent_hex.set(
                    status
                        .prefs
                        .accent
                        .map(clashlite::preferences::format_accent_hex)
                        .unwrap_or_default(),
                );
                inputs.accent_error.set(false);
                rev_task.set(rev_task.get_untracked().wrapping_add(1));
                inputs
                    .locale_rev
                    .set(inputs.locale_rev.get_untracked().wrapping_add(1));
            }
            if started && status.prefs.global_shortcuts != shortcuts.get_untracked() {
                shortcuts.set(status.prefs.global_shortcuts);
                if !status.prefs.global_shortcuts {
                    inputs.shortcut_recording.set(None);
                }
            }
            if started && status.prefs.shortcuts != shortcut_bindings.get_untracked() {
                shortcut_bindings.set(status.prefs.shortcuts);
                inputs.shortcut_recording.set(None);
            }

            if started && status.prefs.language != language.get_untracked() {
                language.set(status.prefs.language);
            }
            #[cfg(target_os = "macos")]
            if started && status.prefs.keep_in_dock != keep_in_dock.get_untracked() {
                keep_in_dock.set(status.prefs.keep_in_dock);
            }
            if started && status.dns != last_dns {
                inputs.reset_dns(&status.dns);
                last_dns = status.dns.clone();
            }
            if started && status.prefs.secure_dns != last_secure {
                last_secure = status.prefs.secure_dns;
                inputs.dns_saving.set(false);
                inputs.dns_mode_draft.set(None);
            }
            if status.save_failed != inputs.save_failed.get_untracked() {
                inputs.save_failed.set(status.save_failed);
            }
            if started {
                if status.prefs.settings_cards != inputs.settings_cards.get_untracked() {
                    inputs.settings_cards.set(status.prefs.settings_cards);
                }
                if status.prefs.settings_open != inputs.settings_open.get_untracked() {
                    inputs.settings_open.set(status.prefs.settings_open);
                }
                if status.prefs.node_list_view != inputs.node_list_view.get_untracked() {
                    inputs.node_list_view.set(status.prefs.node_list_view);
                }
                // Only poll section revisions while Settings is on screen: a
                // fresh mount reads the current snapshot itself.
                if open_task.get_untracked() && page_task.get_untracked() == Page::Settings {
                    let snapshot = SettingsSnapshot::from(&status);
                    {
                        // The first change after entering Settings may already be
                        // the reply to a button press. Refresh even without a baseline.
                        let dirty = last_settings
                            .as_ref()
                            .map_or(!0, |previous| previous.dirty(&snapshot));
                        for (k, rev) in inputs.settings_section_rev.iter().enumerate() {
                            if dirty & (1 << k) != 0 {
                                rev.set(rev.get_untracked().wrapping_add(1));
                            }
                        }
                    }
                    last_settings = Some(snapshot);
                } else {
                    last_settings = None;
                }
            }
            if let Some((level, msg)) = session::take_toast_event() {
                if level == toast::ToastLevel::Error && status.network_error.is_some() {
                    if status.network.system() {
                        inputs.feedback.pulse_switch_error("system");
                    }
                    if status.network.tun() {
                        inputs.feedback.pulse_switch_error("tun");
                    }
                }
                if level == toast::ToastLevel::Error
                    && msg == t().subscription.invalid_link
                    && inputs.page.get_untracked() == Page::Files
                    && !inputs.files.editing_card()
                {
                    inputs.notify_field_warn("library-url", &msg, true);
                } else {
                    inputs.notify_typed(level, &msg);
                }
            } else if started
                && status.library.busy
                && status.library.refreshing.is_none()
                && !last_library_busy
                && !status.library.automatic
                && session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            {
                inputs.notify_working_delayed("library-apply", t().files.applying);
            } else if let Some((prefs, failed)) = previous {
                if status.save_failed && !failed {
                    inputs.notify_error(t().shell.settings_save_failed);
                } else if prefs.chosen() != status.prefs.chosen() && !status.save_failed {
                    inputs.notify_success(t().shell.settings_saved);
                }
            }
            if !status.library.busy && last_library_busy {
                inputs.cancel_working_delayed("library-apply");
            }
            if started {
                let ids: Vec<u64> = status.library.cards.iter().map(|c| c.id).collect();
                if let Some(prev) = &last_card_ids
                    && ids.len() > prev.len()
                    && let Some(&added_id) = ids.iter().find(|id| !prev.contains(id))
                {
                    inputs.feedback.flash_added_row(&format!("lib:{added_id}"));
                }
                last_card_ids = Some(ids);
            }
            if status.restart_exhausted && !last_restart_exhausted {
                inputs.feedback.pulse_emphasis("home-retry");
            }
            last_restart_exhausted = status.restart_exhausted;
            let batch_failed = !status.library.busy
                && status
                    .library
                    .updates
                    .as_ref()
                    .is_some_and(|b| !b.failed.is_empty());
            if batch_failed && !last_batch_failed {
                inputs.feedback.pulse_emphasis("library-batch-retry");
            }
            last_batch_failed = batch_failed;
            last_library_busy = status.library.busy;
            previous = Some((status.prefs, status.save_failed));
            inputs
                .files
                .complete(inputs.url, &status, session::library_results());
            let key = (status.yaml.clone(), status.http_port);
            let exit = dashboard::lookup_key(&status);
            if key != last_check {
                inputs.route_open.set(false);
                inputs.retarget.set(None);
                inputs.checks.reset();
                last_check = key;
            } else if exit != last_exit {
                inputs.checks.clear_probes();
            }
            last_exit = exit;
            let sidebar_status = SidebarStatusSnapshot::from(&status);
            if sidebar_status != last_sidebar_status {
                last_sidebar_status = sidebar_status;
                inputs
                    .sidebar_status_rev
                    .set(inputs.sidebar_status_rev.get_untracked().wrapping_add(1));
            }
            let update_overlay = UpdateOverlaySnapshot::from(&status);
            if update_overlay != last_update_overlay {
                if !update_overlay.prompt {
                    inputs.expanded_update_note.set(None);
                }
                last_update_overlay = update_overlay;
                inputs
                    .update_overlay_rev
                    .set(inputs.update_overlay_rev.get_untracked().wrapping_add(1));
            }
            let proxy = ProxySnapshot::from_status(&status);
            if proxy != last_proxy {
                last_proxy = proxy;
                inputs
                    .proxy_rev
                    .set(inputs.proxy_rev.get_untracked().wrapping_add(1));
            }
            let proxy_delay = ProxyDelaySnapshot::from_status(&status);
            if proxy_delay != last_proxy_delay {
                last_proxy_delay = proxy_delay;
                inputs
                    .proxy_delay_rev
                    .set(inputs.proxy_delay_rev.get_untracked().wrapping_add(1));
            }
            rev_task.set(rev_task.get_untracked().wrapping_add(1));
            let tray = TraySnapshot::from_status(&status);
            if tray != last_tray {
                last_tray = tray;
                if !session::is_helper() {
                    tray::sync_tray(open_task, page_task, show_panel, inputs);
                }
            }
        }
    });
    let shown = open;
    let current = page;
    window()
        .id("clash-lite")
        .title("Clash Lite")
        .open(move || shown.get())
        .restore_bounds(true)
        .attributes(main_window_attributes())
        .on_close_press(move |_| {
            let s = session::status();
            if s.update_prompt
                && matches!(
                    s.update.as_ref(),
                    clashlite::updater::State::Downloading { .. }
                        | clashlite::updater::State::Verifying(_)
                )
            {
                session::send(Message::Update(clashlite::updater::Action::Dismiss));
            }
            if session::is_helper() {
                #[cfg(target_os = "macos")]
                macos_icon::set_dock_visible(false, false);
                shown.set(false);
                session::request_local_quit();
            } else {
                shown.set(false);
            }
        })
        .content(move || {
            register_bundled_fonts();
            panel.set(Some(desktop::current_window()));
            #[cfg(target_os = "macos")]
            {
                let panel = desktop::current_window();
                // Only the mounted window has a usable ref. Consume the request
                // here so a hidden window and an obscured one both get focus.
                effect(move || {
                    if focus_requested.get() {
                        focus_requested.set(false);
                        panel.focus();
                    }
                });
            }
            shell(shown, current, rev, collapsed, inputs)
        })
}

#[cfg(not(target_os = "android"))]
fn main_window_attributes() -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    attrs.min_size = Some(Some(nsh_core::Size::new(
        px(MIN_WINDOW_WIDTH),
        px(MIN_WINDOW_HEIGHT),
    )));
    let mut bar = TitleBarOptions::default();
    bar.style = TitleBarStyle::Hidden;
    bar.height = Some(px(TITLE_BAR_HEIGHT));
    #[cfg(target_os = "macos")]
    {
        bar.controls_offset = Some(nsh_core::Point::new(
            px(MAC_TRAFFIC_LIGHTS_X),
            px(MAC_TRAFFIC_LIGHTS_Y),
        ));
    }
    // Windows and Linux get the app's own buttons so the bar looks the same on every desktop.
    #[cfg(not(target_os = "macos"))]
    {
        bar.controls = TitleBarControls::App;
    }
    attrs.title_bar = Some(bar);
    attrs
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SidebarStatusSnapshot {
    phase: Phase,
    network: clashlite::network::Mode,
    has_error: bool,
    has_network_error: bool,
    proxy_owner: Option<clashlite::network::ProxyOwner>,
    library_busy: bool,
    yaml_empty: bool,
    proxy_authorizing: bool,
    tun_authorizing: bool,
}
impl SidebarStatusSnapshot {
    fn from(status: &clashlite::service::Status) -> Self {
        Self {
            phase: status.phase,
            network: status.network,
            has_error: status.error.is_some(),
            has_network_error: status.network_error.is_some(),
            proxy_owner: status.system_proxy.as_ref().map(|p| p.owner),
            library_busy: status.library.busy,
            yaml_empty: status.yaml.is_empty(),
            proxy_authorizing: status.proxy_authorizing,
            tun_authorizing: status.tun_authorizing,
        }
    }
}

#[derive(Clone, PartialEq)]
struct UpdateOverlaySnapshot {
    prompt: bool,
    confirm: bool,
    update: Option<clashlite::updater::State>,
}
impl UpdateOverlaySnapshot {
    fn from(status: &clashlite::service::Status) -> Self {
        let visible = status.update_prompt || status.update_confirm;
        Self {
            prompt: status.update_prompt,
            confirm: status.update_confirm,
            update: visible.then(|| (*status.update).clone()),
        }
    }
}

/// Structural proxy-page fingerprint that intentionally excludes per-node
/// delays and `groups_ptr`, so 200ms delay-progress ticks never tear down the
/// scroll container, search input, node cards, or context menus.
#[derive(Clone, PartialEq)]
struct ProxySnapshot {
    phase: Phase,
    mode: clashlite::proxy::ProxyMode,
    groups_struct_hash: u64,
    providers_ptr: usize,
    provider_progress: clashlite::session::ProviderProgress,
    error: Option<String>,
    favorites_hash: u64,
    active_hash: u64,
    library_busy: bool,
    yaml_empty: bool,
}
impl ProxySnapshot {
    fn from_status(status: &clashlite::service::Status) -> Self {
        use std::hash::{Hash, Hasher};
        let mut groups_struct = std::collections::hash_map::DefaultHasher::new();
        if let Some(snap) = session::groups() {
            std::mem::discriminant(&snap.mode).hash(&mut groups_struct);
            snap.groups.len().hash(&mut groups_struct);
            for g in &snap.groups {
                g.name.hash(&mut groups_struct);
                g.kind.hash(&mut groups_struct);
                g.now.hash(&mut groups_struct);
                g.fixed.hash(&mut groups_struct);
                g.members.len().hash(&mut groups_struct);
                g.members.first().hash(&mut groups_struct);
                g.members.last().hash(&mut groups_struct);
            }
            snap.nodes.len().hash(&mut groups_struct);
        }
        let mut favorites = std::collections::hash_map::DefaultHasher::new();
        status.favorites.hash(&mut favorites);
        let mut active = std::collections::hash_map::DefaultHasher::new();
        if let Some(card) = status.library.cards.iter().find(|c| c.active) {
            card.id.hash(&mut active);
            for group in &card.routes.groups {
                group.name.hash(&mut active);
            }
            for chain in &card.routes.chains {
                chain.name.hash(&mut active);
                chain.hops.hash(&mut active);
            }
        }
        Self {
            phase: status.phase,
            mode: status.mode,
            groups_struct_hash: groups_struct.finish(),
            providers_ptr: session::providers_ptr(),
            provider_progress: session::provider_progress(),
            error: session::error(),
            favorites_hash: favorites.finish(),
            active_hash: active.finish(),
            library_busy: status.library.busy,
            yaml_empty: status.yaml.is_empty(),
        }
    }
}

/// Fine-grained fingerprint for delay-test progress and active probe flags.
#[derive(Clone, PartialEq)]
struct ProxyDelaySnapshot {
    /// Monotonic session revision; unlike a raw `Arc` address, this never
    /// collides when consecutive snapshots reuse the same allocation.
    groups_rev: u64,
    delay_group: Option<String>,
    delay_node: Option<String>,
}
impl ProxyDelaySnapshot {
    fn from_status(status: &clashlite::service::Status) -> Self {
        Self {
            groups_rev: session::groups_rev(),
            delay_group: status.delay_group.clone(),
            delay_node: status.delay_node.clone(),
        }
    }
}

/// Everything the tray menu renders. Delay progress republishes the groups
/// snapshot several times a second but changes none of these fields (node
/// delays are not in the tray), so those ticks skip the menu rebuild; a
/// selection change (`now`), mode, profile, or rate change still rebuilds.
#[derive(Clone, PartialEq)]
struct TraySnapshot {
    phase: Phase,
    mode: clashlite::proxy::ProxyMode,
    network: clashlite::network::Mode,
    http_port: Option<u16>,
    library_busy: bool,
    proxy_authorizing: bool,
    tun_authorizing: bool,
    has_error: bool,
    profiles_hash: u64,
    nodes_hash: u64,
    rate: Option<(u64, u64)>,
}
impl TraySnapshot {
    fn from_status(status: &clashlite::service::Status) -> Self {
        use std::hash::{Hash, Hasher};
        let mut profiles = std::collections::hash_map::DefaultHasher::new();
        for card in status.library.cards.iter().take(40) {
            card.id.hash(&mut profiles);
            card.name.hash(&mut profiles);
            card.active.hash(&mut profiles);
        }
        let mut nodes = std::collections::hash_map::DefaultHasher::new();
        if status.phase == Phase::Running
            && let Some(snapshot) = session::groups()
        {
            for group in &snapshot.groups {
                group.name.hash(&mut nodes);
                group.now.hash(&mut nodes);
            }
            for group in snapshot
                .groups
                .iter()
                .filter(|g| g.selectable() && g.shown(snapshot.mode))
                .take(12)
            {
                for member in group.members.iter().take(32) {
                    member.hash(&mut nodes);
                }
            }
        }
        Self {
            phase: status.phase,
            mode: status.mode,
            network: status.network,
            http_port: status.http_port,
            library_busy: status.library.busy,
            proxy_authorizing: status.proxy_authorizing,
            tun_authorizing: status.tun_authorizing,
            has_error: status.error.is_some() || status.network_error.is_some(),
            profiles_hash: profiles.finish(),
            nodes_hash: nodes.finish(),
            rate: (status.phase == Phase::Running)
                .then_some(status.rate)
                .flatten()
                .map(|r| (r.down, r.up)),
        }
    }
}

#[derive(Clone, PartialEq)]
struct SettingsSnapshot {
    phase: Phase,
    network: clashlite::network::Mode,
    prefs: clashlite::preferences::Preferences,
    dns: clashlite::dns::Settings,
    bypass: Vec<String>,
    http_port: Option<u16>,
    endpoint: String,
    proxy_authorizing: bool,
    tun_authorizing: bool,
    recovery: bool,
    library_busy: bool,
    geo: clashlite::service::GeoState,
    version: String,
    update: clashlite::updater::State,
    testing: bool,
}
impl SettingsSnapshot {
    fn from(status: &clashlite::service::Status) -> Self {
        Self {
            phase: status.phase,
            network: status.network,
            prefs: status.prefs,
            dns: status.dns.clone(),
            bypass: status.bypass.clone(),
            http_port: status.http_port,
            endpoint: status.endpoint.clone(),
            proxy_authorizing: status.proxy_authorizing,
            tun_authorizing: status.tun_authorizing,
            recovery: status.recovery,
            library_busy: status.library.busy,
            geo: status.geo.clone(),
            version: status.version.clone(),
            update: (*status.update).clone(),
            testing: status.testing(),
        }
    }
    /// Bitmask of Settings sections whose inputs or service data changed.
    fn dirty(&self, next: &Self) -> u32 {
        let (old, new) = (&self.prefs, &next.prefs);
        let mut mask = 0u32;
        if old.language != new.language
            || old.dark != new.dark
            || old.accent != new.accent
            || old.ui_backend != new.ui_backend
            || old.global_shortcuts != new.global_shortcuts
            || old.shortcuts != new.shortcuts
            || old.keep_in_dock != new.keep_in_dock
        {
            mask |= 1 << 0;
        }
        if old.page != new.page
            || old.silent_start != new.silent_start
            || old.startup_proxy != new.startup_proxy
            || old.auto_restart != new.auto_restart
            || old.accent != new.accent
        {
            mask |= 1 << 1;
        }
        if self.phase != next.phase
            || self.network != next.network
            || self.http_port != next.http_port
            || self.endpoint != next.endpoint
            || self.bypass != next.bypass
            || self.proxy_authorizing != next.proxy_authorizing
            || self.tun_authorizing != next.tun_authorizing
            || self.recovery != next.recovery
            || self.library_busy != next.library_busy
            || old.allow_lan != new.allow_lan
            || old.fallback != new.fallback
            || old.ipv6 != new.ipv6
            || old.sniffer != new.sniffer
            || old.mixed_port != new.mixed_port
            || old.env_type != new.env_type
        {
            mask |= 1 << 2;
        }
        if self.phase != next.phase
            || self.library_busy != next.library_busy
            || self.dns != next.dns
            || old.fail_closed != new.fail_closed
            || old.secure_dns != new.secure_dns
            || old.vault != new.vault
        {
            mask |= 1 << 3;
        }
        if self.phase != next.phase
            || self.library_busy != next.library_busy
            || self.dns != next.dns
        {
            mask |= 1 << 4;
        }
        if self.geo != next.geo || old.geo_days != new.geo_days {
            mask |= 1 << 5;
        }
        if self.phase != next.phase
            || self.library_busy != next.library_busy
            || self.testing != next.testing
            || old.core_log != new.core_log
            || old.probe_target != new.probe_target
            || old.probe_timeout_ms != new.probe_timeout_ms
        {
            mask |= 1 << 6;
        }
        if old.auto_update_check != new.auto_update_check
            || old.update_channel != new.update_channel
            || old.update_mirror != new.update_mirror
            || self.update != next.update
        {
            mask |= 1 << 8;
        }
        if self.version != next.version {
            mask |= 1 << 9;
        }
        mask
    }
}

// A click can immediately replace its own button. Keep work that updates
// app state alive until the application is disposed, across page rebuilds.
fn run_task(owner: Owner, task: impl Future<Output = ()> + 'static) {
    owner.run(|| {
        spawn(task);
    });
}

#[cfg(target_os = "macos")]
fn should_show_in_dock(window_open: bool, keep_in_dock: bool) -> bool {
    window_open || keep_in_dock
}
/// Visible Links sparkline samples; mirrors `pages::links::SAMPLE_WINDOW`.
const LINKS_SPARKLINE_WINDOW: usize = 45;

/// Whether the newest [`LINKS_SPARKLINE_WINDOW`] samples are all `(0, 0)`.
/// Bounded: at most the window length is inspected.
fn links_window_saturated(samples: &std::collections::VecDeque<(u64, u64)>) -> bool {
    samples.len() >= LINKS_SPARKLINE_WINDOW
        && samples
            .iter()
            .rev()
            .take(LINKS_SPARKLINE_WINDOW)
            .all(|&(down, up)| down == 0 && up == 0)
}

/// Decides whether to publish a new pair of rates and chart samples.
/// The first saturated all-zero window still publishes once, so a peak leaving
/// the tail is redrawn flat; only later identical all-zero ticks are skipped.
fn links_tick_should_publish(
    samples: &std::collections::VecDeque<(u64, u64)>,
    last_published_saturated: &mut bool,
) -> bool {
    let saturated = links_window_saturated(samples);
    let publish = !saturated || !*last_published_saturated;
    if publish {
        *last_published_saturated = saturated;
    }
    publish
}
impl Inputs {
    fn notify(self, msg: &str) {
        self.notify_typed(toast::ToastLevel::Info, msg);
    }
    fn notify_info(self, msg: &str) {
        self.notify_typed(toast::ToastLevel::Info, msg);
    }
    fn notify_success(self, msg: &str) {
        self.notify_typed(toast::ToastLevel::Success, msg);
    }
    fn notify_warn(self, msg: &str) {
        self.notify_typed(toast::ToastLevel::Warn, msg);
    }
    fn notify_error(self, msg: &str) {
        self.notify_typed(toast::ToastLevel::Error, msg);
    }
    fn notify_typed(self, level: toast::ToastLevel, msg: &str) {
        self.notify_event(toast::ToastRequest::new(level, msg));
    }
    fn notify_field_warn(self, target: &str, msg: &str, shake: bool) {
        let cur_page = self.page.get_untracked();
        let req =
            toast::ToastRequest::new(toast::ToastLevel::Warn, msg).with_target(target, cur_page);
        let decision = self.notify_event(req);
        match decision {
            toast::ToastDecision::Entered { .. } | toast::ToastDecision::Replaced { .. } => {
                self.feedback.trigger_field_warn(target, cur_page, shake);
            }
            toast::ToastDecision::Refreshed { .. } => {
                // Keep highlight ring active without re-shaking on repeated submit.
                self.feedback.trigger_field_warn(target, cur_page, false);
            }
            toast::ToastDecision::Ignored => {}
        }
    }
    fn clear_field_warn(self, target: &str) {
        self.feedback.clear_field(target);
        let mut ctrl = self.toast_ctrl.get_untracked();
        let cleared = ctrl.dismiss_target(target);
        self.toast_ctrl.set(ctrl);
        if cleared {
            self.begin_toast_exit_current();
        }
    }
    fn notify_working_delayed(self, task: &'static str, msg: &'static str) {
        let token = self.toast_working_token.get_untracked().wrapping_add(1);
        self.toast_working_token.set(token);
        let owner = self.owner;
        owner.run(|| {
            set_timeout(
                std::time::Duration::from_millis(toast::TOAST_WORKING_DELAY_MS),
                move || {
                    if self.toast_working_token.get_untracked() != token
                        || !session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
                    {
                        return;
                    }
                    self.notify_event(
                        toast::ToastRequest::new(toast::ToastLevel::Working, msg).with_task(task),
                    );
                },
            );
        });
    }
    fn cancel_working_delayed(self, task: &str) {
        self.toast_working_token
            .set(self.toast_working_token.get_untracked().wrapping_add(1));
        let mut ctrl = self.toast_ctrl.get_untracked();
        let cleared = ctrl.dismiss_task(task);
        self.toast_ctrl.set(ctrl);
        if cleared {
            self.toast_state.set(None);
            self.toast_progress.set(0.);
        }
    }
    #[allow(dead_code)]
    fn notify_task_done(self, task: &str, level: toast::ToastLevel, msg: &str) {
        self.toast_working_token
            .set(self.toast_working_token.get_untracked().wrapping_add(1));
        self.notify_event(toast::ToastRequest::new(level, msg).with_task(task));
    }
    // Publish speed and history together so a resize or filter change while
    // paused cannot mix a frozen chart with a newer rate.
    fn sync_link_traffic(self) {
        let paused = session::PAUSED.load(std::sync::atomic::Ordering::Relaxed);
        self.links_paused.set(paused);
        if !paused {
            self.link_traffic.set(session::link_traffic());
        }
    }

    // Keep transient prompts and revealed subscription fields scoped to their page.
    fn on_page_change(self, page: Page, visible: bool) {
        if visible && page == Page::Links {
            self.sync_link_traffic();
        }
        if !visible || page != Page::Links {
            self.links_close_confirm.set(false);
            self.flow_detail.set(None);
        }
        self.feedback.on_page_change(page);
        if !visible {
            self.on_window_hidden();
        }
        if !visible || page != Page::Settings {
            #[cfg(target_os = "android")]
            {
                self.accent_dialog.set(false);
                self.dashboard.set(None);
            }
            self.confirm_fail_open.set(false);
            self.confirm_reset.set(false);
        }
        if !visible || page != Page::Proxy {
            self.node_detail.set(None);
            self.proxy_modal.set(None);
        }
        if !visible || page != Page::Files {
            self.files.conceal();
        }
    }
    fn on_window_hidden(self) {
        self.toast_working_token
            .set(self.toast_working_token.get_untracked().wrapping_add(1));
        let mut ctrl = self.toast_ctrl.get_untracked();
        ctrl.on_window_hidden();
        let empty = ctrl.current().is_none();
        self.toast_ctrl.set(ctrl);
        if empty {
            self.toast_state.set(None);
            self.toast_progress.set(0.);
        }
    }
    fn begin_toast_exit_current(self) {
        let cur = self.toast_ctrl.get_untracked().current().cloned();
        if let Some(cur) = cur {
            self.begin_toast_exit(cur.seq, cur.request.target.clone());
        } else {
            self.toast_state.set(None);
            self.toast_progress.set(0.);
        }
    }
    fn begin_toast_exit(self, seq: u64, target: Option<String>) {
        let mut ctrl = self.toast_ctrl.get_untracked();
        if !ctrl.begin_exit_if_seq(seq) {
            return;
        }
        let cur_snapshot = ctrl.current().cloned();
        self.toast_ctrl.set(ctrl);
        // anim_kind = 2 -> exiting fade up.
        self.toast_anim_kind.set(2);
        self.toast_state.set(cur_snapshot);
        if let Some(t) = target {
            self.feedback.clear_field(&t);
        }
        let exit_ms = if reduce_motion() {
            120
        } else {
            motion::MOTION_TOAST_EXIT as u64
        };
        self.owner.run(|| {
            set_timeout(std::time::Duration::from_millis(exit_ms), move || {
                let mut ctrl = self.toast_ctrl.get_untracked();
                let dismissed = ctrl.dismiss_if_seq(seq);
                self.toast_ctrl.set(ctrl);
                if dismissed {
                    self.toast_state.set(None);
                    self.toast_progress.set(0.);
                    self.toast_anim_kind.set(0);
                }
            });
        });
    }
    fn start_toast_countdown(self, seq: u64, duration_ms: u64, target: Option<String>) {
        if duration_ms == 0 {
            return;
        }
        let start = std::time::Instant::now();
        let owner = self.owner;
        let toast_ctrl = self.toast_ctrl;
        let toast_progress = self.toast_progress;
        let deadline_target = target.clone();
        let reduced = reduce_motion();

        // Always drive exact dismissal via a single monotonic timer.
        owner.run(|| {
            set_timeout(std::time::Duration::from_millis(duration_ms), move || {
                if self
                    .toast_ctrl
                    .get_untracked()
                    .current()
                    .is_some_and(|t| t.seq == seq && !t.exiting)
                {
                    toast_progress.set(1.);
                    self.begin_toast_exit(seq, deadline_target.clone());
                }
            });
        });

        // When motion is enabled, smoothly advance the arc-length countdown border.
        if !reduced {
            fn tick(
                owner: Owner,
                ctrl: Signal<toast::ToastController>,
                progress_sig: Signal<f32>,
                seq: u64,
                start: std::time::Instant,
                duration_ms: u64,
            ) {
                owner.run(|| {
                    request_animation_frame(move |_| {
                        let active = ctrl
                            .get_untracked()
                            .current()
                            .is_some_and(|t| t.seq == seq && !t.exiting);
                        if !active {
                            return;
                        }
                        if !session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed) {
                            return;
                        }
                        let elapsed = start.elapsed().as_secs_f32() * 1000.;
                        let u = (elapsed / duration_ms as f32).clamp(0., 1.);
                        progress_sig.set(u);
                        if u < 1. {
                            tick(owner, ctrl, progress_sig, seq, start, duration_ms);
                        }
                    });
                });
            }
            tick(owner, toast_ctrl, toast_progress, seq, start, duration_ms);
        }
    }
    fn notify_event(self, req: toast::ToastRequest) -> toast::ToastDecision {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let active_page = Some(self.page.get_untracked());
        let mut ctrl = self.toast_ctrl.get_untracked();
        let decision = ctrl.submit(req.clone(), now_ms, active_page);
        let cur = ctrl.current().cloned();
        self.toast_ctrl.set(ctrl);
        match decision {
            toast::ToastDecision::Ignored => {}
            toast::ToastDecision::Refreshed { seq } => {
                // Keep text & position; restore full colored border and restart hold+countdown.
                if let Some(active) = cur {
                    self.toast_progress.set(0.);
                    self.toast_state.set(Some(active.clone()));
                    let target = active.request.target.clone();
                    let duration_ms = active.duration_ms;
                    let expected_shown = active.shown_at_ms;
                    self.owner.run(|| {
                        set_timeout(
                            std::time::Duration::from_millis(toast::TOAST_HOLD_MS),
                            move || {
                                let matches =
                                    self.toast_ctrl.get_untracked().current().is_some_and(|t| {
                                        t.seq == seq
                                            && !t.exiting
                                            && t.shown_at_ms == expected_shown
                                    });
                                if matches {
                                    self.start_toast_countdown(seq, duration_ms, target.clone());
                                }
                            },
                        );
                    });
                }
            }
            toast::ToastDecision::Entered { seq } | toast::ToastDecision::Replaced { seq, .. } => {
                let is_enter = matches!(decision, toast::ToastDecision::Entered { .. });
                let cleaned_text = cur
                    .as_ref()
                    .map_or_else(|| req.text.clone(), |t| t.request.text.clone());
                animate_next(false);
                self.toast.set((seq, cleaned_text));
                self.toast_progress.set(0.);
                self.toast_content_seq.set(seq);
                // 1 = enter slide down, 3 = content cross-fade swap.
                self.toast_anim_kind.set(if is_enter { 1 } else { 3 });
                if let Some(active) = cur {
                    self.toast_state.set(Some(active.clone()));
                    if active.request.level != toast::ToastLevel::Working {
                        let target = active.request.target.clone();
                        let duration_ms = active.duration_ms;
                        let expected_shown = active.shown_at_ms;
                        self.owner.run(|| {
                            set_timeout(
                                std::time::Duration::from_millis(toast::TOAST_HOLD_MS),
                                move || {
                                    let matches =
                                        self.toast_ctrl.get_untracked().current().is_some_and(
                                            |t| {
                                                t.seq == seq
                                                    && !t.exiting
                                                    && t.shown_at_ms == expected_shown
                                            },
                                        );
                                    if matches {
                                        self.start_toast_countdown(
                                            seq,
                                            duration_ms,
                                            target.clone(),
                                        );
                                    }
                                },
                            );
                        });
                    }
                }
            }
        }
        decision
    }
    #[cfg(not(target_os = "android"))]
    fn toggle_login(self) {
        let Some(active) = self.login.get_untracked() else {
            return;
        };
        self.login.set(None);
        run_task(self.owner, async move {
            let result = desktop::set_launch_at_login(!active).await;
            #[cfg(windows)]
            let marked = active || (result.is_ok() && mark_login_launch());
            #[cfg(not(windows))]
            let marked = true;
            let enabled = desktop::launch_at_login().await;
            self.login.set(Some(enabled));
            self.notify_typed(
                if !marked || result.is_err() || enabled == active {
                    toast::ToastLevel::Error
                } else {
                    toast::ToastLevel::Success
                },
                if !marked || result.is_err() || enabled == active {
                    t().shell.login_check
                } else if enabled {
                    t().shell.login_on
                } else {
                    t().shell.login_off
                },
            );
        });
    }
    #[cfg(target_os = "android")]
    fn toggle_login(self) {}
    fn new() -> Self {
        Self {
            owner: Owner::current(),
            #[cfg(any(windows, target_os = "macos"))]
            icon_rev: signal(0),
            #[cfg(target_os = "android")]
            boot_request_pending: signal(false),
            #[cfg(target_os = "android")]
            android_vpn: signal(
                clashlite::platform::android::data_dir()
                    .map(clashlite::platform::android::load_vpn_settings)
                    .unwrap_or_default(),
            ),
            catalog: signal(Default::default()),
            scanning: signal(false),
            route_open: signal(false),
            retarget: signal(None),
            url: signal(String::new()),
            files: Editor::new(),
            checks: Checks::new(),
            ip: dashboard::IpLookup::new(),
            proxy: Filter::new(),
            home_tick: signal(0),
            live_rate: signal(session::rate()),
            flow_rev: signal(0),
            flow_detail: signal(None),
            link_traffic: signal(session::link_traffic()),
            links: Filter::new(),
            links_counts: signal((0, 0)),
            links_filtered: signal(false),
            links_paused: signal(session::PAUSED.load(std::sync::atomic::Ordering::Relaxed)),
            links_close_confirm: signal(false),
            rules: Filter::new(),
            rules_view: signal(0),
            smart_draft: signal(None),
            custom: CustomForm::new(),
            logs: Filter::new(),
            log_core: signal(true),
            log_core_levels: signal(pages::logs::DEFAULT_CORE_LEVELS),
            log_snapshot: signal(None),
            log_ascending: signal(false),
            log_expanded: signal(None),
            proxy_search_open: signal(false),
            proxy_search_focus: signal(0),
            selected_group: signal(String::new()),
            group_sort: signal(Default::default()),
            group_hide_timeouts: signal(Default::default()),
            group_only_favorites: signal(Default::default()),
            group_queries: signal(Default::default()),
            group_regions: signal(Default::default()),
            node_detail: signal(None),
            proxy_modal: signal(None),
            traffic_window: signal(60),
            dns_main: signal(session::status().dns.nameserver.join("\n")),
            dns_fallback: signal(session::status().dns.fallback.join("\n")),
            dns_policy: signal(clashlite::dns::format_policy(&session::status().dns.policy)),
            dns_filter: signal(clashlite::dns::format_filter(
                &session::status().dns.fake_ip_filter,
            )),
            dns_error: signal(String::new()),
            dns_mode_draft: signal(None),
            dns_fake_ip: signal(session::status().dns.fake_ip),
            dns_policy_modal: signal(false),
            dns_policy_batch: signal(false),
            dns_policy_rows: signal(std::rc::Rc::new(std::cell::RefCell::new(Vec::new()))),
            dns_policy_rev: signal(0),
            dns_policy_error: signal(String::new()),
            dns_filter_modal: signal(false),
            dns_filter_draft: signal(String::new()),
            dns_filter_error: signal(String::new()),
            dns_saving: signal(false),
            port_custom_draft: signal(None),
            geo_site: signal(String::new()),
            geo_mmdb: signal(String::new()),
            more: signal(Default::default()),
            columns: signal(4),
            node_rows: signal(5),
            home_two_col: signal(true),
            home_top_split: signal(false),
            probe_cols: signal(3),
            profile_cols: signal(2),
            links_tier: signal(0),
            rules_wide: signal(false),
            narrow: signal(false),
            dashboard: signal(None),
            page: signal(session::initial_page(session::status().prefs.page)),
            locale_rev: signal(0),
            sidebar_status_rev: signal(0),
            update_overlay_rev: signal(0),
            expanded_update_note: signal(None),
            proxy_rev: signal(0),
            proxy_delay_rev: signal(0),
            save_failed: signal(session::status().save_failed),
            settings_query: signal(String::new()),
            settings_tab: signal(0),
            #[cfg(any(target_os = "android", test))]
            mobile_width: signal(380.),
            #[cfg(target_os = "android")]
            node_grid: signal(
                clashlite::platform::android::data_dir()
                    .is_some_and(|dir| dir.join("node-grid").is_file()),
            ),
            #[cfg(any(target_os = "android", test))]
            accent_dialog: signal(false),
            #[cfg(target_os = "android")]
            minimal_home: signal(
                clashlite::platform::android::data_dir()
                    .is_some_and(clashlite::platform::android::minimal_home),
            ),
            settings_mobile_detail: signal(false),
            settings_search_open: signal(false),
            settings_open: signal(session::status().prefs.settings_open),
            settings_cards: signal(session::status().prefs.settings_cards),
            node_list_view: signal(session::status().prefs.node_list_view),
            settings_section_rev: std::array::from_fn(|_| signal(0)),
            speed_group: signal(String::new()),
            test_view: signal(0),
            traffic_history: signal(false),
            sort: signal((0, true)),
            manual_route: signal(false),
            site: signal(false),
            toast: signal((0, String::new())),
            toast_state: signal(None),
            toast_progress: signal(0.),
            toast_dark: signal(session::status().prefs.dark.unwrap_or(false)),
            toast_ctrl: signal(toast::ToastController::default()),
            toast_working_token: signal(0),
            toast_content_seq: signal(0),
            toast_anim_kind: signal(0),
            feedback: feedback::ControlFeedback::new(Owner::current()),
            #[cfg(unix)]
            vault_busy: signal(false),
            #[cfg(unix)]
            vault_off: signal(false),
            confirm_fail_open: signal(false),
            confirm_reset: signal(false),
            confirm_repair: signal(false),
            generated_config: signal(None),
            #[cfg(windows)]
            loopback_busy: signal(false),
            login: signal(None),
            notice: signal(String::new()),
            port_error: signal(false),
            accent_hex: signal(
                session::status()
                    .prefs
                    .accent
                    .map(clashlite::preferences::format_accent_hex)
                    .unwrap_or_default(),
            ),
            accent_error: signal(false),
            shortcut_recording: signal(None),
            shortcut_failed: signal([false; 4]),
            bypass: signal(session::status().bypass.join("\n")),
            bypass_error: signal(false),
            default_ua: signal(
                session::status()
                    .library
                    .default_user_agent
                    .clone()
                    .unwrap_or_default(),
            ),
            default_ua_error: signal(false),
            process: signal(String::new()),
            target: signal(String::new()),
            port: signal(
                session::status()
                    .prefs
                    .mixed_port
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            ),
        }
    }

    fn scan_apps_if_stale(self) {
        let fresh = !self.catalog.get_untracked().is_empty()
            && LAST_APP_SCAN.with_borrow(|slot| {
                slot.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60))
            });
        if fresh {
            return;
        }
        self.scan_apps();
    }

    fn scan_apps(self) {
        if self.scanning.get_untracked() {
            return;
        }
        self.scanning.set(true);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(apps::discover());
        });
        run_task(self.owner, async move {
            if let Ok(items) = rx.recv().await
                && session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            {
                self.catalog.set(std::rc::Rc::new(items));
                LAST_APP_SCAN.with_borrow_mut(|slot| {
                    *slot = Some(std::time::Instant::now());
                });
            }
            self.scanning.set(false);
        });
    }
}

thread_local! {
    static LAST_APP_SCAN: std::cell::RefCell<Option<std::time::Instant>> =
        const { std::cell::RefCell::new(None) };
}
fn navigate(page: Signal<Page>, id: Page) {
    // Avoid a global layout fade-in on page switches; otherwise rebuilt header
    // text and sidebar elements blink instead of swapping cleanly.
    page.set(id);
}
fn refresh(id: Page) {
    match id {
        Page::Links => session::send(Message::Connections(0)),
        Page::Proxy | Page::Test => {
            session::send(Message::Proxy(clashlite::proxy::Request::Refresh))
        }
        _ => {}
    }
    if id == Page::Rules && session::rules().items.is_empty() {
        session::send(Message::ReadRules);
    }
}
fn reveal(id: &str) {
    let dir = session::data_dir();
    let folder = match id {
        "bin" => std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|path| path.to_owned()))
            .unwrap_or(dir),
        "profiles" => dir.join("profiles"),
        _ => dir,
    };
    commands::reveal_folder(&folder);
}

fn appearance(value: Option<bool>) -> Appearance {
    match value {
        None => Appearance::System,
        Some(true) => Appearance::Dark,
        Some(false) => Appearance::Light,
    }
}
pub(in crate::ui) fn color_rgba(rgb: u32, alpha: f32) -> nsh_core::Color {
    let r = ((rgb >> 16) & 0xff) as u8;
    let g = ((rgb >> 8) & 0xff) as u8;
    let b = (rgb & 0xff) as u8;
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    nsh_core::Color::rgba(r, g, b, a)
}

pub(in crate::ui) fn view_box_drawing(w: f32, h: f32, stretch: bool) -> nsh_core::canvas::Drawing {
    use nsh_core::canvas::{CanvasOp, Drawing, Num, ViewBoxFit, ViewPaint};
    let size = nsh_core::Size::new(px(w), px(h));
    let fit = ViewBoxFit {
        view_box: nsh_core::Bounds::new(nsh_core::Point::default(), size),
        align: (!stretch).then_some((Percentage(0.5), Percentage(0.5))),
        slice: false,
        size,
    };
    let mut drawing = Drawing::default();
    drawing.view_paints.push((0, ViewPaint::Fit(fit)));
    drawing.ops.push(CanvasOp::Transform([Num::Const(0.0); 6]));
    drawing
}

fn smooth_path_ops(points: &[(f64, f64)]) -> Option<Vec<nsh_core::canvas::PathOp>> {
    use nsh_core::canvas::{Num, PathOp};
    let mut rest = points.iter().rev();
    let &(x, y) = rest.next()?;
    let mut ops = Vec::with_capacity(points.len() + 3);
    ops.push(PathOp::MoveTo(Num::Const(x as f32), Num::Const(y as f32)));
    let mut last = (x, y);
    for &(x, y) in rest {
        let mid = ((last.0 + x) / 2., (last.1 + y) / 2.);
        ops.push(PathOp::QuadTo([
            Num::Const(last.0 as f32),
            Num::Const(last.1 as f32),
            Num::Const(mid.0 as f32),
            Num::Const(mid.1 as f32),
        ]));
        last = (x, y);
    }
    ops.push(PathOp::LineTo(
        Num::Const(last.0 as f32),
        Num::Const(last.1 as f32),
    ));
    Some(ops)
}

/// Builds the live traffic chart directly as canvas vector operations without
/// per-second SVG XML formatting or `usvg` parsing.
pub(in crate::ui) fn traffic_drawing(
    samples: &std::collections::VecDeque<(u64, u64)>,
    window_secs: usize,
    grid: u32,
    download: u32,
    upload: u32,
) -> nsh_core::canvas::Drawing {
    use nsh_core::canvas::{CanvasOp, FillRule, LineCap, LineJoin, Num, Paint, PathOp};
    use std::sync::Arc;
    let window = window_secs.max(1);
    let visible = window + 1;
    let step = 600. / window as f64;
    let mut drawing = view_box_drawing(600., 120., true);
    let grid_dashed: Arc<[Points]> = Arc::from([px(3.), px(5.)]);
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(color_rgba(grid, 0.7))));
    drawing.ops.push(CanvasOp::LineWidth(Num::Const(1.)));
    drawing.ops.push(CanvasOp::LineDash(grid_dashed));
    for y in [16.5_f32, 64.5_f32] {
        let path: Arc<[PathOp]> = Arc::from([
            PathOp::MoveTo(Num::Const(0.), Num::Const(y)),
            PathOp::LineTo(Num::Const(600.), Num::Const(y)),
        ]);
        drawing.ops.push(CanvasOp::Stroke(Some(path)));
    }
    drawing.ops.push(CanvasOp::LineDash(Arc::from([])));
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(color_rgba(grid, 1.0))));
    drawing.ops.push(CanvasOp::Stroke(Some(Arc::from([
        PathOp::MoveTo(Num::Const(0.), Num::Const(119.5)),
        PathOp::LineTo(Num::Const(600.), Num::Const(119.5)),
    ]))));

    let peak = samples
        .iter()
        .rev()
        .take(visible)
        .map(|(d, u)| (*d).max(*u))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    drawing.ops.push(CanvasOp::LineWidth(Num::Const(2.)));
    drawing.ops.push(CanvasOp::LineJoin(LineJoin::Round));
    drawing.ops.push(CanvasOp::LineCap(LineCap::Round));
    let mut points = Vec::with_capacity(visible + 1);
    // Upload first so the download area, usually larger, stays on top.
    for (down, color, fill) in [(false, upload, 0.12_f32), (true, download, 0.22_f32)] {
        points.clear();
        points.extend(
            samples
                .iter()
                .rev()
                .take(visible)
                .enumerate()
                .map(|(i, (d, u))| {
                    let value = if down { *d } else { *u };
                    (600. - i as f64 * step, 117. - 101. * value as f64 / peak)
                }),
        );
        // Until the window fills, the chart rises from the baseline instead of a wall.
        if let Some(&(x, _)) = points.last().filter(|p| p.0 > 0.) {
            points.push(((x - step).max(0.), 117.));
        }
        let Some(stroke_ops) = smooth_path_ops(&points) else {
            continue;
        };
        let (left, right) = (points[points.len() - 1].0 as f32, points[0].0 as f32);
        let newest_y = points[0].1 as f32;
        let mut fill_ops = stroke_ops.clone();
        fill_ops.push(PathOp::LineTo(Num::Const(right), Num::Const(120.)));
        fill_ops.push(PathOp::LineTo(Num::Const(left), Num::Const(120.)));
        fill_ops.push(PathOp::Close);
        drawing
            .ops
            .push(CanvasOp::FillStyle(Paint::Color(color_rgba(color, fill))));
        drawing
            .ops
            .push(CanvasOp::Fill(Some(Arc::from(fill_ops)), FillRule::NonZero));
        drawing
            .ops
            .push(CanvasOp::StrokeStyle(Paint::Color(color_rgba(color, 1.0))));
        drawing
            .ops
            .push(CanvasOp::Stroke(Some(Arc::from(stroke_ops))));
        // End-of-series beacon (outer halo + solid dot).
        for (radius, alpha) in [(5.0_f32, 0.28_f32), (2.6_f32, 1.0_f32)] {
            drawing
                .ops
                .push(CanvasOp::FillStyle(Paint::Color(color_rgba(color, alpha))));
            let circle: Arc<[PathOp]> = Arc::from([PathOp::Arc {
                x: Num::Const(right),
                y: Num::Const(newest_y),
                radius: Num::Const(radius),
                start: Num::Const(0.),
                end: Num::Const(std::f32::consts::TAU),
                ccw: false,
            }]);
            drawing
                .ops
                .push(CanvasOp::Fill(Some(circle), FillRule::NonZero));
        }
    }
    drawing
}

/// Daily bars drawn directly as canvas vector operations without SVG parsing.
pub(in crate::ui) fn history_drawing(
    days: &[(i64, u64, u64)],
    grid: u32,
    download: u32,
    upload: u32,
) -> nsh_core::canvas::Drawing {
    use nsh_core::canvas::{CanvasOp, Num, Paint, PathOp};
    use std::sync::Arc;
    let mut drawing = view_box_drawing(600., 96., true);
    drawing
        .ops
        .push(CanvasOp::StrokeStyle(Paint::Color(color_rgba(grid, 1.0))));
    drawing.ops.push(CanvasOp::LineWidth(Num::Const(1.)));
    drawing.ops.push(CanvasOp::Stroke(Some(Arc::from([
        PathOp::MoveTo(Num::Const(0.), Num::Const(95.5)),
        PathOp::LineTo(Num::Const(600.), Num::Const(95.5)),
    ]))));
    let peak = days
        .iter()
        .map(|(_, d, u)| (*d).max(*u))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    let slot = 600. / days.len().max(1) as f64;
    let bar_w = (slot * 0.35) as f32;
    for (color, is_down, offset) in [(download, true, 0.15), (upload, false, 0.5)] {
        drawing
            .ops
            .push(CanvasOp::FillStyle(Paint::Color(color_rgba(color, 1.0))));
        for (k, (_, down, up)) in days.iter().enumerate() {
            let value = if is_down { *down } else { *up };
            let h = (90. * value as f64 / peak) as f32;
            if h > 0. {
                let x = (slot * (k as f64 + offset)) as f32;
                drawing.ops.push(CanvasOp::FillRect([
                    Num::Const(x),
                    Num::Const(95. - h),
                    Num::Const(bar_w),
                    Num::Const(h),
                ]));
            }
        }
    }
    drawing
}

#[cfg(test)]
fn traffic_plot(
    samples: &std::collections::VecDeque<(u64, u64)>,
    window_secs: usize,
    grid: u32,
    download: u32,
    upload: u32,
) -> String {
    let window = window_secs.max(1);
    let visible = window + 1;
    let step = 600. / window as f64;
    let mut plot = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 120" preserveAspectRatio="none"><path stroke="#{grid:06x}" stroke-dasharray="3 5" stroke-opacity="0.7" fill="none" d="M0 16.5H600"/><path stroke="#{grid:06x}" stroke-dasharray="3 5" stroke-opacity="0.7" fill="none" d="M0 64.5H600"/><path stroke="#{grid:06x}" fill="none" d="M0 119.5H600"/>"##
    );
    let peak = samples
        .iter()
        .rev()
        .take(visible)
        .map(|(d, u)| (*d).max(*u))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    // Upload first so the download area, usually larger, stays on top.
    for (down, color, fill) in [(false, upload, 0.12), (true, download, 0.22)] {
        let mut points: Vec<(f64, f64)> = samples
            .iter()
            .rev()
            .take(visible)
            .enumerate()
            .map(|(i, (d, u))| {
                let value = if down { *d } else { *u };
                (600. - i as f64 * step, 117. - 101. * value as f64 / peak)
            })
            .collect();
        // Until the window fills, the chart rises from the baseline instead of a wall.
        if let Some(&(x, _)) = points.last().filter(|p| p.0 > 0.) {
            points.push(((x - step).max(0.), 117.));
        }
        let Some(line) = smooth(&points) else {
            continue;
        };
        let (left, right) = (points[points.len() - 1].0, points[0].0);
        let newest_y = points[0].1;
        plot.push_str(&format!(
            r##"<path d="{line}L{right:.1} 120L{left:.1} 120Z" fill="#{color:06x}" fill-opacity="{fill}"/><path d="{line}" fill="none" stroke="#{color:06x}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/><circle cx="{right:.1}" cy="{newest_y:.1}" r="5" fill="#{color:06x}" opacity="0.28"/><circle cx="{right:.1}" cy="{newest_y:.1}" r="2.6" fill="#{color:06x}"/>"##
        ));
    }
    plot.push_str("</svg>");
    plot
}

/// A path through `points` (newest first), curved through the midpoints so
/// one-second steps read as a flow instead of spikes. It ends at the newest point.
#[cfg(test)]
fn smooth(points: &[(f64, f64)]) -> Option<String> {
    let mut rest = points.iter().rev();
    let &(x, y) = rest.next()?;
    let mut d = format!("M{x:.1} {y:.1}");
    let mut last = (x, y);
    for &(x, y) in rest {
        let mid = ((last.0 + x) / 2., (last.1 + y) / 2.);
        d.push_str(&format!(
            "Q{:.1} {:.1} {:.1} {:.1}",
            last.0, last.1, mid.0, mid.1
        ));
        last = (x, y);
    }
    d.push_str(&format!("L{:.1} {:.1}", last.0, last.1));
    Some(d)
}
/// Daily bars, download left and upload right within each day, scaled to the busiest day.
#[cfg(test)]
fn history_plot(days: &[(i64, u64, u64)], grid: u32, download: u32, upload: u32) -> String {
    let mut plot = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 96" preserveAspectRatio="none"><path stroke="#{grid:06x}" fill="none" d="M0 95.5H600"/>"##
    );
    let peak = days
        .iter()
        .map(|(_, d, u)| (*d).max(*u))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    let slot = 600. / days.len().max(1) as f64;
    for (k, (_, down, up)) in days.iter().enumerate() {
        for (value, color, offset) in [(*down, download, 0.15), (*up, upload, 0.5)] {
            let h = 90. * value as f64 / peak;
            if h > 0. {
                plot.push_str(&format!(
                    r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{h:.1}" fill="#{color:06x}"/>"##,
                    slot * (k as f64 + offset),
                    95. - h,
                    slot * 0.35
                ));
            }
        }
    }
    plot.push_str("</svg>");
    plot
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum LoginLaunchChange {
    Keep,
    Update(String),
    Ignore,
}

/// NSH registers the quoted executable path. Append `--login` only to that
/// exact command, and never shorten or rewrite a value someone else owns.
#[cfg(any(windows, test))]
fn login_launch_change(current: &str, exe: &str) -> LoginLaunchChange {
    let command = format!("\"{exe}\"");
    let tagged = format!("{command} --login");
    if current == tagged {
        LoginLaunchChange::Keep
    } else if current == command && tagged.encode_utf16().count() <= 260 {
        LoginLaunchChange::Update(tagged)
    } else {
        LoginLaunchChange::Ignore
    }
}

#[cfg(windows)]
fn read_login_command(branch: &[u16], key: &[u16]) -> Option<String> {
    use windows_sys::Win32::{Foundation::ERROR_MORE_DATA, System::Registry::*};

    if branch.last() != Some(&0) || key.last() != Some(&0) {
        return None;
    }
    // SAFETY: Both UTF-16 names are NUL-terminated and live through the call.
    // A null buffer queries size. Each retry allocates exactly the validated
    // byte count in writable u16 storage before passing the pointer to Win32.
    let read = |data: Option<&mut [u16]>, bytes: &mut u32| unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            branch.as_ptr(),
            key.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            data.map_or(std::ptr::null_mut(), |b| b.as_mut_ptr().cast()),
            bytes,
        )
    };
    let mut bytes = 0u32;
    if read(None, &mut bytes) != 0 {
        return None;
    }
    for _ in 0..3 {
        if bytes < 2 || bytes & 1 != 0 {
            return None;
        }
        let mut current = vec![0u16; (bytes as usize) / 2];
        let status = read(Some(&mut current), &mut bytes);
        if status == ERROR_MORE_DATA {
            continue;
        }
        if status != 0 {
            return None;
        }
        let units = &current[..(bytes as usize / 2).min(current.len())];
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        return String::from_utf16(&units[..end]).ok();
    }
    None
}

#[cfg(windows)]
fn mark_login_launch() -> bool {
    use windows_sys::Win32::System::Registry::*;
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(exe) = exe.to_str() else {
        return false;
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let branch = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let key = wide(if std::env::args_os().any(|a| a == "--dev-host") {
        "app.clashlite.nsh.dev"
    } else {
        "app.clashlite.desktop"
    });
    let Some(current) = read_login_command(&branch, &key) else {
        return false;
    };
    let tagged_text = match login_launch_change(&current, exe) {
        LoginLaunchChange::Keep => return true,
        LoginLaunchChange::Update(tagged) => tagged,
        LoginLaunchChange::Ignore => return false,
    };
    let tagged = wide(&tagged_text);
    // SAFETY: NUL-terminated UTF-16 keys and buffers live through both calls.
    let written = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            branch.as_ptr(),
            key.as_ptr(),
            REG_SZ,
            tagged.as_ptr().cast(),
            (tagged.len() * 2) as u32,
        )
    };
    written == 0 && read_login_command(&branch, &key).is_some_and(|current| current == tagged_text)
}

#[cfg(target_os = "android")]
pub fn mobile_app() -> impl IntoElement {
    nsh_core::image::budget().set_limit(8 << 20);
    register_bundled_fonts();
    let inputs = Inputs::new();
    let page = inputs.page;
    let rev = signal(0u64);
    let language = signal(session::status().prefs.language);
    effect(move || {
        let system: Vec<String> = locale_settings()
            .languages
            .iter()
            .map(|l| l.as_str().to_owned())
            .collect();
        if clashlite::i18n::apply(language.get(), system.iter().map(String::as_str)) {
            rev.set(rev.get_untracked().wrapping_add(1));
            inputs
                .locale_rev
                .set(inputs.locale_rev.get_untracked().wrapping_add(1));
        }
    });
    session::set_mobile_visibility(true);
    effect(move || {
        let current = page.get();
        inputs.on_page_change(current, true);
        session::set_page(current);
        refresh(current);
        if current == Page::Rules {
            inputs.scan_apps_if_stale();
        }
    });
    let wake = session::take_wake();
    session::poke();
    set_color_scheme(appearance(session::status().prefs.dark));
    set_accent(session::status().prefs.accent);
    spawn(async move {
        let mut started = false;
        let mut previous: Option<(clashlite::preferences::Preferences, bool)> = None;
        let mut last_check = (String::new(), None);
        let mut last_exit = None;
        let mut last_dns = clashlite::dns::Settings::default();
        let mut last_port = None;
        let mut last_bypass = None;
        let mut last_default_ua: Option<Option<String>> = None;
        let mut last_dark = None;
        // Preferences can finish loading between the initial paint and this task.
        // Apply the initialized snapshot once even if it already contains a saved color.
        let mut last_accent = None;
        let mut last_sidebar_status = SidebarStatusSnapshot::from(&session::status());
        let mut last_update_overlay = UpdateOverlaySnapshot::from(&session::status());
        let mut last_proxy_delay = ProxyDelaySnapshot::from_status(&session::status());
        let mut last_proxy = ProxySnapshot::from_status(&session::status());
        let mut last_settings: Option<SettingsSnapshot> = None;
        let mut last_library_busy = session::status().library.busy;
        #[cfg(target_os = "android")]
        let mut check_share = true;
        loop {
            if wake.recv().await.is_err() {
                break;
            }
            // The native resume callback requests a fresh snapshot. A queued
            // wake from before onStop must not rebuild a hidden page.
            if !session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed) {
                continue;
            }
            if let Some(target) = session::take_show_page() {
                navigate(page, target);
                started = true;
            }
            let resumed = session::take_show();
            if resumed && started {
                refresh(page.get_untracked());
            }
            #[cfg(target_os = "android")]
            {
                // Warm shares wake the current UI. Cold shares wait for the catalog.
                if resumed {
                    check_share = true;
                }
                if check_share
                    && session::INITIALIZED.load(std::sync::atomic::Ordering::Acquire)
                    && !session::status().library.busy
                {
                    check_share = false;
                    if let Some(input) = clashlite::platform::android::take_share() {
                        started = true;
                        navigate(page, Page::Files);
                        run_task(inputs.owner, async move {
                            let (tx, rx) = async_channel::bounded(1);
                            std::thread::spawn(move || {
                                let _ =
                                    tx.send_blocking(clashlite::subscriptions::shared_operation(
                                        &input,
                                        &session::data_dir(),
                                    ));
                            });
                            match rx.recv().await {
                                Ok(Ok(op)) => session::send(Message::Subscription(op)),
                                Ok(Err(reason)) => inputs.notify_warn(reason),
                                Err(_) => inputs.notify_warn(t().subscription.io),
                            }
                        });
                    }
                }
            }
            let flow_changed = session::take_flow_change();
            if flow_changed {
                inputs
                    .flow_rev
                    .set(inputs.flow_rev.get_untracked().wrapping_add(1));
            }
            if page.get_untracked() == Page::Links
                && session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            {
                inputs.sync_link_traffic();
            }
            let sample = session::take_home_sample();
            if !session::take_shell_change() {
                if sample {
                    inputs.live_rate.set(session::rate());
                    if page.get_untracked() == Page::Home {
                        inputs
                            .home_tick
                            .set(inputs.home_tick.get_untracked().wrapping_add(1));
                    }
                }
                continue;
            }
            inputs.live_rate.set(session::rate());
            let status = session::status();
            if !started && session::INITIALIZED.load(std::sync::atomic::Ordering::Acquire) {
                started = true;
                page.set(status.prefs.page);
            }
            if started && last_port != Some(status.prefs.mixed_port) {
                last_port = Some(status.prefs.mixed_port);
                inputs.port.set(
                    status
                        .prefs
                        .mixed_port
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                );
                inputs.port_error.set(false);
            }
            if started && last_bypass.as_ref() != Some(&status.bypass) {
                last_bypass = Some(status.bypass.clone());
                inputs.bypass.set(status.bypass.join(", "));
                inputs.bypass_error.set(false);
            }
            if started && last_default_ua.as_ref() != Some(&status.library.default_user_agent) {
                last_default_ua = Some(status.library.default_user_agent.clone());
                inputs.default_ua.set(
                    status
                        .library
                        .default_user_agent
                        .clone()
                        .unwrap_or_default(),
                );
                inputs.default_ua_error.set(false);
            }
            if started && last_dark != Some(status.prefs.dark) {
                last_dark = Some(status.prefs.dark);
                set_color_scheme(appearance(status.prefs.dark));
                inputs.toast_dark.set(status.prefs.dark.unwrap_or(false));
            }
            if started && last_accent != Some(status.prefs.accent) {
                last_accent = Some(status.prefs.accent);
                set_accent(status.prefs.accent);
                inputs.accent_hex.set(
                    status
                        .prefs
                        .accent
                        .map(clashlite::preferences::format_accent_hex)
                        .unwrap_or_default(),
                );
                inputs.accent_error.set(false);
                rev.set(rev.get_untracked().wrapping_add(1));
                inputs
                    .locale_rev
                    .set(inputs.locale_rev.get_untracked().wrapping_add(1));
            }
            if started && status.prefs.language != language.get_untracked() {
                language.set(status.prefs.language);
            }
            if started && status.dns != last_dns {
                inputs.reset_dns(&status.dns);
                last_dns = status.dns.clone();
            }
            if status.save_failed != inputs.save_failed.get_untracked() {
                inputs.save_failed.set(status.save_failed);
            }
            if started {
                if status.prefs.settings_cards != inputs.settings_cards.get_untracked() {
                    inputs.settings_cards.set(status.prefs.settings_cards);
                }
                if status.prefs.settings_open != inputs.settings_open.get_untracked() {
                    inputs.settings_open.set(status.prefs.settings_open);
                }
                if page.get_untracked() == Page::Settings {
                    let snapshot = SettingsSnapshot::from(&status);
                    let dirty = last_settings
                        .as_ref()
                        .map_or(!0, |previous| previous.dirty(&snapshot));
                    for (k, rev_sig) in inputs.settings_section_rev.iter().enumerate() {
                        if dirty & (1 << k) != 0 {
                            rev_sig.set(rev_sig.get_untracked().wrapping_add(1));
                        }
                    }
                    last_settings = Some(snapshot);
                } else {
                    last_settings = None;
                }
            }
            if let Some((level, msg)) = session::take_toast_event() {
                if level == toast::ToastLevel::Error && status.network_error.is_some() {
                    if status.network.system() {
                        inputs.feedback.pulse_switch_error("system");
                    }
                    if status.network.tun() {
                        inputs.feedback.pulse_switch_error("tun");
                    }
                }
                if level == toast::ToastLevel::Error
                    && msg == t().subscription.invalid_link
                    && inputs.page.get_untracked() == Page::Files
                    && !inputs.files.editing_card()
                {
                    inputs.notify_field_warn("library-url", &msg, true);
                } else {
                    inputs.notify_typed(level, &msg);
                }
            } else if started
                && status.library.busy
                && status.library.refreshing.is_none()
                && !last_library_busy
                && !status.library.automatic
            {
                inputs.notify_working_delayed("library-apply", t().files.applying);
            } else if let Some((prefs, failed)) = previous {
                if status.save_failed && !failed {
                    inputs.notify_error(t().shell.settings_save_failed);
                } else if prefs.chosen() != status.prefs.chosen() && !status.save_failed {
                    inputs.notify_success(t().shell.settings_saved);
                }
            }
            if !status.library.busy && last_library_busy {
                inputs.cancel_working_delayed("library-apply");
            }
            last_library_busy = status.library.busy;
            previous = Some((status.prefs, status.save_failed));
            inputs
                .files
                .complete(inputs.url, &status, session::library_results());
            let key = (status.yaml.clone(), status.http_port);
            let exit = dashboard::lookup_key(&status);
            if key != last_check {
                inputs.route_open.set(false);
                inputs.retarget.set(None);
                inputs.checks.reset();
                last_check = key;
            } else if exit != last_exit {
                inputs.checks.clear_probes();
            }
            last_exit = exit;
            let sidebar_status = SidebarStatusSnapshot::from(&status);
            if sidebar_status != last_sidebar_status {
                last_sidebar_status = sidebar_status;
                inputs
                    .sidebar_status_rev
                    .set(inputs.sidebar_status_rev.get_untracked().wrapping_add(1));
            }
            let update_overlay = UpdateOverlaySnapshot::from(&status);
            if update_overlay != last_update_overlay {
                last_update_overlay = update_overlay;
                inputs
                    .update_overlay_rev
                    .set(inputs.update_overlay_rev.get_untracked().wrapping_add(1));
            }
            let proxy = ProxySnapshot::from_status(&status);
            if proxy != last_proxy {
                last_proxy = proxy;
                inputs
                    .proxy_rev
                    .set(inputs.proxy_rev.get_untracked().wrapping_add(1));
            }
            let proxy_delay = ProxyDelaySnapshot::from_status(&status);
            if proxy_delay != last_proxy_delay {
                last_proxy_delay = proxy_delay;
                inputs
                    .proxy_delay_rev
                    .set(inputs.proxy_delay_rev.get_untracked().wrapping_add(1));
            }
            rev.set(rev.get_untracked().wrapping_add(1));
        }
    });
    shell_mobile::shell_mobile(page, rev, inputs)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod links_tick_tests {
    use super::{LINKS_SPARKLINE_WINDOW, links_tick_should_publish, links_window_saturated};
    use std::collections::VecDeque;

    fn zeros(n: usize) -> VecDeque<(u64, u64)> {
        (0..n).map(|_| (0, 0)).collect()
    }

    #[test]
    fn links_tick_idle_zero_suppression_sequence() {
        let mut samples: VecDeque<(u64, u64)> = VecDeque::new();
        let mut saturated = false;
        // Empty window publishes (nothing saturated yet).
        assert!(links_tick_should_publish(&samples, &mut saturated));
        assert!(!saturated);
        // First zero and the filling zeros each publish.
        samples.push_back((0, 0));
        assert!(links_tick_should_publish(&samples, &mut saturated));
        for _ in 1..LINKS_SPARKLINE_WINDOW - 1 {
            samples.push_back((0, 0));
            assert!(links_tick_should_publish(&samples, &mut saturated));
            assert!(!saturated);
        }
        samples.push_back((0, 0));
        // First saturated window publishes once to flush any peak out.
        assert!(links_window_saturated(&samples));
        assert!(links_tick_should_publish(&samples, &mut saturated));
        assert!(saturated);
        // Repeated saturated all-zero ticks are skipped.
        samples.push_back((0, 0));
        assert!(!links_tick_should_publish(&samples, &mut saturated));
        samples.push_back((0, 0));
        assert!(!links_tick_should_publish(&samples, &mut saturated));
        // A non-zero sample wakes publishing and clears the saturated flag.
        samples.push_back((128, 64));
        assert!(links_tick_should_publish(&samples, &mut saturated));
        assert!(!saturated);
        // While the non-zero sample is in the tail, zeros publish again;
        // the 45th zero after it flushes once, then suppression resumes.
        for _ in 0..LINKS_SPARKLINE_WINDOW - 1 {
            samples.push_back((0, 0));
            assert!(links_tick_should_publish(&samples, &mut saturated));
            assert!(!saturated);
        }
        samples.push_back((0, 0));
        assert!(links_window_saturated(&samples));
        assert!(links_tick_should_publish(&samples, &mut saturated));
        assert!(saturated);
        samples.push_back((0, 0));
        assert!(!links_tick_should_publish(&samples, &mut saturated));
    }

    #[test]
    fn links_window_saturated_checks_only_the_tail() {
        // Filling all-zero window is not saturated until it reaches the width.
        assert!(!links_window_saturated(&zeros(LINKS_SPARKLINE_WINDOW - 1)));
        // A non-zero older than the window does not block saturation.
        let mut older_peak = VecDeque::from([(9, 9)]);
        older_peak.extend(zeros(LINKS_SPARKLINE_WINDOW));
        assert!(links_window_saturated(&older_peak));
        // A non-zero inside the tail (either direction) blocks it.
        let mut tail_peak = zeros(LINKS_SPARKLINE_WINDOW);
        tail_peak.push_back((0, 1));
        assert!(!links_window_saturated(&tail_peak));
    }
}
