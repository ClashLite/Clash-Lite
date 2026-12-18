//! NSH window and tray. Closing the window hides it. Quit is explicit.
use crate::commands::{self, can_start};
use crate::preferences::{Change, Page};
use crate::service::{Action, Message};
use crate::session;
use crate::subscriptions::{Operation, Source};
mod apps;
mod components;
mod dashboard;
#[cfg(windows)]
mod exe_icon;
mod icons;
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
    #[cfg(windows)]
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
    flips: Signal<std::collections::HashSet<String>>,
    more: Signal<std::collections::HashSet<String>>,
    columns: Signal<usize>,
    layout: Signal<usize>,
    dashboard: Signal<Option<crate::preferences::Dashboard>>,
    settings_query: Signal<String>,
    speed_group: Signal<String>,
    sort: Signal<(usize, bool)>,
    manual_route: Signal<bool>,
    site: Signal<bool>,
    toast: Signal<(u64, String)>,
    #[cfg(unix)]
    vault_busy: Signal<bool>,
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

const PAGES: [(Page, &str); 8] = [
    (Page::Home, "首页"),
    (Page::Proxy, "代理"),
    (Page::Files, "订阅"),
    (Page::Links, "连接"),
    (Page::Rules, "规则"),
    (Page::Logs, "日志"),
    (Page::Test, "测试"),
    (Page::Settings, "设置"),
];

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
    spawn(async move {
        inputs.login.set(Some(desktop::launch_at_login().await));
    });
    #[cfg(windows)]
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
                inputs.port.set(
                    status
                        .prefs
                        .mixed_port
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                );
                set_color_scheme(appearance(status.prefs.dark));
            }
            if let Some((prefs, failed, busy)) = previous {
                if status.save_failed && !failed {
                    inputs.notify("设置保存失败，请检查目录权限");
                } else if prefs != status.prefs && !status.save_failed {
                    inputs.notify("设置已保存");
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
                "请在系统登录项中检查 Clash Lite 的启动权限"
            } else if enabled {
                "已开启登录自启"
            } else {
                "已关闭登录自启"
            });
        });
    }
    fn new() -> Self {
        Self {
            owner: Owner::current(),
            #[cfg(windows)]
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
            flips: signal(Default::default()),
            more: signal(Default::default()),
            columns: signal(4),
            layout: signal(830),
            dashboard: signal(None),
            settings_query: signal(String::new()),
            speed_group: signal(String::new()),
            sort: signal((0, true)),
            manual_route: signal(false),
            site: signal(false),
            toast: signal((0, String::new())),
            #[cfg(unix)]
            vault_busy: signal(false),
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
    let running = status.phase == "running";
    let title = PAGES.iter().find(|p| p.0 == current).unwrap().1;
    let content = if current == Page::Home {
        home(page, inputs).into_element()
    } else {
        page_body(page, inputs)
    };
    let status_color = if status.error.is_some() || status.network_error.is_some() {
        danger_color()
    } else if commands::takeover_warning(&status).is_some() {
        warn_color()
    } else if running && (status.network.system() || status.network.tun()) {
        mint()
    } else {
        muted()
    };
    let page_header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(text(title).font_weight(FontWeight::BOLD).text_size(px(22.)))
        .when(current == Page::Settings, |v| {
            v.child(
                view()
                    .w(px(220.))
                    .flex_row()
                    .child(field(inputs.settings_query, "搜索设置")),
            )
        })
        .when(current != Page::Settings, |v| {
            let label = commands::phase_label(&status);
            let badge_text = label.strip_prefix("运行中 · ").unwrap_or(&label);
            v.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(status_badge(badge_text.to_owned(), status_color, true))
                    .when(current == Page::Home, |v| {
                        v.child(compact("编辑卡片", true, move || {
                            inputs.dashboard.set(Some(status.prefs.dashboard))
                        }))
                    }),
            )
        });
    let body_frame = view()
        .flex_1()
        .rounded(px(16.))
        .overflow_hidden()
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            let width = frame.size.width.0 as usize;
            if width > 0 && width != inputs.layout.get_untracked() {
                inputs.layout.set(width);
            }
        })
        .child(if current == Page::Links {
            content
        } else {
            scroll()
                .flex_1()
                .child(
                    view()
                        .gap_4()
                        .pb_3()
                        .when(status.save_failed, |v| {
                            v.child(
                                view()
                                    .px_4()
                                    .py_3()
                                    .rounded(px(12.))
                                    .bg(rgba((danger_color() << 8) | 24))
                                    .border_1()
                                    .border_color(rgb(danger_color()))
                                    .child(
                                        text("保存失败，请检查目录权限")
                                            .text_color(rgb(danger_color())),
                                    ),
                            )
                        })
                        .child(content),
                )
                .into_element()
        });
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
        .p_6()
        .gap_5()
        .child(page_header)
        .child(body_frame);
    view()
        .flex_1()
        .flex_row()
        .bg(rgb(rail()))
        .text_color(rgb(ink()))
        .text_size(px(14.))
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
                            .rounded(px(22.))
                            .border_1()
                            .border_color(rgb(edge()))
                            .px_4()
                            .py_2()
                            .child(
                                text(inputs.toast.get().1)
                                    .text_color(rgb(ink()))
                                    .text_size(px(13.)),
                            ),
                    ),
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
    for (id, label) in PAGES {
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
                        .text_size(px(17.))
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
            .w(px(if small { SIDEBAR_COLLAPSED_WIDTH } else { 200. }))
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
                    .child(divider())
                    .child(nav(Page::Settings, "设置")),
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
                        .text_size(px(17.))
                        .font_weight(FontWeight::BOLD)
                        .flex_1(),
                )
            })
            .child(sidebar_toggle(collapsed));
        view()
            .w(px(if small { SIDEBAR_COLLAPSED_WIDTH } else { 200. }))
            .px_3()
            .py_4()
            .gap_4()
            .bg(rgb(rail()))
            .child(header)
            .child(scroll().flex_1().child(items))
            .child(divider())
            .child(nav(Page::Settings, "设置"))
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
    let running = s.phase == "running";
    let warning = commands::takeover_warning(&s);
    let empty = s.yaml.is_empty();
    let columns = width >= 900 && s.prefs.dashboard.traffic;
    let phase = match s.phase.as_str() {
        "running" => "运行中",
        "starting" => "正在校验配置",
        "idle" if s.library.busy => "正在处理订阅",
        "idle" if empty => "尚未导入订阅",
        "idle" if s.error.is_some() => "已停止",
        "idle" if s.available && !empty => "准备就绪",
        "idle" => "未启动",
        _ => "正在连接后台",
    };
    let hint = if running {
        format!(
            "{}模式   ·   {}",
            match s.mode.as_str() {
                "rule" => "规则",
                "direct" => "直连",
                "global" => "全局",
                other => other,
            },
            s.endpoint
        )
    } else if s.phase == "starting" {
        "正在检查版本、端口和规则".into()
    } else if s.library.busy {
        "订阅处理完成后即可启动。".into()
    } else if empty {
        "无法启动代理，请先导入订阅链接或本地配置文件。".into()
    } else {
        s.prefs.mixed_port.map_or_else(
            || "使用当前订阅的端口".to_string(),
            |p| format!("混合 127.0.0.1:{p}"),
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
                        .child(subtle("代理服务"))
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
                .child(text(phase).text_size(px(26.)).font_weight(FontWeight::BOLD))
                .child(subtle(hint)),
        )
        .when((!columns && width >= 690) || width >= 1260, |v| {
            v.child(
                svg(nsh_core::element::ImageSrc::svg_markup(HORIZON))
                    .w(px(156.))
                    .h(px(84.)),
            )
        })
        .child(
            (if running {
                danger_action("停止", true, || session::send(Message::Run(Action::Stop)))
            } else if empty && s.phase == "idle" {
                task_action("导入订阅", true, s.library.busy, true, move || {
                    navigate(page, Page::Files)
                })
            } else {
                task_action("启动", can_start(&s), s.phase == "starting", true, || {
                    session::send(Message::Run(Action::Start))
                })
            })
            .min_w(px(80.)),
        );
    let mut switches = view().flex_row().flex_wrap().gap_3();
    for (key, label, active) in [
        ("system", "系统代理", s.network.system()),
        ("tun", "TUN 模式", s.network.tun()),
    ] {
        if !cfg!(any(windows, target_os = "macos")) && key == "tun" {
            continue;
        }
        let enabled = commands::can_toggle(&s, active);
        let detail =
            if (key == "tun" && s.tun_authorizing) || (key == "system" && s.proxy_authorizing) {
                "等待授权"
            } else if key == "system" && cfg!(target_os = "macos") {
                if active {
                    warning.unwrap_or("接管已生效")
                } else {
                    "未启用接管"
                }
            } else if active {
                "已开启"
            } else {
                "已关闭"
            };
        switches = switches.child(switch_with_detail(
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
                        .rounded(px(10.))
                        .bg(rgba((danger_color() << 8) | 22))
                        .child(text(e).text_size(px(13.)).text_color(rgb(danger_color()))),
                )
            },
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .justify_between()
                .child(subtle("出站模式"))
                .child(mode_bar(&s.mode, running)),
        )
        .child(switches)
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
            text(if s.recovery {
                "恢复未完成，已暂停网络接管。下次启动时会再次检查。"
            } else if cfg!(target_os = "macos") {
                if warning == Some("接管状态未知") {
                    "无法核实系统代理归属，已保留当前设置。可稍后刷新或关闭接管开关。"
                } else if warning.is_some() {
                    "当前系统代理未由 Clash Lite 接管。关闭接管开关会保留其他程序的设置。"
                } else if s.network.tun() {
                    "TUN 已开启，正在接管路由和 DNS。下次启动时会自动恢复。"
                } else if s.network.system() {
                    "Clash Lite 正在接管网页代理。TUN 首次授权后可直接切换。"
                } else {
                    "首次开启系统代理或 TUN 需管理员授权。之后可直接切换，无需重复验证。"
                }
            } else if !cfg!(windows) && crate::network::supported() {
                "仅接管 GNOME 或 KDE 的 HTTP 和 HTTPS 代理，退出后恢复。"
            } else if !cfg!(windows) {
                "可在应用中手动填写本地代理地址。"
            } else if empty {
                "导入订阅后可开启系统代理或 TUN。"
            } else if !running {
                "开启开关将自动启动代理服务。TUN 需要管理员权限。"
            } else if s.network.tun() {
                "TUN 正在接管路由和 DNS，请避免与其他 VPN 同时使用。"
            } else if s.network.system() {
                "支持系统代理的应用将使用当前端口。"
            } else {
                "系统代理与 TUN 均已关闭，可手动使用上方代理地址。"
            })
            .text_color(rgb(muted()))
            .text_size(px(12.)),
        );
    dashboard::layout(page, inputs, &s, columns, status.into_element())
}
fn system_proxy_detail(proxy: &crate::network::SystemProxy) -> String {
    let mut parts = Vec::new();
    if !proxy.endpoints.is_empty() {
        parts.push(format!("当前系统代理 {}", proxy.endpoints.join("、")));
    }
    if proxy.automatic {
        parts.push("PAC 或自动代理发现已启用".into());
    }
    if proxy.incomplete {
        parts.push("代理地址或端口配置不完整".into());
    }
    if parts.is_empty() {
        "未提供代理地址".into()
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
            "系统代理状态未知",
            "无法读取 macOS 当前生效的系统代理配置。".to_string(),
        ),
        Some(proxy) => match proxy.owner {
            ProxyOwner::None if takeover_on => (
                true,
                warn_color(),
                "系统代理未生效",
                "已开启接管，但 macOS 当前没有生效的系统代理。".to_string(),
            ),
            ProxyOwner::None => (
                false,
                muted(),
                "系统代理未开启",
                "macOS 当前没有生效的系统代理。".to_string(),
            ),
            ProxyOwner::Ours => (
                false,
                accent(),
                "系统代理由 Clash Lite 管理",
                system_proxy_detail(proxy),
            ),
            ProxyOwner::Unknown => (
                true,
                warn_color(),
                "系统代理归属未知",
                format!("{} · 暂时无法核实监听进程归属", system_proxy_detail(proxy)),
            ),
            ProxyOwner::External => (
                true,
                warn_color(),
                "系统代理由外部程序管理",
                system_proxy_detail(proxy),
            ),
        },
    };
    view()
        .p_3()
        .rounded(px(12.))
        .bg(rgb(if warn {
            tone(0x342f25, 0xfff7e5)
        } else {
            control()
        }))
        .border_1()
        .border_color(rgb(if warn {
            tone(0x6a5a2d, 0xf0d79c)
        } else {
            edge()
        }))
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
                        .text_size(px(13.))
                        .text_color(rgb(if warn { warn_color() } else { ink() })),
                )
                .child(
                    text(detail)
                        .text_size(px(12.))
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
    match state {
        Idle => "尚未检查更新".into(),
        Checking => "正在检查更新".into(),
        Empty | Current => "已是当前版本".into(),
        Missing(version) => format!("v{version} 暂无适用于当前平台的安装包"),
        Failed(err) => err.clone(),
        Available(pkg) => format!("可更新到 {}", pkg.version),
        Downloading {
            received, package, ..
        } => {
            format!("正在下载 {}（{received} 字节）", package.version)
        }
        Verifying(_) => "正在校验".into(),
        Ready(pkg) => format!("{} 已下载", pkg.version),
    }
}

fn menu(
    open: Signal<bool>,
    page: Signal<Page>,
    show_panel: impl Fn() + Copy + 'static,
) -> nsh_core::element::desktop::Tray {
    let status = session::status();
    let label = commands::tray_label(&status);
    let running = status.phase == "running";
    let show = move |id: Page| {
        page.set(id);
        show_panel();
    };
    let needs_profile = status.phase == "idle" && status.yaml.is_empty();
    let toggle = move |key: &str| {
        let s = session::status();
        if s.phase == "idle" && s.yaml.is_empty() {
            show(Page::Files);
            return;
        }
        if s.phase == "idle" {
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
        MenuItem::new("仪表板").on_select(move || show(Page::Home)),
        MenuItem::separator(),
        MenuItem::new(label).disabled(true),
        MenuItem::new(if needs_profile {
            "导入订阅"
        } else {
            "启动"
        })
        .disabled(!needs_profile && !can_start(&status))
        .on_select(move || {
            if needs_profile {
                show(Page::Files)
            } else {
                session::send(Message::Run(Action::Start))
            }
        }),
        MenuItem::new("停止")
            .disabled(!running)
            .on_select(|| session::send(Message::Run(Action::Stop))),
        MenuItem::separator(),
        MenuItem::submenu(
            match status.mode.as_str() {
                "rule" => "出站模式 (规则)",
                "global" => "出站模式 (全局)",
                "direct" => "出站模式 (直连)",
                _ => "出站模式",
            },
            [
                MenuItem::new("规则")
                    .checked(running && status.mode == "rule")
                    .disabled(!running)
                    .on_select(|| {
                        session::send(Message::Proxy(crate::proxy::Request::Mode("rule".into())))
                    }),
                MenuItem::new("全局")
                    .checked(running && status.mode == "global")
                    .disabled(!running)
                    .on_select(|| {
                        session::send(Message::Proxy(crate::proxy::Request::Mode("global".into())))
                    }),
                MenuItem::new("直连")
                    .checked(running && status.mode == "direct")
                    .disabled(!running)
                    .on_select(|| {
                        session::send(Message::Proxy(crate::proxy::Request::Mode("direct".into())))
                    }),
            ],
        ),
        profile_menu(&status, move || show(Page::Files)),
        node_menu(&status, move || show(Page::Proxy)),
        MenuItem::separator(),
        MenuItem::new(if needs_profile {
            "系统代理（请先导入订阅）"
        } else if cfg!(target_os = "macos") {
            "系统代理接管"
        } else {
            "系统代理"
        })
        .checked(status.network.system())
        .disabled(!crate::network::supported())
        .on_select(move || toggle("system")),
        MenuItem::new(if needs_profile {
            "TUN 模式（请先导入订阅）"
        } else {
            "TUN 模式"
        })
        .checked(status.network.tun())
        .disabled(status.tun_authorizing || !cfg!(any(windows, target_os = "macos")))
        .on_select(move || toggle("tun")),
        MenuItem::separator(),
        MenuItem::new("轻量模式")
            .checked(!open.get_untracked())
            .on_select(move || {
                if open.get_untracked() {
                    open.set(false);
                } else {
                    show_panel();
                }
            }),
        MenuItem::submenu(
            "打开目录",
            [
                MenuItem::new("数据目录").on_select(|| reveal("data")),
                MenuItem::new("订阅目录").on_select(|| reveal("profiles")),
                MenuItem::new("程序目录").on_select(|| reveal("bin")),
            ],
        ),
        MenuItem::submenu(
            "更多",
            [
                MenuItem::new("连接").on_select(move || show(Page::Links)),
                MenuItem::new("日志").on_select(move || show(Page::Logs)),
                MenuItem::new("设置").on_select(move || show(Page::Settings)),
            ],
        ),
        MenuItem::separator(),
        MenuItem::new("退出").on_select(|| session::send(Message::Quit)),
    ])
}

fn profile_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut items = vec![MenuItem::new("管理订阅").on_select(manage)];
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
    MenuItem::submenu("订阅", items)
}

fn node_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut items = vec![MenuItem::new("管理代理").on_select(manage)];
    if status.phase == "running"
        && let Some(snapshot) = session::groups()
    {
        for group in snapshot
            .groups
            .iter()
            .filter(|g| g.selectable() && (g.name != "GLOBAL" || snapshot.mode == "global"))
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
    MenuItem::submenu("代理", items)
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
        app.wait_for("系统代理由外部程序管理").unwrap();
        app.wait_for("当前系统代理 127.0.0.1:7893").unwrap();
        app.wait_for("系统代理归属未知").unwrap();
        app.wait_for("当前系统代理 127.0.0.1:7894 · 暂时无法核实监听进程归属")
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
        state.phase = "running".into();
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
            app.press("收起导航").unwrap();
            app.wait_for("展开导航").unwrap();
            assert!(!app.shows("Clash Lite"));
            app.press("展开导航").unwrap();
            app.wait_for("Clash Lite").unwrap();
        }
        app.wait_for("编辑文件").unwrap();
        let saved = session::status();
        session::note_status(crate::service::Status {
            phase: "idle".into(),
            available: true,
            ..Default::default()
        });
        app.press("首页").unwrap();
        app.wait_for("无法启动代理，请先导入订阅链接或本地配置文件。")
            .unwrap();
        app.press("导入订阅").unwrap();
        app.wait_for("本地文件").unwrap();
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
        app.press("首页").unwrap();
        app.press("订阅").unwrap();
        app.wait_for("编辑文件").unwrap();
        app.press("编辑文件").unwrap();
        app.wait_for("保存并应用").unwrap();
        app.press("取消").unwrap();
        app.wait_for("编辑文件").unwrap();
        std::fs::remove_file(&path).unwrap();
        app.press("编辑文件").unwrap();
        app.wait_for("无法读写配置，请检查文件路径与权限。")
            .unwrap();
        std::fs::write(&path, "rules:\r\n  - MATCH,DIRECT\r\n").unwrap();
        app.press("编辑文件").unwrap();
        app.wait_for("保存并应用").unwrap();
        app.press("取消").unwrap();
        for (page, expected) in [
            ("首页", "实时流量"),
            ("代理", "测试延迟"),
            ("连接", "暂停刷新"),
            ("规则", "应用与网站分流"),
            ("日志", "清空"),
            ("测试", "网站连通性"),
            ("设置", "本地代理"),
            ("订阅", "编辑文件"),
        ] {
            if page == "首页" || page == "设置" {
                app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                    .unwrap();
            } else if page == "代理" {
                app.set_viewport(nsh_core::Size::new(px(980.), px(650.)))
                    .unwrap();
            }
            app.press(page).unwrap();
            app.wait_for(expected).unwrap();
            if page == "设置" {
                app.wait_for("开机自启").unwrap();
                app.wait_for("断网保护").unwrap();
            }
            if page == "首页" {
                assert!(!app.shows("重启"));
                app.press("编辑卡片").unwrap();
                app.wait_for("自定义首页").unwrap();
                app.wait_for("保存布局").unwrap();
                app.press("取消").unwrap();
                app.wait_for_gone("自定义首页", std::time::Duration::from_secs(2))
                    .unwrap();
                app.wait_for("出站模式").unwrap();
            }
            if page == "连接" {
                app.wait_for("row-0.test").unwrap();
                // macOS can retain row zero as a measurement row in the test tree.
                // At this viewport the compact rows are 54 points tall.
                assert!(!app.shows("row-62.test"));
                app.scroll("text:row-0.test", px(3200.)).unwrap();
                app.wait_for("row-62.test").unwrap();
                app.wait_for_gone("text:row-3.test", std::time::Duration::from_secs(5))
                    .unwrap();
                app.press("下载量").unwrap();
                app.wait_for("row-4999.test").unwrap();
                app.press("暂停刷新").unwrap();
                app.wait_for("继续刷新").unwrap();
                session::note_flows((0, Ok(Vec::new())));
                assert_eq!(session::flows().0.len(), 5000);
                app.press("继续刷新").unwrap();
                app.wait_for("暂停刷新").unwrap();
            }
            if page == "代理" {
                app.press("测试延迟").unwrap();
            }
            if page == "日志" {
                app.press("ERROR").unwrap();
                app.wait_for("暂无匹配记录").unwrap();
                app.press("全部").unwrap();
            }
            if page == "规则" {
                assert!(!app.shows("指定网站节点"));
                let profile = dir.path().join("targets.yaml");
                std::fs::write(&profile,"proxy-groups: [{name: 测试组, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,测试组']\n").unwrap();
                session::note_groups(crate::proxy::read_profile(&profile, true));
                app.press("id:add-route").unwrap();
                app.wait_for("分流设置").unwrap();
                app.wait_for("id:modal-backdrop").unwrap();
                assert!(!app.shows("GitHub"));
                app.press("role:combobox[分流目标]").unwrap();
                app.press("role:option[测试组]").unwrap();
                app.wait_for("测试组").unwrap();
                app.press("关闭").unwrap();
                app.press("指定目标").unwrap();
                app.wait_for("指定规则目标").unwrap();
                app.wait_for("id:modal-backdrop").unwrap();
                app.press("role:combobox[分流目标]").unwrap();
                app.press("role:option[直连 · DIRECT]").unwrap();
                app.wait_for("指定规则目标").unwrap();
                app.press_at("id:modal-backdrop", nsh_core::Point::new(px(5.), px(5.)))
                    .unwrap();
                app.wait_for_gone("指定规则目标", std::time::Duration::from_secs(2))
                    .unwrap();
            }
            if page == "测试" {
                app.wait_for("x.com").unwrap();
                assert!(!app.shows("Wikipedia"));
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        session::bind_commands(tx);
        assert!(rx.try_iter().any(
            |m| matches!(m,Message::Proxy(crate::proxy::Request::Delay(ref g)) if g=="GLOBAL")
        ));
        app.press("编辑文件").unwrap();
        app.wait_for("保存并应用").unwrap();
        app.wait_for("text:2").unwrap();
        app.press("全部折叠").unwrap();
        app.wait_for_gone("text:2", std::time::Duration::from_secs(2))
            .unwrap();
        app.press("全部展开").unwrap();
        app.wait_for("text:2").unwrap();
        app.type_text("id:document-text", "new-").unwrap();
        app.press("全部折叠").unwrap();
        app.press("保存并应用").unwrap();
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
        app.wait_for("后台下载").unwrap();
        app.press("后台下载").unwrap();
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
        app.wait_for("确认").unwrap();
        assert!(!app.shows("后台下载"));
        app.press("取消").unwrap();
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
