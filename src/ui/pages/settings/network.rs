use super::*;
use crate::ui::features::Tab;

pub(super) fn network_tab(
    i: Inputs,
    s: &clashlite::service::Status,
    selected: Signal<Option<Tab>>,
    narrow: bool,
) -> AnyElement {
    network_view(i, s, selected, narrow, cfg!(target_os = "android"))
}

fn network_view(
    i: Inputs,
    s: &clashlite::service::Status,
    selected: Signal<Option<Tab>>,
    narrow: bool,
    mobile: bool,
) -> AnyElement {
    let st = &t().settings;

    // System proxy and TUN switches live on Home and Tray; Settings only keeps
    // bypass rules and the advanced DNS & TUN editor.
    let mut takeover = view().gap(px(2.));
    if !mobile && clashlite::network::supported() {
        takeover = takeover.child(bypass_row(i, s));
    }
    takeover = takeover.child(b4_nav(t().studio.network, move || {
        selected.set(Some(Tab::Network))
    }));

    let port = i.port;
    let saved = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let settled = s.phase != Phase::Starting;
    let listening = (s.phase == Phase::Running)
        .then(|| st.network.listening(s.endpoint.replace("127.0.0.1:", "")));
    let port_shake = feedback::field_shake_motion(i.feedback, "settings-port");
    let locked = mobile && s.mobile_port_locked();
    let port_row = view()
        .child(b4_row(
            st.network.port,
            listening,
            view()
                .w(px(140.))
                .relative()
                .bind_motion(&port_shake)
                .flex_row()
                .when(!locked, |v| v.child(field(port, st.network.follow_profile)))
                .when(locked, |v| {
                    v.justify_end().child(subtle(st.network.port_locked))
                }),
        ))
        .child(dynamic(move || {
            view().gap_2().when(
                !locked && (port.get() != saved || i.feedback.is_saved("settings-port")),
                |v| {
                    v.pb_2()
                        .child(subtle(if mobile {
                            st.network.port_hint_android
                        } else {
                            st.network.port_hint
                        }))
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
                                        i.clear_field_warn("settings-port");
                                        i.feedback.clear_saved("settings-port");
                                    }
                                }))
                                .child(feedback::save_feedback_button(
                                    t().settings.network.save_port,
                                    t().common.saved,
                                    settled,
                                    false,
                                    i.feedback.is_saved("settings-port"),
                                    88.,
                                    move || {
                                        let raw = port.get_untracked();
                                        let raw = raw.trim();
                                        let parsed = (raw.len() <= 5
                                            && raw.bytes().all(|c| c.is_ascii_digit()))
                                        .then(|| raw.parse().ok())
                                        .flatten();
                                        let err = !raw.is_empty() && parsed.is_none();
                                        i.port_error.set(err);
                                        if err {
                                            i.notify_field_warn(
                                                "settings-port",
                                                st.network.port_invalid,
                                                true,
                                            );
                                        } else {
                                            i.clear_field_warn("settings-port");
                                            session::send(Message::Set(Change::MixedPort(parsed)));
                                            i.feedback.mark_saved("settings-port");
                                        }
                                    },
                                )),
                        )
                },
            )
        }))
        .when(!locked && i.port_error.get(), |v| {
            v.child(warning(st.network.port_invalid))
        });

    let ports_body = view()
        .gap(px(2.))
        .child(port_row)
        .child(b4_toggle(
            st.network.fallback,
            Some(st.network.fallback_hint.to_owned()),
            s.prefs.fallback,
            true,
            || {
                session::send(Message::Set(Change::Fallback(
                    !session::status().prefs.fallback,
                )))
            },
        ))
        .when(!mobile, |v| {
            v.child(b4_toggle(
                st.network.allow_lan,
                Some(if s.prefs.allow_lan {
                    lan_hint(s)
                } else {
                    st.lan.off.to_owned()
                }),
                s.prefs.allow_lan,
                !s.library.busy && s.phase != Phase::Starting,
                || {
                    session::send(Message::Set(Change::AllowLan(
                        !session::status().prefs.allow_lan,
                    )))
                },
            ))
        })
        .child(b4_toggle(
            st.network.ipv6,
            None,
            s.prefs.ipv6,
            !s.library.busy && s.phase != Phase::Starting,
            || session::send(Message::Set(Change::Ipv6(!session::status().prefs.ipv6))),
        ))
        .child(b4_toggle(
            st.network.sniffer,
            Some(st.network.sniffer_hint.to_owned()),
            s.prefs.sniffer,
            !s.library.busy && s.phase != Phase::Starting,
            || {
                session::send(Message::Set(Change::Sniffer(
                    !session::status().prefs.sniffer,
                )))
            },
        ));

    let out = view()
        .child(split_section(
            ICON_GLOBE,
            st.network.takeover,
            true,
            false,
            narrow,
            takeover.into_element(),
        ))
        .child(split_section(
            ICON_LINK,
            st.network.ports,
            false,
            false,
            narrow,
            ports_body.into_element(),
        ));
    #[cfg(target_os = "android")]
    let out = out.child(super::android_vpn::android_vpn_section(i, narrow));
    out.into_element()
}

/// Hosts that skip the system proxy; saving re-applies a system proxy that is on.
fn bypass_row(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
    let n = &t().settings.network;
    let value = i.bypass;
    let saved = s.bypass.join(", ");
    let active = s.network.system();
    let ready =
        s.phase != Phase::Starting && !s.proxy_authorizing && !s.tun_authorizing && !s.recovery;
    let bypass_shake = feedback::field_shake_motion(i.feedback, "settings-bypass");
    view()
        .child(b4_row(
            n.bypass,
            None,
            view()
                .w(px(230.))
                .relative()
                .bind_motion(&bypass_shake)
                .flex_row()
                .child(field(value, n.bypass_placeholder)),
        ))
        .child(dynamic(move || {
            view().when(
                value.get() != saved || i.feedback.is_saved("settings-bypass"),
                |v| {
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
                                    i.clear_field_warn("settings-bypass");
                                    i.feedback.clear_saved("settings-bypass");
                                }
                            }))
                            .child(feedback::save_feedback_button(
                                t().common.save,
                                t().common.saved,
                                ready,
                                false,
                                i.feedback.is_saved("settings-bypass"),
                                80.,
                                move || match clashlite::network::parse_bypass(
                                    &value.get_untracked(),
                                ) {
                                    Ok(list) => {
                                        i.bypass_error.set(false);
                                        i.clear_field_warn("settings-bypass");
                                        session::send(Message::Bypass(list));
                                        i.feedback.mark_saved("settings-bypass");
                                    }
                                    Err(_) => {
                                        i.bypass_error.set(true);
                                        i.notify_field_warn(
                                            "settings-bypass",
                                            n.bypass_invalid,
                                            true,
                                        );
                                    }
                                },
                            )),
                    )
                },
            )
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

pub(super) fn dns_section(i: Inputs, s: &clashlite::service::Status, narrow: bool) -> AnyElement {
    let saved = s.dns.clone();
    let running = s.phase == Phase::Running;
    let ready = !s.library.busy && s.phase != Phase::Starting;
    let d = &t().settings.dns;
    let sys = &t().settings.system;

    let secure_dns_sub = if saved.custom {
        d.custom_priority.to_owned()
    } else {
        sys.secure_dns_hint.to_owned()
    };
    let custom_sub = if saved.custom {
        d.custom_on.to_owned()
    } else if i.dns_main.get().trim().is_empty() {
        if running {
            d.main_restart.to_owned()
        } else {
            d.main_needed.to_owned()
        }
    } else {
        d.custom_off.to_owned()
    };

    let mut body = view()
        .gap(px(2.))
        .child(b4_toggle(
            sys.secure_dns,
            Some(secure_dns_sub),
            s.prefs.secure_dns,
            ready && !saved.custom,
            || {
                session::send(Message::Set(Change::SecureDns(
                    !session::status().prefs.secure_dns,
                )))
            },
        ))
        .child(b4_row(
            d.main,
            None,
            view().w(px(230.)).flex_row().child(field(
                i.dns_main,
                "223.5.5.5, https://dns.example/dns-query",
            )),
        ))
        .child(b4_row(
            d.fallback,
            None,
            view()
                .w(px(230.))
                .flex_row()
                .child(field(i.dns_fallback, d.optional)),
        ))
        .child(b4_toggle(
            d.custom,
            Some(custom_sub),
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
        ))
        .child(b4_row(
            d.policy,
            None,
            view().w(px(230.)).flex_row().child(field(
                i.dns_policy,
                "+.corp.example=192.0.2.1; geosite:cn=223.5.5.5",
            )),
        ));

    if clashlite::dns::FAKE_IP_SUPPORTED {
        let fake = saved.fake_ip;
        let base = saved.clone();
        body = body.child(b4_toggle(
            d.fake_ip,
            Some(if !saved.custom {
                d.custom_needed.to_owned()
            } else {
                d.fake_ip_hint.to_owned()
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

    body = body.child(b4_row(
        d.fake_ip_filter,
        None,
        view()
            .w(px(230.))
            .flex_row()
            .child(field(i.dns_filter, "*.lan, +.local, time.*.com")),
    ));

    let edited = i.dns_main.get() != clashlite::dns::format_servers(&saved.nameserver)
        || i.dns_fallback.get() != clashlite::dns::format_servers(&saved.fallback)
        || i.dns_policy.get() != clashlite::dns::format_policy(&saved.policy)
        || i.dns_filter.get() != clashlite::dns::format_filter(&saved.fake_ip_filter);
    let error = i.dns_error.get();
    let content = body
        .when(!error.is_empty(), |v| v.child(warning(error)))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .pt_2()
                .child(action(d.flush, running, || {
                    session::send(Message::FlushDns)
                }))
                .child(view().flex_1())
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
                }),
        );

    split_section(
        ICON_DNS,
        t().settings.dns.title,
        false,
        false,
        narrow,
        content.into_element(),
    )
    .into_element()
}

pub(super) fn geo_section(i: Inputs, s: &clashlite::service::Status, narrow: bool) -> AnyElement {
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

    let body = view()
        .gap(px(4.))
        .child(b4_row(
            "GeoSite & GeoIP",
            Some(g.hint.to_owned()),
            text(status).text_size(px(TEXT_SMALL)).text_color(muted()),
        ))
        .child(b4_row(
            g.schedule,
            None,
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
        .child(
            view()
                .pt_1()
                .gap_2()
                .child(view().flex_row().child(field(i.geo_site, g.site_url)))
                .child(view().flex_row().child(field(i.geo_mmdb, g.mmdb_url))),
        )
        .when(!custom.is_empty(), |v| {
            v.child(subtle(custom.join("  ·  ")))
        })
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .pt_2()
                .child(action(g.reset, !state.busy && meta.updated != 0, || {
                    session::send(Message::Geo(GeoRequest::Reset))
                }))
                .child(view().flex_1())
                .child(primary_action(
                    if state.busy { g.updating } else { g.update },
                    !state.busy,
                    move || {
                        session::send(Message::Geo(GeoRequest::Update {
                            site: source(i.geo_site.get_untracked(), &site),
                            mmdb: source(i.geo_mmdb.get_untracked(), &mmdb),
                        }))
                    },
                )),
        );

    split_section(
        ICON_GLOBE,
        g.title,
        false,
        false,
        narrow,
        body.into_element(),
    )
    .into_element()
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

#[test]
fn mobile_network_keeps_port_locked_until_idle_and_hides_lan() {
    use crate::ui::tests::{install_demo_session, preview_session};
    use clashlite::service::Status;
    let _guard = preview_session();
    install_demo_session();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    #[component]
    fn PortPreview() -> impl IntoElement {
        let i = Inputs::new();
        i.port.set("8123".to_owned());
        let selected = signal(None);
        let state = signal(0);
        view()
            .w_full()
            .h_full()
            .child(action("next phase", true, move || {
                state.set(state.get_untracked() + 1)
            }))
            .child(dynamic(move || {
                let stage = state.get();
                let mut status = Status {
                    phase: match stage {
                        0 => Phase::Connecting,
                        1 => Phase::Starting,
                        2 => Phase::Running,
                        _ => Phase::Idle,
                    },
                    tun_authorizing: stage == 3,
                    proxy_authorizing: stage == 4,
                    recovery: stage == 5,
                    endpoint: "127.0.0.1:7890".into(),
                    ..Default::default()
                };
                status.prefs.allow_lan = true;
                network_view(i, &status, selected, true, true)
            }))
    }
    let config = nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(360.), px(840.)),
        ui_sets: vec![crate::ui::widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<PortPreview>())
    };
    let labels = &t().settings.network;
    let mut app = nsh_testing::Headless::start(config).unwrap();
    for _ in 0..6 {
        app.wait_for(labels.port_locked).unwrap();
        assert!(!app.shows(labels.allow_lan));
        assert!(!app.shows(labels.save_port));
        app.press("next phase").unwrap();
    }
    app.wait_for(labels.save_port).unwrap();
    assert!(!app.shows(labels.allow_lan));
    app.press(labels.save_port).unwrap();
    assert!(
        rx.try_iter()
            .any(|m| matches!(m,Message::Set(Change::MixedPort(Some(port))) if port.get()==8123))
    );
}
