use super::*;
use crate::ui::features::Tab;

pub(super) fn network_tab(
    i: Inputs,
    s: &clashlite::service::Status,
    selected: Signal<Option<Tab>>,
    narrow: bool,
) -> AnyElement {
    let st = &t().settings;

    // System proxy and TUN switches live on Home and Tray; Settings keeps the
    // bypass list, ports and traffic handling.
    let mut takeover = view().gap(px(2.));
    if clashlite::network::supported() {
        takeover = takeover.child(bypass_row(i, s));
    }

    let ports_body = view()
        .gap(px(2.))
        .child(port_row(i, s))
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
        .child(lan_row(i, s));

    let traffic_body = view()
        .gap(px(2.))
        .child(b4_toggle(
            st.network.ipv6,
            Some(st.network.ipv6_hint.to_owned()),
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

    view()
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
        ))
        .child(split_section(
            SLIDERS,
            st.network.traffic,
            false,
            false,
            narrow,
            traffic_body.into_element(),
        ))
        .into_element()
}

/// Number of distinct bypass entries in typed text (parse failure still counts
/// tokens so the counter stays useful while correcting a bad entry).
fn bypass_entry_count(text: &str) -> usize {
    if let Ok(list) = clashlite::network::parse_bypass(text) {
        return list.len();
    }
    let mut seen: Vec<String> = Vec::new();
    for host in text.split(|c: char| matches!(c, ',' | ';') || c.is_whitespace()) {
        if !host.is_empty() && !seen.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            seen.push(host.to_owned());
        }
    }
    seen.len()
}

/// Hosts that skip the system proxy; saving re-applies a system proxy that is on.
fn bypass_row(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
    let n = &t().settings.network;
    let value = i.bypass;
    let saved = s.bypass.join("\n");
    let active = s.network.system();
    let ready =
        s.phase != Phase::Starting && !s.proxy_authorizing && !s.tun_authorizing && !s.recovery;
    let bypass_shake = feedback::field_shake_motion(i.feedback, "settings-bypass");
    view()
        .gap(px(2.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(n.bypass)
                        .text_size(px(TEXT_BODY))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .child(dynamic(move || {
                    text(format!("{} / 64", bypass_entry_count(&value.get())))
                        .test_id("settings-bypass-count")
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1)
                })),
        )
        .child(subtle(n.bypass_tun_hint))
        .child(
            view()
                .w_full()
                .relative()
                .bind_motion(&bypass_shake)
                .child(multiline_field(value, n.bypass_placeholder, 72.)),
        )
        .child(dynamic(move || {
            let too_many = bypass_entry_count(&value.get_untracked()) > 64;
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .when(
                    value.get() != saved || i.feedback.is_saved("settings-bypass"),
                    |v| {
                        let v = v;
                        let v = v.when(active, |v| v.child(subtle(n.bypass_apply)));
                        v.child(view().flex_1())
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
                                n.bypass_save,
                                t().common.saved,
                                ready,
                                false,
                                i.feedback.is_saved("settings-bypass"),
                                96.,
                                move || {
                                    if too_many {
                                        i.bypass_error.set(true);
                                        i.notify_field_warn(
                                            "settings-bypass",
                                            n.bypass_too_many,
                                            true,
                                        );
                                        return;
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

/// Effective resolution mode: 0 follow profile, 1 encrypted, 2 custom.
/// Custom wins when both legacy flags are on, matching `core::prepare`.
fn dns_mode_of(custom: bool, secure: bool) -> u8 {
    if custom {
        2
    } else if secure {
        1
    } else {
        0
    }
}

fn server_count(text: &str) -> usize {
    if let Ok(list) = clashlite::dns::parse_servers(text) {
        return list.len();
    }
    text.split(|c: char| matches!(c, ',' | ';') || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .count()
}

fn policy_entry_count(text: &str) -> usize {
    if let Ok(list) = clashlite::dns::parse_policy(text) {
        return list.len();
    }
    text.split([';', '\n'])
        .filter(|e| !e.trim().is_empty())
        .count()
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
        self.dns_fake_ip.set(dns.fake_ip);
        self.dns_mode_draft.set(None);
        self.dns_saving.set(false);
        self.dns_policy_modal.set(false);
        self.dns_filter_modal.set(false);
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
            fake_ip: self.dns_fake_ip.get_untracked(),
            fake_ip_filter: clashlite::dns::parse_filter(&self.dns_filter.get_untracked())?,
            advanced: base.advanced.clone(),
        };
        next.validate()?;
        Ok(next)
    }

    /// Builds the atomic (secure flag, settings) pair for a draft mode while
    /// keeping the saved custom payload intact in follow/secure modes.
    fn edited_dns_mode(
        self,
        mode: u8,
        base: &clashlite::dns::Settings,
    ) -> Result<(bool, clashlite::dns::Settings), &'static str> {
        match mode {
            1 => Ok((
                true,
                clashlite::dns::Settings {
                    custom: false,
                    ..base.clone()
                },
            )),
            2 => {
                let mut next = self.edited_dns(base)?;
                next.custom = true;
                next.validate()?;
                Ok((false, next))
            }
            _ => Ok((
                false,
                clashlite::dns::Settings {
                    custom: false,
                    ..base.clone()
                },
            )),
        }
    }
}

pub(super) fn dns_section(i: Inputs, s: &clashlite::service::Status, narrow: bool) -> AnyElement {
    let saved = s.dns.clone();
    let saved_mode = dns_mode_of(saved.custom, s.prefs.secure_dns);
    let draft_mode = i.dns_mode_draft.get().unwrap_or(saved_mode);
    let running = s.phase == Phase::Running;
    let saving = i.dns_saving.get();
    let ready = !s.library.busy && s.phase != Phase::Starting && !saving;
    let d = &t().settings.dns;
    let sys = &t().settings.system;

    let mode_hint = match draft_mode {
        1 => d.secure_detail.to_owned(),
        2 => d.custom_hint.to_owned(),
        _ => d.follow_hint.to_owned(),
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

        let filter = i.dns_filter;
        body = body.child(
            button()
                .test_id("settings-dns-filter-open")
                .accessibility_label(d.fake_ip_filter)
                .w_full()
                .min_h(px(44.))
                .rounded(px(CONTROL_RADIUS))
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .cursor_pointer()
                .hover(|s| s.bg(hover_fill()))
                .active(|s| s.opacity(PRESSED_OPACITY))
                .on_press(move || {
                    let current = filter.get_untracked();
                    i.dns_filter_draft.set(if current.trim().is_empty() {
                        clashlite::dns::FAKE_IP_FILTER.join("\n")
                    } else {
                        current
                    });
                    i.dns_filter_error.set(String::new());
                    i.dns_filter_modal.set(true);
                })
                .child(
                    text(d.fake_ip_filter)
                        .text_size(px(TEXT_BODY))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .child(dynamic(move || {
                    let current = filter.get();
                    let label = if current.trim().is_empty() {
                        d.filter_builtin(clashlite::dns::FAKE_IP_FILTER.len())
                    } else {
                        let count = clashlite::dns::parse_filter(&current)
                            .map(|l| l.len())
                            .unwrap_or_else(|_| server_count(&current));
                        d.filter_custom(count)
                    };
                    text(format!("{label}  ›"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1)
                })),
        );
    }

    body = body.child(b4_nav_sub(t().studio.network, None, move || {
        selected.set(Some(Tab::Network))
    }));

    let fields_edited = draft_mode == 2
        && (i.dns_main.get() != clashlite::dns::format_servers(&saved.nameserver)
            || i.dns_fallback.get() != clashlite::dns::format_servers(&saved.fallback)
            || i.dns_policy.get() != clashlite::dns::format_policy(&saved.policy)
            || i.dns_filter.get() != clashlite::dns::format_filter(&saved.fake_ip_filter)
            || i.dns_fake_ip.get() != saved.fake_ip);
    let edited = draft_mode != saved_mode || fields_edited;
    let error = i.dns_error.get();
    let content = body
        .when(!error.is_empty(), |v| v.child(warning(error)))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .pt_2()
                .child(action(d.flush, running && !saving, || {
                    session::send(Message::FlushDns)
                }))
                .child(view().flex_1())
                .when(edited, |v| {
                    let original = saved.clone();
                    let base = saved.clone();
                    v.child(action(t().common.cancel, !saving, move || {
                        i.reset_dns(&original)
                    }))
                    .child(primary_action(d.save, ready, move || {
                        match i.edited_dns(&base) {
                            Ok(next) => {
                                i.dns_error.set(String::new());
                                i.dns_saving.set(true);
                                session::send(Message::DnsMode(secure, settings));
                            }
                            Err(e) => i.dns_error.set(e.into()),
                        }
                    }))
                }),
        );

    view()
        .child(split_section(
            ICON_DNS,
            t().settings.dns.title,
            false,
            false,
            narrow,
            content.into_element(),
        ))
        .child(policy_modal(i))
        .child(filter_modal(i))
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
    assert!(i.dns_fake_ip.get_untracked());
    assert_eq!(i.edited_dns(&saved), Ok(saved.clone()));
    assert_eq!(i.edited_dns_mode(2, &saved), Ok((false, saved.clone())));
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
fn dns_mode_precedence_and_payload_retention() {
    assert_eq!(dns_mode_of(true, true), 2);
    assert_eq!(dns_mode_of(true, false), 2);
    assert_eq!(dns_mode_of(false, true), 1);
    assert_eq!(dns_mode_of(false, false), 0);
    let runtime = nsh_core::element::Runtime::default();
    let _entered = runtime.enter();
    let (owner, i) = nsh_core::element::create_root(Inputs::new);
    let saved = clashlite::dns::Settings {
        custom: true,
        nameserver: vec!["223.5.5.5".into()],
        ..Default::default()
    };
    i.reset_dns(&saved);
    let (secure, follow) = i.edited_dns_mode(0, &saved).unwrap();
    assert!(!secure && !follow.custom);
    assert_eq!(follow.nameserver, saved.nameserver);
    let (secure, encrypted) = i.edited_dns_mode(1, &saved).unwrap();
    assert!(secure && !encrypted.custom);
    assert_eq!(encrypted.nameserver, saved.nameserver);
    owner.dispose();
}

#[test]
fn lan_hint_reports_pending_when_not_running() {
    let lan = &t().settings.lan;
    let expected = format!("{}{}", lan.pending, lan.private_only);
    assert_eq!(lan_hint(&clashlite::service::Status::default()), expected);
}
