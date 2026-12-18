use super::*;
use nsh_base::editor::{
    Editor as CodeEditor, EditorApi, EditorCommand, EditorFoldRange, EditorPosition,
    EditorSelection,
};
#[derive(Clone, Copy)]
pub(in crate::ui) struct Editor {
    owner: Owner,
    generation: Signal<u64>,
    crlf: Signal<bool>,
    id: Signal<Option<u64>>,
    name: Signal<String>,
    auto: Signal<bool>,
    interval: Signal<String>,
    request: Signal<u64>,
    revealed: Signal<Option<String>>,
    link: Signal<String>,
    saving: Signal<bool>,
    loading: Signal<bool>,
    hash: Signal<Option<String>>,
    body: Signal<SharedString>,
    json: Signal<bool>,
    cursor: Signal<EditorPosition>,
    confirm: Signal<Option<u64>>,
    notice: Signal<String>,
    links: Signal<bool>,
}
impl Editor {
    pub(in crate::ui) fn new() -> Self {
        Self {
            owner: Owner::current(),
            generation: signal(0),
            crlf: signal(false),
            id: signal(None),
            name: signal(String::new()),
            auto: signal(false),
            interval: signal(String::new()),
            request: signal(0),
            revealed: signal(None),
            link: signal(String::new()),
            saving: signal(false),
            loading: signal(false),
            hash: signal(None),
            body: signal(SharedString::from("")),
            json: signal(false),
            cursor: signal(EditorPosition::default()),
            confirm: signal(None),
            notice: signal(String::new()),
            links: signal(false),
        }
    }
    pub(in crate::ui) fn complete(self, status: &crate::service::Status) {
        if self.saving.get_untracked()
            && !status.library.busy
            && let Some(result) = &status.library.result
        {
            self.saving.set(false);
            match result {
                Ok(_) => self.close(),
                Err(err) => self.notice.set(err.clone()),
            }
        }
    }
    pub(in crate::ui) fn conceal(self) {
        self.request
            .set(self.request.get_untracked().wrapping_add(1));
        self.revealed.set(None);
    }
    fn reveal(self, id: u64, i: Inputs, copy: bool) {
        if !copy && self.revealed.get_untracked().is_some() {
            self.conceal();
            return;
        }
        let generation = self.request.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        session::send(Message::ReadLink(id, tx));
        run_task(self.owner, async move {
            let url = rx.recv().await.ok().flatten();
            if self.request.get_untracked() != generation
                || self.id.get_untracked() != Some(id)
                || !session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            {
                return;
            }
            let Some(url) = url else {
                i.notify("无法读取链接，请检查当前账户权限");
                return;
            };
            if copy {
                let result = nsh_core::element::set_clipboard_text(url).await;
                i.notify(
                    if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                        "复制失败，请重试"
                    } else {
                        "已复制"
                    },
                );
            } else {
                self.revealed.set(Some(url));
                set_timeout(std::time::Duration::from_secs(20), move || {
                    if self.request.get_untracked() == generation {
                        self.conceal();
                    }
                });
            }
        });
    }
    fn close(self) {
        self.conceal();
        self.generation
            .set(self.generation.get_untracked().wrapping_add(1));
        self.saving.set(false);
        self.id.set(None);
        self.link.set(String::new());
        self.hash.set(None);
        self.body.set(SharedString::from(""));
        self.cursor.set(EditorPosition::default());
        self.notice.set(String::new());
        self.confirm.set(None);
        self.loading.set(false);
    }
    fn load(self, id: u64, path: std::path::PathBuf) {
        self.close();
        self.id.set(Some(id));
        self.json.set(
            path.extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("json")),
        );
        self.loading.set(true);
        let token = self.generation.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(crate::subscriptions::read_snapshot(&path).map(|s| {
                let crlf = s.contains("\r\n");
                let hash = crate::subscriptions::file_hash(&s);
                (hash, if crlf { s.replace("\r\n", "\n") } else { s }, crlf)
            }));
        });
        run_task(self.owner, async move {
            let deadline = rx.clone();
            let timeout = set_timeout(std::time::Duration::from_secs(12), move || {
                deadline.close();
            });
            let result = rx
                .recv()
                .await
                .unwrap_or(Err("读取文件超时或中断，请检查路径和权限后重试。"));
            timeout.cancel();
            if self.generation.get_untracked() == token
                && self.id.get_untracked() == Some(id)
                && self.loading.get_untracked()
            {
                self.loading.set(false);
                match result {
                    Ok((hash, raw, crlf)) => {
                        self.crlf.set(crlf);
                        self.body.set(raw.into());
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
fn pick(owner: Owner, replace: Option<(u64, String)>) {
    run_task(owner, async move {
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
pub(in crate::ui) fn age(time: u64) -> String {
    if time == 0 {
        return "尚未更新".into();
    }
    match crate::subscriptions::now().saturating_sub(time) {
        0..60 => "刚刚更新".into(),
        v @ 60..3600 => format!("{} 分钟前更新", v / 60),
        v @ 3600..86400 => format!("{} 小时前更新", v / 3600),
        v => format!("{} 天前更新", v / 86400),
    }
}
// Days since 1970-01-01 to a proleptic Gregorian date, in UTC.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}
pub(in crate::ui) fn usage_line(u: &crate::subscriptions::Usage, now: u64) -> String {
    let mut parts = Vec::new();
    if u.total > 0 {
        parts.push(format!(
            "已用 {} / {}",
            super::bytes(u.used()),
            super::bytes(u.total)
        ));
    } else if u.used() > 0 {
        parts.push(format!("已用 {}", super::bytes(u.used())));
    }
    if let Some(expire) = u.expire {
        let (y, m, d) = civil((expire / 86400) as i64);
        parts.push(if expire <= now {
            format!("已于 {y}-{m:02}-{d:02} 到期")
        } else {
            format!("{y}-{m:02}-{d:02} 到期")
        });
    }
    parts.join("  ·  ")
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
pub(in crate::ui) fn files(i: Inputs) -> impl IntoElement {
    let s = session::status();
    let ready = !s.library.busy && s.phase != Phase::Starting;
    let e = i.files;
    let url = i.url;
    let out = view()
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
                        .child(masked_field(url, "粘贴订阅链接"))
                        .child(dynamic(move || {
                            view().when(!url.get().is_empty(), |v| {
                                v.child(compact("清空", true, move || url.set(String::new())))
                            })
                        }))
                        .child(primary_action("导入", ready, move || {
                            let value = url.get_untracked().trim().to_owned();
                            if value.is_empty() {
                                e.notice.set("请先输入订阅链接".into());
                                return;
                            }
                            e.notice.set(String::new());
                            url.set(String::new());
                            submit(Operation::Import(Source::Remote(value)));
                        }))
                        .child(action("本地文件", ready, move || pick(i.owner, None))),
                )
                .when(!e.notice.get().is_empty(), |v| {
                    v.child(warning(e.notice.get()))
                }),
        ))
        .child(
            view()
                .flex_row()
                .gap_3()
                .items_center()
                .child(title("我的订阅"))
                .child(status_badge(
                    s.library.cards.len().to_string(),
                    muted(),
                    false,
                ))
                .child(view().flex_1())
                .child(feedback()),
        );
    if s.library.cards.is_empty() {
        return out
            .child(card(
                view()
                    .gap_2()
                    .items_center()
                    .child(icon_badge(Page::Files, accent(), ICON_BADGE_SIZE))
                    .child(title("添加第一份配置"))
                    .child(subtle(
                        "导入 Clash 订阅链接或本地 YAML / JSON 文件后自动选中。",
                    )),
            ))
            .child(backup(i, ready));
    }
    let columns = profile_columns(i.layout.get());
    let mut grid = view().gap_3();
    for chunk in s.library.cards.chunks(columns) {
        let mut line = view().flex_row().items_start().gap_3();
        for p in chunk {
            let id = p.id;
            let name = p.name.clone();
            let remote = p.remote;
            let minutes = p.interval;
            let color = accent();
            let mut body = view()
                .gap_3()
                .p_4()
                .rounded(px(CARD_RADIUS))
                .border_1()
                .border_color(rgb(if p.active {
                    tone(0x3a5485, 0xc0d2fa)
                } else {
                    edge()
                }))
                .bg(rgb(if p.active {
                    tone(0x232d42, 0xf2f6ff)
                } else {
                    surface()
                }))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(icon_badge(
                            if remote { Page::Links } else { Page::Files },
                            color,
                            ICON_BADGE_SIZE,
                        ))
                        .child(
                            view()
                                .flex_1()
                                .gap(px(2.))
                                .child(
                                    text(name.clone())
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::BOLD)
                                        .number_of_lines(1),
                                )
                                .child(
                                    text(format!(
                                        "{}  ·  {}",
                                        if remote { "远程" } else { "本地" },
                                        p.origin
                                    ))
                                    .number_of_lines(1)
                                    .text_size(px(12.))
                                    .text_color(rgb(muted())),
                                ),
                        )
                        .when(p.active, |v| {
                            v.child(status_badge("当前".into(), accent(), true))
                        }),
                );
            if e.confirm.get() == Some(id) {
                body = body.child(warning("仅移除订阅及缓存，保留源文件。")).child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action("取消", true, move || e.confirm.set(None)))
                        .child(danger_action("确认移除", ready, move || {
                            e.close();
                            submit(Operation::Remove(id));
                        })),
                );
            } else if e.id.get() == Some(id) && e.hash.get().is_none() && !e.loading.get() {
                body = body.child(view().flex_row().child(field(e.name, "订阅名称")));
                if remote {
                    let visible = e.revealed.get();
                    let icon = |shape: &'static str, copy: bool| {
                        button()
                            .w(px(32.))
                            .h(px(32.))
                            .rounded(px(8.))
                            .items_center()
                            .justify_center()
                            .when(true, interactive)
                            .on_press(move || e.reveal(id, i, copy))
                            .child(
                                svg(nsh_core::element::ImageSrc::svg_markup(shape))
                                    .w(px(18.))
                                    .h(px(18.))
                                    .text_color(rgb(accent())),
                            )
                    };
                    body = body
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(
                                    text(
                                        visible.clone().unwrap_or_else(|| "原链接 ••••••••".into()),
                                    )
                                    .flex_1()
                                    .text_size(px(12.)),
                                )
                                .child(icon(
                                    if visible.is_some() {
                                        include_str!("../../../assets/ui/eye-off.svg")
                                    } else {
                                        include_str!("../../../assets/ui/eye.svg")
                                    },
                                    false,
                                ))
                                .child(icon(include_str!("../../../assets/ui/copy.svg"), true)),
                        )
                        .child(
                            view()
                                .flex_row()
                                .child(masked_field(e.link, "新链接，留空保留原链接")),
                        )
                        .child(view().flex_row().child(switch(
                            "自动更新",
                            e.auto.get(),
                            ready,
                            move || e.auto.set(!e.auto.get_untracked()),
                        )))
                        .when(e.auto.get(), |v| {
                            v.child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(subtle("每"))
                                    .child(field(e.interval, "60"))
                                    .child(subtle("分钟更新")),
                            )
                        });
                } else {
                    body = body.child(action("更换本地文件", ready, move || {
                        pick(i.owner, Some((id, name.clone())))
                    }));
                }
                body = body.child(
                    action("移除", ready, move || e.confirm.set(Some(id)))
                        .text_color(rgb(latency(0))),
                );
                body = body.child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action("取消", true, move || e.close()))
                        .child(primary_action(
                            "保存",
                            ready && !e.loading.get() && !e.saving.get(),
                            move || {
                                let value = if remote && e.auto.get_untracked() {
                                    e.interval.get_untracked()
                                } else {
                                    String::new()
                                };
                                let Ok(minutes) = interval(&value).and_then(|v| {
                                    if remote && e.auto.get_untracked() && v.is_none() {
                                        Err("请填写更新间隔")
                                    } else {
                                        Ok(v)
                                    }
                                }) else {
                                    e.notice.set("更新间隔应为 1 到 10080 分钟".into());
                                    return;
                                };
                                let link = e.link.get_untracked().trim().to_string();
                                e.saving.set(true);
                                submit(Operation::Edit {
                                    id,
                                    name: e.name.get_untracked().trim().to_string(),
                                    interval: minutes,
                                    source: (!link.is_empty()).then_some(Source::Remote(link)),
                                });
                                e.notice.set(String::new());
                            },
                        )),
                );
            } else {
                let mut actions = view().flex_row().flex_wrap().gap_2();
                if let Some(path) = p.local.clone() {
                    actions = actions.child(compact("编辑文件", ready, move || {
                        e.load(id, path.clone())
                    }));
                }
                actions = actions
                    .child(compact("更新", ready, move || {
                        submit(Operation::Update(id))
                    }))
                    .child(compact("管理", ready, move || {
                        e.close();
                        e.name.set(name.clone());
                        e.auto.set(minutes.is_some());
                        e.interval.set(minutes.unwrap_or(60).to_string());
                        e.id.set(Some(id));
                    }))
                    .child(view().flex_1())
                    .when(!p.active, |v| {
                        v.child(
                            compact("切换", ready, move || submit(Operation::Select(id)))
                                .text_color(rgb(accent())),
                        )
                    });
                let usage = p
                    .usage
                    .map(|u| usage_line(&u, crate::subscriptions::now()))
                    .filter(|line| !line.is_empty());
                body = body
                    .when_some(minutes, |v, m| {
                        v.child(
                            text(format!("每 {m} 分钟自动更新"))
                                .text_size(px(12.))
                                .text_color(rgb(accent())),
                        )
                    })
                    .when_some(usage, |v, line| v.child(subtle(line)))
                    .child(
                        view()
                            .flex_row()
                            .justify_between()
                            .child(subtle(
                                p.nodes
                                    .map_or_else(|| "YAML".into(), |n| format!("{n} 个节点")),
                            ))
                            .child(subtle(age(p.updated))),
                    )
                    .child(divider())
                    .child(actions);
            }
            line = line.child(view().flex_1().child(body));
        }
        for _ in chunk.len()..columns {
            line = line.child(view().flex_1());
        }
        grid = grid.child(line);
    }
    out.child(grid)
        .when(e.loading.get() || e.hash.get().is_some(), |v| {
            v.child(document(e, ready))
        })
        .child(backup(i, ready))
}
fn backup(i: Inputs, ready: bool) -> impl IntoElement {
    let links = i.files.links;
    card(
        view()
            .gap_3()
            .child(title("备份与恢复"))
            .child(subtle(
                "备份包含设置、DNS、分流和各订阅的配置内容，配置中的节点密码会一并保存，请妥善保管。链接保护密钥不会导出。恢复时追加到现有订阅，逐份校验，不覆盖已有内容。",
            ))
            .child(setting_switch(
                "包含订阅链接",
                links.get(),
                ready,
                move || links.set(!links.get_untracked()),
            ))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(action("导出备份", ready, move || {
                        let links = links.get_untracked();
                        run_task(i.owner, async move {
                            if let Ok(Some(mut path)) = file_dialog()
                                .title("导出 Clash Lite 备份")
                                .file_name("clash-lite-backup.json")
                                .filter(FileFilter::new("JSON", ["json"]))
                                .save_file()
                                .await
                            {
                                if path.extension().is_none() {
                                    path.set_extension("json");
                                }
                                session::send(Message::Backup { path, links });
                            }
                        });
                    }))
                    .child(action("从备份恢复", ready, move || {
                        run_task(i.owner, async move {
                            if let Ok(Some(path)) = file_dialog()
                                .title("选择 Clash Lite 备份")
                                .filter(FileFilter::new("JSON", ["json"]))
                                .open_file()
                                .await
                            {
                                session::send(Message::Restore(path));
                            }
                        });
                    })),
            ),
    )
}
fn profile_columns(width: usize) -> usize {
    ((width + 12) / 326).max(1)
}
#[test]
fn profile_grid_tracks_content_width() {
    assert_eq!(
        [300, 639, 640, 965, 966].map(profile_columns),
        [1, 1, 2, 2, 3]
    );
}
#[test]
fn usage_and_expiry_text() {
    use crate::subscriptions::Usage;
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(19782), (2024, 2, 29));
    let u = Usage {
        upload: 512 * 1048576,
        download: 512 * 1048576,
        total: 10 * 1073741824,
        expire: Some(1798761600),
    };
    assert_eq!(
        usage_line(&u, 1798761599),
        "已用 1.00 GiB / 10.00 GiB  ·  2027-01-01 到期"
    );
    assert!(usage_line(&u, 1798761600).ends_with("已于 2027-01-01 到期"));
    assert_eq!(usage_line(&Usage::default(), 0), "");
}
#[test]
fn interval_bounds() {
    assert_eq!(interval(" "), Ok(None));
    assert_eq!(interval("60"), Ok(Some(60)));
    assert!(interval("0").is_err());
    assert!(interval("10081").is_err());
}
// YAML allows a sequence to start in the same column as its key.
// When that occurs, rank list entries between the key and nested fields.
// Leave ordinary files to NSH's incremental indentation folding.
fn yaml_folds(body: &str) -> Option<Vec<EditorFoldRange>> {
    let mut stack: Vec<(usize, u32, bool)> = Vec::new();
    let mut ranges = Vec::new();
    let mut extra = false;
    let mut last = 0;
    for (index, line) in body.lines().enumerate() {
        let text = line.trim_start();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let item = text == "-" || text.starts_with("- ");
        let depth = (line.len() - text.len()) * 2 + usize::from(item);
        while let Some(&(level, start, key)) = stack.last() {
            if level < depth && !(level + 1 == depth && item && !key) {
                extra |= item && level + 1 == depth;
                break;
            }
            stack.pop();
            if last > start {
                ranges.push(EditorFoldRange::new(start, last));
            }
        }
        last = index as u32;
        let key = text
            .split_once(" #")
            .map_or(text, |(key, _)| key)
            .trim_end()
            .ends_with(':');
        stack.push((depth, last, key));
    }
    if !extra {
        return None;
    }
    for (_, start, _) in stack {
        if last > start {
            ranges.push(EditorFoldRange::new(start, last));
        }
    }
    ranges.sort_unstable_by_key(|r| r.start_line);
    Some(ranges)
}
#[test]
fn yaml_sequence_folds_end_before_the_next_key() {
    let ranges = yaml_folds(
        "proxies:\n- name: a\n  type: ss\n- name: b\nrules: # routes\n- MATCH,DIRECT\nmode: rule",
    )
    .unwrap();
    assert_eq!(
        ranges
            .iter()
            .map(|r| (r.start_line, r.end_line))
            .collect::<Vec<_>>(),
        [(0, 3), (1, 2), (4, 5)]
    );
    assert!(yaml_folds("rules:\n  - MATCH,DIRECT").is_none());
}
fn line_hint(body: &str, cursor: EditorPosition) -> String {
    let row = cursor.line + 1;
    let mut offset = cursor.column as usize;
    let line = body
        .split('\n')
        .nth(cursor.line as usize)
        .unwrap_or_default();
    let col = line
        .chars()
        .take_while(|ch| {
            if offset < ch.len_utf16() {
                return false;
            }
            offset -= ch.len_utf16();
            true
        })
        .count()
        + 1;
    let hint = if line.contains("PROCESS-NAME") {
        "PROCESS-NAME · 按进程文件名匹配，例如 chrome.exe"
    } else if line.contains("DOMAIN-SUFFIX") {
        "DOMAIN-SUFFIX · 匹配域名及子域名"
    } else if line.contains("MATCH") {
        "MATCH · 匹配其余连接，通常放在规则末尾"
    } else {
        "规则按顺序匹配。DIRECT 直连，REJECT 拒绝，也可填写代理组名。"
    };
    format!("行 {row}   列 {col}     {hint}")
}
#[test]
fn hints_use_utf16_caret() {
    assert!(
        line_hint("中文😀\nMATCH,DIRECT", EditorPosition::new(1, 0))
            .starts_with("行 2   列 1     MATCH")
    );
    assert!(line_hint("😀a", EditorPosition::new(0, 2)).starts_with("行 1   列 2"));
}

fn document(e: Editor, ready: bool) -> impl IntoElement {
    let saving = e.saving.get();
    let loading = e.loading.get();
    let close = move || {
        if !e.saving.get_untracked() {
            e.close()
        }
    };

    let code = component_ref::<CodeEditor>();
    let language = if e.json.get() { "json" } else { "yaml" };
    // NSH adjusts existing folds on each edit. Re-index YAML only after
    // typing pauses, so large rule lists aren't scanned for every key.
    let ranges = signal(None);
    if !loading && language == "yaml" {
        let first = std::cell::Cell::new(true);
        effect(move || {
            let body = e.body.get();
            if first.replace(false) {
                ranges.set(yaml_folds(&body));
            } else {
                set_timeout(std::time::Duration::from_millis(250), move || {
                    ranges.set(yaml_folds(&body))
                });
            }
        });
    }
    let fold = move |command| {
        if let Some(api) = code.api::<EditorApi>() {
            api.run(command);
            api.focus();
        }
    };
    let header = view()
        .flex_row()
        .items_center()
        .gap_3()
        .flex_wrap()
        .child(title("编辑配置"))
        .child(status_badge(language.to_uppercase(), accent(), false))
        .when(!loading, |v| {
            v.child(compact("全部折叠", !saving, move || {
                fold(EditorCommand::FoldAll)
            }))
            .child(compact("全部展开", !saving, move || {
                fold(EditorCommand::UnfoldAll)
            }))
        })
        .child(view().flex_1())
        .child(action("取消", !saving, close))
        .when(!loading, |v| {
            v.child(primary_action(
                if saving {
                    "校验中…"
                } else {
                    "保存并应用"
                },
                ready && !saving,
                move || {
                    if let (Some(id), Some(original)) =
                        (e.id.get_untracked(), e.hash.get_untracked())
                    {
                        let mut text = e.body.get_untracked().to_string();
                        if e.crlf.get_untracked() {
                            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
                        }
                        e.saving.set(true);
                        e.notice.set(String::new());
                        submit(Operation::SaveLocal { id, original, text });
                    }
                },
            ))
        });
    let body = if loading {
        view()
            .flex_1()
            .gap_3()
            .child(header)
            .child(subtle("正在读取文件…"))
    } else {
        view()
            .flex_1()
            .gap_3()
            .child(header)
            .child(
                view()
                    .test_id("document-text")
                    .flex_1()
                    .min_h(px(100.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(edge()))
                    .overflow_hidden()
                    .bg(rgb(control()))
                    .child(
                        nsh_base::editor()
                            .component_ref(&code)
                            .accessibility_label("配置内容")
                            .language(language)
                            .tab_size(2u32)
                            .line_numbers(true)
                            .folding(true)
                            .indent_guides(true)
                            .fold_ranges(move || ranges.get())
                            .auto_focus(true)
                            .read_only(saving)
                            .default_value(e.body.get_untracked())
                            .on_change(move |v: &SharedString| e.body.set(v.clone()))
                            .on_selection_change(move |all: &Vec<EditorSelection>| {
                                if let Some(sel) = all.last() {
                                    e.cursor.set(sel.head);
                                }
                            })
                            .size_full(),
                    ),
            )
            .child(dynamic(move || {
                let cursor = e.cursor.get();
                subtle(e.body.with(|s| line_hint(s, cursor)))
            }))
            .when(!e.notice.get().is_empty(), |v| {
                v.child(warning(e.notice.get()))
            })
    };
    modal_shell(1040., Some(0.90), !saving, close, body)
}
#[cfg(test)]
mod fold_tests {
    use super::*;
    #[component]
    fn JsonDocument() -> impl IntoElement {
        let e = Editor::new();
        e.json.set(true);
        e.body
            .set("{\n  \"rules\": [\n    \"MATCH,DIRECT\"\n  ]\n}".into());
        document(e, true)
    }
    #[test]
    fn json_keeps_original_line_numbers_when_collapsed() {
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(1050.), px(720.)),
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<JsonDocument>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("text:3").unwrap();
        app.press("全部折叠").unwrap();
        app.wait_for_gone("text:3", std::time::Duration::from_secs(2))
            .unwrap();
        app.wait_for("text:5").unwrap();
        app.press("全部展开").unwrap();
        app.wait_for("text:3").unwrap();
    }
}
