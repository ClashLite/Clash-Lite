use super::*;
use nsh_base::input;
mod activity;
mod library;
mod probes;
pub(super) use activity::{links, logs, rules};
pub(super) use library::{Editor, files};
pub(super) use probes::{Checks, tests};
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
                .when(k == self.tab.get(), selected_button),
            );
        }
        list
    }
    fn range(self, len: usize) -> std::ops::Range<usize> {
        let start = self.page.get().min(len.saturating_sub(1) / 24) * 24;
        start..(start + 24).min(len)
    }
    fn pager(self, len: usize) -> impl IntoElement {
        let r = self.range(len);
        let n = r.start / 24;
        view()
            .flex_row()
            .gap_2()
            .items_center()
            .child(subtle(format!("共 {len} 条")))
            .child(view().flex_1())
            .when(len > 24, |v| {
                v.child(action("上一页", n > 0, move || {
                    self.page.set(n.saturating_sub(1))
                }))
                .child(subtle(format!("{} / {}", n + 1, len.div_ceil(24))))
                .child(action("下一页", r.end < len, move || {
                    self.page.set(n + 1)
                }))
            })
    }
}
fn title(t: impl Into<String>) -> impl IntoElement {
    text(t.into())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(16.))
}
fn subtle(t: impl Into<String>) -> impl IntoElement {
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
fn latency(ms: u64) -> u32 {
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
pub(super) fn settings(i: Inputs) -> impl IntoElement {
    use crate::updater::{Action as Update, State};
    let s = session::status();
    let port = i.port;
    let network = card(
        view()
            .gap_3()
            .child(title("本地代理"))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(subtle("127.0.0.1"))
                    .child(field(port, "自动"))
                    .child(action("保存端口", true, move || {
                        let raw = port.get_untracked();
                        let parsed = raw.trim().parse().ok();
                        let err = !raw.trim().is_empty() && parsed.is_none();
                        i.port_error.set(err);
                        if !err {
                            session::send(Message::Set(Change::MixedPort(parsed)));
                        }
                    })),
            )
            .when(i.port_error.get(), |v| {
                v.child(warning("请输入 1 到 65535，或留空跟随配置。"))
            })
            .when(s.phase == "running", |v| {
                v.child(subtle(format!("正在监听  {}", s.endpoint)))
            })
            .child(switch(
                "端口占用时顺延",
                s.prefs.fallback,
                true,
                || {
                    session::send(Message::Set(Change::Fallback(
                        !session::status().prefs.fallback,
                    )))
                },
            ))
            .child(switch(
                "启动时系统代理",
                s.prefs.startup_proxy,
                cfg!(windows),
                || {
                    session::send(Message::Set(Change::StartupProxy(
                        !session::status().prefs.startup_proxy,
                    )))
                },
            )),
    );
    let appearance = card(
        view()
            .gap_3()
            .child(title("界面与目录"))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .flex_wrap()
                    .child(theme_button("跟随系统", None, s.prefs.dark))
                    .child(theme_button("浅色", Some(false), s.prefs.dark))
                    .child(theme_button("深色", Some(true), s.prefs.dark)),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(action("数据目录", true, || reveal("data")))
                    .child(action("订阅目录", true, || reveal("profiles")))
                    .child(action("程序目录", true, || reveal("bin"))),
            ),
    );
    let mut update = view()
        .gap_3()
        .child(title("版本与更新"))
        .child(subtle(format!(
            "Clash Lite {}    ·    Concord {}",
            env!("CARGO_PKG_VERSION"),
            s.version
        )))
        .child(switch(
            "自动检查更新",
            s.prefs.auto_update_check,
            true,
            || {
                session::send(Message::Set(Change::AutoUpdateCheck(
                    !session::status().prefs.auto_update_check,
                )))
            },
        ))
        .child(subtle(update_label(&s.update)));
    update = match s.update.as_ref() {
        State::Available(pkg) => {
            update
                .child(text(pkg.notes.clone()))
                .child(action("下载更新", true, || {
                    session::send(Message::Update(Update::Download))
                }))
        }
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
        State::Checking | State::Verifying(_) => update,
        _ => update.child(action("检查更新", true, || {
            session::send(Message::Update(Update::Check))
        })),
    };
    view()
        .flex_row()
        .flex_wrap()
        .gap_4()
        .child(
            view()
                .flex_1()
                .min_w(px(340.))
                .gap_4()
                .child(network)
                .child(appearance),
        )
        .child(view().flex_1().min_w(px(340.)).child(card(update)))
}
