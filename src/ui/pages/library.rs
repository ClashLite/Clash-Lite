use super::*;
#[derive(Clone, Copy)]
pub(in crate::ui) struct Editor {
    id: Signal<Option<u64>>,
    name: Signal<String>,
    interval: Signal<String>,
    link: Signal<String>,
    saving: Signal<bool>,
    loading: Signal<bool>,
    hash: Signal<Option<String>>,
    body: Signal<String>,
    confirm: Signal<Option<u64>>,
    notice: Signal<String>,
}
impl Editor {
    pub(in crate::ui) fn new() -> Self {
        Self {
            id: signal(None),
            name: signal(String::new()),
            interval: signal(String::new()),
            link: signal(String::new()),
            saving: signal(false),
            loading: signal(false),
            hash: signal(None),
            body: signal(String::new()),
            confirm: signal(None),
            notice: signal(String::new()),
        }
    }
    pub(in crate::ui) fn complete(self, status: &crate::service::Status) {
        if self.saving.get_untracked()
            && !status.library.busy
            && let Some(result) = &status.library.result
        {
            self.saving.set(false);
            if result.is_ok() {
                self.close();
            }
        }
    }
    fn close(self) {
        self.saving.set(false);
        self.id.set(None);
        self.link.set(String::new());
        self.hash.set(None);
        self.body.set(String::new());
        self.notice.set(String::new());
        self.confirm.set(None);
        self.loading.set(false);
    }
    fn load(self, id: u64, path: std::path::PathBuf) {
        self.close();
        self.id.set(Some(id));
        self.loading.set(true);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(
                crate::subscriptions::read_snapshot(&path)
                    .map(|s| (crate::subscriptions::file_hash(&s), s)),
            );
        });
        spawn(async move {
            let result = rx.recv().await.unwrap_or(Err("读取中断"));
            if self.id.get_untracked() == Some(id) && self.loading.get_untracked() {
                self.loading.set(false);
                match result {
                    Ok((hash, raw)) => {
                        self.body.set(raw);
                        self.hash.set(Some(hash));
                    }
                    Err(e) => {
                        self.close();
                        self.notice.set(e.into());
                    }
                }
            }
        });
    }
}
fn submit(op: Operation) {
    session::send(Message::Subscription(op));
}
fn pick(replace: Option<(u64, String)>) {
    spawn(async move {
        if let Ok(Some(path)) = file_dialog()
            .title("选择 YAML / JSON 配置")
            .open_file()
            .await
        {
            let source = Source::Local(path);
            submit(match replace {
                Some((id, name)) => Operation::Edit {
                    id,
                    name,
                    source: Some(source),
                    interval: None,
                },
                None => Operation::Import(source),
            });
        }
    });
}
fn interval(s: &str) -> Result<Option<u32>, &'static str> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    s.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=10080).contains(n))
        .map(Some)
        .ok_or("请输入 1 到 10080 分钟，留空关闭定时更新。")
}
pub(super) fn feedback() -> impl IntoElement {
    let s = session::status();
    let mut v = view();
    if s.library.busy {
        return v.child(subtle("正在校验并应用配置…"));
    }
    if let Some(r) = s.library.result {
        v = match r {
            Ok(t) => v.child(subtle(t)),
            Err(e) => v.child(warning(e)),
        };
    }
    v
}
fn masked(value: Signal<String>, hint: &'static str) -> impl IntoElement {
    input()
        .masked(true)
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(hint)
        .flex_1()
        .min_w(px(180.))
        .rounded(px(12.))
        .bg(rgb(control()))
        .border_1()
        .border_color(rgb(edge()))
        .px_3()
        .py_2()
}
pub(in crate::ui) fn files(i: Inputs) -> impl IntoElement {
    let s = session::status();
    let ready = !s.library.busy;
    let e = i.files;
    let url = i.url;
    let mut out = view()
        .gap_4()
        .child(card(
            view()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(masked(url, "粘贴订阅链接"))
                        .child(action("清空", true, move || url.set(String::new())))
                        .child(action("导入链接", ready, move || {
                            let value = url.get_untracked().trim().to_owned();
                            if value.is_empty() {
                                e.notice.set("请先输入订阅链接".into());
                                return;
                            }
                            e.notice.set(String::new());
                            submit(Operation::Import(Source::Remote(value)));
                        }))
                        .child(action("本地文件", ready, || pick(None))),
                )
                .child(feedback())
                .when(!e.notice.get().is_empty(), |v| {
                    v.child(warning(e.notice.get()))
                }),
        ))
        .child(title(format!("我的订阅   {}", s.library.cards.len())));
    if s.library.cards.is_empty() {
        return out.child(card(subtle(
            "支持 Clash YAML 和 JSON 配置。每个文件或远程链接对应一份订阅。",
        )));
    }
    let mut grid = view().flex_row().flex_wrap().gap_3();
    for p in &s.library.cards {
        let id = p.id;
        let name = p.name.clone();
        let remote = p.remote;
        let minutes = p.interval;
        let detail = format!(
            "{}   ·   {}{}",
            if remote { "远程" } else { "本地" },
            p.nodes
                .map_or("节点数未知".into(), |n| format!("{n} 个节点")),
            minutes
                .map(|v| format!("   ·   每 {v} 分钟"))
                .unwrap_or_default()
        );
        let mut actions = view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(action(
                if p.active { "使用中" } else { "切换" },
                ready && !p.active,
                move || submit(Operation::Select(id)),
            ))
            .child(action(
                if remote { "更新" } else { "重新加载" },
                ready,
                move || submit(Operation::Update(id)),
            ))
            .child(action("编辑", ready, move || {
                e.close();
                e.name.set(name.clone());
                e.interval
                    .set(minutes.map(|v| v.to_string()).unwrap_or_default());
                e.id.set(Some(id));
            }));
        if let Some(path) = p.local.clone() {
            let label = p.name.clone();
            actions = actions
                .child(action("编辑文件", ready, move || {
                    e.load(id, path.clone())
                }))
                .child(action("更换文件", ready, move || {
                    pick(Some((id, label.clone())))
                }));
        }
        actions = actions.child(action("移除", ready, move || e.confirm.set(Some(id))));
        let mut body = view()
            .gap_3()
            .child(title(format!(
                "{}{}",
                if p.active { "✓  " } else { "" },
                p.name
            )))
            .child(subtle(detail))
            .child(actions);
        if e.confirm.get() == Some(id) {
            body = body.child(warning("确认从列表移除这份订阅？")).child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(action("取消", true, move || e.confirm.set(None)))
                    .child(action("确认移除", ready, move || {
                        e.close();
                        submit(Operation::Remove(id));
                    })),
            );
        }
        if e.id.get() == Some(id) {
            let file = e.hash.get().is_some();
            if e.loading.get() {
                body = body.child(subtle("正在读取文件…"));
            } else if file {
                body = body
                    .child(
                        input()
                            .multiline(true)
                            .value(move || e.body.get())
                            .on_change(move |v: &str| e.body.set(v.to_owned()))
                            .h(px(300.))
                            .bg(rgb(control()))
                            .p_3()
                            .rounded(px(10.)),
                    )
                    .child(subtle("保存将校验配置并写回本地文件。"));
            } else {
                body = body.child(view().flex_row().child(field(e.name, "订阅名称")));
                if remote {
                    body = body
                        .child(
                            view()
                                .flex_row()
                                .child(masked(e.link, "新链接，留空保留原链接")),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(subtle("自动更新（分钟）"))
                                .child(field(e.interval, "留空关闭")),
                        );
                }
            }
            body = body.child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(action("关闭", true, move || e.close()))
                    .child(action(
                        if file { "保存文件" } else { "保存" },
                        ready && !e.loading.get() && !e.saving.get(),
                        move || {
                            if let Some(original) = e.hash.get_untracked() {
                                e.saving.set(true);
                                submit(Operation::SaveLocal {
                                    id,
                                    original,
                                    text: e.body.get_untracked(),
                                });
                            } else {
                                let Ok(minutes) = interval(&e.interval.get_untracked()) else {
                                    e.notice.set("更新间隔应为 1 到 10080 分钟".into());
                                    return;
                                };
                                let link = e.link.get_untracked().trim().to_string();
                                submit(Operation::Edit {
                                    id,
                                    name: e.name.get_untracked().trim().to_string(),
                                    interval: minutes,
                                    source: (!link.is_empty()).then_some(Source::Remote(link)),
                                });
                            }
                            e.notice.set(String::new());
                        },
                    )),
            );
            out = out.child(card(body));
        } else {
            grid = grid.child(view().flex_1().min_w(px(320.)).child(card(body)));
        }
    }
    out.child(grid)
}
#[test]
fn interval_bounds() {
    assert_eq!(interval(" "), Ok(None));
    assert_eq!(interval("60"), Ok(Some(60)));
    assert!(interval("0").is_err());
    assert!(interval("10081").is_err());
}
