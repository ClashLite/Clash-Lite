use super::*;
use crate::ui::features::Tab;

/// What the system proxy switch changes on this platform and desktop.
fn proxy_hint() -> &'static str {
    let n = &t().settings.network;
    if cfg!(windows) {
        n.proxy_windows
    } else if cfg!(target_os = "macos") {
        n.proxy_mac
    } else if clashlite::network::experimental() {
        n.proxy_experimental
    } else if clashlite::network::supported() {
        n.proxy_linux
    } else {
        n.proxy_unsupported
    }
}
fn tun_hint() -> &'static str {
    let n = &t().settings.network;
    if cfg!(windows) {
        n.tun_windows
    } else if cfg!(target_os = "macos") {
        n.tun_mac
    } else {
        n.tun_linux
    }
}

pub(super) fn network(
    i: Inputs,
    s: &clashlite::service::Status,
    selected: Signal<Option<Tab>>,
) -> AnyElement {
    let st = &t().settings;
    let mut takeover = Vec::new();
    for (key, label, active, detail) in [
        (
            "system",
            t().common.system_proxy,
            s.network.system(),
            proxy_hint(),
        ),
        ("tun", st.system.tun, s.network.tun(), tun_hint()),
    ] {
        if key == "tun" && !clashlite::network::tun_supported() {
            continue;
        }
        takeover.push(
            setting_toggle(
                label,
                hint(detail).with_status(match key {
                    "tun" if !active && cfg!(windows) => Some(st.admin_needed),
                    "tun" if !active => Some(st.authorization),
                    "system"
                        if !clashlite::network::supported()
                            || clashlite::network::experimental() =>
                    {
                        Some(detail)
                    }
                    "system" if !active && cfg!(target_os = "macos") => Some(st.authorization),
                    _ => None,
                }),
                active,
                commands::can_toggle(s, key, active),
                move || {
                    if let Some(msg) = commands::command(key, &session::status()) {
                        session::send(msg);
                    }
                },
            )
            .into_element(),
        );
    }
    if clashlite::network::supported() {
        takeover.push(bypass_row(i, s));
    }
    takeover.push(
        setting_nav(t().studio.network, move || selected.set(Some(Tab::Network))).into_element(),
    );
    let port = i.port;
    let saved = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let settled = s.phase != Phase::Starting;
    let listening = (s.phase == Phase::Running)
        .then(|| st.network.listening(s.endpoint.replace("127.0.0.1:", "")));
    let port_row = view()
        .child(setting_row(
            st.network.port,
            listening,
            view()
                .w(px(150.))
                .flex_row()
                .child(field(port, st.network.follow_profile)),
        ))
        .child(dynamic(move || {
            view().gap_2().when(port.get() != saved, |v| {
                v.pb_2()
                    .child(subtle(t().settings.network.port_hint))
                    .child(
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
            })
        }))
        .when(i.port_error.get(), |v| {
            v.child(warning(st.network.port_invalid))
        });
    view()
        .pb_1()
        .child(sub_group(st.network.takeover, takeover))
        .child(divider())
        .child(sub_group(
            st.network.ports,
            vec![
                port_row.into_element(),
                setting_toggle(
                    st.network.fallback,
                    hint(st.network.fallback_hint),
                    s.prefs.fallback,
                    true,
                    || {
                        session::send(Message::Set(Change::Fallback(
                            !session::status().prefs.fallback,
                        )))
                    },
                )
                .into_element(),
                setting_toggle(
                    st.network.allow_lan,
                    if s.prefs.allow_lan {
                        SettingHint::from(Some(lan_hint(s)))
                    } else {
                        hint(st.lan.off).restart(s.phase == Phase::Running)
                    },
                    s.prefs.allow_lan,
                    !s.library.busy && s.phase != Phase::Starting,
                    || {
                        session::send(Message::Set(Change::AllowLan(
                            !session::status().prefs.allow_lan,
                        )))
                    },
                )
                .into_element(),
                setting_toggle(
                    st.network.ipv6,
                    hint(st.network.ipv6_hint).restart(s.phase == Phase::Running),
                    s.prefs.ipv6,
                    !s.library.busy && s.phase != Phase::Starting,
                    || session::send(Message::Set(Change::Ipv6(!session::status().prefs.ipv6))),
                )
                .into_element(),
                setting_toggle(
                    st.network.sniffer,
                    hint(st.network.sniffer_hint).restart(s.phase == Phase::Running),
                    s.prefs.sniffer,
                    !s.library.busy && s.phase != Phase::Starting,
                    || {
                        session::send(Message::Set(Change::Sniffer(
                            !session::status().prefs.sniffer,
                        )))
                    },
                )
                .into_element(),
            ],
        ))
        .into_element()
}

/// Hosts that skip the system proxy; saving re-applies a system proxy that is on.
fn bypass_row(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
    let n = &t().settings.network;
    let value = i.bypass;
    let saved = s.bypass.join(", ");
    let active = s.network.system();
    let ready =
        s.phase != Phase::Starting && !s.proxy_authorizing && !s.tun_authorizing && !s.recovery;
    view()
        .child(setting_row(
            n.bypass,
            hint(if cfg!(windows) {
                n.bypass_hint_windows
            } else {
                n.bypass_hint_linux
            }),
            view()
                .w(px(240.))
                .flex_row()
                .child(field(value, n.bypass_placeholder)),
        ))
        .child(dynamic(move || {
            view().when(value.get() != saved, |v| {
                let v = v.when(active, |v| v.child(subtle(n.bypass_apply)));
                v.pb_2().child(
                    view()
                        .flex_row()
                        .gap_2()
                        .justify_end()
                        .child(action(t().common.cancel, true, {
                            let original = saved.clone();
                            move || {
                                value.set(original.clone());
                                i.bypass_error.set(false);
                            }
                        }))
                        .child(primary_action(t().common.save, ready, move || {
                            match clashlite::network::parse_bypass(&value.get_untracked()) {
                                Ok(list) => {
                                    i.bypass_error.set(false);
                                    session::send(Message::Bypass(list));
                                }
                                Err(_) => i.bypass_error.set(true),
                            }
                        })),
                )
            })
        }))
        .when(i.bypass_error.get(), |v| v.child(warning(n.bypass_invalid)))
        .into_element()
}

fn lan_hint(s: &clashlite::service::Status) -> String {
    let lan = &t().settings.lan;
    let state = match (
        s.phase == Phase::Running,
        clashlite::core::lan_address(),
        s.http_port,
    ) {
        (true, Some(ip), Some(port)) => lan.address(ip, port),
        _ => lan.pending.into(),
    };
    format!("{state}{}", lan.private_only)
}

impl Inputs {
    pub(in crate::ui) fn reset_dns(self, dns: &clashlite::dns::Settings) {
        self.dns_main
            .set(clashlite::dns::format_servers(&dns.nameserver));
        self.dns_fallback
            .set(clashlite::dns::format_servers(&dns.fallback));
        self.dns_policy
            .set(clashlite::dns::format_policy(&dns.policy));
        self.dns_filter
            .set(clashlite::dns::format_filter(&dns.fake_ip_filter));
        self.dns_error.set(String::new());
    }
    fn edited_dns(
        self,
        base: &clashlite::dns::Settings,
    ) -> Result<clashlite::dns::Settings, &'static str> {
        let next = clashlite::dns::Settings {
            custom: base.custom,
            nameserver: clashlite::dns::parse_servers(&self.dns_main.get_untracked())?,
            fallback: clashlite::dns::parse_servers(&self.dns_fallback.get_untracked())?,
            policy: clashlite::dns::parse_policy(&self.dns_policy.get_untracked())?,
            fake_ip: base.fake_ip,
            fake_ip_filter: clashlite::dns::parse_filter(&self.dns_filter.get_untracked())?,
            advanced: base.advanced.clone(),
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

pub(super) fn dns_card(i: Inputs, s: &clashlite::service::Status) -> impl IntoElement {
    let saved = s.dns.clone();
    let running = s.phase == Phase::Running;
    let ready = !s.library.busy && s.phase != Phase::Starting;
    let d = &t().settings.dns;
    let mut body = view().gap_3().child(setting_toggle(
        d.custom,
        hint(if saved.custom {
            d.custom_on
        } else {
            d.custom_off
        })
        .with_status(
            match (!saved.custom && i.dns_main.get().trim().is_empty(), running) {
                (true, true) => Some(d.main_restart),
                (true, false) => Some(d.main_needed),
                (false, true) => Some(t().settings.restart_notice),
                _ => None,
            },
        ),
        saved.custom,
        ready,
        {
            let saved = saved.clone();
            move || {
                if saved.custom {
                    session::send(Message::Dns(clashlite::dns::Settings {
                        custom: false,
                        ..saved.clone()
                    }));
                    return;
                }
                match i.edited_dns(&clashlite::dns::Settings {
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
        ))
        .child(labeled_field(
            d.fake_ip_filter,
            i.dns_filter,
            "*.lan, +.local, time.*.com",
        ));
    if clashlite::dns::FAKE_IP_SUPPORTED {
        let fake = saved.fake_ip;
        let base = saved.clone();
        body = body.child(setting_toggle(
            d.fake_ip,
            hint(d.fake_ip_hint).with_status(if !saved.custom {
                Some(d.custom_needed)
            } else if running {
                Some(t().settings.restart_notice)
            } else {
                None
            }),
            fake,
            ready && saved.custom,
            move || {
                session::send(Message::Dns(clashlite::dns::Settings {
                    fake_ip: !fake,
                    ..base.clone()
                }))
            },
        ));
    }
    let edited = i.dns_main.get() != clashlite::dns::format_servers(&saved.nameserver)
        || i.dns_fallback.get() != clashlite::dns::format_servers(&saved.fallback)
        || i.dns_policy.get() != clashlite::dns::format_policy(&saved.policy)
        || i.dns_filter.get() != clashlite::dns::format_filter(&saved.fake_ip_filter);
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
}

pub(super) fn geo_card(i: Inputs, s: &clashlite::service::Status) -> impl IntoElement {
    use clashlite::service::GeoRequest;
    let g = &t().geo;
    let state = s.geo.clone();
    let meta = &state.meta;
    let status = if meta.updated == 0 {
        g.bundled.to_owned()
    } else {
        let (y, m, d) = clashlite::logs::civil((meta.updated / 86400) as i64);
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
    view()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(view().flex_1().child(subtle(g.hint)))
                .child(status_badge(status, muted(), false)),
        )
        .child(setting_row(
            g.schedule,
            hint(g.schedule_hint),
            sliding_segmented(
                "settings-geo-days",
                [(0, g.off), (1, g.daily), (7, g.weekly), (30, g.monthly)]
                    .into_iter()
                    .map(|(days, label)| {
                        SegmentSpec::new(label, s.prefs.geo_days == days, !state.busy, move || {
                            session::send(Message::Set(Change::GeoDays(days)))
                        })
                    })
                    .collect(),
            ),
        ))
        .child(view().flex_row().child(field(i.geo_site, g.site_url)))
        .child(view().flex_row().child(field(i.geo_mmdb, g.mmdb_url)))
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
}

#[test]
fn dns_draft_round_trips_through_reset_and_edit() {
    let runtime = nsh_core::element::Runtime::default();
    let _entered = runtime.enter();
    let (owner, i) = nsh_core::element::create_root(Inputs::new);
    let saved = clashlite::dns::Settings {
        custom: true,
        nameserver: vec!["223.5.5.5".into(), "https://dns.example/dns-query".into()],
        fallback: vec!["1.1.1.1".into()],
        policy: vec![("+.corp.example".into(), vec!["192.0.2.1".into()])],
        fake_ip: true,
        fake_ip_filter: vec!["*.lan".into()],
        advanced: None,
    };
    i.dns_error.set("stale".into());
    i.reset_dns(&saved);
    assert_eq!(
        i.dns_main.get_untracked(),
        "223.5.5.5, https://dns.example/dns-query"
    );
    assert_eq!(i.dns_fallback.get_untracked(), "1.1.1.1");
    assert_eq!(i.dns_policy.get_untracked(), "+.corp.example=192.0.2.1");
    assert_eq!(i.dns_filter.get_untracked(), "*.lan");
    assert_eq!(i.dns_error.get_untracked(), "");
    assert_eq!(i.edited_dns(&saved), Ok(saved));
    owner.dispose();
}

#[test]
fn dns_draft_rejects_an_invalid_server() {
    let runtime = nsh_core::element::Runtime::default();
    let _entered = runtime.enter();
    let (owner, i) = nsh_core::element::create_root(Inputs::new);
    let saved = clashlite::dns::Settings {
        custom: true,
        nameserver: vec!["223.5.5.5".into()],
        ..Default::default()
    };
    i.reset_dns(&saved);
    i.dns_main.set("not a server".into());
    assert!(i.edited_dns(&saved).is_err());
    owner.dispose();
}

#[test]
fn lan_hint_reports_pending_when_not_running() {
    let lan = &t().settings.lan;
    let expected = format!("{}{}", lan.pending, lan.private_only);
    assert_eq!(lan_hint(&clashlite::service::Status::default()), expected);
}
