use super::*;
use nsh_base::input;
mod activity;
mod library;
mod probes;
pub(super) use activity::{links, logs, rules};
pub(super) use library::{Editor, files};
pub(super) use probes::{Checks, SITES, tests};
#[derive(Clone, Copy)]
pub(super) struct Filter {
    query: Signal<String>,
    tab: Signal<usize>,
    page: Signal<usize>,
}
impl Filter {
    pub(super) fn new() -> Self {
        Self {
            query: signal(String::new()),
            tab: signal(0),
            page: signal(0),
        }
    }
    fn search(self, hint: &'static str) -> impl IntoElement {
        input()
            .value(move || self.query.get())
            .on_change(move |q: &str| {
                self.query.set(q.to_owned());
                self.page.set(0);
            })
            .placeholder(hint)
            .min_w(px(150.))
            .flex_1()
            .bg(rgb(control()))
            .border_1()
            .border_color(rgb(edge()))
            .rounded(px(12.))
            .px_3()
            .py_2()
    }
    fn tabs(self, labels: &[&str]) -> impl IntoElement {
        let mut list = view().flex_row().flex_wrap().gap_2();
        for (k, label) in labels.iter().enumerate() {
            list = list.child(
                action(label, true, move || {
                    self.tab.set(k);
                    self.page.set(0);
                })
                .h(px(32.))
                .rounded(px(12.))
                .px_3()
                .when(k == self.tab.get(), selected_button),
            );
        }
        list
    }
}
pub(super) fn title(t: impl Into<String>) -> impl IntoElement {
    text(t.into())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(16.))
}
pub(super) fn subtle(t: impl Into<String>) -> impl IntoElement {
    text(t.into()).text_color(rgb(muted())).text_size(px(13.))
}
fn warning(t: impl Into<String>) -> impl IntoElement {
    text(t.into()).text_color(rgb(latency(0)))
}
fn empty(page: Signal<Page>, msg: &'static str) -> impl IntoElement {
    let missing = session::status().yaml.is_empty();
    card(
        view()
            .flex_row()
            .gap_3()
            .items_center()
            .child(view().flex_1().child(subtle(msg)))
            .child(action(
                if missing {
                    "导入订阅"
                } else {
                    "返回首页"
                },
                true,
                move || navigate(page, if missing { Page::Files } else { Page::Home }),
            )),
    )
}
pub(super) fn latency(ms: u64) -> u32 {
    match ms {
        1..=99 => tone(0x65d8c1, 0x047760),
        100..=299 => accent(),
        300..=500 => tone(0xffce67, 0x936100),
        _ => tone(0xff958b, 0xb43d38),
    }
}
fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}
mod groups;
pub(super) use groups::proxies;
fn settings_card(body: impl IntoElement) -> impl IntoElement {
    view()
        .bg(rgb(tone(0x282a36, 0xffffff)))
        .rounded(px(10.))
        .p_4()
        .child(body)
}
fn settings_row(enabled: bool) -> nsh_base::ButtonElement {
    let hover = tone(0x353845, 0xeff3f9);
    button()
        .flex_row()
        .items_center()
        .h(px(42.))
        .mx(px(-10.))
        .px(px(10.))
        .rounded(px(8.))
        .disabled(!enabled)
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(rgb(hover)))
                .active(|s| s.opacity(0.8))
        })
        .when(!enabled, |b| b.opacity(0.6))
}
fn setting_switch(
    label: &'static str,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    settings_row(enabled)
        .on_press(press)
        .child(text(label))
        .child(view().flex_1())
        .child(
            view()
                .w(px(40.))
                .p(px(3.))
                .flex_row()
                .rounded(px(12.))
                .bg(rgb(if active {
                    0x1684ed
                } else {
                    tone(0x50525c, 0xb6bbc5)
                }))
                .when(active, |v| v.justify_end())
                .child(
                    view()
                        .w(px(18.))
                        .h(px(18.))
                        .rounded(px(9.))
                        .bg(rgb(0xffffff)),
                ),
        )
}

pub(super) fn settings(i: Inputs) -> impl IntoElement {
    dynamic(move || settings_content(i))
}
fn settings_content(i: Inputs) -> impl IntoElement {
    let s = session::status();
    let port = i.port;

    let query = i.settings_query.get().trim().to_ascii_lowercase();
    let show = |words: &str| words.contains(&query);
    let sys = show("系统设置 系统代理 tun 模式 虚拟网卡 启动时开启系统代理");
    let net = show("本地代理 混合端口 端口占用时顺延 跟随配置 监听");
    let basic = show("基础设置 界面 主题模式 浅色 深色 跟随系统 启动页面");
    let paths = show("目录 数据目录 订阅目录 程序目录");
    let updates = show("版本与更新 自动检查更新 内核 concord clash lite 下载");
    let mut system = view().gap_1().child(title("系统设置"));
    for (key, label, active) in [
        ("tun", "虚拟网卡模式 (TUN)", s.network.tun()),
        ("system", "系统代理", s.network.system()),
    ] {
        system = system.child(setting_switch(
            label,
            active,
            cfg!(windows) && (s.phase == "running" || active),
            move || {
                if let Some(msg) = commands::command(key, &session::status()) {
                    session::send(msg);
                }
            },
        ));
    }
    let system = system.child(setting_switch(
        "启动时开启系统代理",
        s.prefs.startup_proxy,
        cfg!(windows),
        || {
            session::send(Message::Set(Change::StartupProxy(
                !session::status().prefs.startup_proxy,
            )))
        },
    ));
    let saved = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let network = settings_card(
        view()
            .gap_3()
            .child(title("本地代理"))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(text("混合端口"))
                    .child(view().flex_1())
                    .child(view().w(px(115.)).flex_row().child(field(port, "跟随配置"))),
            )
            .child(dynamic(move || {
                view().gap_2().when(port.get() != saved, |v| {
                    v.child(
                        view()
                            .flex_row()
                            .gap_2()
                            .justify_end()
                            .child(action("取消", true, {
                                let original = saved.clone();
                                move || {
                                    port.set(original.clone());
                                    i.port_error.set(false);
                                }
                            }))
                            .child(action("保存端口", true, move || {
                                let raw = port.get_untracked();
                                let raw = raw.trim();
                                let parsed = (raw.len() <= 5
                                    && raw.bytes().all(|c| c.is_ascii_digit()))
                                .then(|| raw.parse().ok())
                                .flatten();
                                let err = !raw.is_empty() && parsed.is_none();
                                i.port_error.set(err);
                                if !err {
                                    session::send(Message::Set(Change::MixedPort(parsed)));
                                }
                            })),
                    )
                    .child(subtle("清空后保存可跟随配置，修改会短暂中断连接。"))
                })
            }))
            .when(i.port_error.get(), |v| {
                v.child(warning("请输入 1 到 65535，或留空跟随配置。"))
            })
            .when(s.phase == "running", |v| {
                v.child(subtle(format!(
                    "正在监听  {}",
                    s.endpoint.replace("127.0.0.1:", "")
                )))
            })
            .child(setting_switch(
                "端口占用时顺延",
                s.prefs.fallback,
                true,
                || {
                    session::send(Message::Set(Change::Fallback(
                        !session::status().prefs.fallback,
                    )))
                },
            )),
    );
    let appearance = settings_card(
        view()
            .gap_3()
            .child(title("基础设置"))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text("启动页面"))
                    .child(view().flex_1())
                    .child(
                        nsh_base::select()
                            .items(
                                PAGES
                                    .iter()
                                    .map(|(_, label)| nsh_base::SelectItem::new(*label, *label))
                                    .collect::<Vec<_>>(),
                            )
                            .value(Some(SharedString::from(
                                PAGES.iter().find(|(id, _)| *id == s.prefs.page).unwrap().1,
                            )))
                            .on_change(|value: &Option<SharedString>| {
                                if let Some((id, _)) = PAGES
                                    .iter()
                                    .find(|(_, name)| value.as_deref() == Some(*name))
                                {
                                    session::send(Message::Set(Change::Open(*id)));
                                }
                            })
                            .w(px(126.)),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .flex_wrap()
                    .child(text("主题模式"))
                    .child(view().flex_1())
                    .child(
                        view()
                            .flex_row()
                            .p(px(3.))
                            .rounded(px(10.))
                            .bg(rgb(tone(0x1c1e27, 0xeef1f6)))
                            .child(theme_button("浅色", Some(false), s.prefs.dark))
                            .child(theme_button("深色", Some(true), s.prefs.dark))
                            .child(theme_button("系统", None, s.prefs.dark)),
                    ),
            ),
    );
    let mut folders = view().gap_1().child(title("目录"));
    for (label, key) in [
        ("数据目录", "data"),
        ("订阅目录", "profiles"),
        ("程序目录", "bin"),
    ] {
        folders = folders.child(
            settings_row(true)
                .on_press(move || reveal(key))
                .child(text(label))
                .child(view().flex_1())
                .child(text("›").text_size(px(21.)).text_color(rgb(muted()))),
        );
    }
    let wide = i.layout.get() >= 800;
    let column = || view().gap_3().when(wide, |v| v.flex_1());
    let left = column()
        .when(sys, |v| v.child(settings_card(system)))
        .when(net, |v| v.child(network));
    let right = column()
        .when(basic, |v| v.child(appearance))
        .when(paths, |v| v.child(settings_card(folders)))
        .when(updates, |v| v.child(settings_card(update_controls())));
    view()
        .gap_3()
        .when(wide, |v| v.flex_row().items_start())
        .when(sys || net, |v| v.child(left))
        .when(basic || paths || updates, |v| v.child(right))
        .when(!(sys || net || basic || paths || updates), |v| {
            v.child(subtle("没有匹配的设置"))
        })
}
fn update_controls() -> impl IntoElement {
    use crate::updater::{Action as Update, State};
    let s = session::status();
    let mut update = view()
        .gap_3()
        .child(title("版本与更新"))
        .child(subtle(format!(
            "Clash Lite {}    ·    Concord {}",
            env!("CARGO_PKG_VERSION"),
            s.version
        )))
        .child(setting_switch(
            "自动检查更新",
            s.prefs.auto_update_check,
            true,
            || {
                session::send(Message::Set(Change::AutoUpdateCheck(
                    !session::status().prefs.auto_update_check,
                )))
            },
        ))
        .when(
            matches!(s.update.as_ref(), State::Available(_) | State::Ready(_)),
            |v| v.child(subtle(update_label(&s.update))),
        );
    update = match s.update.as_ref() {
        State::Available(pkg) => update.child(text(numbered_notes(&pkg.notes))).child(action(
            "下载更新",
            true,
            || session::send(Message::Update(Update::Download)),
        )),
        State::Downloading {
            received,
            speed,
            package,
            ..
        } => {
            let percent = (*received as f32 / package.size.max(1) as f32).clamp(0., 1.);
            update
                .child(
                    view().h(px(6.)).rounded(px(3.)).bg(rgb(edge())).child(
                        view()
                            .w(relative(percent))
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(accent())),
                    ),
                )
                .child(subtle(format!(
                    "{:.1}%   {} / {}    {}/s",
                    percent * 100.,
                    bytes(*received),
                    bytes(package.size),
                    bytes(speed.unwrap_or_default())
                )))
                .child(action("取消下载", true, || {
                    session::send(Message::Update(Update::Cancel))
                }))
        }
        State::Ready(_pkg) => {
            #[cfg(windows)]
            if _pkg.installer {
                update = update.child(action("安装新版", true, || {
                    session::send(Message::Update(Update::Install))
                }));
            }
            update.child(action("打开下载目录", true, || {
                session::send(Message::Update(Update::Open))
            }))
        }
        state => {
            let busy = matches!(state, State::Checking | State::Verifying(_));
            let failed = matches!(state, State::Missing(_) | State::Failed(_));
            let label = match state {
                State::Checking => "检查中…",
                State::Verifying(_) => "校验中…",
                State::Missing(_) | State::Failed(_) => "重新检查",
                _ => "检查更新",
            };
            let status = match state {
                State::Idle | State::Checking => "软件更新",
                State::Verifying(_) => "安装包校验",
                State::Missing(_) | State::Failed(_) => "检查或更新失败",
                _ => "已是最新版本",
            };
            update
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .h(px(42.))
                        .child(text(status))
                        .child(view().flex_1())
                        .child(
                            action(label, !busy, || {
                                session::send(Message::Update(Update::Check))
                            })
                            .w(px(104.))
                            .h(px(34.))
                            .rounded(px(10.)),
                        ),
                )
                .when(failed, |v| v.child(warning(update_label(state))))
        }
    };

    update
}
fn numbered_notes(notes: &str) -> String {
    notes
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
        .map(|(n, s)| {
            let plain = s.trim_start_matches(|c: char| c.is_ascii_digit());
            let label = plain
                .strip_prefix(". ")
                .or_else(|| plain.strip_prefix("、"))
                .unwrap_or(s);
            format!(
                "{}. {}",
                n + 1,
                ["- ", "• ", "* "]
                    .iter()
                    .find_map(|p| label.strip_prefix(p))
                    .unwrap_or(label)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
fn popup(content: impl IntoElement, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    nsh_core::element::modal()
        .on_close(close)
        .close_on_escape(true)
        .child(
            view()
                .flex_1()
                .p_5()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000070))
                .child(
                    view()
                        .w_full()
                        .max_w(px(580.))
                        .max_h(relative(0.92))
                        .bg(rgb(surface()))
                        .text_color(rgb(ink()))
                        .rounded(px(22.))
                        .p_5()
                        .gap_3()
                        .child(scroll().child(content))
                        .child(action("关闭", true, close)),
                ),
        )
}
pub(super) fn update_dialog() -> impl IntoElement {
    popup(update_controls(), || {
        session::send(Message::Update(crate::updater::Action::Dismiss))
    })
}
#[test]
fn release_notes_are_numbered_once() {
    assert_eq!(
        numbered_notes("1. 修复\n\n- 新功能"),
        "1. 修复\n\n2. 新功能"
    );
}
