//! Headless interaction tests via `cpui-test::Harness`, mirroring the NSH
//! contract tests in `ui::tests`: navigation, sidebar collapse, toasts and
//! the settings engine switch.

use super::*;
use cpui_test::{Harness, Role};

fn harness() -> Harness<CpuiApp> {
    Harness::new(CpuiApp::for_test())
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
