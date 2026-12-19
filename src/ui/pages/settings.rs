use super::*;
pub(in crate::ui) fn settings(i: Inputs) -> impl IntoElement {
    dynamic(move || settings_content(i))
}
// Hints and inline actions stay in the same row as their setting.
pub(super) fn setting_item(content: impl IntoElement) -> View {
    view()
        .border_t_1()
        .border_color(rgb(edge()))
        .py_2()
        .child(content)
}

pub(super) fn first_setting_item(content: impl IntoElement) -> View {
    view().py_2().child(content)
}

pub(super) fn settings_card(header: impl IntoElement, body: impl IntoElement) -> View {
    view()
        .test_id("settings-section-card")
        .rounded(px(CARD_RADIUS))
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .child(view().px_4().pt_4().pb_2().child(header))
        .child(view().test_id("settings-header-divider").child(divider()))
        .child(view().px_4().pb_4().child(body))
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
        st.system.auto_restart,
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
    let geo = show(&[
        t().geo.title,
        "geoip geosite mmdb",
        t().geo.update,
        t().geo.reset,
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
        st.basic.shortcuts,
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
    let about = show(&[
        st.about.title,
        st.about.keywords,
        st.about.license,
        st.about.notices,
        st.about.community,
    ]);
    let core_version = s.version.clone();
    let mut system = view();
    let mut first = true;
    for (key, label, active) in [
        ("tun", st.system.tun, s.network.tun()),
        ("system", t().common.system_proxy, s.network.system()),
    ] {
        if key == "tun" && !crate::network::tun_supported() {
            continue;
        }
        let item = setting_switch(
            label,
            active,
            commands::can_toggle(&s, key, active),
            move || {
                if let Some(msg) = commands::command(key, &session::status()) {
                    session::send(msg);
                }
            },
        );
        system = if std::mem::take(&mut first) {
            system.child(first_setting_item(item))
        } else {
            system.child(setting_item(item))
        };
    }
    #[cfg(unix)]
    {
        let enabled = s.prefs.vault.is_some();
        let previous = s.prefs.previous_vault;
        system = system.child(setting_item(
            view()
                .gap_1()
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
                }),
        ));
    }
    let login = i.login.get();
    let system = system
        .child(setting_item(
            view()
                .gap_1()
                .child(setting_switch(
                    st.system.login,
                    login.unwrap_or(false),
                    login.is_some(),
                    move || i.toggle_login(),
                ))
                .child(subtle(st.system.login_hint)),
        ))
        .child(setting_item(
            view()
                .gap_1()
                .child(setting_switch(
                    st.system.fail_closed,
                    s.prefs.fail_closed,
                    crate::network::supported(),
                    move || {
                        if session::status().prefs.fail_closed {
                            i.confirm_fail_open.set(true);
                        } else {
                            session::send(Message::Set(Change::FailClosed(true)));
                        }
                    },
                ))
                .child(subtle(st.system.fail_closed_hint))
                .when(s.prefs.fail_closed && i.confirm_fail_open.get(), |v| {
                    v.child(
                        text(st.system.fail_closed_confirm)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(rgb(warn_color())),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(view().flex_1())
                            .child(action(t().common.cancel, true, move || {
                                i.confirm_fail_open.set(false)
                            }))
                            .child(danger_action(
                                st.system.fail_closed_disable,
                                true,
                                move || {
                                    i.confirm_fail_open.set(false);
                                    session::send(Message::Set(Change::FailClosed(false)));
                                },
                            )),
                    )
                }),
        ))
        .child(setting_item(
            view()
                .gap_1()
                .child(setting_switch(
                    st.system.auto_restart,
                    s.prefs.auto_restart,
                    true,
                    || {
                        session::send(Message::Set(Change::AutoRestart(
                            !session::status().prefs.auto_restart,
                        )))
                    },
                ))
                .child(subtle(st.system.auto_restart_hint)),
        ))
        .child(setting_item(
            view()
                .gap_1()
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
                .child(subtle(st.system.secure_dns_hint)),
        ))
        .child(setting_item(
            view()
                .gap_1()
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
                .child(subtle(st.system.startup_proxy_hint)),
        ));
    let saved = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let settled = s.phase != Phase::Starting;
    let network = settings_card(
        title(st.network.title),
        view()
            .child(first_setting_item(
                view()
                    .gap_1()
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
                                    .w(px(150.))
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
                                                session::send(Message::Set(Change::MixedPort(
                                                    parsed,
                                                )));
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
                    }),
            ))
            .child(setting_item(
                view()
                    .gap_1()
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
                    .child(subtle(st.network.fallback_hint)),
            ))
            .child(setting_item(
                view()
                    .gap_1()
                    .child(setting_switch(
                        st.network.allow_lan,
                        s.prefs.allow_lan,
                        cfg!(not(target_os = "macos"))
                            && !s.library.busy
                            && s.phase != Phase::Starting,
                        || {
                            session::send(Message::Set(Change::AllowLan(
                                !session::status().prefs.allow_lan,
                            )))
                        },
                    ))
                    .child(subtle(lan_hint(&s))),
            )),
    );
    let appearance = settings_card(
        title(st.basic.title),
        view()
            .child(first_setting_item(
                view().gap_1().child(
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
                            .w(px(SETTING_CHOICE_WIDTH)),
                        ),
                ),
            ))
            .child(setting_item(language_row(s.prefs.language)))
            .child(setting_item(
                view().child(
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
            ))
            .child(setting_item(
                view()
                    .gap_1()
                    .child(setting_switch(
                        st.basic.shortcuts,
                        s.prefs.global_shortcuts,
                        true,
                        || {
                            session::send(Message::Set(Change::GlobalShortcuts(
                                !session::status().prefs.global_shortcuts,
                            )))
                        },
                    ))
                    .child(subtle(st.basic.shortcuts_hint)),
            )),
    );
    let mut folders = view();
    for (index, (label, key)) in [
        (t().tray.data_folder, "data"),
        (t().tray.profiles_folder, "profiles"),
        (t().tray.app_folder, "bin"),
    ]
    .into_iter()
    .enumerate()
    {
        let item = setting_nav(label, move || reveal(key));
        folders = if index == 0 {
            folders.child(first_setting_item(item))
        } else {
            folders.child(setting_item(item))
        };
    }
    let dns_status = s.clone();
    type Build = Box<dyn FnOnce() -> AnyElement>;
    let geo_status = s.clone();
    let sections: [(&'static str, bool, Build); 8] = [
        (
            st.basic.title,
            basic,
            Box::new(move || appearance.into_element()),
        ),
        (
            st.system.title,
            sys,
            Box::new(move || settings_card(title(st.system.title), system).into_element()),
        ),
        (
            st.network.title,
            net,
            Box::new(move || network.into_element()),
        ),
        (
            st.dns.title,
            dns,
            Box::new(move || dns_card(i, &dns_status).into_element()),
        ),
        (
            t().geo.title,
            geo,
            Box::new(move || geo_card(i, &geo_status).into_element()),
        ),
        (
            st.folders.title,
            paths,
            Box::new(move || settings_card(title(st.folders.title), folders).into_element()),
        ),
        (
            t().update.title,
            updates,
            Box::new(|| update_controls().into_element()),
        ),
        (
            st.about.title,
            about,
            Box::new(move || about_card(&core_version).into_element()),
        ),
    ];
    let any = sections.iter().any(|(_, shown, _)| *shown);
    // Wide windows show one section at a time beside a section list; a search shows every match.
    let wide = i.settings_wide.get();
    let searching = !query.is_empty();
    let tab = i.settings_tab.get().min(sections.len() - 1);
    let mut nav = view().w(px(168.)).gap_1();
    // Rows stop growing past a comfortable reading width, so a label and its control stay close.
    let mut body = view().gap_4().max_w(px(760.)).when(wide, |v| v.flex_1());
    for (k, (label, shown, build)) in sections.into_iter().enumerate() {
        if !shown {
            continue;
        }
        let selected = !searching && k == tab;
        nav = nav.child(section_tab(label, selected, move || {
            i.settings_query.set(String::new());
            animate_next(false);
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
/// Wide enough for the longest page and language names in every locale.
const SETTING_CHOICE_WIDTH: f32 = 168.;
const SOURCE_URL: &str = "https://github.com/ClashLite/Clash-Lite";
const RELEASES_URL: &str = "https://github.com/ClashLite/Clash-Lite/releases";
const WEBSITE_URL: &str = "https://clashlite.github.io/ClashLite-web/";
const COMMUNITY_URL: &str = "https://t.me/+aDylVteIMMJhZGU1";
/// Bundled programs and assets whose licenses ask to be credited where users can see them.
const NOTICES: [(&str, &str); 5] = [
    ("Concord", "GPL-3.0-or-later"),
    ("Hugeicons", "MIT"),
    ("Twemoji", "CC-BY 4.0"),
    ("Devicon", "MIT"),
    ("Simple Icons", "CC0 1.0"),
];
fn about_card(core_version: &str) -> impl IntoElement {
    let a = &t().settings.about;
    let link = |label: &'static str, url: &'static str| {
        action(label, true, move || commands::open_url(url))
    };
    let header = view()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                .w(px(44.))
                .h(px(44.)),
        )
        .child(
            view()
                .flex_1()
                .gap(px(2.))
                .child(
                    text("Clash Lite")
                        .text_size(px(TEXT_TITLE))
                        .font_weight(FontWeight::BOLD),
                )
                .child(subtle(a.tagline)),
        )
        .child(status_badge(
            a.version(env!("CARGO_PKG_VERSION")),
            accent(),
            false,
        ));
    let mut body = view()
        .child(first_setting_item(info_row(
            a.core,
            if core_version.is_empty() {
                "—".to_owned()
            } else {
                format!("Concord {core_version}")
            },
            false,
        )))
        .child(setting_item(
            view()
                .gap_1()
                .child(info_row(a.license, "PolyForm Noncommercial 1.0.0", false))
                .child(subtle(a.license_note)),
        ))
        .child(setting_item(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(link(a.source, SOURCE_URL))
                .child(link(a.website, WEBSITE_URL))
                .child(link(a.community, COMMUNITY_URL))
                .child(link(t().update.releases, RELEASES_URL)),
        ))
        .child(setting_item(title(a.notices)))
        .child(view().mx(px(-16.)).child(divider()));
    for (index, (name, license)) in NOTICES.into_iter().enumerate() {
        let item = info_row(name, license, false);
        body = if index == 0 {
            body.child(first_setting_item(item))
        } else {
            body.child(setting_item(item))
        };
    }
    settings_card(header, body)
}
fn language_row(choice: crate::i18n::Language) -> impl IntoElement {
    use crate::i18n::{Language, languages};
    let mut options = vec![(Language::SYSTEM, t().language.follow_system)];
    options.extend(languages().map(|(tag, name)| (Language::fixed(tag), name)));
    let current = options
        .iter()
        .find(|(value, _)| *value == choice)
        .map_or(t().language.follow_system, |(_, name)| *name);
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(t().language.title))
        .child(view().flex_1())
        .child(emoji(language_flag(choice.tag()), 18.))
        .child(
            dropdown(move || current.to_owned())
                .items(
                    options
                        .iter()
                        .map(|(_, name)| nsh_base::SelectItem::new(*name, *name))
                        .collect::<Vec<_>>(),
                )
                .value(Some(SharedString::from(current)))
                .on_change(move |value: &Option<SharedString>| {
                    if let Some((lang, _)) = options
                        .iter()
                        .find(|(_, name)| value.as_deref() == Some(*name))
                    {
                        session::send(Message::Set(Change::Language(*lang)))
                    }
                })
                .w(px(SETTING_CHOICE_WIDTH)),
        )
}
/// Flags are emoji text, kept out of the translations so every locale shows the same set.
fn language_flag(tag: Option<&str>) -> &'static str {
    match tag {
        Some("zh-CN") => "🇨🇳",
        Some("en") => "🇺🇸",
        _ => "🌐",
    }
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
    pub(in crate::ui) fn reset_dns(self, dns: &crate::dns::Settings) {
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
    let mut body = view().child(first_setting_item(
        view()
            .gap_1()
            .child(setting_switch(d.custom, saved.custom, ready, {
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
            }))
            .child(subtle(if saved.custom {
                d.custom_on
            } else {
                d.custom_off
            })),
    ));
    body = body
        .child(setting_item(labeled_field(
            d.main,
            i.dns_main,
            "223.5.5.5, https://dns.example/dns-query",
        )))
        .child(setting_item(labeled_field(
            d.fallback,
            i.dns_fallback,
            d.optional,
        )))
        .child(setting_item(labeled_field(
            d.policy,
            i.dns_policy,
            "+.corp.example=192.0.2.1; geosite:cn=223.5.5.5",
        )));
    if crate::dns::FAKE_IP_SUPPORTED {
        let fake = saved.fake_ip;
        let base = saved.clone();
        body = body.child(setting_item(
            view()
                .gap_1()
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
                .child(subtle(d.fake_ip_hint)),
        ));
    }
    let edited = i.dns_main.get() != crate::dns::format_servers(&saved.nameserver)
        || i.dns_fallback.get() != crate::dns::format_servers(&saved.fallback)
        || i.dns_policy.get() != crate::dns::format_policy(&saved.policy);
    let error = i.dns_error.get();
    let body = body
        .when(!error.is_empty(), |v| v.child(warning(error)))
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
        .when_some(s.notice.clone(), |v, n| v.child(subtle(n)));
    settings_card(title(d.title), body)
}
#[test]
fn every_language_flag_is_in_the_bundled_font() {
    let kept: Vec<_> = include_str!("../../../assets/emoji/emoji.txt")
        .lines()
        .map(|l| l.split('#').next().unwrap_or_default().trim())
        .filter(|l| !l.is_empty())
        .collect();
    let globe = language_flag(None);
    assert!(kept.contains(&globe));
    for (tag, _) in crate::i18n::languages() {
        let flag = language_flag(Some(tag));
        assert_ne!(flag, globe, "{tag} needs a flag");
        assert!(kept.contains(&flag), "{tag}: {flag} is not in emoji.txt");
    }
}

fn geo_card(i: Inputs, s: &crate::service::Status) -> impl IntoElement {
    use crate::service::GeoRequest;
    let g = &t().geo;
    let state = s.geo.clone();
    let meta = &state.meta;
    let status = if meta.updated == 0 {
        g.bundled.to_owned()
    } else {
        let (y, m, d) = crate::logs::civil((meta.updated / 86400) as i64);
        g.updated(format!("{y}-{m:02}-{d:02}"))
    };
    let (site, mmdb) = (meta.site_url.clone(), meta.mmdb_url.clone());
    let custom: Vec<String> = [&site, &mmdb]
        .into_iter()
        .filter(|u| !u.is_empty())
        .cloned()
        .collect();
    // Blank fields keep the saved sources, so a later update needn't retype them.
    let source = |typed: String, saved: &str| {
        let typed = typed.trim().to_owned();
        if typed.is_empty() {
            saved.to_owned()
        } else {
            typed
        }
    };
    let header = view()
        .gap_1()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(title(g.title))
                .child(view().flex_1())
                .child(status_badge(status, muted(), false)),
        )
        .child(subtle(g.hint));
    let body = view()
        .child(first_setting_item(
            view().flex_row().child(field(i.geo_site, g.site_url)),
        ))
        .child(setting_item(
            view().flex_row().child(field(i.geo_mmdb, g.mmdb_url)),
        ))
        .when(!custom.is_empty(), |v| {
            v.child(subtle(custom.join("  ·  ")))
        })
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(primary_action(
                    if state.busy { g.updating } else { g.update },
                    !state.busy,
                    move || {
                        session::send(Message::Geo(GeoRequest::Update {
                            site: source(i.geo_site.get_untracked(), &site),
                            mmdb: source(i.geo_mmdb.get_untracked(), &mmdb),
                        }))
                    },
                ))
                .child(action(g.reset, !state.busy && meta.updated != 0, || {
                    session::send(Message::Geo(GeoRequest::Reset))
                })),
        )
        .when_some(state.result, |v, r| {
            v.child(match r {
                Ok(text) => subtle(text).into_element(),
                Err(e) => warning(e).into_element(),
            })
        });
    settings_card(header, body)
}
