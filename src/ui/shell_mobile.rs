//! Mobile navigation shell for Android.
//!
//! Reuses `Inputs`, `home`, `shell::page_body`, `shell::page_content`,
//! `shell::with_overlays`, and `shell::update_breakpoints` so all pages and
//! components stay unified with desktop while replacing the desktop sidebar,
//! window chrome, and tray with a safe-area-aware bottom tab bar and back-key
//! handling.

use super::*;

const PRIMARY_TABS: [Page; 3] = [Page::Home, Page::Proxy, Page::Files];
const MORE_PAGES: [Page; 5] = [
    Page::Links,
    Page::Rules,
    Page::Test,
    Page::Logs,
    Page::Settings,
];

fn page_label(id: Page) -> &'static str {
    let p = &t().pages;
    match id {
        Page::Home => p.home,
        Page::Proxy => p.proxy,
        Page::Files => p.files,
        Page::Links => p.links,
        Page::Rules => p.rules,
        Page::Logs => p.logs,
        Page::Test => p.test,
        Page::Settings => p.settings,
    }
}

pub(super) fn shell_mobile(
    page: Signal<Page>,
    rev: Signal<u64>,
    inputs: Inputs,
) -> impl IntoElement {
    let more_open = signal(false);
    let shell_width = signal(390.0_f32);
    let sections = [signal(None), signal(None)];

    effect(move || {
        let _ = inputs.home_tick.get();
        inputs.live_rate.set(session::rate());
    });

    on_back_press(move || {
        if more_open.get_untracked() {
            more_open.set(false);
            return true;
        }
        if page.get_untracked() == Page::Files && inputs.files.is_dismissible() {
            inputs.files.dismiss();
            return true;
        }
        if page.get_untracked() == Page::Proxy && inputs.proxy_modal.get_untracked().is_some() {
            inputs.proxy_modal.set(None);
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

    let header = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .px_4()
        .pt(move || px(safe_area().top.0.max(8.)))
        .pb(px(10.))
        .bg(rail())
        .border_b_1()
        .border_color(edge())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(image(icons::app_icon()).w(px(24.)).h(px(24.)))
                .child(dynamic(move || {
                    let _ = inputs.locale_rev.get();
                    text(page_label(page.get()))
                        .text_size(px(TEXT_TITLE))
                        .font_weight(weight_bold())
                        .text_color(ink())
                })),
        )
        .child(dynamic(move || {
            let _ = inputs.sidebar_status_rev.get();
            let s = session::status();
            let active = s.phase == Phase::Running && s.network.tun();
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(status_dot(
                    if active {
                        mint()
                    } else if s.error.is_some() || s.network_error.is_some() {
                        danger_color()
                    } else {
                        muted()
                    },
                    8.,
                ))
                .child(
                    text(if active {
                        t().common.on
                    } else {
                        t().common.off
                    })
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                )
        }));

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
            let content = if current == Page::Home {
                home(page, inputs).into_element()
            } else {
                shell::page_body(page, inputs, sections, rev)
            };
            shell::page_content(current, content, save_failed, main_settings)
        }));

    let more_sheet = dynamic(move || {
        let _ = inputs.locale_rev.get();
        if !more_open.get() {
            return view().into_element();
        }
        let mut grid = view().flex_row().flex_wrap().gap_2().p_4();
        for target in MORE_PAGES {
            let selected = page.get() == target;
            grid = grid.child(
                button()
                    .min_h(px(44.))
                    .px_4()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(if selected {
                        tone(0x1f3654, 0xd8e8ff)
                    } else {
                        surface_alt()
                    })
                    .border_1()
                    .border_color(if selected { accent() } else { edge() })
                    .items_center()
                    .justify_center()
                    .on_press(move || {
                        more_open.set(false);
                        navigate(page, target);
                    })
                    .child(
                        text(page_label(target))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected { accent() } else { ink() }),
                    ),
            );
        }
        view()
            .w_full()
            .bg(surface())
            .border_t_1()
            .border_color(edge())
            .child(grid)
            .into_element()
    });

    let bottom_bar = dynamic(move || {
        let _ = inputs.locale_rev.get();
        let current = page.get();
        let in_more = MORE_PAGES.contains(&current);
        let mut row = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_around()
            .pt(px(6.))
            .pb(move || px(safe_area().bottom.0.max(8.)))
            .bg(rail())
            .border_t_1()
            .border_color(edge());
        for target in PRIMARY_TABS {
            let active = current == target && !more_open.get();
            row = row.child(
                button()
                    .flex_1()
                    .min_h(px(48.))
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .on_press(move || {
                        more_open.set(false);
                        navigate(page, target);
                    })
                    .child(
                        text(page_label(target))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { accent() } else { muted() }),
                    ),
            );
        }
        let more_label = t().tray.more;
        let more_active = in_more || more_open.get();
        row = row.child(
            button()
                .flex_1()
                .min_h(px(48.))
                .items_center()
                .justify_center()
                .gap(px(2.))
                .on_press(move || more_open.set(!more_open.get_untracked()))
                .child(
                    text(more_label)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(if more_active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if more_active { accent() } else { muted() }),
                ),
        );
        row
    });

    let root = view()
        .size_full()
        .bg(backdrop())
        .flex_col()
        .child(header)
        .child(body)
        .child(more_sheet)
        .child(bottom_bar);
    shell::with_overlays(root, page, inputs, shell_width)
}
