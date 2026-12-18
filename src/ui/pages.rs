use super::*;
mod activity;
mod library;
mod probes;
pub(super) use activity::{links, logs, rules};
pub(super) use library::{Editor, age, files, usage_line};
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
        search_field(self.query, self.page, hint)
    }
    fn tabs(self, labels: &[&str]) -> impl IntoElement {
        let active = self.tab.get();
        let items = labels
            .iter()
            .enumerate()
            .map(|(k, label)| {
                segment_button(label, k == active, true, move || {
                    self.tab.set(k);
                    self.page.set(0);
                })
                .into_element()
            })
            .collect();
        segmented_bar(items)
    }
}
pub(super) fn title(t: impl Into<String>) -> impl IntoElement {
    text(t.into())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(TEXT_TITLE))
}
pub(super) fn subtle(t: impl Into<String>) -> impl IntoElement {
    text(t.into())
        .text_color(rgb(muted()))
        .text_size(px(TEXT_SMALL))
}
fn warning(t: impl Into<String>) -> impl IntoElement {
    text(t.into()).text_color(rgb(danger_color()))
}
fn empty(page: Signal<Page>, msg: &'static str) -> impl IntoElement {
    let missing = session::status().yaml.is_empty();
    card(
        view()
            .flex_row()
            .gap_3()
            .items_center()
            .child(icon_badge(
                if missing { Page::Files } else { Page::Home },
                accent(),
                ICON_BADGE_SIZE,
            ))
            .child(view().flex_1().child(subtle(msg)))
            .child(action(
                if missing {
                    t().common.import_subscription
                } else {
                    t().common.back_home
                },
                true,
                move || navigate(page, if missing { Page::Files } else { Page::Home }),
            )),
    )
}
pub(super) fn latency(ms: u64) -> u32 {
    match ms {
        1..=99 => mint(),
        100..=299 => accent(),
        300..=500 => warn_color(),
        _ => danger_color(),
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
pub(super) use groups::{mode_bar, proxies};

pub(super) fn settings(i: Inputs) -> impl IntoElement {
    dynamic(move || settings_content(i))
}
fn settings_content(i: Inputs) -> impl IntoElement {
    let s = session::status();
    let port = i.port;

    let query = i.settings_query.get().trim().to_lowercase();
    let show = |words: &[&str]| words.join(" ").to_lowercase().contains(&query);
    let st = &t().settings;
    let sys = show(&[
        st.system.title,
        st.system.keywords,
        st.system.tun,
        t().common.system_proxy,
        t().common.tun_mode,
        st.system.vault,
        st.system.login,
        st.system.fail_closed,
        st.system.secure_dns,
        st.system.startup_proxy,
    ]);
    let net = show(&[
        st.network.title,
        st.network.keywords,
        st.network.port,
        st.network.follow_profile,
        st.network.fallback,
        st.network.allow_lan,
    ]);
    let dns = show(&[
        "dns",
        st.dns.keywords,
        st.dns.custom,
        st.dns.main,
        st.dns.fallback,
        st.dns.policy,
        st.dns.flush,
    ]);
    let basic = show(&[
        st.basic.title,
        st.basic.keywords,
        st.basic.start_page,
        st.basic.theme,
        st.basic.light,
        st.basic.dark,
        st.basic.system,
        t().language.title,
        t().language.follow_system,
    ]);
    let paths = show(&[
        st.folders.title,
        t().tray.data_folder,
        t().tray.profiles_folder,
        t().tray.app_folder,
    ]);
    let updates = show(&[
        t().update.title,
        t().update.keywords,
        t().update.auto_check,
        t().update.channel,
        t().update.stable,
        t().update.beta,
    ]);
    let mut system = view().gap_1().child(title(st.system.title));
    for (key, label, active) in [
        ("tun", st.system.tun, s.network.tun()),
        ("system", t().common.system_proxy, s.network.system()),
    ] {
        if key == "tun" && !crate::network::tun_supported() {
            continue;
        }
        system = system.child(setting_switch(
            label,
            active,
            commands::can_toggle(&s, key, active),
            move || {
                if let Some(msg) = commands::command(key, &session::status()) {
                    session::send(msg);
                }
            },
        ));
    }
    #[cfg(unix)]
    {
        let enabled = s.prefs.vault.is_some();
        let previous = s.prefs.previous_vault;
        system = system
            .child(setting_switch(
                st.system.vault,
                enabled,
                !s.library.busy && !i.vault_busy.get(),
                move || {
                    if enabled {
                        i.vault_off.set(true);
                        return;
                    }
                    i.vault_busy.set(true);
                    let (tx, rx) = async_channel::bounded(1);
                    std::thread::spawn(move || {
                        let _ = tx.send_blocking(crate::subscriptions::vault::create(previous));
                    });
                    run_task(i.owner, async move {
                        let created = rx.recv().await;
                        i.vault_busy.set(false);
                        match created {
                            Ok(Ok(id)) => session::send(Message::Set(Change::Vault(Some(id)))),
                            _ => i.notify(t().settings.system.vault_unavailable),
                        }
                    });
                },
            ))
            .child(subtle(if cfg!(target_os = "macos") {
                st.system.vault_mac
            } else {
                st.system.vault_linux
            }))
            .when(enabled && i.vault_off.get(), |v| {
                v.child(
                    text(st.system.vault_off_confirm)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(rgb(warn_color())),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action(t().common.cancel, true, move || {
                            i.vault_off.set(false)
                        }))
                        .child(danger_action(
                            st.system.vault_off_apply,
                            !s.library.busy,
                            move || {
                                i.vault_off.set(false);
                                session::send(Message::Set(Change::Vault(None)));
                            },
                        )),
                )
            });
    }
    let login = i.login.get();
    let system = system
        .child(setting_switch(
            st.system.login,
            login.unwrap_or(false),
            login.is_some(),
            move || i.toggle_login(),
        ))
        .child(subtle(st.system.login_hint))
        .child(setting_switch(
            st.system.fail_closed,
            s.prefs.fail_closed,
            crate::network::supported(),
            || {
                session::send(Message::Set(Change::FailClosed(
                    !session::status().prefs.fail_closed,
                )))
            },
        ))
        .child(subtle(st.system.fail_closed_hint))
        .child(setting_switch(
            st.system.secure_dns,
            s.prefs.secure_dns,
            !s.library.busy && s.phase != Phase::Starting && !s.dns.custom,
            || {
                session::send(Message::Set(Change::SecureDns(
                    !session::status().prefs.secure_dns,
                )))
            },
        ))
        .child(subtle(st.system.secure_dns_hint))
        .child(setting_switch(
            st.system.startup_proxy,
            s.prefs.startup_proxy,
            crate::network::supported(),
            || {
                session::send(Message::Set(Change::StartupProxy(
                    !session::status().prefs.startup_proxy,
                )))
            },
        ))
        .child(subtle(st.system.startup_proxy_hint));
    let saved = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let settled = s.phase != Phase::Starting;
    let network = card(
        view()
            .gap_3()
            .child(title(st.network.title))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(text(st.network.port))
                    .child(view().flex_1())
                    .child(
                        view()
                            .w(px(120.))
                            .flex_row()
                            .child(field(port, st.network.follow_profile)),
                    ),
            )
            .child(dynamic(move || {
                view().gap_2().when(port.get() != saved, |v| {
                    v.child(
                        view()
                            .flex_row()
                            .gap_2()
                            .justify_end()
                            .child(action(t().common.cancel, true, {
                                let original = saved.clone();
                                move || {
                                    port.set(original.clone());
                                    i.port_error.set(false);
                                }
                            }))
                            .child(primary_action(
                                t().settings.network.save_port,
                                settled,
                                move || {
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
                                },
                            )),
                    )
                    .child(subtle(t().settings.network.port_hint))
                })
            }))
            .when(i.port_error.get(), |v| {
                v.child(warning(st.network.port_invalid))
            })
            .when(s.phase == Phase::Running, |v| {
                v.child(subtle(
                    st.network.listening(s.endpoint.replace("127.0.0.1:", "")),
                ))
            })
            .child(setting_switch(
                st.network.fallback,
                s.prefs.fallback,
                true,
                || {
                    session::send(Message::Set(Change::Fallback(
                        !session::status().prefs.fallback,
                    )))
                },
            ))
            .child(subtle(st.network.fallback_hint))
            .child(setting_switch(
                st.network.allow_lan,
                s.prefs.allow_lan,
                cfg!(not(target_os = "macos")) && !s.library.busy && s.phase != Phase::Starting,
                || {
                    session::send(Message::Set(Change::AllowLan(
                        !session::status().prefs.allow_lan,
                    )))
                },
            ))
            .child(subtle(lan_hint(&s))),
    );
    let appearance = card(
        view()
            .gap_3()
            .child(title(st.basic.title))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text(st.basic.start_page))
                    .child(view().flex_1())
                    .child(
                        dropdown(move || {
                            pages()
                                .iter()
                                .find(|(id, _)| *id == s.prefs.page)
                                .unwrap()
                                .1
                                .to_owned()
                        })
                        .items(
                            pages()
                                .iter()
                                .map(|(_, label)| nsh_base::SelectItem::new(*label, *label))
                                .collect::<Vec<_>>(),
                        )
                        .value(Some(SharedString::from(
                            pages()
                                .iter()
                                .find(|(id, _)| *id == s.prefs.page)
                                .unwrap()
                                .1,
                        )))
                        .on_change(|value: &Option<SharedString>| {
                            if let Some((id, _)) = pages()
                                .iter()
                                .find(|(_, name)| value.as_deref() == Some(*name))
                            {
                                session::send(Message::Set(Change::Open(*id)));
                            }
                        })
                        .w(px(126.)),
                    ),
            )
            .child(language_row(s.prefs.language))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(text(st.basic.theme))
                    .child(view().flex_1())
                    .child(segmented_bar(vec![
                        theme_button(st.basic.light, Some(false), s.prefs.dark).into_element(),
                        theme_button(st.basic.dark, Some(true), s.prefs.dark).into_element(),
                        theme_button(st.basic.system, None, s.prefs.dark).into_element(),
                    ])),
            ),
    );
    let mut folders = view().gap_1().child(title(st.folders.title));
    for (label, key) in [
        (t().tray.data_folder, "data"),
        (t().tray.profiles_folder, "profiles"),
        (t().tray.app_folder, "bin"),
    ] {
        folders = folders.child(setting_nav(label, move || reveal(key)));
    }
    let dns_status = s.clone();
    type Build = Box<dyn FnOnce() -> AnyElement>;
    let sections: [(&'static str, bool, Build); 6] = [
        (
            st.basic.title,
            basic,
            Box::new(move || appearance.into_element()),
        ),
        (
            st.system.title,
            sys,
            Box::new(move || card(system).into_element()),
        ),
        (
            st.network.title,
            net,
            Box::new(move || network.into_element()),
        ),
        (
            st.dns.title,
            dns,
            Box::new(move || card(dns_card(i, &dns_status)).into_element()),
        ),
        (
            st.folders.title,
            paths,
            Box::new(move || card(folders).into_element()),
        ),
        (
            t().update.title,
            updates,
            Box::new(|| card(update_controls(false)).into_element()),
        ),
    ];
    let any = sections.iter().any(|(_, shown, _)| *shown);
    // Wide windows show one section at a time beside a section list; a search shows every match.
    let wide = i.layout.get() >= 860;
    let searching = !query.is_empty();
    let tab = i.settings_tab.get().min(sections.len() - 1);
    let mut nav = view().w(px(168.)).gap_1();
    let mut body = view().gap_4().when(wide, |v| v.flex_1());
    for (k, (label, shown, build)) in sections.into_iter().enumerate() {
        if !shown {
            continue;
        }
        let selected = !searching && k == tab;
        nav = nav.child(section_tab(label, selected, move || {
            i.settings_query.set(String::new());
            i.settings_tab.set(k);
        }));
        if !wide || searching || selected {
            body = body.child(build());
        }
    }
    // The header badge is replaced by search here, so restart and rollback failures need their own line.
    let failure = s.error.clone().or_else(|| s.network_error.clone());
    let columns = view()
        .gap_4()
        .when(wide, |v| v.flex_row().items_start())
        .when(wide && any, |v| v.child(nav))
        .when(any, |v| v.child(body))
        .when(!any, |v| v.child(card(subtle(st.no_match))));
    view()
        .gap_4()
        .when_some(failure, |v, e| {
            v.child(card(
                text(e)
                    .text_size(px(TEXT_SMALL))
                    .text_color(rgb(danger_color())),
            ))
        })
        .child(columns)
}
fn section_tab(
    label: &'static str,
    selected: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(press)
        .accessibility_label(label)
        .cursor_pointer()
        .flex_row()
        .items_center()
        .h(px(36.))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .when(selected, |b| b.bg(rgb(selected_fill())))
        .when(!selected, |b| {
            b.hover(|v| v.bg(rgb(hover_fill())))
                .active(|v| v.opacity(PRESSED_OPACITY))
        })
        .child(
            text(label)
                .number_of_lines(1)
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if selected { accent() } else { ink() })),
        )
}
fn language_row(choice: crate::i18n::Language) -> impl IntoElement {
    use crate::i18n::{Language, languages, t};
    const SYSTEM: &str = "system";
    let label = move || match choice.tag() {
        Some(tag) => languages()
            .find(|(t, _)| *t == tag)
            .map_or(tag, |(_, name)| name)
            .to_owned(),
        None => t().language.follow_system.to_owned(),
    };
    let mut items = vec![nsh_base::SelectItem::new(
        SYSTEM,
        t().language.follow_system,
    )];
    items.extend(languages().map(|(tag, name)| nsh_base::SelectItem::new(tag, name)));
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(t().language.title))
        .child(view().flex_1())
        .child(
            dropdown(label)
                .items(items)
                .value(Some(SharedString::from(choice.tag().unwrap_or(SYSTEM))))
                .on_change(|value: &Option<SharedString>| {
                    let choice = match value.as_deref() {
                        Some(SYSTEM) | None => Language::SYSTEM,
                        Some(tag) => Language::fixed(tag),
                    };
                    session::send(Message::Set(Change::Language(choice)));
                })
                .w(px(126.)),
        )
}
fn lan_hint(s: &crate::service::Status) -> String {
    let lan = &t().settings.lan;
    if cfg!(target_os = "macos") {
        return lan.mac.into();
    }
    if !s.prefs.allow_lan {
        return lan.off.into();
    }
    let state = match (
        s.phase == Phase::Running,
        crate::core::lan_address(),
        s.http_port,
    ) {
        (true, Some(ip), Some(port)) => lan.address(ip, port),
        _ => lan.pending.into(),
    };
    format!("{state}{}", lan.private_only)
}
impl Inputs {
    pub(super) fn reset_dns(self, dns: &crate::dns::Settings) {
        self.dns_main
            .set(crate::dns::format_servers(&dns.nameserver));
        self.dns_fallback
            .set(crate::dns::format_servers(&dns.fallback));
        self.dns_policy.set(crate::dns::format_policy(&dns.policy));
        self.dns_error.set(String::new());
    }
    fn edited_dns(self, base: &crate::dns::Settings) -> Result<crate::dns::Settings, &'static str> {
        let next = crate::dns::Settings {
            custom: base.custom,
            nameserver: crate::dns::parse_servers(&self.dns_main.get_untracked())?,
            fallback: crate::dns::parse_servers(&self.dns_fallback.get_untracked())?,
            policy: crate::dns::parse_policy(&self.dns_policy.get_untracked())?,
            fake_ip: base.fake_ip,
        };
        next.validate()?;
        Ok(next)
    }
}
fn labeled_field(
    label: &'static str,
    value: Signal<String>,
    hint: &'static str,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(label).w(px(104.)))
        .child(field(value, hint))
}
fn dns_card(i: Inputs, s: &crate::service::Status) -> impl IntoElement {
    let saved = s.dns.clone();
    let running = s.phase == Phase::Running;
    let ready = !s.library.busy && s.phase != Phase::Starting;
    let d = &t().settings.dns;
    let mut body = view().gap_3().child(title(d.title)).child(setting_switch(
        d.custom,
        saved.custom,
        ready,
        {
            let saved = saved.clone();
            move || {
                if saved.custom {
                    session::send(Message::Dns(crate::dns::Settings {
                        custom: false,
                        ..saved.clone()
                    }));
                    return;
                }
                match i.edited_dns(&crate::dns::Settings {
                    custom: true,
                    ..saved.clone()
                }) {
                    Ok(next) => {
                        i.dns_error.set(String::new());
                        session::send(Message::Dns(next));
                    }
                    Err(e) => i.dns_error.set(e.into()),
                }
            }
        },
    ));
    body = body
        .child(subtle(if saved.custom {
            d.custom_on
        } else {
            d.custom_off
        }))
        .child(labeled_field(
            d.main,
            i.dns_main,
            "223.5.5.5, https://dns.example/dns-query",
        ))
        .child(labeled_field(d.fallback, i.dns_fallback, d.optional))
        .child(labeled_field(
            d.policy,
            i.dns_policy,
            "+.corp.example=192.0.2.1; geosite:cn=223.5.5.5",
        ));
    if crate::dns::FAKE_IP_SUPPORTED {
        let fake = saved.fake_ip;
        let base = saved.clone();
        body = body
            .child(setting_switch(
                d.fake_ip,
                fake,
                ready && saved.custom,
                move || {
                    session::send(Message::Dns(crate::dns::Settings {
                        fake_ip: !fake,
                        ..base.clone()
                    }))
                },
            ))
            .child(subtle(d.fake_ip_hint));
    }
    let edited = i.dns_main.get() != crate::dns::format_servers(&saved.nameserver)
        || i.dns_fallback.get() != crate::dns::format_servers(&saved.fallback)
        || i.dns_policy.get() != crate::dns::format_policy(&saved.policy);
    let error = i.dns_error.get();
    body.when(!error.is_empty(), |v| v.child(warning(error)))
        .child(
            view()
                .flex_row()
                .gap_2()
                .justify_end()
                .when(edited, |v| {
                    let original = saved.clone();
                    let base = saved.clone();
                    v.child(action(t().common.cancel, true, move || {
                        i.reset_dns(&original)
                    }))
                    .child(primary_action(d.save, ready, move || {
                        match i.edited_dns(&base) {
                            Ok(next) => {
                                i.dns_error.set(String::new());
                                session::send(Message::Dns(next));
                            }
                            Err(e) => i.dns_error.set(e.into()),
                        }
                    }))
                })
                .child(action(d.flush, running, || {
                    session::send(Message::FlushDns)
                })),
        )
        .when_some(s.notice.clone(), |v, n| v.child(subtle(n)))
}
fn update_controls(dialog: bool) -> impl IntoElement {
    use crate::updater::{Action as Update, State};
    let s = session::status();
    let u = &t().update;
    let mut update = view()
        .gap_3()
        .child(section_header(
            u.title,
            Some(format!(
                "Clash Lite {}  ·  Concord {}",
                env!("CARGO_PKG_VERSION"),
                s.version
            )),
            None,
        ))
        .child(setting_switch(
            u.auto_check,
            s.prefs.auto_update_check,
            true,
            || {
                session::send(Message::Set(Change::AutoUpdateCheck(
                    !session::status().prefs.auto_update_check,
                )))
            },
        ))
        .child(update_channel(s.prefs.update_channel))
        .child(subtle(u.channel_hint))
        .when(
            matches!(s.update.as_ref(), State::Available(_) | State::Ready(_)),
            |v| v.child(subtle(update_label(&s.update))),
        );
    let package = match s.update.as_ref() {
        State::Available(pkg) | State::Ready(pkg) | State::Downloading { package: pkg, .. } => {
            Some(pkg)
        }
        _ => None,
    };
    if dialog
        && let Some(pkg) = package
        && !pkg.notes.trim().is_empty()
    {
        update = update.child(text(numbered_notes(&pkg.notes)));
    }
    update = match s.update.as_ref() {
        State::Available(pkg) => update
            .child(subtle(u.available(&pkg.version, bytes(pkg.size))))
            .child(primary_action(u.download, true, || {
                session::send(Message::Update(Update::Download))
            })),
        State::Downloading {
            received,
            speed,
            package,
            retries,
            port,
        } => {
            let route = port.map_or_else(
                || u.default_route.to_owned(),
                |p| format!("Clash Lite · 127.0.0.1:{p}"),
            );
            let route = if *retries > 0 {
                u.reconnected(route, retries)
            } else {
                route
            };
            let percent = (*received as f32 / package.size.max(1) as f32).clamp(0., 1.);
            update
                .child(subtle(format!("v{} · {route}", package.version)))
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
                .child(danger_action(u.cancel_download, true, || {
                    session::send(Message::Update(Update::Cancel))
                }))
        }
        State::Ready(_pkg) => {
            #[cfg(target_os = "macos")]
            if _pkg.installer {
                update = update.child(subtle(u.dmg_hint)).child(primary_action(
                    u.open_dmg,
                    true,
                    || session::send(Message::Update(Update::Install)),
                ));
            }
            #[cfg(target_os = "linux")]
            if _pkg.installer {
                let appimage = _pkg.appimage();
                update = update
                    .child(subtle(if appimage {
                        u.appimage_hint
                    } else {
                        u.linux_hint
                    }))
                    .child(primary_action(
                        if appimage { u.launch } else { u.install },
                        true,
                        || session::send(Message::Update(Update::Install)),
                    ));
            }
            #[cfg(windows)]
            if _pkg.installer {
                update = update.child(subtle(u.install_hint)).child(primary_action(
                    u.install,
                    true,
                    || session::send(Message::Update(Update::Install)),
                ));
            }
            update.child(action(u.open_folder, true, || {
                session::send(Message::Update(Update::Open))
            }))
        }
        state => {
            let busy = matches!(state, State::Checking | State::Verifying(_));
            let failed = matches!(state, State::Missing(_) | State::Failed(_));
            let label = match state {
                State::Checking => u.checking,
                State::Verifying(_) => u.verifying,
                State::Missing(_) | State::Failed(_) => u.retry,
                _ => u.check,
            };
            let status = match state {
                State::Idle | State::Checking => u.software,
                State::Empty => u.no_release,
                State::Verifying(_) => u.verify_package,
                State::Missing(_) | State::Failed(_) => u.failed,
                _ => u.latest,
            };
            update
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .h(px(42.))
                        .child(text(status))
                        .child(view().flex_1())
                        .child(compact(label, !busy, || {
                            session::send(Message::Update(Update::Check))
                        })),
                )
                .when(failed, |v| v.child(warning(update_label(state))))
        }
    };

    let processing = matches!(
        s.update.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );
    if !dialog && (package.is_some() || processing) {
        update = update.child(
            view()
                .flex_row()
                .gap_2()
                .flex_wrap()
                .child(action(
                    if processing { u.progress } else { u.notes },
                    true,
                    || session::send(Message::Update(Update::Details)),
                ))
                .when(!processing, |v| {
                    v.child(action(u.check, true, || {
                        session::send(Message::Update(Update::Check))
                    }))
                }),
        );
    }
    update.child(
        view()
            .flex_row()
            .gap_2()
            .child(action(u.releases, true, || {
                crate::commands::open_url("https://github.com/ClashLite/Clash-Lite/releases");
            }))
            .child(action(u.repository, true, || {
                crate::commands::open_url("https://github.com/ClashLite/ClashLite-web");
            })),
    )
}
fn update_channel(channel: crate::preferences::UpdateChannel) -> impl IntoElement {
    use crate::preferences::UpdateChannel;
    let u = &t().update;
    let label = move || {
        match channel {
            UpdateChannel::Beta => u.beta,
            UpdateChannel::Stable => u.stable,
        }
        .to_owned()
    };
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(u.channel))
        .child(view().flex_1())
        .child(
            dropdown(label)
                .items(vec![
                    nsh_base::SelectItem::new("stable", u.stable),
                    nsh_base::SelectItem::new("beta", u.beta),
                ])
                .value(Some(SharedString::from(match channel {
                    UpdateChannel::Beta => "beta",
                    UpdateChannel::Stable => "stable",
                })))
                .on_change(|value: &Option<SharedString>| {
                    let next = match value.as_deref() {
                        Some("beta") => UpdateChannel::Beta,
                        _ => UpdateChannel::Stable,
                    };
                    session::send(Message::Set(Change::UpdateChannel(next)));
                }),
        )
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
    modal_shell(
        580.,
        None,
        true,
        close,
        view()
            .gap_3()
            .child(scroll().child(content))
            .child(action(t().common.close, true, close)),
    )
}
pub(super) fn update_dialog() -> impl IntoElement {
    use crate::updater::{Action, State};
    let s = session::status();
    let close = || session::send(Message::Update(Action::Dismiss));
    let u = &t().update;
    if s.update_confirm
        && let State::Ready(pkg) = s.update.as_ref()
    {
        let install = pkg.installer && cfg!(any(windows, target_os = "macos", target_os = "linux"));
        return modal_shell(
            370.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(title(if install {
                    u.confirm_install
                } else {
                    u.downloaded
                }))
                .child(subtle(if install {
                    if cfg!(windows) {
                        u.windows_confirm
                    } else if cfg!(target_os = "linux") {
                        if pkg.appimage() {
                            u.appimage_hint
                        } else {
                            u.linux_hint
                        }
                    } else {
                        u.mac_confirm
                    }
                } else {
                    u.open_confirm
                }))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action(t().common.cancel, true, close))
                        .child(primary_action(t().common.confirm, true, move || {
                            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                            if install {
                                session::send(Message::Update(Action::Install));
                                return;
                            }
                            session::send(Message::Update(Action::Open))
                        })),
                ),
        )
        .into_element();
    }
    let busy = matches!(
        s.update.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );
    modal_shell(
        580.,
        None,
        true,
        close,
        view()
            .gap_3()
            .child(scroll().child(update_controls(true)))
            .child(action(
                if busy { u.background } else { t().common.close },
                true,
                close,
            )),
    )
    .into_element()
}
#[test]
fn release_notes_are_numbered_once() {
    assert_eq!(
        numbered_notes("1. 修复\n\n- 新功能"),
        "1. 修复\n\n2. 新功能"
    );
}
