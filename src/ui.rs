//! NSH window and tray. Closing the window hides it. Quit is explicit.
use crate::commands::{self, can_start};
use crate::i18n::t;
use crate::preferences::{Change, Page};
use crate::service::{Action, Message, Phase};
use crate::session;
use crate::subscriptions::{Operation, Source};
mod apps;
mod components;
mod dashboard;
#[cfg(windows)]
mod exe_icon;
mod icons;
#[cfg(target_os = "macos")]
mod macos_icon;
mod pages;
mod site_icons;
use components::*;
use nsh_base::button;
#[cfg(target_os = "macos")]
use nsh_base::title_bar;
pub(crate) fn widget_registry() -> nsh_core::element::Registry {
    use nsh_base::parts;
    nsh_base::registry_of([parts::core as parts::Part, parts::select, parts::editor])
}
use pages::*;
#[derive(Clone, Copy)]
struct Inputs {
    owner: Owner,
    #[cfg(any(windows, target_os = "macos"))]
    icon_rev: Signal<u64>,
    catalog: Signal<std::rc::Rc<Vec<apps::Application>>>,
    scanning: Signal<bool>,
    route_open: Signal<bool>,
    retarget: Signal<Option<crate::routing::Rule>>,
    url: Signal<String>,
    files: Editor,
    checks: Checks,
    proxy: Filter,
    flow_rev: Signal<u64>,
    link_rate: Signal<Option<crate::core::Rate>>,
    links: Filter,
    rules: Filter,
    logs: Filter,
    log_core: Signal<bool>,
    node_sort: Signal<usize>,
    dns_main: Signal<String>,
    dns_fallback: Signal<String>,
    dns_policy: Signal<String>,
    dns_error: Signal<String>,
    flips: Signal<std::collections::HashSet<String>>,
    more: Signal<std::collections::HashSet<String>>,
    columns: Signal<usize>,
    layout: Signal<usize>,
    dashboard: Signal<Option<crate::preferences::Dashboard>>,
    settings_query: Signal<String>,
    settings_tab: Signal<usize>,
    speed_group: Signal<String>,
    sort: Signal<(usize, bool)>,
    manual_route: Signal<bool>,
    site: Signal<bool>,
    toast: Signal<(u64, String)>,
    #[cfg(unix)]
    vault_busy: Signal<bool>,
    #[cfg(unix)]
    vault_off: Signal<bool>,
    login: Signal<Option<bool>>,
    notice: Signal<String>,
    port_error: Signal<bool>,
    process: Signal<String>,
    target: Signal<String>,
    port: Signal<String>,
}

use nsh_core::desktop::{QuitMode, WindowAttributes};
#[cfg(target_os = "macos")]
use nsh_core::desktop::{TitleBarOptions, TitleBarStyle};
use nsh_core::element::desktop::{self, MenuItem, set_quit_mode, set_tray, tray, window};
use nsh_core::prelude::*;

#[cfg(target_os = "macos")]
const MAC_TITLE_BAR_HEIGHT: f32 = 52.;
#[cfg(target_os = "macos")]
const MAC_TRAFFIC_LIGHTS_X: f32 = 16.;
#[cfg(target_os = "macos")]
const MAC_TRAFFIC_LIGHTS_Y: f32 = 18.;
#[cfg(target_os = "macos")]
const SIDEBAR_COLLAPSED_WIDTH: f32 = 84.;
#[cfg(not(target_os = "macos"))]
const SIDEBAR_COLLAPSED_WIDTH: f32 = 72.;
const SIDEBAR_WIDTH: f32 = 176.;
const CONTENT_MAX_WIDTH: f32 = 1160.;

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

#[component]
pub fn App() -> impl IntoElement {
    set_quit_mode(QuitMode::Explicit);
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
        desktop::on_quit_request(|| session::send(Message::Quit));
    }
    let page = signal(session::status().prefs.page);
    let rev = signal(0u64);
    let collapsed = signal(false);
    let inputs = Inputs::new();
    let language = signal(session::status().prefs.language);
    effect(move || {
        let system: Vec<String> = locale_settings()
            .languages
            .iter()
            .map(|l| l.as_str().to_owned())
            .collect();
        if crate::i18n::apply(language.get(), system.iter().map(String::as_str)) {
            rev.set(rev.get_untracked().wrapping_add(1));
            set_tray(menu(open, page, show_panel));
        }
    });
    spawn(async move {
        inputs.login.set(Some(desktop::launch_at_login().await));
    });
    #[cfg(any(windows, target_os = "macos"))]
    icons::init(inputs.icon_rev);
    effect(move || {
        let visible = open.get();
        session::VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
        session::set_page(page.get());
        if !visible || page.get() != Page::Files {
            inputs.files.conceal();
        }
        set_tray(menu(open, page, show_panel));
        if visible {
            if page.get() == Page::Links {
                inputs.link_rate.set(session::rate());
            }
            refresh(page.get());
            if page.get() == Page::Rules {
                inputs.scan_apps();
            }
        } else {
            // Reopening after close or lightweight mode reuses the same window ID.
            panel.set(None);
        }
    });
    let wake = session::take_wake();
    let open_task = open;
    set_color_scheme(appearance(session::status().prefs.dark));
    let page_task = page;
    let rev_task = rev;
    spawn(async move {
        let mut started = false;
        let mut previous: Option<(crate::preferences::Preferences, bool, bool)> = None;
        let mut last_check = (String::new(), None);
        let mut last_dns = crate::dns::Settings::default();
        let mut last_port = None;
        let mut last_dark = None;
        loop {
            if wake.recv().await.is_err() {
                break;
            }
            if session::quit_requested() {
                #[cfg(debug_assertions)]
                if session::data_dir().ends_with(crate::DEV_DIR) {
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
                show_panel();
            }
            if session::take_flow_change() {
                inputs
                    .flow_rev
                    .set(inputs.flow_rev.get_untracked().wrapping_add(1));
            }
            if page_task.get_untracked() == Page::Links
                && !session::PAUSED.load(std::sync::atomic::Ordering::Relaxed)
            {
                inputs.link_rate.set(session::rate());
            }
            if !session::take_shell_change() {
                continue;
            }
            let status = session::status();
            if !started && session::INITIALIZED.load(std::sync::atomic::Ordering::Acquire) {
                started = true;
                page_task.set(status.prefs.page);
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
                inputs.port_error.set(false);
            }
            if started && last_dark != Some(status.prefs.dark) {
                last_dark = Some(status.prefs.dark);
                set_color_scheme(appearance(status.prefs.dark));
            }
            if started && status.prefs.language != language.get_untracked() {
                language.set(status.prefs.language);
            }
            if started && status.dns != last_dns {
                inputs.reset_dns(&status.dns);
                last_dns = status.dns.clone();
            }
            if let Some((prefs, failed, busy)) = previous {
                if status.save_failed && !failed {
                    inputs.notify(t().shell.settings_save_failed);
                } else if prefs.chosen() != status.prefs.chosen() && !status.save_failed {
                    inputs.notify(t().shell.settings_saved);
                } else if busy
                    && !status.library.busy
                    && !status.library.automatic
                    && let Some(Ok(msg)) = &status.library.result
                {
                    inputs.notify(msg);
                }
            }
            previous = Some((status.prefs, status.save_failed, status.library.busy));
            inputs.files.complete(&status);
            let key = (status.yaml, status.http_port);
            if key != last_check {
                inputs.route_open.set(false);
                inputs.retarget.set(None);
                inputs.checks.reset();
                last_check = key;
            }
            rev_task.set(rev_task.get_untracked().wrapping_add(1));
            set_tray(menu(open_task, page_task, show_panel));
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
                    crate::updater::State::Downloading { .. } | crate::updater::State::Verifying(_)
                )
            {
                session::send(Message::Update(crate::updater::Action::Dismiss));
            }
            shown.set(false)
        })
        .content(move || {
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
            dynamic(move || shell(shown, current, rev, collapsed, inputs))
        })
}

fn main_window_attributes() -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    #[cfg(target_os = "macos")]
    {
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        bar.height = Some(px(MAC_TITLE_BAR_HEIGHT));
        bar.controls_offset = Some(nsh_core::Point::new(
            px(MAC_TRAFFIC_LIGHTS_X),
            px(MAC_TRAFFIC_LIGHTS_Y),
        ));
        attrs.title_bar = Some(bar);
    }
    attrs
}

// A click can immediately replace its own button. Keep work that updates
// app state alive until the application is disposed, across page rebuilds.
fn run_task(owner: Owner, task: impl Future<Output = ()> + 'static) {
    owner.run(|| {
        spawn(task);
    });
}
impl Inputs {
    fn notify(self, msg: &str) {
        let id = self.toast.get_untracked().0.wrapping_add(1);
        self.toast.set((id, msg.into()));
        self.owner.run(|| {
            set_timeout(std::time::Duration::from_millis(2300), move || {
                if self.toast.get_untracked().0 == id {
                    self.toast.set((id, String::new()));
                }
            });
        });
    }
    fn toggle_login(self) {
        let Some(active) = self.login.get_untracked() else {
            return;
        };
        self.login.set(None);
        run_task(self.owner, async move {
            let result = desktop::set_launch_at_login(!active).await;
            let enabled = desktop::launch_at_login().await;
            self.login.set(Some(enabled));
            self.notify(if result.is_err() || enabled == active {
                t().shell.login_check
            } else if enabled {
                t().shell.login_on
            } else {
                t().shell.login_off
            });
        });
    }
    fn new() -> Self {
        Self {
            owner: Owner::current(),
            #[cfg(any(windows, target_os = "macos"))]
            icon_rev: signal(0),
            catalog: signal(Default::default()),
            scanning: signal(false),
            route_open: signal(false),
            retarget: signal(None),
            url: signal(String::new()),
            files: Editor::new(),
            checks: Checks::new(),
            proxy: Filter::new(),
            flow_rev: signal(0),
            link_rate: signal(session::rate()),
            links: Filter::new(),
            rules: Filter::new(),
            logs: Filter::new(),
            log_core: signal(false),
            node_sort: signal(0),
            dns_main: signal(String::new()),
            dns_fallback: signal(String::new()),
            dns_policy: signal(String::new()),
            dns_error: signal(String::new()),
            flips: signal(Default::default()),
            more: signal(Default::default()),
            columns: signal(4),
            layout: signal(830),
            dashboard: signal(None),
            settings_query: signal(String::new()),
            settings_tab: signal(0),
            speed_group: signal(String::new()),
            sort: signal((0, true)),
            manual_route: signal(false),
            site: signal(false),
            toast: signal((0, String::new())),
            #[cfg(unix)]
            vault_busy: signal(false),
            #[cfg(unix)]
            vault_off: signal(false),
            login: signal(None),
            notice: signal(String::new()),
            port_error: signal(false),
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
            if let Ok(items) = rx.recv().await {
                self.catalog.set(std::rc::Rc::new(items));
            }
            self.scanning.set(false);
        });
    }
}
fn navigate(page: Signal<Page>, id: Page) {
    page.set(id);
}
fn refresh(id: Page) {
    match id {
        Page::Links => session::send(Message::Connections(0)),
        Page::Proxy | Page::Rules | Page::Test => {
            session::send(Message::Proxy(crate::proxy::Request::Refresh))
        }
        _ => {}
    }
    if id == Page::Rules {
        session::send(Message::ReadRules);
    }
}
fn shell(
    open: Signal<bool>,
    page: Signal<Page>,
    rev: Signal<u64>,
    collapsed: Signal<bool>,
    inputs: Inputs,
) -> impl IntoElement {
    let _ = rev.get();
    let _ = open.get();
    let current = page.get();
    let status = session::status();
    let title = pages().iter().find(|p| p.0 == current).unwrap().1;
    let content = if current == Page::Home {
        home(page, inputs).into_element()
    } else {
        page_body(page, inputs)
    };
    let subtitle = match current {
        Page::Home | Page::Logs | Page::Settings => None,
        Page::Files => Some(t().shell.profile_count(status.library.cards.len())),
        _ if status.yaml.is_empty() => Some(t().dashboard.not_imported.to_owned()),
        _ => Some(status.yaml.clone()),
    };
    let page_header = view()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            view()
                .flex_1()
                .gap(px(2.))
                .child(
                    text(title)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(TEXT_PAGE)),
                )
                .when_some(subtitle, |v, s| {
                    v.child(
                        text(s)
                            .number_of_lines(1)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(rgb(muted())),
                    )
                }),
        )
        .when(current == Page::Settings, |v| {
            v.child(
                view()
                    .w(px(240.))
                    .flex_row()
                    .child(field(inputs.settings_query, t().shell.search_settings)),
            )
        })
        .when(current == Page::Home, |v| {
            v.child(compact(t().shell.edit_cards, true, move || {
                inputs.dashboard.set(Some(status.prefs.dashboard))
            }))
        });
    // Wide windows keep a readable line length instead of stretching every card.
    let body_frame = view().flex_1().items_center().child(
        view()
            .flex_1()
            .w_full()
            .max_w(px(CONTENT_MAX_WIDTH))
            .rounded(px(SUBCARD_RADIUS))
            .overflow_hidden()
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let width = frame.size.width.0 as usize;
                if width > 0 && width != inputs.layout.get_untracked() {
                    inputs.layout.set(width);
                }
            })
            .child(page_content(current, content, status.save_failed)),
    );
    let page_header = view().items_center().child(
        view()
            .w_full()
            .max_w(px(CONTENT_MAX_WIDTH))
            .child(page_header),
    );
    #[cfg(target_os = "macos")]
    let pane = view()
        .flex_1()
        .bg(rgb(backdrop()))
        .border_l_1()
        .border_color(rgb(edge()))
        .rounded_tl(px(22.))
        .rounded_bl(px(22.))
        .child(
            title_bar()
                .test_id("content-title-bar")
                .h(px(MAC_TITLE_BAR_HEIGHT))
                .child(page_header.flex_1().px_6()),
        )
        .child(view().flex_1().px_6().pb_6().pt_2().child(body_frame));
    #[cfg(not(target_os = "macos"))]
    let pane = view()
        .flex_1()
        .bg(rgb(backdrop()))
        .border_l_1()
        .border_color(rgb(edge()))
        .rounded_tl(px(22.))
        .rounded_bl(px(22.))
        .px_6()
        .pt_5()
        .pb_6()
        .gap_4()
        .child(page_header)
        .child(body_frame);
    view()
        .flex_1()
        .flex_row()
        .bg(rgb(rail()))
        .text_color(rgb(ink()))
        .text_size(px(TEXT_BODY))
        .child(sidebar(page, collapsed))
        .child(pane)
        .when(
            current == Page::Home && !status.update_prompt && !status.update_confirm,
            |v| {
                v.when_some(inputs.dashboard.get(), |v, draft| {
                    v.child(dashboard::editor(inputs.dashboard, draft))
                })
            },
        )
        .when(status.update_prompt || status.update_confirm, |v| {
            v.child(pages::update_dialog())
        })
        .when(!inputs.toast.get().1.is_empty(), |v| {
            v.child(
                view()
                    .absolute()
                    .inset_0()
                    .h(px(62.))
                    .pt_4()
                    .items_center()
                    .child(
                        view()
                            .bg(rgb(surface_alt()))
                            .rounded(px(PILL_RADIUS))
                            .border_1()
                            .border_color(rgb(edge()))
                            .px_4()
                            .py_2()
                            .child(
                                text(inputs.toast.get().1)
                                    .text_color(rgb(ink()))
                                    .text_size(px(TEXT_SMALL)),
                            ),
                    ),
            )
        })
}
fn page_content(current: Page, content: AnyElement, save_failed: bool) -> AnyElement {
    let banner = |v: View| {
        v.when(save_failed, |v| {
            v.child(
                view()
                    .px_4()
                    .py_3()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgba((danger_color() << 8) | 24))
                    .border_1()
                    .border_color(rgb(danger_color()))
                    .child(text(t().shell.save_failed).text_color(rgb(danger_color()))),
            )
        })
    };
    // Connection and log lists scroll their own rows so the toolbar above them stays put.
    if matches!(current, Page::Links | Page::Logs) {
        return banner(view().flex_1().gap_4())
            .child(content)
            .into_element();
    }
    scroll()
        .flex_1()
        .child(banner(view().gap_4().pb_3()).child(content))
        .into_element()
}
/// Service state for the sidebar footer, visible on every page. Pressing it opens Home.
fn service_status(page: Signal<Page>, small: bool) -> impl IntoElement {
    let status = session::status();
    let running = status.phase == Phase::Running;
    let color = if status.error.is_some() || status.network_error.is_some() {
        danger_color()
    } else if commands::takeover_warning(&status).is_some() {
        warn_color()
    } else if running && (status.network.system() || status.network.tun()) {
        mint()
    } else if running {
        accent()
    } else {
        muted()
    };
    let label = commands::phase_label(&status);
    let prefix = t().phase.running_warning("");
    let label = label
        .strip_prefix(prefix.as_str())
        .unwrap_or(&label)
        .to_owned();
    interactive(button())
        .accessibility_label(label.clone())
        .on_press(move || navigate(page, Page::Home))
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(36.))
        .rounded(px(CONTROL_RADIUS))
        .when(small, |b| b.justify_center())
        .when(!small, |b| b.px_3().bg(rgba((color << 8) | 24)))
        .child(status_dot(color, 8.))
        .when(!small, |b| {
            b.child(
                text(label)
                    .number_of_lines(1)
                    .flex_1()
                    .text_size(px(TEXT_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(color)),
            )
        })
}
fn sidebar(page: Signal<Page>, collapsed: Signal<bool>) -> impl IntoElement {
    let small = collapsed.get();
    let nav = move |id, label: &'static str| {
        nav_button(id, label, page.get() == id, small, move || {
            navigate(page, id)
        })
    };
    let mut items = view().gap_1();
    for (id, label) in pages() {
        if id == Page::Settings {
            continue;
        }
        if id == Page::Links {
            items = items.child(view().my_2().child(divider()));
        }
        items = items.child(nav(id, label));
    }
    #[cfg(target_os = "macos")]
    {
        let brand_row = if small {
            view()
                .flex_row()
                .items_center()
                .justify_center()
                .h(px(40.))
                .child(sidebar_toggle(collapsed))
        } else {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(40.))
                .px_1()
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                        .w(px(30.))
                        .h(px(30.)),
                )
                .child(
                    text("Clash Lite")
                        .text_size(px(TEXT_HEADING))
                        .font_weight(FontWeight::BOLD)
                        .flex_1(),
                )
        };
        let top_bar = title_bar()
            .test_id("sidebar-title-bar")
            .h(px(MAC_TITLE_BAR_HEIGHT))
            .when(!small, |bar| {
                bar.child(
                    view()
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .pr_3()
                        .child(sidebar_toggle(collapsed)),
                )
            });
        view()
            .w(px(if small {
                SIDEBAR_COLLAPSED_WIDTH
            } else {
                SIDEBAR_WIDTH
            }))
            .bg(rgb(rail()))
            .child(top_bar)
            .child(
                view()
                    .flex_1()
                    .px_3()
                    .pb_4()
                    .gap_4()
                    .child(brand_row)
                    .child(scroll().flex_1().child(items))
                    .child(service_status(page, small))
                    .child(divider())
                    .child(nav(Page::Settings, t().pages.settings)),
            )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let header = view()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_2()
            .h(px(48.))
            .when(!small, |v| {
                v.child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                        .w(px(30.))
                        .h(px(30.)),
                )
                .child(
                    text("Clash Lite")
                        .text_size(px(TEXT_HEADING))
                        .font_weight(FontWeight::BOLD)
                        .flex_1(),
                )
            })
            .child(sidebar_toggle(collapsed));
        view()
            .w(px(if small {
                SIDEBAR_COLLAPSED_WIDTH
            } else {
                SIDEBAR_WIDTH
            }))
            .px_3()
            .py_4()
            .gap_4()
            .bg(rgb(rail()))
            .child(header)
            .child(scroll().flex_1().child(items))
            .child(service_status(page, small))
            .child(divider())
            .child(nav(Page::Settings, t().pages.settings))
    }
}
fn page_body(page: Signal<Page>, inputs: Inputs) -> AnyElement {
    match page.get() {
        Page::Home => unreachable!(),
        Page::Proxy => proxies(inputs, page).into_element(),
        Page::Files => files(inputs).into_element(),
        Page::Links => links(inputs, page).into_element(),
        Page::Rules => rules(inputs, page).into_element(),
        Page::Logs => logs(inputs).into_element(),
        Page::Test => tests(inputs, page).into_element(),
        Page::Settings => settings(inputs).into_element(),
    }
}

fn home(page: Signal<Page>, inputs: Inputs) -> impl IntoElement {
    let width = inputs.layout.get();
    let s = session::status();
    let running = s.phase == Phase::Running;
    let warning = commands::takeover_warning(&s);
    let empty = s.yaml.is_empty();
    let phase = match s.phase {
        Phase::Running => t().home.running,
        Phase::Starting => t().home.starting,
        Phase::Idle if s.library.busy => t().phase.processing,
        Phase::Idle if empty => t().phase.no_profile,
        Phase::Idle if s.error.is_some() => t().phase.stopped,
        Phase::Idle if s.available && !empty => t().home.ready,
        Phase::Idle => t().home.idle,
        Phase::Connecting => t().home.connecting,
    };
    let hint = if running {
        t().home.hint_running(s.mode.label(), &s.endpoint)
    } else if s.phase == Phase::Starting {
        t().home.hint_starting.into()
    } else if s.library.busy {
        t().home.hint_processing.into()
    } else if empty {
        t().home.hint_empty.into()
    } else {
        s.prefs.mixed_port.map_or_else(
            || t().home.profile_ports.to_string(),
            |p| t().home.mixed_port(p),
        )
    };
    let hero_color = if s.error.is_some() || s.network_error.is_some() {
        danger_color()
    } else if running {
        accent()
    } else {
        muted()
    };
    let hero = view()
        .flex_row()
        .gap_3()
        .items_center()
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(status_dot(hero_color, 8.))
                        .child(subtle(t().home.service))
                        .when(running && s.started_at != 0, |v| {
                            let t = crate::subscriptions::now().saturating_sub(s.started_at);
                            v.child(subtle(format!(
                                "·  {:02}:{:02}:{:02}",
                                t / 3600,
                                t / 60 % 60,
                                t % 60
                            )))
                        }),
                )
                .child(
                    text(phase)
                        .text_size(px(TEXT_DISPLAY))
                        .font_weight(FontWeight::BOLD),
                )
                .child(subtle(hint)),
        )
        .when(width >= 690, |v| {
            v.child(
                svg(nsh_core::element::ImageSrc::svg_markup(HORIZON))
                    .w(px(156.))
                    .h(px(84.)),
            )
        })
        .child(
            (if running {
                danger_action(t().common.stop, true, || {
                    session::send(Message::Run(Action::Stop))
                })
            } else if empty && s.phase == Phase::Idle {
                task_action(
                    t().common.import_subscription,
                    true,
                    s.library.busy,
                    true,
                    move || navigate(page, Page::Files),
                )
            } else {
                task_action(
                    t().common.start,
                    can_start(&s),
                    s.phase == Phase::Starting,
                    true,
                    || session::send(Message::Run(Action::Start)),
                )
            })
            .min_w(px(80.)),
        );
    // Mode and takeover switches share one row so the service controls read as a single strip.
    let mut controls = view().flex_row().flex_wrap().items_center().gap_3().child(
        view()
            .flex_row()
            .items_center()
            .gap_3()
            .child(subtle(t().mode.title))
            .child(mode_bar(s.mode, running)),
    );
    for (key, label, active) in [
        ("system", t().common.system_proxy, s.network.system()),
        ("tun", t().common.tun_mode, s.network.tun()),
    ] {
        if key == "tun" && !crate::network::tun_supported() {
            continue;
        }
        let enabled = commands::can_toggle(&s, key, active);
        let detail =
            if (key == "tun" && s.tun_authorizing) || (key == "system" && s.proxy_authorizing) {
                t().home.waiting_auth
            } else if key == "system" && cfg!(target_os = "macos") {
                if active {
                    warning.unwrap_or(t().home.takeover_active)
                } else {
                    t().home.takeover_off
                }
            } else if active {
                t().common.on
            } else {
                t().common.off
            };
        controls = controls.child(switch_with_detail(
            label,
            detail,
            active,
            enabled,
            move || {
                if let Some(msg) = commands::command(key, &session::status()) {
                    session::send(msg);
                }
            },
        ));
    }
    let status = view()
        .gap_4()
        .child(hero)
        .when_some(
            s.error.clone().or_else(|| s.network_error.clone()),
            |v, e| {
                v.child(
                    view()
                        .px_3()
                        .py_2()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(rgba((danger_color() << 8) | 22))
                        .child(
                            text(e)
                                .text_size(px(TEXT_SMALL))
                                .text_color(rgb(danger_color())),
                        ),
                )
            },
        )
        .child(divider())
        .child(controls)
        .when(
            s.system_proxy.is_some() || (cfg!(target_os = "macos") && s.network.system()),
            |v| {
                v.child(system_proxy_status(
                    s.system_proxy.as_ref(),
                    s.network.system(),
                ))
            },
        )
        .child(
            text({
                let n = &t().home.note;
                if s.recovery {
                    n.recovery
                } else if cfg!(target_os = "macos") {
                    if warning == Some(t().phase.takeover_unknown) {
                        n.mac_unknown
                    } else if warning.is_some() {
                        n.mac_external
                    } else if s.network.tun() {
                        n.mac_tun
                    } else if s.network.system() {
                        n.mac_active
                    } else {
                        n.mac_hint
                    }
                } else if !cfg!(windows) && s.network.tun() {
                    n.tun
                } else if !cfg!(windows) && crate::network::supported() {
                    n.desktop
                } else if !cfg!(windows) {
                    n.manual
                } else if empty {
                    n.empty
                } else if !running {
                    n.idle
                } else if s.network.tun() {
                    n.tun
                } else if s.network.system() {
                    n.system
                } else {
                    n.neither
                }
            })
            .text_color(rgb(muted()))
            .text_size(px(TEXT_CAPTION)),
        );
    dashboard::layout(page, inputs, &s, status.into_element())
}
fn system_proxy_detail(proxy: &crate::network::SystemProxy) -> String {
    let mut parts = Vec::new();
    if !proxy.endpoints.is_empty() {
        parts.push(
            t().system_proxy
                .current(proxy.endpoints.join(t().common.list_separator)),
        );
    }
    if proxy.automatic {
        parts.push(t().system_proxy.automatic.into());
    }
    if proxy.incomplete {
        parts.push(t().system_proxy.incomplete.into());
    }
    if parts.is_empty() {
        t().system_proxy.no_address.into()
    } else {
        parts.join(" · ")
    }
}
fn system_proxy_status(
    proxy: Option<&crate::network::SystemProxy>,
    takeover_on: bool,
) -> impl IntoElement {
    use crate::network::ProxyOwner;
    let (warn, color, label, detail) = match proxy {
        None => (
            true,
            warn_color(),
            t().system_proxy.unknown,
            t().system_proxy.unknown_detail.to_string(),
        ),
        Some(proxy) => match proxy.owner {
            ProxyOwner::None if takeover_on => (
                true,
                warn_color(),
                t().system_proxy.inactive,
                t().system_proxy.inactive_detail.to_string(),
            ),
            ProxyOwner::None => (
                false,
                muted(),
                t().system_proxy.off,
                t().system_proxy.mac_none.to_string(),
            ),
            ProxyOwner::Ours => (
                false,
                accent(),
                t().system_proxy.managed,
                system_proxy_detail(proxy),
            ),
            ProxyOwner::Unknown => (
                true,
                warn_color(),
                t().system_proxy.owner_unknown,
                t().system_proxy
                    .owner_unknown_detail(system_proxy_detail(proxy)),
            ),
            ProxyOwner::External => (
                true,
                warn_color(),
                t().system_proxy.external_app,
                system_proxy_detail(proxy),
            ),
        },
    };
    view()
        .p_3()
        .rounded(px(CONTROL_RADIUS))
        .bg(rgb(if warn { warn_soft() } else { control() }))
        .border_1()
        .border_color(rgb(if warn { warn_edge() } else { edge() }))
        .flex_row()
        .gap_2()
        .items_start()
        .child(status_dot(color, 8.))
        .child(
            view()
                .flex_1()
                .gap(px(2.))
                .child(
                    text(label)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(TEXT_SMALL))
                        .text_color(rgb(if warn { warn_color() } else { ink() })),
                )
                .child(
                    text(detail)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(rgb(muted()))
                        .number_of_lines(2),
                ),
        )
}
fn theme_button(
    label: &'static str,
    value: Option<bool>,
    current: Option<bool>,
) -> impl IntoElement {
    segment_button(label, current == value, true, move || {
        set_color_scheme(appearance(value));
        session::send(Message::Set(Change::Theme(value)));
    })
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

fn update_label(state: &crate::updater::State) -> String {
    use crate::updater::State::*;
    let u = &t().update_state;
    match state {
        Idle => u.idle.into(),
        Checking => u.checking.into(),
        Empty | Current => u.current.into(),
        Missing(version) => u.missing(version),
        Failed(err) => err.clone(),
        Available(pkg) => u.available(&pkg.version),
        Downloading {
            received, package, ..
        } => u.downloading(&package.version, received),
        Verifying(_) => u.verifying.into(),
        Ready(pkg) => u.ready(&pkg.version),
    }
}

fn menu(
    open: Signal<bool>,
    page: Signal<Page>,
    show_panel: impl Fn() + Copy + 'static,
) -> nsh_core::element::desktop::Tray {
    let status = session::status();
    let label = commands::tray_label(&status);
    let running = status.phase == Phase::Running;
    let show = move |id: Page| {
        page.set(id);
        show_panel();
    };
    let needs_profile = status.phase == Phase::Idle && status.yaml.is_empty();
    let toggle = move |key: &str| {
        let s = session::status();
        if s.phase == Phase::Idle && s.yaml.is_empty() {
            show(Page::Files);
            return;
        }
        if s.phase == Phase::Idle {
            show(Page::Home);
        }
        if let Some(msg) = commands::command(key, &s) {
            session::send(msg);
        }
    };
    // NSH keeps the menu on secondary click (also Control-click on macOS).
    let item = if cfg!(target_os = "macos") {
        tray().icon(nsh_core::element::ImageSrc::svg_markup(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="M11 2 2 16l3 3 6-7zm2 0v10l6 7 3-3zM5 20h14v2H5z"/></svg>"#
        ))
    } else {
        tray().icon(icons::tray_image(&status))
    };
    item.on_click(move |_| show_panel()).menu([
        MenuItem::new(t().tray.dashboard).on_select(move || show(Page::Home)),
        MenuItem::separator(),
        MenuItem::new(label).disabled(true),
        MenuItem::new(if needs_profile {
            t().common.import_subscription
        } else {
            t().common.start
        })
        .disabled(!needs_profile && !can_start(&status))
        .on_select(move || {
            if needs_profile {
                show(Page::Files)
            } else {
                session::send(Message::Run(Action::Start))
            }
        }),
        MenuItem::new(t().common.stop)
            .disabled(!running)
            .on_select(|| session::send(Message::Run(Action::Stop))),
        MenuItem::separator(),
        MenuItem::submenu(
            if running {
                t().tray.mode(status.mode.label())
            } else {
                t().mode.title.into()
            },
            crate::proxy::ProxyMode::ALL.map(|mode| {
                MenuItem::new(mode.label())
                    .checked(running && status.mode == mode)
                    .disabled(!running)
                    .on_select(move || {
                        session::send(Message::Proxy(crate::proxy::Request::Mode(mode)))
                    })
            }),
        ),
        profile_menu(&status, move || show(Page::Files)),
        node_menu(&status, move || show(Page::Proxy)),
        MenuItem::separator(),
        MenuItem::new(if needs_profile {
            t().tray.system_needs_profile
        } else if cfg!(target_os = "macos") {
            t().tray.system_takeover
        } else {
            t().common.system_proxy
        })
        .checked(status.network.system())
        .disabled(
            !needs_profile && !commands::can_toggle(&status, "system", status.network.system()),
        )
        .on_select(move || toggle("system")),
        MenuItem::new(if needs_profile {
            t().tray.tun_needs_profile
        } else {
            t().common.tun_mode
        })
        .checked(status.network.tun())
        .disabled(!needs_profile && !commands::can_toggle(&status, "tun", status.network.tun()))
        .on_select(move || toggle("tun")),
        MenuItem::separator(),
        MenuItem::new(t().tray.lite)
            .checked(!open.get_untracked())
            .on_select(move || {
                if open.get_untracked() {
                    open.set(false);
                } else {
                    show_panel();
                }
            }),
        MenuItem::submenu(
            t().tray.open_folder,
            [
                MenuItem::new(t().tray.data_folder).on_select(|| reveal("data")),
                MenuItem::new(t().tray.profiles_folder).on_select(|| reveal("profiles")),
                MenuItem::new(t().tray.app_folder).on_select(|| reveal("bin")),
            ],
        ),
        MenuItem::submenu(
            t().tray.more,
            [
                MenuItem::new(t().pages.links).on_select(move || show(Page::Links)),
                MenuItem::new(t().pages.logs).on_select(move || show(Page::Logs)),
                MenuItem::new(t().pages.settings).on_select(move || show(Page::Settings)),
            ],
        ),
        MenuItem::separator(),
        MenuItem::new(t().tray.quit).on_select(|| session::send(Message::Quit)),
    ])
}

fn profile_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut items = vec![MenuItem::new(t().tray.manage_subscriptions).on_select(manage)];
    for card in status.library.cards.iter().take(40) {
        let id = format!("sub:{}", card.id);
        items.push(
            MenuItem::new(card.name.clone())
                .checked(card.active)
                .disabled(status.library.busy || card.active)
                .on_select(move || {
                    if let Some(msg) = commands::command(&id, &session::status()) {
                        session::send(msg);
                    }
                }),
        );
    }
    MenuItem::submenu(t().pages.files, items)
}

fn node_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut items = vec![MenuItem::new(t().tray.manage_proxies).on_select(manage)];
    if status.phase == Phase::Running
        && let Some(snapshot) = session::groups()
    {
        for group in snapshot
            .groups
            .iter()
            .filter(|g| g.selectable() && g.shown(snapshot.mode))
            .take(12)
        {
            let mut nodes = Vec::new();
            for node in group.members.iter().take(32) {
                let id = serde_json::to_string(&(&group.name, node)).unwrap_or_default();
                let title = if node == &group.now {
                    format!("✓ {node}")
                } else {
                    node.clone()
                };
                nodes.push(MenuItem::new(title).on_select(move || {
                    if let Some(msg) = commands::command(&id, &session::status()) {
                        session::send(msg);
                    }
                }));
            }
            items.push(MenuItem::submenu(group.name.clone(), nodes));
        }
    }
    MenuItem::submenu(t().pages.proxy, items)
}

fn appearance(value: Option<bool>) -> Appearance {
    match value {
        None => Appearance::System,
        Some(true) => Appearance::Dark,
        Some(false) => Appearance::Light,
    }
}
fn traffic_plot(
    samples: &std::collections::VecDeque<(u64, u64)>,
    grid: u32,
    download: u32,
    upload: u32,
) -> String {
    let mut plot = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 96" preserveAspectRatio="none"><path stroke="#{:06x}" fill="none" d="M0 6H600M0 34H600M0 62H600M0 90H600"/>"##,
        grid
    );
    let peak = samples
        .iter()
        .map(|(d, u)| (*d).max(*u))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    for (down, color) in [(true, download), (false, upload)] {
        let mut points = String::new();
        for (i, (d, u)) in samples.iter().rev().enumerate() {
            let y = 90. - 84. * (if down { *d } else { *u }) as f64 / peak;
            points.push_str(&format!("{},{y:.1} ", 600 - i * 10));
        }
        if !points.is_empty() {
            plot.push_str(&format!(r##"<polyline points="{points}" fill="none" stroke="#{color:06x}" stroke-width="2"/>"##));
        }
    }
    plot.push_str("</svg>");
    plot
}
#[cfg(test)]
mod dashboard_test {
    use super::*;
    #[component]
    fn Preview() -> impl IntoElement {
        let i = Inputs::new();
        let visible = signal(true);
        let page = signal(Page::Files);
        let rev = signal(0);
        let collapsed = signal(false);
        dynamic(move || shell(visible, page, rev, collapsed, i))
    }

    #[component]
    fn LoadingPreview() -> impl IntoElement {
        let busy = signal(false);
        view()
            .child(dynamic(move || {
                task_action("测试延迟", true, busy.get(), false, move || {
                    busy.set(true)
                })
            }))
            .child(action("完成", true, move || busy.set(false)))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_embedded_title_bar_attributes() {
        let attrs = main_window_attributes();
        assert_eq!(attrs.close_on_press, Some(false));
        let bar = attrs.title_bar.expect("macOS title bar options");
        assert_eq!(bar.style, TitleBarStyle::Hidden);
        assert_eq!(bar.height, Some(px(MAC_TITLE_BAR_HEIGHT)));
        assert_eq!(
            bar.controls_offset,
            Some(nsh_core::Point::new(
                px(MAC_TRAFFIC_LIGHTS_X),
                px(MAC_TRAFFIC_LIGHTS_Y),
            ))
        );
    }

    #[component]
    fn ProxyStatusPreview() -> impl IntoElement {
        view()
            .gap_2()
            .child(system_proxy_status(
                Some(&crate::network::SystemProxy {
                    active: true,
                    managed_by_us: false,
                    owner: crate::network::ProxyOwner::External,
                    endpoints: vec!["127.0.0.1:7893".into()],
                    automatic: false,
                    incomplete: false,
                }),
                false,
            ))
            .child(system_proxy_status(
                Some(&crate::network::SystemProxy {
                    active: true,
                    managed_by_us: false,
                    owner: crate::network::ProxyOwner::Unknown,
                    endpoints: vec!["127.0.0.1:7894".into()],
                    automatic: false,
                    incomplete: false,
                }),
                true,
            ))
    }

    #[test]
    fn external_proxy_status_is_visible() {
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ProxyStatusPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(t().system_proxy.external_app).unwrap();
        app.wait_for(&t().system_proxy.current("127.0.0.1:7893"))
            .unwrap();
        app.wait_for(t().system_proxy.owner_unknown).unwrap();
        app.wait_for(
            &t().system_proxy
                .owner_unknown_detail(t().system_proxy.current("127.0.0.1:7894")),
        )
        .unwrap();
    }

    #[test]
    fn loading_button_blocks_reentry_and_recovers() {
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LoadingPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("测试延迟").unwrap();
        app.press("测试延迟").unwrap();
        app.wait_for("id:task-spinner").unwrap();
        assert!(app.press("id:task-spinner").is_err());
        app.press("完成").unwrap();
        app.wait_for_gone("id:task-spinner", std::time::Duration::from_secs(2))
            .unwrap();
        app.press("测试延迟").unwrap();
    }

    #[test]
    fn edit_local_and_navigate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.yaml");
        std::fs::write(&path, "rules:\n  - MATCH,DIRECT\n").unwrap();
        session::install(dir.path().to_owned(), true, true);
        let mut state = session::status();
        state.phase = Phase::Running;
        state.yaml = "demo.yaml".into();
        state.library.cards.push(crate::subscriptions::Card {
            id: 1,
            name: "demo".into(),
            origin: "demo.yaml".into(),
            local: Some(path.clone()),
            active: true,
            updated: 0,
            remote: false,
            nodes: None,
            usage: None,
            routes: Default::default(),
            interval: None,
        });
        session::note_status(state);
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(1100.), px(720.)))
            .unwrap();
        #[cfg(target_os = "macos")]
        {
            app.wait_for("id:sidebar-title-bar").unwrap();
            app.wait_for("id:content-title-bar").unwrap();
            app.wait_for("Clash Lite").unwrap();
            app.press(t().nav.collapse).unwrap();
            app.wait_for(t().nav.expand).unwrap();
            assert!(!app.shows("Clash Lite"));
            app.press(t().nav.expand).unwrap();
            app.wait_for("Clash Lite").unwrap();
        }
        let tr = t();
        app.wait_for(tr.files.edit_file).unwrap();
        let saved = session::status();
        session::note_status(crate::service::Status {
            phase: Phase::Idle,
            available: true,
            ..Default::default()
        });
        app.press(tr.pages.home).unwrap();
        app.wait_for(tr.home.hint_empty).unwrap();
        app.press(tr.common.import_subscription).unwrap();
        app.wait_for(tr.files.local_file).unwrap();
        session::note_status(saved);
        session::note_flows((
            0,
            Ok((0..5000)
                .map(|n| crate::connections::Flow {
                    id: n.to_string(),
                    host: format!("row-{n}.test"),
                    down: n,
                    ..Default::default()
                })
                .collect()),
        ));
        app.press(tr.pages.home).unwrap();
        app.press(tr.pages.files).unwrap();
        app.wait_for(tr.files.edit_file).unwrap();
        app.press(tr.files.edit_file).unwrap();
        app.wait_for(tr.files.editor.save).unwrap();
        app.press(tr.common.cancel).unwrap();
        app.wait_for(tr.files.edit_file).unwrap();
        std::fs::remove_file(&path).unwrap();
        app.press(tr.files.edit_file).unwrap();
        app.wait_for(tr.subscription.io).unwrap();
        std::fs::write(&path, "rules:\r\n  - MATCH,DIRECT\r\n").unwrap();
        app.press(tr.files.edit_file).unwrap();
        app.wait_for(tr.files.editor.save).unwrap();
        app.press(tr.common.cancel).unwrap();
        let p = &tr.pages;
        for (page, expected) in [
            (p.home, tr.dashboard.traffic),
            (p.proxy, tr.groups.test_delay),
            (p.links, tr.links.pause),
            (p.rules, tr.rules.title),
            (p.logs, tr.logs.clear),
            (p.test, tr.probes.sites),
            (p.settings, tr.settings.network.title),
            (p.files, tr.files.edit_file),
        ] {
            if page == p.home || page == p.settings {
                app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                    .unwrap();
            } else if page == p.proxy {
                app.set_viewport(nsh_core::Size::new(px(980.), px(650.)))
                    .unwrap();
            }
            app.press(page).unwrap();
            app.wait_for(expected).unwrap();
            if page == p.settings {
                assert!(!app.shows(tr.settings.system.login));
                app.press(tr.settings.system.title).unwrap();
                app.wait_for(tr.settings.system.login).unwrap();
                app.wait_for(tr.settings.system.fail_closed).unwrap();
            }
            if page == p.home {
                assert!(!app.shows("重启"));
                app.press(tr.shell.edit_cards).unwrap();
                app.wait_for(tr.dashboard.customize).unwrap();
                app.wait_for(tr.dashboard.save).unwrap();
                app.press(tr.common.cancel).unwrap();
                app.wait_for_gone(tr.dashboard.customize, std::time::Duration::from_secs(2))
                    .unwrap();
                app.wait_for(tr.mode.title).unwrap();
            }
            if page == p.links {
                app.wait_for("row-0.test").unwrap();
                // macOS can retain row zero as a measurement row in the test tree.
                // At this viewport the compact rows are 54 points tall.
                assert!(!app.shows("row-62.test"));
                app.scroll("text:row-0.test", px(3200.)).unwrap();
                app.wait_for("row-62.test").unwrap();
                app.wait_for_gone("text:row-3.test", std::time::Duration::from_secs(5))
                    .unwrap();
                app.press(tr.links.download).unwrap();
                app.wait_for("row-4999.test").unwrap();
                app.press(tr.links.pause).unwrap();
                app.wait_for(tr.links.resume).unwrap();
                session::note_flows((0, Ok(Vec::new())));
                assert_eq!(session::flows().0.len(), 5000);
                app.press(tr.links.resume).unwrap();
                app.wait_for(tr.links.pause).unwrap();
            }
            if page == p.proxy {
                app.press(tr.groups.test_delay).unwrap();
            }
            if page == p.logs {
                app.press("ERROR").unwrap();
                app.wait_for(tr.common.no_records).unwrap();
                app.press(tr.common.all).unwrap();
            }
            if page == p.rules {
                assert!(!app.shows("指定网站节点"));
                let profile = dir.path().join("targets.yaml");
                std::fs::write(&profile,"proxy-groups: [{name: 测试组, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,测试组']\n").unwrap();
                session::note_groups(crate::proxy::read_profile(&profile, true));
                app.press("id:add-route").unwrap();
                let r = &tr.rules;
                let combobox = format!("role:combobox[{}]", r.target);
                app.wait_for(r.editor_title).unwrap();
                app.wait_for("id:modal-backdrop").unwrap();
                assert!(!app.shows("GitHub"));
                app.press(&combobox).unwrap();
                app.press("role:option[测试组]").unwrap();
                app.wait_for("测试组").unwrap();
                app.press(tr.common.close).unwrap();
                app.press(r.retarget).unwrap();
                app.wait_for(r.retarget_title).unwrap();
                app.wait_for("id:modal-backdrop").unwrap();
                app.press(&combobox).unwrap();
                app.press(&format!("role:option[{}]", r.direct)).unwrap();
                app.wait_for(r.retarget_title).unwrap();
                app.press_at("id:modal-backdrop", nsh_core::Point::new(px(5.), px(5.)))
                    .unwrap();
                app.wait_for_gone(r.retarget_title, std::time::Duration::from_secs(2))
                    .unwrap();
            }
            if page == p.test {
                app.wait_for("x.com").unwrap();
                assert!(!app.shows("Wikipedia"));
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        session::bind_commands(tx);
        assert!(rx.try_iter().any(
            |m| matches!(m,Message::Proxy(crate::proxy::Request::Delay(ref g)) if g==crate::proxy::GLOBAL)
        ));
        let ed = &tr.files.editor;
        app.press(tr.files.edit_file).unwrap();
        app.wait_for(ed.save).unwrap();
        app.wait_for("text:2").unwrap();
        app.press(ed.fold_all).unwrap();
        app.wait_for_gone("text:2", std::time::Duration::from_secs(2))
            .unwrap();
        app.press(ed.unfold_all).unwrap();
        app.wait_for("text:2").unwrap();
        app.type_text("id:document-text", "new-").unwrap();
        app.press(ed.fold_all).unwrap();
        app.press(ed.save).unwrap();
        let Some(Operation::SaveLocal { id, original, text }) =
            rx.try_iter().find_map(|msg| match msg {
                Message::Subscription(op) => Some(op),
                _ => None,
            })
        else {
            panic!("missing save request")
        };
        assert_eq!(id, 1);
        use crate::updater::{Action, State};
        let pkg:crate::updater::Package=serde_json::from_value(serde_json::json!({
          "version":"9.0.0","size":1024,"notes":"测试版本","installer":true,"tag":"v9.0.0","sha256":""
        })).unwrap();
        let mut state = session::status();
        state.update_prompt = true;
        state.update = Box::new(State::Downloading {
            package: pkg.clone(),
            received: 512,
            retries: 0,
            speed: None,
            port: None,
        });
        drop(app);
        let preview = || {
            nsh_testing::Headless::start(nsh_engine::EngineConfig {
                ui_sets: vec![widget_registry()],
                ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
            })
            .unwrap()
        };
        session::note_status(state.clone());
        let mut app = preview();
        app.wait_for(tr.update.background).unwrap();
        app.press(tr.update.background).unwrap();
        assert!(
            rx.try_iter()
                .any(|m| matches!(m, Message::Update(Action::Dismiss)))
        );
        state.update_prompt = false;
        state.update_confirm = true;
        state.update = Box::new(State::Ready(pkg));
        session::note_status(state);
        drop(app);
        let mut app = preview();
        app.wait_for(tr.common.confirm).unwrap();
        assert!(!app.shows(tr.update.background));
        app.press(tr.common.cancel).unwrap();
        assert!(
            rx.try_iter()
                .any(|m| matches!(m, Message::Update(Action::Dismiss)))
        );
        assert_eq!(text, "new-rules:\r\n  - MATCH,DIRECT\r\n");
        assert_eq!(
            original,
            crate::subscriptions::file_hash("rules:\r\n  - MATCH,DIRECT\r\n")
        );
    }
}
