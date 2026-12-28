//! Mobile navigation shell for Android.
//!
//! Reuses `Inputs`, `glyph`, `shell::page_body`, `shell::page_content`,
//! `shell::with_overlays`, and `shell::update_breakpoints` so all pages and
//! components stay unified with desktop while replacing the desktop sidebar,
//! window chrome, and tray with a safe-area-aware bottom tab bar, header quick
//! VPN toggle pill, icon-backed "More" sheet, and back-key handling.

use super::*;
#[path = "mobile_home.rs"]
mod minimal;

pub(super) use super::mobile_nav::dock_space;
use super::mobile_nav::{minimal_page, navigation, page_label};

pub(super) fn shell_mobile(
    page: Signal<Page>,
    rev: Signal<u64>,
    inputs: Inputs,
) -> impl IntoElement {
    let more_open = signal(false);
    let settings_entry = signal(0u32);
    let picker = signal(false);
    let query = signal(String::new());
    effect(move || {
        if page.get() != Page::Home {
            picker.set(false);
            query.set(String::new());
        }
    });
    let shell_width = inputs.mobile_width;
    let sections = [signal(None), signal(None)];

    effect(move || {
        let _ = inputs.home_tick.get();
        inputs.live_rate.set(session::rate());
    });

    on_back_press(move || {
        let status = session::status();
        if status.update_prompt || status.update_confirm {
            session::send(Message::Update(clashlite::updater::Action::Dismiss));
            return true;
        }
        if more_open.get_untracked() {
            more_open.set(false);
            return true;
        }
        if picker.get_untracked() {
            picker.set(false);
            return true;
        }
        if inputs.dashboard.get_untracked().is_some() {
            inputs.dashboard.set(None);
            return true;
        }
        if inputs.accent_dialog.get_untracked() {
            inputs.accent_dialog.set(false);
            return true;
        }
        if page.get_untracked() == Page::Settings {
            if inputs.generated_config.get_untracked().is_some() {
                inputs.generated_config.set(None);
                return true;
            }
            for prompt in [
                inputs.confirm_reset,
                inputs.confirm_fail_open,
                inputs.vault_off,
            ] {
                if prompt.get_untracked() {
                    prompt.set(false);
                    return true;
                }
            }
            if sections[1].get_untracked().is_some() {
                sections[1].set(None);
                return true;
            }
        }
        if inputs.settings_search_open.get_untracked() && page.get_untracked() == Page::Settings {
            inputs.settings_search_open.set(false);
            inputs.settings_query.set(String::new());
            return true;
        }
        if page.get_untracked() == Page::Links {
            if inputs.links_close_confirm.get_untracked() {
                inputs.links_close_confirm.set(false);
                return true;
            }
            if inputs.flow_detail.get_untracked().is_some() {
                inputs.flow_detail.set(None);
                return true;
            }
        }
        if page.get_untracked() == Page::Rules && inputs.route_open.get_untracked() {
            inputs.route_open.set(false);
            return true;
        }
        if page.get_untracked() == Page::Test && inputs.confirm_repair.get_untracked() {
            inputs.confirm_repair.set(false);
            return true;
        }
        if page.get_untracked() == Page::Logs && inputs.log_expanded.get_untracked().is_some() {
            inputs.log_expanded.set(None);
            return true;
        }
        if page.get_untracked() == Page::Home && inputs.traffic_history.get_untracked() {
            inputs.traffic_history.set(false);
            return true;
        }
        if page.get_untracked() == Page::Files && inputs.files.back() {
            return true;
        }
        if page.get_untracked() == Page::Files && sections[0].get_untracked().is_some() {
            sections[0].set(None);
            return true;
        }
        if page.get_untracked() == Page::Proxy && inputs.node_detail.get_untracked().is_some() {
            inputs.node_detail.set(None);
            return true;
        }
        if page.get_untracked() == Page::Proxy && inputs.proxy_modal.get_untracked().is_some() {
            inputs.proxy_modal.set(None);
            return true;
        }
        if page.get_untracked() == Page::Settings {
            if !inputs.settings_query.get_untracked().is_empty() {
                inputs.settings_query.set(String::new());
                inputs.settings_search_open.set(false);
                return true;
            }
            if inputs.settings_mobile_detail.get_untracked() {
                inputs.settings_mobile_detail.set(false);
                return true;
            }
        }
        if page.get_untracked() == Page::Proxy && inputs.proxy_search_open.get_untracked() {
            inputs.proxy_search_open.set(false);
            let group = inputs.selected_group.get_untracked();
            let mut queries = inputs.group_queries.get_untracked();
            queries.remove(&group);
            inputs.group_queries.set(queries);
            return true;
        }
        if page.get_untracked() != Page::Home {
            navigate(page, Page::Home);
            return true;
        }
        // On Home, yield to Android so the activity moves to background while
        // the foreground VPN service continues running.
        false
    });

    let header = move || {
        view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .px_4()
            .pt(move || px(safe_area().top.0.max(10.)))
            .pb(px(10.))
            .bg(rail())
            .border_b_1()
            .border_color(edge())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(image(icons::app_icon()).w(px(26.)).h(px(26.)))
                    .child(dynamic(move || {
                        let _ = inputs.locale_rev.get();
                        text(page_label(page.get()))
                            .text_size(px(TEXT_TITLE))
                            .font_weight(weight_bold())
                            .text_color(ink())
                    })),
            )
            .child(view().flex_1())
            .child(dynamic(move || {
                let _ = inputs.sidebar_status_rev.get();
                let _ = inputs.locale_rev.get();
                let s = session::status();
                let active = s.phase == Phase::Running && s.network.tun();
                let has_err = s.error.is_some() || s.network_error.is_some();
                let busy = s.phase == Phase::Starting;
                let dot_color = if active {
                    mint()
                } else if has_err {
                    danger_color()
                } else {
                    muted()
                };
                let pill_bg = if active {
                    with_alpha(mint(), 28)
                } else if has_err {
                    with_alpha(danger_color(), 24)
                } else {
                    surface_alt()
                };
                let pill_border = if active {
                    with_alpha(mint(), 84)
                } else if has_err {
                    with_alpha(danger_color(), 80)
                } else {
                    edge()
                };
                let label = if active {
                    t().common.on
                } else {
                    t().common.off
                };
                button()
                    .min_h(px(34.))
                    .px(px(12.))
                    .rounded_full()
                    .bg(pill_bg)
                    .border_1()
                    .border_color(pill_border)
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                    .on_press(move || {
                        if busy {
                            return;
                        }
                        toggle_android_vpn(inputs);
                    })
                    .child(status_dot(dot_color, 8.))
                    .child(
                        text(label)
                            .text_size(px(TEXT_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if active { mint() } else { ink() }),
                    )
            }))
    };

    let body = view()
        .flex_1()
        .w_full()
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            if frame.size.width.0 > 0.
                && (frame.size.width.0 - shell_width.get_untracked()).abs() >= 0.5
            {
                shell_width.set(frame.size.width.0);
            }
            let width = (frame.size.width.0 - 24.).clamp(0., CONTENT_MAX_WIDTH) as usize;
            if width == 0 {
                return;
            }
            shell::update_breakpoints(inputs, width, frame.size.height.0);
        })
        .child(dynamic(move || {
            let current = page.get();
            if current == Page::Proxy {
                let _ = inputs.proxy_rev.get();
            } else if (current != Page::Settings || sections[1].get().is_some())
                && current != Page::Logs
            {
                let _ = rev.get();
            }
            let _ = inputs.locale_rev.get();
            let save_failed = inputs.save_failed.get();
            let main_settings = current == Page::Settings && sections[1].get().is_none();
            if minimal_page(current, inputs.minimal_home.get()) {
                return minimal::home_view(page, inputs, picker, query);
            }
            let content = shell::page_body(page, inputs, sections, rev);
            let pane = shell::page_content(current, content, save_failed, main_settings);
            if main_settings {
                // A fresh navigation resets both scroll axes, unlike closing search.
                view()
                    .key(format!("settings-entry-{}", settings_entry.get()))
                    .flex_1()
                    .w_full()
                    .child(pane)
                    .into_element()
            } else {
                pane
            }
        }));

    let (more_scrim, more_sheet, bottom_bar) =
        navigation(inputs, page, more_open, shell_width, move || {
            sections[1].set(None);
            settings_entry.set(settings_entry.get_untracked().wrapping_add(1));
        });

    let root = view()
        .size_full()
        .bg(backdrop())
        .text_color(ink())
        .text_size(px(TEXT_BODY))
        .flex_col()
        .child(dynamic(move || {
            if minimal_page(page.get(), inputs.minimal_home.get()) {
                view().into_element()
            } else {
                header().into_element()
            }
        }))
        .child(view().flex_1().w_full().child(body).child(more_scrim))
        .child(more_sheet)
        .child(bottom_bar);
    shell::with_overlays(root, page, inputs, shell_width)
}
