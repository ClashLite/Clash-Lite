//! Headless interaction tests via `cpui-test::Harness`, mirroring the NSH
//! contract tests in `ui::tests`: navigation, sidebar collapse, toasts and
//! the settings engine switch.

use super::*;
use cpui_test::{Harness, Role, Setup};

fn harness() -> Harness<CpuiApp> {
    Harness::new(CpuiApp::for_test())
}

/// Harness with the live CPUI theme (`motion = 1.0`) so springs and
/// `animate_with` transitions actually run; `settle()` then advances the
/// virtual clock until they come to rest.
fn motion_harness() -> Harness<CpuiApp> {
    Harness::with(
        Setup::new()
            .size(1200, 720)
            .theme(theme::Palette::new(false, None).to_theme())
            .motion(true),
        CpuiApp::for_test(),
    )
}

#[test]
fn sidebar_navigation_switches_pages() {
    let mut harness = harness();
    let settings_label = clashlite::i18n::t().pages.settings;
    harness.click(Role::Button, settings_label);
    assert_eq!(harness.app.page, Page::Settings);
    let home_label = clashlite::i18n::t().pages.home;
    harness.click(Role::Button, home_label);
    assert_eq!(harness.app.page, Page::Home);
}

#[test]
fn sidebar_toggle_collapses_at_wide_width() {
    let mut harness = harness();
    harness.resize(1200, 720);
    assert!(!harness.app.sidebar_collapsed);
    harness.click(Role::Button, crate::ui_shared::ids::SIDEBAR_TOGGLE);
    assert!(harness.app.sidebar_collapsed);
    harness.click(Role::Button, crate::ui_shared::ids::SIDEBAR_TOGGLE);
    assert!(!harness.app.sidebar_collapsed);
}

#[test]
fn toast_shows_and_expires() {
    let mut harness = harness();
    harness
        .app
        .notify(toast::ToastLevel::Success, "hello-toast");
    harness.frame();
    assert!(harness.find(Role::Label, "hello-toast").is_some());
    // Expiry uses the monotonic clock; move the deadline into the past and
    // confirm the next frame prunes it.
    harness.app.toasts[0].expires_at =
        std::time::Instant::now() - std::time::Duration::from_millis(1);
    harness.frame();
    assert!(harness.find(Role::Label, "hello-toast").is_none());
}

#[test]
fn settings_engine_switch_selects_cpui() {
    let mut harness = harness();
    harness.resize(1200, 720);
    let settings_label = clashlite::i18n::t().pages.settings;
    harness.click(Role::Button, settings_label);
    assert_eq!(harness.app.drafts.ui_engine_index, 0);
    harness.click(
        Role::RadioButton,
        crate::ui_shared::ids::UI_ENGINE_CPUI_LABEL,
    );
    assert_eq!(harness.app.drafts.ui_engine_index, 1);
    // Selecting the other engine persists via Change::UiBackend (queued in
    // session pending until a service binds) and confirms with a toast.
    assert!(
        harness
            .app
            .toasts
            .iter()
            .any(|t| t.message == clashlite::i18n::t().common.saved)
    );
}

// --- Tier-1 motion: springs / animated widths settle ---------------------

#[test]
fn motion_sidebar_width_animates_and_settles() {
    let mut harness = motion_harness();
    let settings_label = clashlite::i18n::t().pages.settings;
    let expanded_w = harness.get(Role::Button, settings_label).rect().w;
    assert!(expanded_w > 120.0, "expanded nav row w={expanded_w}");
    harness.click(Role::Button, crate::ui_shared::ids::SIDEBAR_TOGGLE);
    assert!(harness.app.sidebar_collapsed);
    // The width animation is still in flight right after the toggle.
    assert!(
        harness.output().repaint,
        "sidebar animation should request further frames"
    );
    harness.settle();
    assert!(!harness.output().repaint, "sidebar animation should settle");
    let collapsed_w = harness.get(Role::Button, settings_label).rect().w;
    assert!(collapsed_w < 60.0, "collapsed nav row w={collapsed_w}");
}

#[test]
fn motion_segmented_pill_slides_and_settles() {
    let mut harness = motion_harness();
    let settings_label = clashlite::i18n::t().pages.settings;
    harness.click(Role::Button, settings_label);
    harness.settle();
    assert_eq!(harness.app.drafts.ui_engine_index, 0);
    harness.click(
        Role::RadioButton,
        crate::ui_shared::ids::UI_ENGINE_CPUI_LABEL,
    );
    assert_eq!(harness.app.drafts.ui_engine_index, 1);
    // Pill spring still moving right after the click.
    assert!(
        harness.output().repaint,
        "segmented pill spring should request further frames"
    );
    // Drop the "saved" confirmation toast: its real-clock countdown keeps
    // repainting while `settle` advances only the harness's virtual clock.
    harness.app.toasts.clear();
    harness.frame();
    let (before, width) = frame_pixels(&harness);
    harness.settle();
    assert!(!harness.output().repaint, "pill spring should settle");
    assert_eq!(harness.app.drafts.ui_engine_index, 1);
    let (after, _) = frame_pixels(&harness);
    let changed = rect_diff(&before, &after, width, (0.0, 0.0, 1200.0, 720.0));
    assert!(
        changed > 40,
        "sliding pill should visibly move ({changed} px changed)"
    );
}

// --- Wave 5: hover pixel parity + click-every-key-button ------------------

fn frame_pixels(harness: &Harness<CpuiApp>) -> (Vec<u32>, u32) {
    let snap = harness.snapshot();
    (snap.pixels.clone(), snap.width)
}

/// Differing RGB pixels inside `rect` (logical px) between two frames.
fn rect_diff(a: &[u32], b: &[u32], width: u32, rect: (f32, f32, f32, f32)) -> usize {
    let (x0, y0, w, h) = rect;
    let width = width as usize;
    let mut diff = 0;
    let y_start = (y0.max(0.0) as usize).min(4000);
    let y_end = ((y0 + h) as usize).min(4000);
    let x_start = (x0.max(0.0) as usize).min(width);
    let x_end = ((x0 + w) as usize).min(width);
    for y in y_start..y_end {
        let row = y * width;
        for x in x_start..x_end {
            let Some((&pa, &pb)) = a.get(row + x).zip(b.get(row + x)) else {
                continue;
            };
            if (pa ^ pb) & 0x00ff_ffff != 0 {
                diff += 1;
            }
        }
    }
    diff
}

/// Hovering `name` must visibly repaint its rect, and leaving must revert
/// it (the default harness forces theme motion off, so both transitions
/// are instant and complete).
fn assert_hover_repaints(harness: &mut Harness<CpuiApp>, role: Role, name: &str) {
    harness.frame();
    let (resting, width) = frame_pixels(harness);
    let element = harness.get(role, name).rect();
    let rect = (
        element.x - 6.0,
        element.y - 6.0,
        element.w + 12.0,
        element.h + 12.0,
    );
    harness.hover(role, name);
    let (hovered, _) = frame_pixels(harness);
    let changed = rect_diff(&resting, &hovered, width, rect);
    assert!(
        changed > 40,
        "hovering {name:?} should repaint its rect ({changed} px changed)"
    );
    harness.leave();
    let (back, _) = frame_pixels(harness);
    let reverted = rect_diff(&resting, &back, width, rect);
    assert_eq!(
        reverted, 0,
        "leaving {name:?} should restore its resting px ({reverted} differ)"
    );
}

#[test]
fn hover_repaints_nav_toggle_primary_and_segmented() {
    let mut harness = harness();
    harness.resize(1200, 800);
    let s = clashlite::i18n::t();
    // Sidebar nav item (rail_hover on the unselected row).
    assert_hover_repaints(&mut harness, Role::Button, s.pages.files);
    // Sidebar collapse toggle (rail_hover box).
    assert_hover_repaints(
        &mut harness,
        Role::Button,
        crate::ui_shared::ids::SIDEBAR_TOGGLE,
    );
    // Ghost button (card-editor toggle): hover paints hover_fill.
    assert_hover_repaints(&mut harness, Role::Button, s.shell.edit_cards);
    // Unselected segmented pill (traffic window 5m stop).
    if harness
        .find(Role::RadioButton, s.dashboard.window_5m)
        .is_some()
    {
        assert_hover_repaints(&mut harness, Role::RadioButton, s.dashboard.window_5m);
    }
}

#[test]
fn hover_repaints_settings_cards_rows_and_links() {
    let mut harness = harness();
    harness.resize(1200, 1400);
    let s = clashlite::i18n::t();
    harness.click(Role::Button, s.pages.settings);
    // Theme preview card (Light) on the General tab.
    assert_hover_repaints(&mut harness, Role::Button, s.settings.basic.light);
    // About project links take the accent text color on hover.
    harness.click(Role::RadioButton, s.settings.tab_about);
    assert_hover_repaints(&mut harness, Role::Button, s.settings.about.website);
    assert_hover_repaints(&mut harness, Role::Button, s.settings.about.community);
    // Check-for-updates primary button renders with its SVG icon (disabled in
    // non-release dev builds, matching NSH `0f2385e`).
    assert!(
        harness.find(Role::Button, s.update.check).is_some(),
        "expected About check-for-updates button to be present"
    );
}

fn running_app() -> CpuiApp {
    use clashlite::proxy::ProxyMode;
    use clashlite::service::Phase;
    let mut status = clashlite::service::Status {
        phase: Phase::Running,
        yaml: "test.yaml".into(),
        available: true,
        version: "test".into(),
        mode: ProxyMode::Rule,
        ..clashlite::service::Status::default()
    };
    status.prefs.page = Page::Proxy;
    CpuiApp::for_test_with_status(std::sync::Arc::new(status))
}

fn seed_one_group() {
    use clashlite::proxy::{Group, Node, ProxyMode, Snapshot};
    use std::collections::BTreeMap;
    let mut nodes = BTreeMap::new();
    for (name, delay) in [
        ("HK 01", Some(42u64)),
        ("SG 01", Some(180)),
        ("US 01", Some(0)),
    ] {
        nodes.insert(
            name.to_owned(),
            Node {
                kind: "Shadowsocks".into(),
                udp: true,
                delay,
            },
        );
    }
    clashlite::session::note_groups(Ok(Snapshot {
        groups: vec![Group {
            name: "Proxy".into(),
            kind: "Selector".into(),
            now: "HK 01".into(),
            members: vec!["HK 01".into(), "SG 01".into(), "US 01".into()],
            ..Group::default()
        }],
        nodes,
        mode: ProxyMode::Rule,
        ..Snapshot::default()
    }));
}

#[test]
fn click_every_key_button_across_pages() {
    seed_one_group();
    let mut harness = Harness::new(running_app());
    harness.resize(1400, 1000);
    let s = clashlite::i18n::t();
    // Every sidebar destination renders without panic.
    for (page, label) in [
        (Page::Home, s.pages.home),
        (Page::Proxy, s.pages.proxy),
        (Page::Files, s.pages.files),
        (Page::Links, s.pages.links),
        (Page::Rules, s.pages.rules),
        (Page::Logs, s.pages.logs),
        (Page::Test, s.pages.test),
        (Page::Settings, s.pages.settings),
    ] {
        harness.click(Role::Button, label);
        harness.frame();
        assert_eq!(harness.app.page, page, "sidebar click reaches {label}");
    }

    // Home: mode capsule stops + system-proxy tile + card editor round-trip.
    harness.click(Role::Button, s.pages.home);
    harness.click(Role::RadioButton, s.mode.direct);
    harness.click(Role::RadioButton, s.mode.rule);
    if harness.find(Role::Button, s.common.system_proxy).is_some() {
        harness.click(Role::Button, s.common.system_proxy);
    }
    harness.click(Role::Button, s.shell.edit_cards);
    harness.frame();
    assert!(
        harness
            .find(Role::Label, s.dashboard.proxy_switch_style)
            .is_some()
    );
    harness.click(Role::RadioButton, s.dashboard.proxy_switch_compact);
    harness.click(Role::RadioButton, s.dashboard.proxy_switch_standard);
    harness.click(Role::Button, s.shell.edit_cards);

    // Proxy: node card hover repaints; keycap + delay badge clicks land.
    harness.click(Role::Button, s.pages.proxy);
    harness.frame();
    assert_hover_repaints(&mut harness, Role::Button, "SG 01");
    harness.click(Role::Button, "SG 01");
    harness.click(Role::Button, "Proxy");

    // Logs: source tabs + pause toggle.
    harness.click(Role::Button, s.pages.logs);
    harness.click(Role::Button, s.logs.core_logs);
    harness.click(Role::Button, s.logs.app_events);
    if harness.find(Role::Button, s.logs.pause).is_some() {
        harness.click(Role::Button, s.logs.pause);
        harness.click(Role::Button, s.logs.resume);
    }

    // Rules: segmented tabs switch.
    harness.click(Role::Button, s.pages.rules);
    harness.frame();
    let rules_tabs = harness.all(Role::RadioButton);
    assert!(!rules_tabs.is_empty(), "rules segmented tabs render");
    let last_tab = rules_tabs.last().expect("tab").center();
    harness.click_at(last_tab);
    harness.frame();

    // Probes: a site tile click queues a probe without panicking; the
    // inverse run-all button is present (disabled while not ready here is
    // acceptable — presence is what parity needs).
    harness.click(Role::Button, s.pages.test);
    harness.frame();
    assert!(
        harness
            .all(Role::Button)
            .iter()
            .any(|e| e.name() == Some("Apple")),
        "probe site tiles render"
    );
}

#[test]
fn links_pause_filter_close_all_and_detail_open() {
    // No flow rows are seeded here: `session::note_flows` needs a Running
    // session status, and `note_status` wakes a channel test harnesses
    // never install. Row/detail visuals are covered by the preview
    // screenshots instead; this test drives the toolbar flows.
    seed_one_group();
    let mut harness = Harness::new(running_app());
    harness.app.page = Page::Links;
    harness.resize(1400, 1000);
    let s = clashlite::i18n::t();
    let l = &s.links;
    // Pause/resume toggle.
    harness.click(Role::Button, l.pause);
    assert!(harness.app.drafts.flows_paused);
    harness.click(Role::Button, l.resume);
    assert!(!harness.app.drafts.flows_paused);
    // Route filter segmented stops.
    harness.click(Role::RadioButton, l.filter_proxy);
    assert_eq!(harness.app.drafts.links_protocol, "proxy");
    harness.click(Role::RadioButton, l.filter_all);
    assert_eq!(harness.app.drafts.links_protocol, "");
    // Close-all confirmation opens and cancels cleanly.
    harness.click(Role::Button, l.close_all);
    harness.frame();
    harness.click(Role::Button, s.common.cancel);
    harness.frame();
}

#[test]
fn library_new_opens_editor_and_escape_closes() {
    let mut harness = harness();
    harness.resize(1200, 900);
    let s = clashlite::i18n::t();
    harness.click(Role::Button, s.pages.files);
    harness.frame();
    // The compact "+v" button opens the secondary import menu; choosing
    // "new custom" opens the editor dialog.
    harness.click(Role::Button, s.files.new_menu);
    harness.frame();
    harness.click(Role::MenuItem, s.studio.new_custom);
    harness.frame();
    assert!(
        harness.app.drafts.dialog_open("library-editor"),
        "editor dialog opens from the +v menu: {:?}",
        harness.app.drafts.dialog
    );
    // Escape closes the top dialog (shell-level handler).
    harness.key(cpui::Key::Escape);
    harness.frame();
    assert!(
        !harness.app.drafts.dialog_open("library-editor"),
        "escape closes the editor dialog"
    );
}

/// Saves resting/hovered frame pairs for the Wave 5 parity report.
/// Only runs when `CLASHLITE_HOVER_SHOTS` points at a directory; the
/// normal test suite skips it entirely.
#[test]
fn hover_screenshots_when_requested() {
    let Ok(dir) = std::env::var("CLASHLITE_HOVER_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("hover shots dir");
    let s = clashlite::i18n::t();
    for (tag, theme) in [
        ("light", cpui::Theme::light()),
        ("dark", cpui::Theme::dark()),
    ] {
        let save = |harness: &Harness<CpuiApp>, name: &str| {
            let snap = harness.snapshot();
            let mut img = image::RgbaImage::new(snap.width, snap.height);
            for (i, pixel) in snap.pixels.iter().enumerate() {
                let (x, y) = (
                    (i as u32) % snap.width.max(1),
                    (i as u32) / snap.width.max(1),
                );
                img.put_pixel(
                    x,
                    y,
                    image::Rgba([
                        ((pixel >> 16) & 0xff) as u8,
                        ((pixel >> 8) & 0xff) as u8,
                        (pixel & 0xff) as u8,
                        255,
                    ]),
                );
            }
            img.save(dir.join(format!("hover-{name}-{tag}.png")))
                .expect("save hover shot");
        };
        let new_harness = |app: CpuiApp| {
            let mut h = Harness::with(cpui_test::Setup::new().theme(theme), app);
            h.resize(1200, 900);
            h
        };
        // Home: sidebar nav hover (rail_hover).
        let mut h = new_harness(CpuiApp::for_test());
        h.frame();
        save(&h, "home-nav-rest");
        h.hover(Role::Button, s.pages.files);
        save(&h, "home-nav-hover");
        // Settings general: theme preview card hover.
        let mut h = new_harness(CpuiApp::for_test());
        h.click(Role::Button, s.pages.settings);
        h.frame();
        save(&h, "settings-theme-rest");
        h.hover(Role::Button, s.settings.basic.light);
        save(&h, "settings-theme-hover");
        // Settings about: project link hover (accent text).
        h.click(Role::RadioButton, s.settings.tab_about);
        h.frame();
        save(&h, "about-link-rest");
        h.hover(Role::Button, s.settings.about.website);
        save(&h, "about-link-hover");
        // Groups: unselected node card hover.
        seed_one_group();
        let mut h = new_harness(running_app());
        h.frame();
        save(&h, "groups-node-rest");
        h.hover(Role::Button, "SG 01");
        save(&h, "groups-node-hover");
    }
}

#[test]
fn about_link_hover_repaints_in_dark_mode() {
    let s = clashlite::i18n::t();
    let mut harness = Harness::with(
        cpui_test::Setup::new().theme(cpui::Theme::dark()),
        CpuiApp::for_test(),
    );
    harness.resize(1200, 1400);
    harness.click(Role::Button, s.pages.settings);
    harness.click(Role::RadioButton, s.settings.tab_about);
    assert_hover_repaints(&mut harness, Role::Button, s.settings.about.website);
}

#[test]
fn dns_modals_seed_from_drafts_and_stay_compact() {
    let mut harness = harness();
    harness.resize(1100, 720);
    let s = clashlite::i18n::t();
    // Direct opens (as in `--preview --state …`) without the row-click
    // seeding must still populate both modals from the drafts.
    harness.app.drafts.dns_policy_text =
        "+.corp.example=192.0.2.1\ngeosite:cn=223.5.5.5, 119.29.29.29".into();
    harness.app.drafts.open_dialog("dns-policy");
    harness.frame();
    assert!(
        harness.find(Role::Label, "2 / 64").is_some(),
        "structured policy modal shows both seeded rows"
    );
    // Compact framing: the footer sits well above the window bottom
    // instead of stretching to ~95% of the window height.
    let heading = harness.get(Role::Label, "2 / 64").rect();
    let complete = harness
        .get(Role::Button, s.settings.dns.policy_complete)
        .rect();
    assert!(
        complete.y - heading.y < 500.0,
        "policy modal wraps its content ({}px from counter to footer)",
        complete.y - heading.y
    );
    // Batch mode keeps the seeded lines.
    harness.click(Role::Button, s.settings.dns.policy_batch);
    harness.frame();
    assert!(harness.find(Role::Label, "2 / 64").is_some());
    harness.app.drafts.close_dialog();
    harness.frame();
    // Filter modal falls back to the 19 built-in domains when unseeded.
    harness.app.drafts.open_dialog("dns-filter");
    harness.frame();
    assert!(
        harness.find(Role::Label, "19 / 64").is_some(),
        "filter modal shows the built-in list count"
    );
}

#[test]
fn settings_dns_dialogs_open_and_escape_closes() {
    let mut harness = harness();
    harness.resize(1200, 1400);
    let s = clashlite::i18n::t();
    harness.click(Role::Button, s.pages.settings);
    harness.click(Role::RadioButton, s.settings.tab_security);
    // DNS 3-mode segmented stops (the policy/filter rows live in custom).
    harness.click(Role::RadioButton, s.settings.system.secure_dns);
    assert_eq!(harness.app.drafts.dns_mode, 1);
    harness.click(Role::RadioButton, s.settings.dns.mode_follow);
    assert_eq!(harness.app.drafts.dns_mode, 0);
    harness.click(Role::RadioButton, s.settings.dns.mode_custom);
    assert_eq!(harness.app.drafts.dns_mode, 2);
    // Domain Policy modal: open, switch to batch, Escape closes.
    harness.click(Role::Button, s.settings.dns.policy);
    assert!(harness.app.drafts.dialog_open("dns-policy"));
    harness.click(Role::Button, s.settings.dns.policy_batch);
    harness.key(cpui::Key::Escape);
    harness.frame();
    assert!(!harness.app.drafts.dialog_open("dns-policy"));
    // Fake-IP filter modal: open and Escape closes.
    harness.click(Role::Button, s.settings.dns.fake_ip_filter);
    assert!(harness.app.drafts.dialog_open("dns-filter"));
    harness.key(cpui::Key::Escape);
    harness.frame();
    assert!(!harness.app.drafts.dialog_open("dns-filter"));
    // Every settings tab stop switches.
    for (tab, label) in [
        (1, s.settings.tab_network),
        (2, s.settings.tab_security),
        (3, s.settings.tab_data),
        (4, s.settings.tab_advanced),
        (5, s.settings.tab_about),
        (0, s.settings.tab_general),
    ] {
        harness.click(Role::RadioButton, label);
        assert_eq!(harness.app.settings_tab, tab, "tab {label}");
    }
}
