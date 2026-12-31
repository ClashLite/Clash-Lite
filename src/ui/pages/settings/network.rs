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

    // System proxy and TUN switches live on Home and Tray; Settings keeps the
    // bypass list, ports and traffic handling.
    let mut takeover = view().gap(px(2.));
    if !mobile && clashlite::network::supported() {
        takeover = takeover.child(bypass_row(i, s));
    }

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut ports_body = view()
        .gap(px(2.))
        .child(port_row(i, s, mobile))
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
        .when(!mobile, |v| v.child(lan_row(i, s)));

    #[cfg(windows)]
    if !mobile {
        use clashlite::preferences::EnvType;
        let current = s.prefs.env_type;
        let env_dropdown = dropdown(move || current.label().to_owned())
            .test_id("settings-env-type")
            .items(
                EnvType::ALL
                    .into_iter()
                    .map(|kind| nsh_base::SelectItem::new(kind.label(), kind.label()))
                    .collect::<Vec<_>>(),
            )
            .value(Some(SharedString::from(current.label())))
            .on_change(|value: &Option<SharedString>| {
                if let Some(next) = EnvType::ALL
                    .into_iter()
                    .find(|kind| value.as_deref() == Some(kind.label()))
                    && session::status().prefs.env_type != next
                {
                    session::send(Message::Set(Change::EnvType(next)));
                }
            })
            .w(px(160.));
        ports_body = ports_body.child(b4_row(
            st.network.env_type,
            Some(st.network.env_type_hint.to_owned()),
            env_dropdown,
        ));
    }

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
        ))
        .child(subscription_ua_row(i, s))
        .child(b4_nav_sub(
            t().studio.network,
            Some(st.network.advanced_subtitle.to_owned()),
            move || selected.set(Some(Tab::Network)),
        ));

    let out = view()
        .when(!mobile, |v| {
            v.child(split_section(
                ICON_GLOBE,
                st.network.takeover,
                true,
                false,
                narrow,
                takeover.into_element(),
            ))
        })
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
        ));
    #[cfg(target_os = "android")]
    let out = out.child(super::android_vpn::android_vpn_section(i, narrow));
    out.into_element()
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

/// Global default User-Agent applied to new imports and subscriptions without
/// a per-card User-Agent override.
fn subscription_ua_row(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
    let n = &t().settings.network;
    let value = i.default_ua;
    let saved = s.library.default_user_agent.clone().unwrap_or_default();
    let ua_shake = feedback::field_shake_motion(i.feedback, "settings-sub-ua");
    view()
        .gap(px(2.))
        .child(
            text(n.sub_ua)
                .text_size(px(TEXT_BODY))
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(subtle(n.sub_ua_hint))
        .child(
            view()
                .test_id("settings-sub-ua")
                .w_full()
                .relative()
                .bind_motion(&ua_shake)
                .child(field(value, clashlite::subscriptions::DEFAULT_USER_AGENT)),
        )
        .child(dynamic(move || {
            let current = value.get();
            let dirty = current.trim() != saved.trim();
            let can_reset = !saved.is_empty() || !current.trim().is_empty();
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .when(dirty || i.feedback.is_saved("settings-sub-ua"), |v| {
                    v.child(view().flex_1())
                        .when(can_reset, |v| {
                            v.child(action(n.sub_ua_reset, true, move || {
                                value.set(String::new());
                                i.default_ua_error.set(false);
                                i.clear_field_warn("settings-sub-ua");
                                session::send(Message::SubscriptionUserAgent(None));
                                i.feedback.mark_saved("settings-sub-ua");
                            }))
                        })
                        .child(action(t().common.cancel, true, {
                            let original = saved.clone();
                            move || {
                                value.set(original.clone());
                                i.default_ua_error.set(false);
                                i.clear_field_warn("settings-sub-ua");
                                i.feedback.clear_saved("settings-sub-ua");
                            }
                        }))
                        .child(feedback::save_feedback_button(
                            n.sub_ua_save,
                            t().common.saved,
                            true,
                            false,
                            i.feedback.is_saved("settings-sub-ua"),
                            96.,
                            move || match clashlite::subscriptions::sanitize_user_agent(Some(
                                value.get_untracked(),
                            )) {
                                Ok(ua) => {
                                    i.default_ua_error.set(false);
                                    i.clear_field_warn("settings-sub-ua");
                                    session::send(Message::SubscriptionUserAgent(ua));
                                    i.feedback.mark_saved("settings-sub-ua");
                                }
                                Err(err) => {
                                    i.default_ua_error.set(true);
                                    i.notify_field_warn("settings-sub-ua", err, true);
                                }
                            },
                        ))
                })
                .when(
                    !dirty && !i.feedback.is_saved("settings-sub-ua") && !saved.is_empty(),
                    |v| {
                        v.child(view().flex_1())
                            .child(action(n.sub_ua_reset, true, move || {
                                value.set(String::new());
                                i.default_ua_error.set(false);
                                i.clear_field_warn("settings-sub-ua");
                                session::send(Message::SubscriptionUserAgent(None));
                                i.feedback.mark_saved("settings-sub-ua");
                            }))
                    },
                )
        }))
        .when(i.default_ua_error.get(), |v| {
            v.child(warning(t().subscription.invalid_user_agent))
        })
        .into_element()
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
                                    match clashlite::network::parse_bypass(&value.get_untracked()) {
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
                                    }
                                },
                            ))
                    },
                )
                .when(
                    value.get() == saved && !i.feedback.is_saved("settings-bypass"),
                    |v| v.child(subtle(n.bypass_format_hint)),
                )
        }))
        .when(i.bypass_error.get(), |v| {
            let msg = if bypass_entry_count(&value.get()) > 64 {
                n.bypass_too_many
            } else {
                n.bypass_invalid
            };
            v.child(warning(msg))
        })
        .into_element()
}

fn copy_button(i: Inputs, key: &'static str, text: String, label: &'static str) -> AnyElement {
    let hover = hover_fill();
    button()
        .test_id(key)
        .accessibility_label(label)
        .tooltip(icon_tooltip(label))
        .w(px(28.))
        .h(px(28.))
        .flex_shrink(0.)
        .rounded(px(CONTROL_RADIUS))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(move |s| s.bg(hover))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .on_press(move || {
            let text = text.clone();
            run_task(i.owner, async move {
                let result = nsh_core::element::set_clipboard_text(text).await;
                if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                    i.notify_error(t().files.copy_failed);
                } else {
                    i.feedback.mark_copied(key);
                    i.notify_info(t().common.copy);
                }
            });
        })
        .child(dynamic(move || {
            feedback::copy_glyph(COPY, 14., muted(), i.feedback.is_copied(key))
        }))
        .into_element()
}

fn port_row(i: Inputs, s: &clashlite::service::Status, mobile: bool) -> AnyElement {
    let st = &t().settings;
    let n = &st.network;
    let port = i.port;
    let saved_text = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let saved_custom = s.prefs.mixed_port.is_some();
    if mobile && s.mobile_port_locked() {
        let listening =
            (s.phase == Phase::Running).then(|| n.listening(s.endpoint.replace("127.0.0.1:", "")));
        return b4_row(n.port, listening, subtle(n.port_locked)).into_element();
    }
    let custom = if mobile {
        !port.get().trim().is_empty()
    } else {
        i.port_custom_draft.get().unwrap_or(saved_custom)
    };
    let settled = s.phase != Phase::Starting;
    let port_shake = feedback::field_shake_motion(i.feedback, "settings-port");

    let mode_label = if custom {
        n.port_custom
    } else {
        n.follow_profile
    };
    let seed = s
        .http_port
        .map(|p| p.to_string())
        .unwrap_or_else(|| saved_text.clone());
    let mode_dropdown = dropdown(move || mode_label.to_owned())
        .test_id("settings-port-mode")
        .items(vec![
            nsh_base::SelectItem::new(n.follow_profile, "follow"),
            nsh_base::SelectItem::new(n.port_custom, "custom"),
        ])
        .value(Some(SharedString::from(if custom {
            "custom"
        } else {
            "follow"
        })))
        .on_change(move |value: &Option<SharedString>| {
            let next_custom = value.as_deref() == Some("custom");
            if next_custom && port.get_untracked().trim().is_empty() {
                port.set(seed.clone());
            }
            i.port_custom_draft.set(Some(next_custom));
        })
        .w(px(150.))
        .flex_shrink(0.);

    let mut controls = view()
        .flex_row()
        .items_center()
        .gap_2()
        .when(!mobile, |v| v.child(mode_dropdown));
    if custom || mobile {
        controls = controls.child(
            view()
                .w(px(96.))
                .flex_shrink(0.)
                .relative()
                .bind_motion(&port_shake)
                .flex_row()
                .child(field(port, if mobile { n.follow_profile } else { "7890" })),
        );
    }

    let listening_line: AnyElement = if s.phase == Phase::Running && !s.endpoint.is_empty() {
        let endpoint = s
            .endpoint
            .split(" · ")
            .map(|seg| seg.rsplit(' ').next().unwrap_or(seg).to_owned())
            .collect::<Vec<_>>()
            .join(" · ");
        view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(
                view()
                    .w(px(8.))
                    .h(px(8.))
                    .flex_shrink(0.)
                    .rounded(px(PILL_RADIUS))
                    .bg(mint()),
            )
            .child(
                text(n.listening_label)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted())
                    .number_of_lines(1),
            )
            .child(
                text(endpoint.clone())
                    .text_size(px(TEXT_SMALL))
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_color(ink())
                    .number_of_lines(1),
            )
            .child(copy_button(
                i,
                "settings-port-copy",
                endpoint,
                t().common.copy,
            ))
            .into_element()
    } else {
        subtle(n.port_pending).into_element()
    };

    let configured_line = s.prefs.mixed_port.and_then(|p| {
        let actual = s.http_port?;
        (p.get() != actual && s.phase == Phase::Running).then(|| n.port_configured(p.to_string()))
    });

    let target_edited = if custom {
        saved_text.is_empty() || port.get().trim() != saved_text
    } else {
        saved_custom
    };
    let mode_edited = custom != saved_custom;

    view()
        .child(b4_row(n.port, None, controls))
        .child(
            view()
                .flex_col()
                .gap(px(4.))
                .pb_2()
                .child(listening_line)
                .when_some(configured_line, |v, line| v.child(subtle(line))),
        )
        .child(dynamic(move || {
            view().when(
                target_edited || mode_edited || i.feedback.is_saved("settings-port"),
                |v| {
                    v.child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(subtle(if mobile {
                                n.port_hint_android
                            } else {
                                n.port_change_hint
                            }))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(action(t().common.cancel, true, {
                                        let original = saved_text.clone();
                                        move || {
                                            port.set(original.clone());
                                            i.port_custom_draft.set(None);
                                            i.port_error.set(false);
                                            i.clear_field_warn("settings-port");
                                            i.feedback.clear_saved("settings-port");
                                        }
                                    }))
                                    .child(feedback::save_feedback_button(
                                        n.save_port,
                                        t().common.saved,
                                        settled,
                                        false,
                                        i.feedback.is_saved("settings-port"),
                                        88.,
                                        move || {
                                            let use_custom = if mobile {
                                                !port.get_untracked().trim().is_empty()
                                            } else {
                                                i.port_custom_draft
                                                    .get_untracked()
                                                    .unwrap_or(saved_custom)
                                            };
                                            let parsed = if use_custom {
                                                let raw = port.get_untracked();
                                                let raw = raw.trim();
                                                let ok = !raw.is_empty()
                                                    && raw.len() <= 5
                                                    && raw.bytes().all(|c| c.is_ascii_digit());
                                                if !ok {
                                                    None
                                                } else {
                                                    match raw.parse::<std::num::NonZeroU16>() {
                                                        Ok(v) => Some(Some(v)),
                                                        Err(_) => None,
                                                    }
                                                }
                                            } else {
                                                Some(None)
                                            };
                                            match parsed {
                                                Some(value) => {
                                                    i.port_error.set(false);
                                                    i.clear_field_warn("settings-port");
                                                    session::send(Message::Set(Change::MixedPort(
                                                        value,
                                                    )));
                                                    i.feedback.mark_saved("settings-port");
                                                }
                                                None => {
                                                    i.port_error.set(true);
                                                    i.notify_field_warn(
                                                        "settings-port",
                                                        n.port_invalid,
                                                        true,
                                                    );
                                                }
                                            }
                                        },
                                    )),
                            ),
                    )
                },
            )
        }))
        .when(i.port_error.get(), |v| v.child(warning(n.port_invalid)))
        .into_element()
}

fn lan_row(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
    let lan = &t().settings.lan;
    let on = s.prefs.allow_lan;
    let address = match (
        s.phase == Phase::Running,
        clashlite::core::lan_address(),
        s.http_port,
    ) {
        (true, Some(ip), Some(port)) => Some(format!("{ip}:{port}")),
        _ => None,
    };
    let subtitle = if on { lan_hint(s) } else { lan.off.to_owned() };
    view()
        .child(b4_toggle(
            t().settings.network.allow_lan,
            Some(subtitle),
            on,
            !s.library.busy && s.phase != Phase::Starting,
            || {
                session::send(Message::Set(Change::AllowLan(
                    !session::status().prefs.allow_lan,
                )))
            },
        ))
        .when(on, |v| {
            v.when_some(address, |v, addr| {
                v.child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .pb_2()
                        .child(
                            text(addr.clone())
                                .text_size(px(TEXT_SMALL))
                                .text_color(ink())
                                .number_of_lines(1),
                        )
                        .child(copy_button(i, "settings-lan-copy", addr, t().common.copy)),
                )
            })
        })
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
        self.dns_main.set(dns.nameserver.join("\n"));
        self.dns_fallback.set(dns.fallback.join("\n"));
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
        let mut next = base.edited(
            &self.dns_main.get_untracked(),
            &self.dns_fallback.get_untracked(),
            Some(&self.dns_policy.get_untracked()),
            Some(&self.dns_filter.get_untracked()),
        )?;
        next.fake_ip = self.dns_fake_ip.get_untracked();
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

fn dns_field_header(label: &'static str, right: String) -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .pt_2()
        .child(
            text(label)
                .text_size(px(TEXT_BODY))
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(
            text(right)
                .text_size(px(TEXT_SMALL))
                .text_color(muted())
                .number_of_lines(1),
        )
        .into_element()
}

fn policy_row(i: Inputs) -> AnyElement {
    let d = &t().settings.dns;
    button()
        .test_id("settings-dns-policy-open")
        .accessibility_label(d.policy)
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
            let parsed = clashlite::dns::parse_policy(&i.dns_policy.get_untracked())
                .map(|list| {
                    list.into_iter()
                        .map(|(p, srv)| (p, srv.join(", ")))
                        .collect()
                })
                .unwrap_or_else(|_| {
                    i.dns_policy
                        .get_untracked()
                        .split([';', '\n'])
                        .map(str::trim)
                        .filter(|e| !e.is_empty())
                        .filter_map(|e| {
                            e.split_once('=')
                                .map(|(p, srv)| (p.trim().to_owned(), srv.trim().to_owned()))
                        })
                        .collect()
                });
            *i.dns_policy_rows.get_untracked().borrow_mut() = parsed;
            i.dns_policy_batch.set(false);
            i.dns_policy_error.set(String::new());
            i.dns_policy_rev
                .set(i.dns_policy_rev.get_untracked().wrapping_add(1));
            i.dns_policy_modal.set(true);
        })
        .child(
            text(d.policy)
                .text_size(px(TEXT_BODY))
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(dynamic(move || {
                    text(format!(
                        "{}  ›",
                        d.policy_count(policy_entry_count(&i.dns_policy.get()))
                    ))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted())
                    .number_of_lines(1)
                })),
        )
        .into_element()
}

fn policy_modal(i: Inputs) -> AnyElement {
    dynamic(move || {
        if !i.dns_policy_modal.get() {
            return view().into_element();
        }
        let d = &t().settings.dns;
        let batch = i.dns_policy_batch.get();
        let _ = i.dns_policy_rev.get();
        let rows_rc = i.dns_policy_rows.get();
        let row_count = rows_rc.borrow().len();
        let close = move || i.dns_policy_modal.set(false);

        let body_area: AnyElement = if batch {
            view()
                .w_full()
                .gap_2()
                .child(multiline_field(
                    i.dns_policy,
                    "+.corp.example=192.0.2.1",
                    160.,
                ))
                .child(subtle(d.policy_batch_hint))
                .into_element()
        } else {
            let mut col = view().w_full().gap_2();
            col = col.child(
                view()
                    .w_full()
                    .flex_row()
                    .gap_2()
                    .child(
                        text(d.policy_domain)
                            .flex_1()
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted())
                            .number_of_lines(1),
                    )
                    .child(
                        text(d.policy_server)
                            .flex_1()
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted())
                            .number_of_lines(1),
                    )
                    .child(view().w(px(32.))),
            );
            let mut list = view().w_full().gap_2();
            for idx in 0..row_count {
                let pattern_rc = rows_rc.clone();
                let pattern_change_rc = rows_rc.clone();
                let server_rc = rows_rc.clone();
                let server_change_rc = rows_rc.clone();
                let delete_rc = rows_rc.clone();
                list = list.child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            nsh_base::input()
                                .test_id("dns-policy-pattern")
                                .font_family("monospace")
                                .value(move || {
                                    pattern_rc
                                        .borrow()
                                        .get(idx)
                                        .map(|r| r.0.clone())
                                        .unwrap_or_default()
                                })
                                .on_change(move |v: &str| {
                                    let mut rows = pattern_change_rc.borrow_mut();
                                    if let Some(row) = rows.get_mut(idx) {
                                        row.0 = v.to_owned();
                                    }
                                })
                                .placeholder("+.corp.example")
                                .flex_1()
                                .min_w(px(0.))
                                .h(px(BTN_H))
                                .rounded(px(CONTROL_RADIUS))
                                .border_1()
                                .border_color(edge())
                                .bg(control())
                                .px_3(),
                        )
                        .child(
                            nsh_base::input()
                                .test_id("dns-policy-servers")
                                .font_family("monospace")
                                .value(move || {
                                    server_rc
                                        .borrow()
                                        .get(idx)
                                        .map(|r| r.1.clone())
                                        .unwrap_or_default()
                                })
                                .on_change(move |v: &str| {
                                    let mut rows = server_change_rc.borrow_mut();
                                    if let Some(row) = rows.get_mut(idx) {
                                        row.1 = v.to_owned();
                                    }
                                })
                                .placeholder("192.0.2.1")
                                .flex_1()
                                .min_w(px(0.))
                                .h(px(BTN_H))
                                .rounded(px(CONTROL_RADIUS))
                                .border_1()
                                .border_color(edge())
                                .bg(control())
                                .px_3(),
                        )
                        .child(
                            icon_button(
                                MINUS,
                                32.,
                                16.,
                                true,
                                false,
                                false,
                                d.policy_remove,
                                move || {
                                    delete_rc.borrow_mut().remove(
                                        idx.min(delete_rc.borrow().len().saturating_sub(1)),
                                    );
                                    i.dns_policy_rev
                                        .set(i.dns_policy_rev.get_untracked().wrapping_add(1));
                                },
                            )
                            .test_id("dns-policy-remove"),
                        ),
                );
            }
            col = col
                .child(scroll().max_h(px(280.)).child(list))
                .child(
                    button()
                        .test_id("dns-policy-add")
                        .h(px(32.))
                        .px_2()
                        .rounded(px(CONTROL_RADIUS))
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(hover_fill()))
                        .on_press({
                            let add_rc = rows_rc.clone();
                            move || {
                                add_rc.borrow_mut().push((String::new(), String::new()));
                                i.dns_policy_error.set(String::new());
                                i.dns_policy_rev
                                    .set(i.dns_policy_rev.get_untracked().wrapping_add(1));
                            }
                        })
                        .child(symbol(PLUS, 14., muted()))
                        .child(
                            text(d.policy_add)
                                .text_size(px(TEXT_SMALL))
                                .text_color(ink())
                                .number_of_lines(1),
                        ),
                )
                .child(subtle(d.policy_servers_hint));
            col.into_element()
        };

        let error = i.dns_policy_error.get();
        let footer_left: AnyElement = if batch {
            let structured_rc = rows_rc.clone();
            button()
                .accessibility_label(d.policy_structured)
                .h(px(BTN_H))
                .px_2()
                .rounded(px(CONTROL_RADIUS))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(hover_fill()))
                .active(|s| s.opacity(PRESSED_OPACITY))
                .on_press(move || {
                    match clashlite::dns::parse_policy(&i.dns_policy.get_untracked()) {
                        Ok(parsed) => {
                            *structured_rc.borrow_mut() = parsed
                                .into_iter()
                                .map(|(p, srv)| (p, srv.join(", ")))
                                .collect();
                            i.dns_policy_batch.set(false);
                            i.dns_policy_error.set(String::new());
                            i.dns_policy_rev
                                .set(i.dns_policy_rev.get_untracked().wrapping_add(1));
                        }
                        Err(e) => i.dns_policy_error.set(e.to_owned()),
                    }
                })
                .child(
                    text(d.policy_structured)
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .into_element()
        } else {
            let batch_rc = rows_rc.clone();
            button()
                .accessibility_label(d.policy_batch)
                .h(px(BTN_H))
                .px_2()
                .rounded(px(CONTROL_RADIUS))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(hover_fill()))
                .active(|s| s.opacity(PRESSED_OPACITY))
                .on_press(move || {
                    let rows = batch_rc.borrow().clone();
                    let text = rows
                        .iter()
                        .filter(|(p, s)| !p.trim().is_empty() || !s.trim().is_empty())
                        .map(|(p, s)| format!("{}={}", p.trim(), s.trim()))
                        .collect::<Vec<_>>()
                        .join("\n");
                    i.dns_policy.set(text);
                    i.dns_policy_batch.set(true);
                    i.dns_policy_error.set(String::new());
                })
                .child(
                    text(d.policy_batch)
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .into_element()
        };

        modal_shell(
            580.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            text(d.policy)
                                .text_size(px(TEXT_TITLE))
                                .font_weight(crate::ui::components::weight_semibold())
                                .text_color(ink())
                                .number_of_lines(1),
                        )
                        .child(dynamic({
                            let count_rc = rows_rc.clone();
                            move || {
                                let _ = i.dns_policy_rev.get();
                                text(format!(
                                    "{} / {}",
                                    count_rc.borrow().len(),
                                    clashlite::dns::MAX_POLICIES
                                ))
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted())
                                .number_of_lines(1)
                            }
                        })),
                )
                .child(subtle(d.policy_hint))
                .child(body_area)
                .when(!error.is_empty(), |v| v.child(warning(error.clone())))
                .child(view().w_full().h(px(1.)).bg(edge()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(footer_left)
                        .child(view().flex_1())
                        .child(action(t().common.cancel, true, close))
                        .child(primary_action(d.policy_complete, true, {
                            let complete_rc = rows_rc.clone();
                            move || {
                                if i.dns_policy_batch.get_untracked() {
                                    match clashlite::dns::parse_policy(
                                        &i.dns_policy.get_untracked(),
                                    ) {
                                        Ok(parsed) => {
                                            i.dns_policy
                                                .set(clashlite::dns::format_policy(&parsed));
                                            i.dns_policy_error.set(String::new());
                                            close();
                                        }
                                        Err(e) => i.dns_policy_error.set(e.to_owned()),
                                    }
                                } else {
                                    let rows = complete_rc.borrow().clone();
                                    let mut text = String::new();
                                    let mut failure: Option<String> = None;
                                    for (idx, (pattern, servers)) in rows.iter().enumerate() {
                                        if pattern.trim().is_empty() && servers.trim().is_empty() {
                                            continue;
                                        }
                                        let line = format!("{}={}", pattern.trim(), servers.trim());
                                        match clashlite::dns::parse_policy(&line) {
                                            Ok(_) => {
                                                if !text.is_empty() {
                                                    text.push_str("; ");
                                                }
                                                text.push_str(&line);
                                            }
                                            Err(e) => {
                                                failure = Some(format!("{} · {}", idx + 1, e));
                                                break;
                                            }
                                        }
                                    }
                                    match failure {
                                        Some(msg) => i.dns_policy_error.set(msg),
                                        None => match clashlite::dns::parse_policy(&text) {
                                            Ok(parsed) => {
                                                i.dns_policy
                                                    .set(clashlite::dns::format_policy(&parsed));
                                                i.dns_policy_error.set(String::new());
                                                close();
                                            }
                                            Err(e) => i.dns_policy_error.set(e.to_owned()),
                                        },
                                    }
                                }
                            }
                        })),
                ),
        )
        .into_element()
    })
    .into_element()
}

fn filter_modal(i: Inputs) -> AnyElement {
    dynamic(move || {
        if !i.dns_filter_modal.get() {
            return view().into_element();
        }
        let d = &t().settings.dns;
        let close = move || i.dns_filter_modal.set(false);
        let draft = i.dns_filter_draft.get();
        let count = clashlite::dns::parse_filter(&draft)
            .map(|l| l.len())
            .unwrap_or_else(|_| server_count(&draft));
        let error = i.dns_filter_error.get();
        let builtin_text = clashlite::dns::FAKE_IP_FILTER.join(", ");
        modal_shell(
            580.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            text(d.fake_ip_filter)
                                .text_size(px(TEXT_TITLE))
                                .font_weight(crate::ui::components::weight_semibold())
                                .text_color(ink())
                                .number_of_lines(1),
                        )
                        .child(
                            text(format!("{count} / {}", clashlite::dns::MAX_POLICIES))
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted())
                                .number_of_lines(1),
                        ),
                )
                .child(subtle(d.filter_hint))
                .child(multiline_field(i.dns_filter_draft, "*.lan", 150.))
                .child(
                    view()
                        .gap_1()
                        .child(
                            text(d.filter_builtin_list(clashlite::dns::FAKE_IP_FILTER.len()))
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted())
                                .number_of_lines(1),
                        )
                        .child(scroll().max_h(px(110.)).child(subtle(builtin_text))),
                )
                .when(!error.is_empty(), |v| v.child(warning(error.clone())))
                .child(view().w_full().h(px(1.)).bg(edge()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(action(d.filter_restore, true, move || {
                            i.dns_filter_draft
                                .set(clashlite::dns::FAKE_IP_FILTER.join("\n"));
                            i.dns_filter_error.set(String::new());
                        }))
                        .child(view().flex_1())
                        .child(action(t().common.cancel, true, close))
                        .child(primary_action(d.policy_complete, true, move || {
                            match clashlite::dns::parse_filter(&i.dns_filter_draft.get_untracked())
                            {
                                Ok(parsed) => {
                                    i.dns_filter.set(clashlite::dns::format_filter(&parsed));
                                    i.dns_filter_error.set(String::new());
                                    close();
                                }
                                Err(e) => i.dns_filter_error.set(e.to_owned()),
                            }
                        })),
                ),
        )
        .into_element()
    })
    .into_element()
}

pub(super) fn dns_section(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
    selected: Signal<Option<Tab>>,
) -> AnyElement {
    let saved = s.dns.clone();
    let saved_mode = dns_mode_of(saved.custom, s.prefs.secure_dns);
    let draft_mode = i.dns_mode_draft.get().unwrap_or(saved_mode);
    let saving = i.dns_saving.get();
    let ready = !s.library.busy && s.phase != Phase::Starting && !saving;
    let d = &t().settings.dns;
    let sys = &t().settings.system;

    let mode_hint = match draft_mode {
        1 => d.secure_detail.to_owned(),
        2 => d.custom_hint.to_owned(),
        _ => d.follow_hint.to_owned(),
    };

    let mode_row = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            text(d.mode)
                .text_size(px(TEXT_BODY))
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(sliding_segmented(
            "settings-dns-mode",
            [
                (0u8, d.mode_follow),
                (1u8, sys.secure_dns),
                (2u8, d.mode_custom),
            ]
            .into_iter()
            .map(|(mode, label)| {
                SegmentSpec::new(label, draft_mode == mode, ready, move || {
                    i.dns_mode_draft.set(Some(mode));
                    i.dns_error.set(String::new());
                })
                .test_id(match mode {
                    1 => "settings-dns-mode-secure",
                    2 => "settings-dns-mode-custom",
                    _ => "settings-dns-mode-follow",
                })
            })
            .collect(),
        ));

    let mut body = view().gap(px(2.)).child(mode_row).child(subtle(mode_hint));

    if draft_mode == 0 {
        let status_text = if saved.nameserver.is_empty() {
            d.custom_unset.to_owned()
        } else {
            d.custom_configured(saved.nameserver.len())
        };
        body = body.child(
            button()
                .test_id("settings-dns-follow-edit")
                .accessibility_label(d.edit_custom)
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
                    i.dns_mode_draft.set(Some(2));
                    i.dns_error.set(String::new());
                })
                .child(
                    text(d.edit_custom)
                        .text_size(px(TEXT_BODY))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .child(
                    text(format!("{status_text}  ›"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                ),
        );
    }

    if draft_mode == 2 {
        let main = i.dns_main;
        let fallback = i.dns_fallback;
        body = body
            .child(dynamic(move || {
                dns_field_header(
                    d.main,
                    format!("{}  {} / 8", d.required, server_count(&main.get())),
                )
            }))
            .child(multiline_field(i.dns_main, "223.5.5.5", 88.))
            .child(dynamic(move || {
                dns_field_header(
                    d.fallback,
                    format!("{}  {} / 8", d.optional, server_count(&fallback.get())),
                )
            }))
            .child(multiline_field(i.dns_fallback, d.optional, 52.))
            .child(policy_row(i));

        if clashlite::dns::FAKE_IP_SUPPORTED {
            body = body.child(b4_toggle(
                d.fake_ip,
                Some(d.fake_ip_hint.to_owned()),
                i.dns_fake_ip.get(),
                ready,
                move || {
                    i.dns_fake_ip.set(!i.dns_fake_ip.get_untracked());
                },
            ));
        }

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

    body = body.child(b4_nav_sub(
        t().studio.network,
        Some(t().settings.network.advanced_subtitle.to_owned()),
        move || selected.set(Some(Tab::Network)),
    ));

    let content = body;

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

pub(super) fn dns_footer(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
    let d = &t().settings.dns;
    let saved = s.dns.clone();
    let saved_mode = dns_mode_of(saved.custom, s.prefs.secure_dns);
    let draft_mode = i.dns_mode_draft.get().unwrap_or(saved_mode);
    let saving = i.dns_saving.get();
    let ready = !s.library.busy && s.phase != Phase::Starting && !saving;
    let running = s.phase == Phase::Running;
    let fields_edited = draft_mode == 2
        && (i.dns_main.get() != saved.nameserver.join("\n")
            || i.dns_fallback.get() != saved.fallback.join("\n")
            || i.dns_policy.get() != clashlite::dns::format_policy(&saved.policy)
            || i.dns_filter.get() != clashlite::dns::format_filter(&saved.fake_ip_filter)
            || i.dns_fake_ip.get() != saved.fake_ip);
    let edited = draft_mode != saved_mode || fields_edited;
    let error = i.dns_error.get();
    view()
        .test_id("settings-dns-footer")
        .gap_2()
        .when(!error.is_empty(), |v| v.child(warning(error)))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(action_icon(
                    ICON_REFRESH,
                    d.flush,
                    running && !saving,
                    || session::send(Message::FlushDns),
                ))
                .child(view().flex_1())
                .when(edited, |v| {
                    let original = saved.clone();
                    let base = saved.clone();
                    v.child(action(t().common.cancel, !saving, move || {
                        i.reset_dns(&original)
                    }))
                    .child(primary_action(d.save, ready, move || {
                        if i.dns_saving.get_untracked() {
                            return;
                        }
                        let mode = i.dns_mode_draft.get_untracked().unwrap_or_else(|| {
                            dns_mode_of(base.custom, session::status().prefs.secure_dns)
                        });
                        match i.edited_dns_mode(mode, &base) {
                            Ok((secure, settings)) => {
                                i.dns_error.set(String::new());
                                i.dns_saving.set(true);
                                session::send(Message::DnsMode(secure, settings));
                            }
                            Err(e) => i.dns_error.set(e.into()),
                        }
                    }))
                }),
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
    use clashlite::geo::source;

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
                            site: source(&i.geo_site.get_untracked(), &site),
                            mmdb: source(&i.geo_mmdb.get_untracked(), &mmdb),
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
        ..Default::default()
    };
    i.dns_error.set("stale".into());
    i.reset_dns(&saved);
    assert_eq!(
        i.dns_main.get_untracked(),
        "223.5.5.5\nhttps://dns.example/dns-query"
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
