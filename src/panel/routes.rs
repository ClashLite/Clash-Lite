use super::*;
use crate::{proxy::Request, subscriptions::Operation};
use gpui::{ElementInputHandler, EntityInputHandler, FocusHandle, Pixels, Point, UTF16Selection};
use std::ops::Range;
use subscriptions::button;

#[derive(Default)]
pub(super) struct Routing {
    pub(super) rules: Vec<crate::routing::Rule>,
    filter: usize,
    menu: bool,
    anchor: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    apps: Vec<apps::Application>,
    loading: bool,
    query: Vec<u16>,
    marked: Option<Range<usize>>,
    selection: Range<usize>,
    focus: Option<FocusHandle>,
    pub(super) selected: Option<Selection>,
    limit: usize,
}
impl Routing {
    pub(super) fn text(&self) -> String {
        String::from_utf16_lossy(&self.query)
    }
    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        mark: bool,
        selection: Option<Range<usize>>,
    ) {
        let range = range
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        if range.start > range.end || range.end > self.query.len() {
            return;
        }
        let insert: Vec<_> = text
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect::<String>()
            .encode_utf16()
            .collect();
        let start = range.start;
        let end = start + insert.len();
        self.query.splice(range, insert);
        self.marked = mark.then_some(start..end);
        self.selection = selection.map_or(end..end, |r| {
            start + r.start.min(end - start)..start + r.end.min(end - start)
        });
        self.limit = 8;
    }
    fn clear(&mut self) {
        self.replace(Some(0..self.query.len()), "", false, None);
        self.selected = None;
    }
}
impl EntityInputHandler for Dashboard {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.routing.query.get(r.clone())?;
        *adjusted = Some(r);
        Some(String::from_utf16_lossy(text))
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.routing.selection.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.routing.marked.clone()
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.routing.marked = None;
        cx.notify()
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.routing.replace(r, text, false, None);
        self.changed(w, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.routing.replace(r, text, true, selection);
        self.changed(w, cx)
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(b)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.routing.selection.end)
    }
}

#[derive(Clone)]
pub(super) enum Selection {
    Site(String),
    App(String),
    Rule(crate::routing::Rule),
}
fn apply(id: u64, selection: Selection, target: Option<String>) {
    send(Message::Subscription(match selection {
        Selection::Site(host) => Operation::Site { id, host, target },
        Selection::App(process) => Operation::Route {
            id,
            process,
            target,
        },
        Selection::Rule(rule) => Operation::Retarget { id, rule, target },
    }))
}
impl Dashboard {
    fn changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == Links {
            self.links.search(self.routing.text());
        }
        if let Some(f) = &self.routing.focus {
            w.notify_text_input_changed(f)
        }
        cx.notify()
    }
    pub(super) fn scan(&mut self, cx: &mut Context<Self>) {
        if self.routing.loading {
            return;
        }
        self.routing.loading = true;
        self.routing.limit = 8;
        let task = cx.background_executor().spawn(async { apps::discover() });
        cx.spawn(async move |this, cx| {
            let apps = task.await;
            let _ = this.update(cx, |this, cx| {
                this.routing.loading = false;
                if this.page == Rules {
                    #[cfg(windows)]
                    this.app_icons.clear();
                    this.routing.apps = apps;
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn app_search(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let f = self
            .routing
            .focus
            .clone()
            .unwrap_or_else(|| cx.focus_handle());
        let handle = f.clone();
        let entity = cx.entity();
        let active = self.routing.focus.is_some();
        let input = self.routing.text();
        row()
            .id("app-query")
            .relative()
            .h(px(40.))
            .px_3()
            .flex_1()
            .min_w_0()
            .rounded(px(15.))
            .cursor_text()
            .border_1()
            .border_color(if active { rgb(t.blue) } else { rgba(t.edge) })
            .bg(rgba(if t.dark { 0x10101488 } else { 0xffffffbb }))
            .track_focus(&f)
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, cx| {
                        w.handle_input(&handle, ElementInputHandler::new(b, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(style::field_text(
                t,
                input,
                if self.page == Links {
                    "搜索进程、域名或 IP"
                } else {
                    "搜索规则或输入网站域名"
                },
                active,
                !self.routing.selection.is_empty(),
            ))
            .when(!self.routing.query.is_empty(), |v| {
                v.child(
                    t.small()
                        .id("clear-query")
                        .cursor_pointer()
                        .child("清空")
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.routing.clear();
                            this.changed(w, cx)
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                this.routing.focus = Some(f.clone());
                f.focus(w, cx);
                cx.notify()
            }))
            .on_mouse_down_out(cx.listener(|this, _, w, cx| {
                if this.routing.focus.take().is_some() {
                    w.blur(cx);
                    cx.notify()
                }
            }))
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, w, cx| {
                let r = &mut this.routing;
                if r.marked.is_some() {
                    return;
                }
                let k = &e.keystroke;
                let ctrl = k.modifiers.control || k.modifiers.platform;
                match k.key.as_str() {
                    "a" if ctrl => r.selection = 0..r.query.len(),
                    "v" if ctrl => {
                        if let Some(s) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            r.replace(None, s.trim(), false, None)
                        }
                    }
                    "escape" => r.clear(),
                    "backspace" | "delete" => {
                        if r.selection.is_empty() {
                            let end = r.selection.end;
                            let step = if end > 1 && (0xdc00..=0xdfff).contains(&r.query[end - 1]) {
                                2
                            } else {
                                1
                            };
                            r.selection = end.saturating_sub(step)..end
                        }
                        r.replace(None, "", false, None)
                    }
                    _ => return,
                }
                cx.stop_propagation();
                this.changed(w, cx)
            }))
    }
    pub(super) fn routes(&self, t: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let page = col().gap_3().pb_6();
        let Some(card) = self.state.library.cards.iter().find(|p| p.active) else {
            return page.child(
                t.card()
                    .child(title(16.).child("应用分流"))
                    .child(t.small().child("请先在订阅页添加配置。")),
            );
        };

        let lib = &self.state.library;
        let enabled = !lib.busy && self.state.phase != "starting";
        let running = self.state.phase == "running";
        let mode = if running {
            &self.state.mode
        } else {
            &self.proxies.data.mode
        };
        let r = &self.routing;
        let mut head = t.card().p_4().gap_3().child(
            row()
                .justify_between()
                .child(title(16.).child("应用与网站分流"))
                .child(t.small().truncate().child(format!(
                    "{}   ·   自定义 {}   /   订阅 {}",
                    card.name,
                    card.routes.sites.len() + card.routes.apps.len() + card.routes.overrides.len(),
                    r.rules.len()
                ))),
        );
        if !mode.is_empty() && mode != "rule" {
            let warning = row().child(t.small().text_color(rgb(t.warn)).child("仅规则模式下生效"));
            head = head.child(warning.when(running, |v| {
                v.child(button(t, "切换到规则模式", true).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.proxies.request(Request::Mode("rule".into()));
                        cx.notify()
                    },
                )))
            }));
        }
        if let Some(error) = &self.proxies.error {
            head = head.child(t.small().text_color(rgb(t.warn)).child(error.clone()));
        }
        if lib.busy {
            head = head.child(t.small().child("正在校验并应用…"));
        } else if let Some(result) = &lib.result {
            let (color, text) = match result {
                Ok(s) => (t.mint, s),
                Err(s) => (t.warn, s),
            };
            head = head.child(t.small().text_color(rgb(color)).child(text.clone()));
        }
        let query = r.text().trim().to_lowercase();
        let filters = ["全部", "订阅已有", "未设置", "自定义"];
        let mut list = head.child(
            row()
                .flex_wrap()
                .child(self.app_search(t, cx))
                .child(
                    div()
                        .child(
                            t.control()
                                .id("filter")
                                .h(px(36.))
                                .cursor_pointer()
                                .child(filters[r.filter])
                                .child("▾")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.routing.menu = !this.routing.menu;
                                    cx.notify()
                                })),
                        )
                        .on_children_prepainted({
                            let anchor = r.anchor.clone();
                            move |items, _, _| {
                                if let Some(b) = items.first() {
                                    anchor.set(*b)
                                }
                            }
                        })
                        .when(r.menu, |v| {
                            use gpui::{Anchor, anchored, deferred, point};
                            let bounds = r.anchor.get();
                            let menu = col()
                                .id("rule-filter-menu")
                                .occlude()
                                .w(px(142.))
                                .p_1()
                                .rounded(px(14.))
                                .shadow_lg()
                                .border_1()
                                .border_color(rgba(t.edge))
                                .bg(rgb(if t.dark { 0x24252b } else { 0xffffff }))
                                .on_mouse_down_out(cx.listener(
                                    move |this, e: &gpui::MouseDownEvent, _, cx| {
                                        if !bounds.contains(&e.position) {
                                            this.routing.menu = false;
                                            cx.notify()
                                        }
                                    },
                                ))
                                .children(filters.into_iter().enumerate().map(|(i, label)| {
                                    row()
                                        .id(("filter-item", i))
                                        .h(px(34.))
                                        .rounded(px(10.))
                                        .px_3()
                                        .cursor_pointer()
                                        .hover(|v| v.bg(rgba(0x5891eb22)))
                                        .child(div().flex_1().child(label))
                                        .when(i == r.filter, |v| {
                                            v.text_color(rgb(t.blue)).child("✓")
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.routing.filter = i;
                                            this.routing.menu = false;
                                            this.routing.limit = 20;
                                            cx.notify()
                                        }))
                                }));
                            v.child(
                                deferred(
                                    anchored()
                                        .anchor(Anchor::TopRight)
                                        .attach(bounds, Anchor::BottomRight)
                                        .offset(point(px(0.), px(5.)))
                                        .snap_to_window_with_margin(px(8.))
                                        .child(menu),
                                )
                                .priority(2),
                            )
                        }),
                )
                .child(
                    button(t, if r.loading { "读取中…" } else { "刷新" }, !r.loading).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.scan(cx);
                            cx.notify()
                        }),
                    ),
                )
                .child(button(t, "选择程序", enabled).when(enabled, |v| {
                    v.on_click(cx.listener(|_, _, _, cx| {
                        let paths = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some("选择应用程序".into()),
                        });
                        cx.spawn(async move |this, cx| {
                            if let Ok(Ok(Some(paths))) = paths.await
                                && let Some(path) = paths.first()
                                && let Some(name) = path.file_name().and_then(|v| v.to_str())
                            {
                                let _ = this.update(cx, |this, cx| {
                                    if this.page == Rules {
                                        this.routing.selected =
                                            Some(Selection::App(name.to_owned()));
                                        cx.notify()
                                    }
                                });
                            }
                        })
                        .detach();
                    }))
                })),
        );
        let host = crate::routing::domain(&query);
        list = list.child(
            row()
                .flex_wrap()
                .gap_2()
                .child(
                    button(t, "GitHub", enabled)
                        .flex_row_reverse()
                        .gap_1()
                        .when_some(self.site_icons.get("github.com", 18.), |v, img| {
                            v.child(img)
                        })
                        .when(enabled, |v| {
                            v.on_click(cx.listener(|this, _, _, cx| {
                                this.routing.selected =
                                    Some(Selection::Site(crate::routing::GITHUB.into()));
                                cx.notify()
                            }))
                        }),
                )
                .child(
                    button(t, "指定网站节点", enabled && host.is_some()).when_some(
                        host.filter(|_| enabled),
                        |v, host| {
                            v.on_click(cx.listener(move |this, _, _, cx| {
                                this.routing.selected = Some(Selection::Site(host.clone()));
                                cx.notify()
                            }))
                        },
                    ),
                )
                .child(t.small().child("在上方输入域名或网址，包含子域名")),
        );
        let custom_apps: std::collections::HashSet<_> =
            card.routes.apps.keys().map(|k| k.to_lowercase()).collect();
        let mut known = custom_apps.clone();
        let aliases: std::collections::HashMap<_, _> =
            r.apps.iter().map(|a| (a.exe.to_lowercase(), a)).collect();
        let count = std::cell::Cell::new(0usize);
        let limit = r.limit.max(20);
        let mut rows = col().gap_2();
        let mut add = |label: &str, detail: &str, process: Option<Selection>, configured: bool| {
            count.set(count.get() + 1);
            if count.get() > limit {
                return;
            }
            let glyph = match &process {
                Some(Selection::App(name)) => {
                    let shortcut = aliases
                        .get(&name.to_lowercase())
                        .map_or("", |app| app.shortcut.as_str());
                    self.app_icon(name, shortcut, Icon::Files, t, cx)
                }
                Some(Selection::Site(host)) => self.site_icons.rule(host, t),
                _ => {
                    let mut fields = label.split(',').map(str::trim);
                    match fields
                        .next()
                        .unwrap_or_default()
                        .to_ascii_uppercase()
                        .as_str()
                    {
                        "PROCESS-PATH" => {
                            self.app_icon("", fields.next().unwrap_or_default(), Icon::Files, t, cx)
                        }
                        kind if kind.starts_with("DOMAIN") || kind == "GEOSITE" => {
                            self.site_icons.rule(fields.next().unwrap_or_default(), t)
                        }
                        _ => icon(Icon::Rules, t.muted).into_any_element(),
                    }
                }
            };
            let mut line = row()
                .id(("rule", count.get()))
                .h(px(42.))
                .gap_2()
                .child(
                    title(15.)
                        .w(px(20.))
                        .text_color(rgb(if configured { t.mint } else { t.muted }))
                        .child(if configured { "✓" } else { "·" }),
                )
                .child(glyph)
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(label.to_owned()))
                        .child(t.small().truncate().child(detail.to_owned())),
                );
            if let Some(name) = process {
                let name = name.to_owned();
                line = line.child(
                    button(t, if configured { "修改" } else { "设置" }, enabled)
                        .text_color(rgb(t.blue))
                        .when(enabled, |v| {
                            v.on_click(cx.listener(move |this, _, _, cx| {
                                this.routing.selected = Some(name.clone());
                                cx.notify()
                            }))
                        }),
                );
            }
            rows = std::mem::replace(&mut rows, col())
                .child(t.line())
                .child(line);
        };
        for (host, target) in &card.routes.sites {
            if matches!(r.filter, 0 | 3)
                && (host.to_lowercase().contains(&query) || target.to_lowercase().contains(&query))
            {
                add(
                    host,
                    &format!("网站   ·   {target}"),
                    Some(Selection::Site(host.clone())),
                    true,
                )
            }
        }
        for (process, target) in &card.routes.apps {
            let key = process.to_lowercase();

            if matches!(r.filter, 0 | 3)
                && (key.contains(&query)
                    || target.to_lowercase().contains(&query)
                    || aliases.get(&key).is_some_and(|a| a.search.contains(&query)))
            {
                add(
                    process,
                    &format!("自定义   ·   {target}"),
                    Some(Selection::App(process.clone())),
                    true,
                );
            }
        }
        for rule in &r.rules {
            let process = rule.process();
            let key = process.map(str::to_lowercase);
            let overridden = key.as_ref().is_some_and(|k| custom_apps.contains(k));
            if let Some(k) = &key {
                known.insert(k.clone());
            }
            let custom = card.routes.target(rule);
            if !(matches!(r.filter, 0 | 1) || r.filter == 3 && custom.is_some())
                || !(query.is_empty()
                    || rule.line.to_lowercase().contains(&query)
                    || rule.scope.to_lowercase().contains(&query)
                    || key
                        .as_ref()
                        .and_then(|k| aliases.get(k))
                        .is_some_and(|a| a.search.contains(&query)))
            {
                continue;
            }
            if count.get() >= limit {
                count.set(count.get() + 1);
                continue;
            }
            let status = if overridden {
                "   ·   已被自定义覆盖".to_owned()
            } else if let Some(target) = custom {
                format!("   ·   自定义 → {target}")
            } else {
                String::new()
            };
            let selection = process
                .map(|name| Selection::App(name.to_owned()))
                .or_else(|| {
                    rule.retarget("DIRECT")
                        .map(|_| Selection::Rule(rule.clone()))
                });
            add(
                &rule.line,
                &format!("订阅 {} #{}{status}", rule.scope, rule.index),
                selection,
                true,
            );
        }
        if matches!(r.filter, 0 | 2) {
            if query.ends_with(".exe")
                && crate::routing::validate_process(&query).is_ok()
                && !known.contains(&query)
                && !aliases.contains_key(&query)
            {
                add(
                    &query,
                    "手动添加",
                    Some(Selection::App(query.clone())),
                    false,
                )
            }
            for app in &r.apps {
                if app.search.contains(&query) && !known.contains(&app.exe.to_lowercase()) {
                    let state = if app.running {
                        "运行中"
                    } else {
                        "未设置"
                    };
                    add(
                        if app.label.is_empty() {
                            &app.exe
                        } else {
                            &app.label
                        },
                        &format!("{}   ·   {state}", app.exe),
                        Some(Selection::App(app.exe.clone())),
                        false,
                    );
                }
            }
        }
        let count = count.get();
        list = list.child(rows).child(
            t.small()
                .child(format!("显示 {} / {count} 条", count.min(limit))),
        );
        if count > limit {
            list = list.child(
                button(t, "显示更多", true)
                    .justify_center()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.routing.limit = limit + 30;
                        cx.notify()
                    })),
            )
        }
        page.child(list)
    }
    pub(super) fn route_picker(&self, t: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let r = &self.routing;
        let process = r.selected.as_ref().unwrap();
        let Some(card) = self.state.library.cards.iter().find(|p| p.active) else {
            return div();
        };
        let id = card.id;
        let enabled = !self.state.library.busy && self.state.phase != "starting";
        let (label, saved) = match process {
            Selection::Site(host) => (
                host.clone(),
                card.routes.sites.get(host).map(String::as_str),
            ),
            Selection::App(name) => (
                name.clone(),
                card.routes
                    .apps
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v.as_str()),
            ),
            Selection::Rule(rule) => (rule.line.clone(), card.routes.target(rule)),
        };
        let remove = process.clone();
        let direct = process.clone();
        let mut picker = t
            .card()
            .p_4()
            .gap_2()
            .child(
                row()
                    .child(title(15.).flex_1().min_w_0().truncate().child(label))
                    .child(
                        button(t, "取消", true).on_click(cx.listener(|this, _, _, cx| {
                            this.routing.selected = None;
                            cx.notify()
                        })),
                    ),
            )
            .child(
                row().flex_wrap().gap_2().child(
                    button(t, "直连", enabled)
                        .text_color(rgb(t.mint))
                        .when(saved == Some("DIRECT"), |v| v.border_color(rgb(t.mint)))
                        .when(enabled, |b| {
                            b.on_click(move |_, _, _| {
                                apply(id, direct.clone(), Some("DIRECT".into()))
                            })
                        }),
                ),
            );
        if self.page == Links && self.state.mode != "rule" {
            picker = picker.child(
                t.small()
                    .text_color(rgb(t.warn))
                    .child("应用分流仅在规则模式下生效"),
            );
        }
        let mut targets = row().flex_wrap().gap_2();
        let eligible = |name: &&String| {
            !matches!(
                name.as_str(),
                "GLOBAL" | "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE"
            ) && crate::routing::valid_field(name)
        };
        let mut names: Vec<_> = self
            .proxies
            .data
            .groups
            .iter()
            .map(|g| &g.name)
            .filter(eligible)
            .collect();
        let nodes = names.is_empty();
        if matches!(process,Selection::Site(host) if host==crate::routing::GITHUB) {
            picker = picker.child(
                t.small()
                    .child("包含 GitHub 主站、Release 下载、静态资源及 ghcr.io"),
            );
        }
        if nodes || matches!(process, Selection::Site(_) | Selection::Rule(_)) {
            let groups: std::collections::HashSet<_> = names.iter().copied().collect();
            names.extend(
                self.proxies
                    .data
                    .nodes
                    .keys()
                    .filter(eligible)
                    .filter(|n| !groups.contains(n)),
            );
        }
        for (i, name) in names.iter().take(r.limit.max(20)).enumerate() {
            let name = (*name).clone();
            let exe = process.clone();
            targets = targets.child(
                t.control()
                    .id(("via", i))
                    .h(px(34.))
                    .max_w_full()
                    .rounded(px(13.))
                    .text_color(rgb(t.blue))
                    .when(saved == Some(name.as_str()), |v| {
                        v.border_color(rgb(t.blue))
                    })
                    .child(div().truncate().child(name.clone()))
                    .when(enabled, |v| {
                        v.cursor_pointer()
                            .hover(move |v| v.border_color(rgb(t.blue)))
                            .on_click(move |_, _, _| apply(id, exe.clone(), Some(name.clone())))
                    }),
            );
        }
        picker = picker
            .child(
                t.small()
                    .child(if self.page == Links && self.proxies.error.is_some() {
                        "读取代理组失败，请重新打开"
                    } else if self.page == Links && self.proxies.is_loading() {
                        "正在读取代理组…"
                    } else if names.is_empty() {
                        "当前订阅没有可选代理组或节点"
                    } else if nodes {
                        "或选择代理节点"
                    } else {
                        "或选择代理组 / 节点"
                    }),
            )
            .child(targets)
            .when(names.len() > r.limit.max(20), |v| {
                v.child(
                    button(t, "显示更多", true).on_click(cx.listener(|this, _, _, cx| {
                        this.routing.limit = this.routing.limit.max(20) + 20;
                        cx.notify()
                    })),
                )
            });
        let picker = picker
            .when(saved.is_some(), |v| {
                v.child(
                    button(t, "移除自定义规则", enabled)
                        .text_color(rgb(t.warn))
                        .when(enabled, |b| {
                            b.on_click(move |_, _, _| apply(id, remove.clone(), None))
                        }),
                )
            })
            .child(
                t.small()
                    .child("应用优先于网站，网站优先于订阅。保存将重启运行中的服务。"),
            )
            .when_some(
                self.state
                    .library
                    .result
                    .as_ref()
                    .and_then(|v| v.as_ref().err()),
                |v, e| v.child(t.small().text_color(rgb(t.warn)).child(e.clone())),
            );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x080d205e))
            .child(
                col()
                    .id("route-dialog")
                    .overflow_y_scroll()
                    .w(px(460.))
                    .max_h(gpui::relative(0.88))
                    .rounded(px(24.))
                    .shadow_lg()
                    .bg(rgb(if t.dark { 0x212229 } else { 0xffffff }))
                    .child(picker),
            )
    }
}

#[test]
fn composing_search_replaces_marked_text() {
    let mut r = Routing::default();
    r.replace(None, "wei", true, None);
    r.replace(None, "微", false, None);
    r.replace(None, "信", false, None);
    assert_eq!(r.text(), "微信");
    assert_eq!(r.selection, 2..2);
    assert!(r.marked.is_none());
    r.clear();
    assert_eq!(r.text(), "");
}
