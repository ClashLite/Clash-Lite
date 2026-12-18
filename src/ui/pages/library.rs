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
    restore: Signal<Option<std::path::PathBuf>>,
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
            restore: signal(None),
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
                i.notify(t().files.link_unreadable);
                return;
            };
            if copy {
                let result = nsh_core::element::set_clipboard_text(url).await;
                i.notify(
                    if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                        t().files.copy_failed
                    } else {
                        t().files.copied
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
            let result = rx.recv().await.unwrap_or(Err(t().files.read_timeout));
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
        if let Ok(Some(path)) = file_dialog().title(t().files.pick_title).open_file().await {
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
    let f = &t().files;
    if time == 0 {
        return f.never_updated.into();
    }
    match crate::subscriptions::now().saturating_sub(time) {
        0..60 => f.just_updated.into(),
        v @ 60..3600 => f.minutes_ago(v / 60),
        v @ 3600..86400 => f.hours_ago(v / 3600),
        v => f.days_ago(v / 86400),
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
    let f = &t().files;
    let mut parts = Vec::new();
    if u.total > 0 {
        parts.push(f.usage(super::bytes(u.used()), super::bytes(u.total)));
    } else if u.used() > 0 {
        parts.push(f.used(super::bytes(u.used())));
    }
    if let Some(expire) = u.expire {
        let (y, m, d) = civil((expire / 86400) as i64);
        let date = format!("{y}-{m:02}-{d:02}");
        parts.push(if expire <= now {
            f.expired(date)
        } else {
            f.expires(date)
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
        .ok_or(t().subscription.interval_range)
}
pub(super) fn feedback() -> impl IntoElement {
    let s = session::status();
    let mut v = view();
    if s.library.busy {
        return v.child(subtle(crate::i18n::t().files.applying));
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
    let f = &t().files;
    let out = view()
        .gap_4()
        .child(toolbar(
            view()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(240.))
                                .flex_row()
                                .child(masked_field(url, f.paste_link)),
                        )
                        .child(dynamic(move || {
                            view().when(!url.get().is_empty(), |v| {
                                v.child(compact(t().common.clear, true, move || {
                                    url.set(String::new())
                                }))
                            })
                        }))
                        .child(primary_action(f.import, ready, move || {
                            let value = url.get_untracked().trim().to_owned();
                            if value.is_empty() {
                                e.notice.set(f.link_required.into());
                                return;
                            }
                            e.notice.set(String::new());
                            url.set(String::new());
                            submit(Operation::Import(Source::Remote(value)));
                        }))
                        .child(action(f.local_file, ready, move || pick(i.owner, None))),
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
                .child(title(f.mine))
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
                    .child(title(f.first))
                    .child(subtle(f.first_hint)),
            ))
            .child(view().pt_4().child(backup(i, ready)));
    }
    let columns = profile_columns(i.layout.get());
    let mut grid = view().gap_3();
    for chunk in s.library.cards.chunks(columns) {
        // Rows share a height so actions line up, except while a card in the row is expanded for editing.
        let editing = chunk
            .iter()
            .any(|p| e.id.get() == Some(p.id) || e.confirm.get() == Some(p.id));
        let mut line = view().flex_row().gap_3().when(editing, |v| v.items_start());
        for p in chunk {
            let id = p.id;
            let name = p.name.clone();
            let remote = p.remote;
            let minutes = p.interval;
            let color = accent();
            let mut body = view()
                .flex_1()
                .gap_3()
                .p_4()
                .rounded(px(CARD_RADIUS))
                .border_1()
                .border_color(rgb(if p.active { selected_edge() } else { edge() }))
                .bg(rgb(if p.active { selected_fill() } else { surface() }))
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
                                        .text_size(px(TEXT_ITEM))
                                        .font_weight(FontWeight::BOLD)
                                        .number_of_lines(1),
                                )
                                .child(
                                    text(format!(
                                        "{}  ·  {}",
                                        if remote { f.remote } else { f.local },
                                        p.origin
                                    ))
                                    .number_of_lines(1)
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(rgb(muted())),
                                ),
                        )
                        .when(p.active, |v| {
                            v.child(status_badge(f.current.into(), accent(), true))
                        }),
                );
            if e.confirm.get() == Some(id) {
                body = body.child(warning(f.remove_hint)).child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action(t().common.cancel, true, move || e.confirm.set(None)))
                        .child(danger_action(f.confirm_remove, ready, move || {
                            e.close();
                            submit(Operation::Remove(id));
                        })),
                );
            } else if e.id.get() == Some(id) && e.hash.get().is_none() && !e.loading.get() {
                body = body.child(view().flex_row().child(field(e.name, f.name)));
                if remote {
                    let visible = e.revealed.get();
                    let icon = |shape: &'static str, copy: bool| {
                        button()
                            .w(px(32.))
                            .h(px(32.))
                            .rounded(px(CHIP_RADIUS))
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
                                    text(visible.clone().unwrap_or_else(|| f.hidden_link.into()))
                                        .flex_1()
                                        .text_size(px(TEXT_CAPTION)),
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
                        .child(view().flex_row().child(masked_field(e.link, f.new_link)))
                        .child(view().flex_row().child(switch(
                            f.auto_update,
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
                                    .child(subtle(f.every))
                                    .child(field(e.interval, "60"))
                                    .child(subtle(f.minutes_update)),
                            )
                        });
                } else {
                    body = body.child(action(f.replace_file, ready, move || {
                        pick(i.owner, Some((id, name.clone())))
                    }));
                }
                body = body.child(
                    action(t().common.remove, ready, move || e.confirm.set(Some(id)))
                        .text_color(rgb(latency(0))),
                );
                body = body.child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action(t().common.cancel, true, move || e.close()))
                        .child(primary_action(
                            t().common.save,
                            ready && !e.loading.get() && !e.saving.get(),
                            move || {
                                let value = if remote && e.auto.get_untracked() {
                                    e.interval.get_untracked()
                                } else {
                                    String::new()
                                };
                                let Some(minutes) = interval(&value)
                                    .ok()
                                    .filter(|v| !(remote && e.auto.get_untracked() && v.is_none()))
                                else {
                                    e.notice.set(t().subscription.interval_range.into());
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
                    actions = actions.child(compact(f.edit_file, ready, move || {
                        e.load(id, path.clone())
                    }));
                }
                actions = actions
                    .child(compact(t().common.update, ready, move || {
                        submit(Operation::Update(id))
                    }))
                    .child(compact(t().common.manage, ready, move || {
                        e.close();
                        e.name.set(name.clone());
                        e.auto.set(minutes.is_some());
                        e.interval.set(minutes.unwrap_or(60).to_string());
                        e.id.set(Some(id));
                    }))
                    .child(view().flex_1())
                    .when(!p.active, |v| {
                        v.child(
                            compact(t().common.switch, ready, move || {
                                submit(Operation::Select(id))
                            })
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
                            text(f.auto_every(m))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(rgb(accent())),
                        )
                    })
                    .when_some(usage, |v, line| v.child(subtle(line)))
                    .child(
                        view()
                            .flex_row()
                            .justify_between()
                            .child(subtle(
                                p.nodes.map_or_else(|| "YAML".into(), |n| f.nodes(n)),
                            ))
                            .child(subtle(age(p.updated))),
                    )
                    .child(view().flex_1())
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
        .child(view().pt_4().child(backup(i, ready)))
}
fn backup(i: Inputs, ready: bool) -> impl IntoElement {
    let links = i.files.links;
    let restore = i.files.restore;
    let b = &t().files.backup;
    card(
        view()
            .gap_3()
            .child(title(b.title))
            .child(subtle(b.hint))
            .child(setting_switch(b.links, links.get(), ready, move || {
                links.set(!links.get_untracked())
            }))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(action(b.export, ready, move || {
                        let links = links.get_untracked();
                        run_task(i.owner, async move {
                            if let Ok(Some(mut path)) = file_dialog()
                                .title(b.export_title)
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
                    .child(action(b.restore, ready, move || {
                        run_task(i.owner, async move {
                            if let Ok(Some(path)) = file_dialog()
                                .title(b.restore_title)
                                .filter(FileFilter::new("JSON", ["json"]))
                                .open_file()
                                .await
                            {
                                restore.set(Some(path));
                            }
                        });
                    })),
            )
            .when_some(restore.get(), |v, path| {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                v.child(
                    text(b.restore_confirm(name))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(rgb(warn_color())),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action(t().common.cancel, true, move || restore.set(None)))
                        .child(danger_action(b.restore_apply, ready, move || {
                            restore.set(None);
                            session::send(Message::Restore(path.clone()));
                        })),
                )
            }),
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
    let f = &t().files;
    assert_eq!(
        usage_line(&u, 1798761599),
        format!(
            "{}  ·  {}",
            f.usage("1.00 GiB", "10.00 GiB"),
            f.expires("2027-01-01")
        )
    );
    assert!(usage_line(&u, 1798761600).ends_with(&f.expired("2027-01-01")));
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
    let ed = &t().files.editor;
    let hint = if line.contains("PROCESS-NAME") {
        ed.process_name
    } else if line.contains("DOMAIN-SUFFIX") {
        ed.domain_suffix
    } else if line.contains("MATCH") {
        ed.match_rule
    } else {
        ed.general
    };
    ed.position(row, col, hint)
}
#[test]
fn hints_use_utf16_caret() {
    let ed = &t().files.editor;
    assert_eq!(
        line_hint("中文😀\nMATCH,DIRECT", EditorPosition::new(1, 0)),
        ed.position(2, 1, ed.match_rule)
    );
    assert_eq!(
        line_hint("😀a", EditorPosition::new(0, 2)),
        ed.position(1, 2, ed.general)
    );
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
    let ed = &t().files.editor;
    let header = view()
        .flex_row()
        .items_center()
        .gap_3()
        .flex_wrap()
        .child(title(ed.title))
        .child(status_badge(language.to_uppercase(), accent(), false))
        .when(!loading, |v| {
            v.child(compact(ed.fold_all, !saving, move || {
                fold(EditorCommand::FoldAll)
            }))
            .child(compact(ed.unfold_all, !saving, move || {
                fold(EditorCommand::UnfoldAll)
            }))
        })
        .child(view().flex_1())
        .child(action(t().common.cancel, !saving, close))
        .when(!loading, |v| {
            v.child(primary_action(
                if saving { ed.checking } else { ed.save },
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
            .child(subtle(ed.reading))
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
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(edge()))
                    .overflow_hidden()
                    .bg(rgb(control()))
                    .child(
                        nsh_base::editor()
                            .component_ref(&code)
                            .accessibility_label(ed.content)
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
        app.press(t().files.editor.fold_all).unwrap();
        app.wait_for_gone("text:3", std::time::Duration::from_secs(2))
            .unwrap();
        app.wait_for("text:5").unwrap();
        app.press(t().files.editor.unfold_all).unwrap();
        app.wait_for("text:3").unwrap();
    }
}
