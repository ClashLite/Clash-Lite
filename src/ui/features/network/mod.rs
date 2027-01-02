//! Compact DNS & TUN advanced settings modal styled with Clash Lite's native
//! card, segmented control, and setting-row primitives. Reads directly from
//! `session::status().dns` and commits via `Message::Dns`.

use crate::ui::Inputs;
use crate::ui::components::{
    CONTROL_RADIUS, SegmentSpec, TEXT_CAPTION, TEXT_SMALL, TEXT_TITLE, accent, action, card,
    compact, danger_color, divider, edge, ink, mint, modal_close, muted, primary_action,
    section_header, setting_row, setting_toggle, sliding_segmented, status_badge, surface,
    surface_alt, weight_semibold,
};
use crate::ui_shared::network::{diagnostic_hint, field_label};
use crate::ui_shared::tokens::{NETWORK_DIALOG_HEIGHT, NETWORK_DIALOG_WIDTH};
use clashlite::dns::TAILSCALE_ROUTE_EXCLUDES;
use clashlite::features::network::{
    FallbackFilter, NetworkConfig, TunConfig, ValidationError, validate_config,
};
use clashlite::i18n::t;
use clashlite::service::Message;
use clashlite::session;
use nsh_core::prelude::*;

fn loc(key: &'static str) -> &'static str {
    clashlite::i18n::feature_tr(clashlite::i18n::feature_locales::NETWORK, key).unwrap_or(key)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NetTab {
    Dns,
    Tun,
}

#[derive(Clone)]
struct DraftSignals {
    nameserver: Signal<String>,
    fallback: Signal<String>,
    enhanced_mode: Signal<usize>, // 0 inherit, 1 redir-host, 2 fake-ip
    fake_ip_range: Signal<String>,
    fake_ip_filter: Signal<String>,
    default_ns: Signal<String>,
    proxy_ns: Signal<String>,
    direct_ns: Signal<String>,
    respect_rules: Signal<bool>,
    ipv6_mode: Signal<usize>, // 0 follow, 1 on, 2 off
    fb_geoip: Signal<bool>,
    fb_code: Signal<String>,
    fb_ipcidr: Signal<String>,
    fb_domain: Signal<String>,
    policy: Signal<Vec<(String, String)>>,
    strict_route: Signal<bool>,
    mtu: Signal<String>,
    route_exclude: Signal<String>,
    advanced_open: Signal<bool>,
    tab: Signal<NetTab>,
}

impl DraftSignals {
    fn from_config(cfg: &NetworkConfig) -> Self {
        Self {
            nameserver: signal(cfg.nameserver.join("\n")),
            fallback: signal(cfg.fallback.join("\n")),
            enhanced_mode: signal(mode_to_idx(&cfg.enhanced_mode)),
            fake_ip_range: signal(cfg.fake_ip_range.clone()),
            fake_ip_filter: signal(cfg.fake_ip_filter.join("\n")),
            default_ns: signal(cfg.default_nameserver.join("\n")),
            proxy_ns: signal(cfg.proxy_server_nameserver.join("\n")),
            direct_ns: signal(cfg.direct_nameserver.join("\n")),
            respect_rules: signal(cfg.respect_rules),
            ipv6_mode: signal(match cfg.ipv6 {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            }),
            fb_geoip: signal(cfg.fallback_filter.geoip),
            fb_code: signal(cfg.fallback_filter.geoip_code.clone()),
            fb_ipcidr: signal(cfg.fallback_filter.ipcidr.join("\n")),
            fb_domain: signal(cfg.fallback_filter.domain.join("\n")),
            policy: signal(
                cfg.policy
                    .iter()
                    .map(|(p, s)| (p.clone(), s.join(", ")))
                    .collect(),
            ),
            strict_route: signal(cfg.tun.strict_route),
            mtu: signal(cfg.tun.mtu.to_string()),
            route_exclude: signal(cfg.tun.route_exclude_address.join("\n")),
            advanced_open: signal(has_advanced_values(cfg)),
            tab: signal(NetTab::Dns),
        }
    }

    fn reset_to(&self, cfg: &NetworkConfig) {
        self.nameserver.set(cfg.nameserver.join("\n"));
        self.fallback.set(cfg.fallback.join("\n"));
        self.enhanced_mode.set(mode_to_idx(&cfg.enhanced_mode));
        self.fake_ip_range.set(cfg.fake_ip_range.clone());
        self.fake_ip_filter.set(cfg.fake_ip_filter.join("\n"));
        self.default_ns.set(cfg.default_nameserver.join("\n"));
        self.proxy_ns.set(cfg.proxy_server_nameserver.join("\n"));
        self.direct_ns.set(cfg.direct_nameserver.join("\n"));
        self.respect_rules.set(cfg.respect_rules);
        self.ipv6_mode.set(match cfg.ipv6 {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        });
        self.fb_geoip.set(cfg.fallback_filter.geoip);
        self.fb_code.set(cfg.fallback_filter.geoip_code.clone());
        self.fb_ipcidr.set(cfg.fallback_filter.ipcidr.join("\n"));
        self.fb_domain.set(cfg.fallback_filter.domain.join("\n"));
        self.policy.set(
            cfg.policy
                .iter()
                .map(|(p, s)| (p.clone(), s.join(", ")))
                .collect(),
        );
        self.strict_route.set(cfg.tun.strict_route);
        self.mtu.set(cfg.tun.mtu.to_string());
        self.route_exclude
            .set(cfg.tun.route_exclude_address.join("\n"));
    }

    fn build(&self) -> (NetworkConfig, bool) {
        let mtu_parsed = self.mtu.get().trim().parse::<u16>();
        let mtu_valid = mtu_parsed.is_ok();
        let cfg = NetworkConfig {
            nameserver: parse_lines(&self.nameserver.get()),
            fallback: parse_lines(&self.fallback.get()),
            policy: self
                .policy
                .get()
                .into_iter()
                .map(|(p, s)| {
                    let servers = s
                        .split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                        .collect();
                    (p.trim().to_owned(), servers)
                })
                .collect(),
            enhanced_mode: idx_to_mode(self.enhanced_mode.get()).into(),
            fake_ip_range: self.fake_ip_range.get().trim().to_owned(),
            fake_ip_filter: parse_lines(&self.fake_ip_filter.get()),
            default_nameserver: parse_lines(&self.default_ns.get()),
            proxy_server_nameserver: parse_lines(&self.proxy_ns.get()),
            direct_nameserver: parse_lines(&self.direct_ns.get()),
            respect_rules: self.respect_rules.get(),
            fallback_filter: FallbackFilter {
                geoip: self.fb_geoip.get(),
                geoip_code: self.fb_code.get().trim().to_ascii_uppercase(),
                ipcidr: parse_lines(&self.fb_ipcidr.get()),
                domain: parse_lines(&self.fb_domain.get()),
            },
            tun: TunConfig {
                strict_route: self.strict_route.get(),
                mtu: mtu_parsed.unwrap_or(0),
                route_exclude_address: parse_lines(&self.route_exclude.get()),
            },
            ipv6: match self.ipv6_mode.get() {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            },
        };
        (cfg, mtu_valid)
    }

    fn validate(&self) -> (NetworkConfig, Vec<ValidationError>) {
        let (cfg, mtu_ok) = self.build();
        let mut errs = validate_config(&cfg);
        if !mtu_ok && !errs.iter().any(|e| e.code == "tun.mtu_range") {
            errs.push(ValidationError::new("tun.mtu_range", "tun.mtu"));
        }
        (cfg, errs)
    }
}

fn has_advanced_values(cfg: &NetworkConfig) -> bool {
    !cfg.default_nameserver.is_empty()
        || !cfg.proxy_server_nameserver.is_empty()
        || !cfg.direct_nameserver.is_empty()
        || cfg.respect_rules
        || cfg.ipv6.is_some()
        || cfg.fallback_filter != FallbackFilter::default()
}

fn mode_to_idx(mode: &str) -> usize {
    match mode {
        "redir-host" => 1,
        "fake-ip" => 2,
        _ => 0,
    }
}

fn idx_to_mode(idx: usize) -> &'static str {
    match idx {
        1 => "redir-host",
        2 => "fake-ip",
        _ => "inherit",
    }
}

fn parse_lines(raw: &str) -> Vec<String> {
    raw.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn multiline_field(
    label: &'static str,
    placeholder: &'static str,
    value: Signal<String>,
    min_h: f32,
    test_id: &'static str,
) -> AnyElement {
    view()
        .flex_1()
        .min_w(px(0.))
        .gap_1()
        .child(
            text(label)
                .text_size(px(TEXT_SMALL))
                .font_weight(weight_semibold())
                .text_color(ink()),
        )
        .child(
            nsh_base::input()
                .test_id(test_id)
                .value(move || value.get())
                .on_change(move |v: &str| value.set(v.to_owned()))
                .placeholder(placeholder)
                .multiline(true)
                .w_full()
                .min_w(px(0.))
                .min_h(px(min_h))
                .px_3()
                .py_2()
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(edge())
                .bg(surface_alt())
                .text_color(ink())
                .text_size(px(TEXT_SMALL)),
        )
        .into_element()
}

fn singleline_input(
    value: Signal<String>,
    placeholder: &'static str,
    width: Option<f32>,
    test_id: &'static str,
) -> AnyElement {
    let mut el = nsh_base::input()
        .test_id(test_id)
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(placeholder)
        .min_w(px(0.))
        .h(px(34.))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(surface_alt())
        .text_color(ink())
        .text_size(px(TEXT_SMALL));
    el = match width {
        Some(w) => el.w(px(w)),
        None => el.w_full(),
    };
    el.into_element()
}

fn dns_tab(d: DraftSignals) -> AnyElement {
    let mode_seg = dynamic({
        let mode = d.enhanced_mode;
        move || {
            let cur = mode.get();
            sliding_segmented(
                "network-enhanced-mode",
                vec![
                    SegmentSpec::new(loc("source_inherit"), cur == 0, true, move || mode.set(0)),
                    SegmentSpec::new("Redir-Host", cur == 1, true, move || mode.set(1)),
                    SegmentSpec::new("Fake-IP", cur == 2, true, move || mode.set(2)),
                ],
            )
            .into_element()
        }
    });

    let fake_ip_extra = dynamic({
        let d = d.clone();
        move || {
            if d.enhanced_mode.get() != 2 {
                return view().into_element();
            }
            view()
                .gap_3()
                .pt_2()
                .child(divider())
                .child(setting_row(
                    loc("dns_fake_ip_range"),
                    Some("198.18.0.1/16".to_owned()),
                    singleline_input(
                        d.fake_ip_range,
                        "198.18.0.1/16",
                        Some(180.),
                        "net-fake-ip-range",
                    ),
                ))
                .child(multiline_field(
                    loc("dns_fake_ip_filter"),
                    loc("list_hint"),
                    d.fake_ip_filter,
                    84.,
                    "net-fake-ip-filter",
                ))
                .into_element()
        }
    });

    let basic_card = card(
        view()
            .gap_3()
            .child(section_header(
                loc("dns_title"),
                Some(loc("dns_hint").to_owned()),
                None::<AnyElement>,
            ))
            .child(setting_row(loc("dns_enhanced"), None::<String>, mode_seg))
            .child(
                view()
                    .flex_row()
                    .gap_3()
                    .w_full()
                    .child(multiline_field(
                        loc("dns_nameserver"),
                        loc("list_hint"),
                        d.nameserver,
                        92.,
                        "net-nameserver",
                    ))
                    .child(multiline_field(
                        loc("dns_fallback"),
                        loc("list_hint"),
                        d.fallback,
                        92.,
                        "net-fallback",
                    )),
            )
            .child(fake_ip_extra),
    );

    let policy_card = card(
        view()
            .gap_3()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(section_header(
                        loc("policy_title"),
                        Some(loc("policy_hint").to_owned()),
                        None::<AnyElement>,
                    ))
                    .child(compact(loc("policy_add"), true, {
                        let policy = d.policy;
                        move || {
                            policy.update(|rows| {
                                rows.push((String::new(), loc("policy_add_servers").to_owned()));
                            });
                        }
                    })),
            )
            .child(dynamic({
                let policy = d.policy;
                move || {
                    let rows = policy.get();
                    if rows.is_empty() {
                        return text(loc("policy_empty"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted())
                            .into_element();
                    }
                    let total = rows.len();
                    let mut list = view().gap_2();
                    for (idx, (pat, srvs)) in rows.into_iter().enumerate() {
                        let pat_sig = signal(pat);
                        let srv_sig = signal(srvs);
                        let row = view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                nsh_base::input()
                                    .value(move || pat_sig.get())
                                    .on_change(move |v: &str| {
                                        pat_sig.set(v.to_owned());
                                        policy.update(|r| {
                                            if let Some(entry) = r.get_mut(idx) {
                                                entry.0 = v.to_owned();
                                            }
                                        });
                                    })
                                    .placeholder(loc("policy_pattern"))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h(px(32.))
                                    .px_2()
                                    .rounded(px(CONTROL_RADIUS))
                                    .border_1()
                                    .border_color(edge())
                                    .bg(surface_alt())
                                    .text_color(ink())
                                    .text_size(px(TEXT_SMALL)),
                            )
                            .child(
                                nsh_base::input()
                                    .value(move || srv_sig.get())
                                    .on_change(move |v: &str| {
                                        srv_sig.set(v.to_owned());
                                        policy.update(|r| {
                                            if let Some(entry) = r.get_mut(idx) {
                                                entry.1 = v.to_owned();
                                            }
                                        });
                                    })
                                    .placeholder(loc("policy_servers"))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h(px(32.))
                                    .px_2()
                                    .rounded(px(CONTROL_RADIUS))
                                    .border_1()
                                    .border_color(edge())
                                    .bg(surface_alt())
                                    .text_color(ink())
                                    .text_size(px(TEXT_SMALL)),
                            )
                            .child(compact("↑", idx > 0, move || {
                                policy.update(|r| {
                                    if idx > 0 && idx < r.len() {
                                        r.swap(idx - 1, idx);
                                    }
                                });
                            }))
                            .child(compact("↓", idx + 1 < total, move || {
                                policy.update(|r| {
                                    if idx + 1 < r.len() {
                                        r.swap(idx, idx + 1);
                                    }
                                });
                            }))
                            .child(compact("×", true, move || {
                                policy.update(|r| {
                                    if idx < r.len() {
                                        r.remove(idx);
                                    }
                                });
                            }));
                        list = list.child(row);
                    }
                    list.into_element()
                }
            })),
    );

    let advanced_card = card(
        view()
            .gap_3()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(section_header(
                        loc("sim_badge"),
                        Some(loc("fb_title").to_owned()),
                        None::<AnyElement>,
                    ))
                    .child(dynamic({
                        let open = d.advanced_open;
                        move || {
                            let is_open = open.get();
                            compact(if is_open { "▴" } else { "▾" }, true, move || {
                                open.set(!is_open)
                            })
                            .test_id("net-advanced-toggle")
                            .into_element()
                        }
                    })),
            )
            .child(dynamic({
                let d = d.clone();
                move || {
                    if !d.advanced_open.get() {
                        return view().into_element();
                    }
                    let ipv6_seg = dynamic({
                        let sig = d.ipv6_mode;
                        move || {
                            let cur = sig.get();
                            sliding_segmented(
                                "network-ipv6-mode",
                                vec![
                                    SegmentSpec::new(
                                        loc("source_inherit"),
                                        cur == 0,
                                        true,
                                        move || sig.set(0),
                                    ),
                                    SegmentSpec::new("IPv6 On", cur == 1, true, move || sig.set(1)),
                                    SegmentSpec::new("IPv6 Off", cur == 2, true, move || {
                                        sig.set(2)
                                    }),
                                ],
                            )
                            .into_element()
                        }
                    });
                    view()
                        .gap_3()
                        .child(divider())
                        .child(
                            view()
                                .flex_row()
                                .gap_3()
                                .w_full()
                                .child(multiline_field(
                                    loc("dns_default"),
                                    "223.5.5.5",
                                    d.default_ns,
                                    72.,
                                    "net-default-ns",
                                ))
                                .child(multiline_field(
                                    loc("dns_proxy"),
                                    loc("list_hint"),
                                    d.proxy_ns,
                                    72.,
                                    "net-proxy-ns",
                                ))
                                .child(multiline_field(
                                    loc("dns_direct"),
                                    loc("list_hint"),
                                    d.direct_ns,
                                    72.,
                                    "net-direct-ns",
                                )),
                        )
                        .child(setting_toggle(
                            loc("dns_respect_rules"),
                            None::<String>,
                            d.respect_rules.get(),
                            true,
                            {
                                let sig = d.respect_rules;
                                move || sig.set(!sig.get_untracked())
                            },
                        ))
                        .child(setting_row(loc("dns_ipv6"), None::<String>, ipv6_seg))
                        .child(divider())
                        .child(setting_toggle(
                            loc("fb_geoip"),
                            None::<String>,
                            d.fb_geoip.get(),
                            true,
                            {
                                let sig = d.fb_geoip;
                                move || sig.set(!sig.get_untracked())
                            },
                        ))
                        .child(setting_row(
                            loc("fb_code"),
                            None::<String>,
                            singleline_input(d.fb_code, "CN", Some(96.), "net-fb-code"),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap_3()
                                .w_full()
                                .child(multiline_field(
                                    loc("fb_ipcidr"),
                                    "240.0.0.0/4",
                                    d.fb_ipcidr,
                                    72.,
                                    "net-fb-ipcidr",
                                ))
                                .child(multiline_field(
                                    loc("fb_domain"),
                                    "+.google.com",
                                    d.fb_domain,
                                    72.,
                                    "net-fb-domain",
                                )),
                        )
                        .into_element()
                }
            })),
    );

    view()
        .gap_3()
        .child(basic_card)
        .child(policy_card)
        .child(advanced_card)
        .into_element()
}

fn tun_tab(d: DraftSignals) -> AnyElement {
    let notice = view()
        .px_3()
        .py_2()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(surface_alt())
        .child(
            text(loc("tun_hint"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );

    let tun_card = card(
        view()
            .gap_3()
            .child(section_header(loc("tun_title"), None, None::<AnyElement>))
            .child(dynamic({
                let sig = d.strict_route;
                move || {
                    setting_toggle(
                        loc("tun_strict_route"),
                        None::<String>,
                        sig.get(),
                        true,
                        move || sig.set(!sig.get_untracked()),
                    )
                }
            }))
            .child(setting_row(
                loc("tun_mtu"),
                Some("576 – 65535".to_owned()),
                singleline_input(d.mtu, "1500", Some(120.), "net-tun-mtu"),
            ))
            .child(divider())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(loc("tun_route_exclude"))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(weight_semibold())
                            .text_color(ink()),
                    )
                    .child(compact("+ Tailscale", true, {
                        let sig = d.route_exclude;
                        move || {
                            let mut items = parse_lines(&sig.get_untracked());
                            for cidr in TAILSCALE_ROUTE_EXCLUDES {
                                if !items.iter().any(|x| x.eq_ignore_ascii_case(cidr)) {
                                    items.push(cidr.to_owned());
                                }
                            }
                            sig.set(items.join("\n"));
                        }
                    })),
            )
            .child(
                nsh_base::input()
                    .test_id("net-tun-exclude")
                    .value(move || d.route_exclude.get())
                    .on_change(move |v: &str| d.route_exclude.set(v.to_owned()))
                    .placeholder(loc("list_hint"))
                    .multiline(true)
                    .w_full()
                    .min_w(px(0.))
                    .min_h(px(96.))
                    .px_3()
                    .py_2()
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(edge())
                    .bg(surface_alt())
                    .text_color(ink())
                    .text_size(px(TEXT_SMALL)),
            ),
    );

    view().gap_3().child(notice).child(tun_card).into_element()
}

pub(super) fn handle_escape() -> bool {
    false
}

pub(super) fn panel(inputs: Inputs, close: impl Fn() + Copy + 'static) -> AnyElement {
    let saved_dns = session::status().dns.clone();
    let initial = NetworkConfig::from_dns(&saved_dns);
    let d = DraftSignals::from_config(&initial);
    let baseline = initial.clone();

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_5()
        .py_3()
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(
                    text(loc("title"))
                        .text_size(px(TEXT_TITLE))
                        .font_weight(weight_semibold())
                        .text_color(ink()),
                )
                .child(
                    text(loc("sim_note"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(dynamic({
                    let d = d.clone();
                    let baseline = baseline.clone();
                    move || {
                        let (cfg, errs) = d.validate();
                        if !errs.is_empty() {
                            status_badge(loc("status_invalid").to_owned(), danger_color(), true)
                        } else if cfg != baseline {
                            status_badge(loc("status_dirty").to_owned(), accent(), true)
                        } else {
                            status_badge(loc("status_valid").to_owned(), mint(), true)
                        }
                    }
                }))
                .child(modal_close(close)),
        );

    let tabs = dynamic({
        let tab = d.tab;
        move || {
            let cur = tab.get();
            sliding_segmented(
                "network-panel-tabs",
                vec![
                    SegmentSpec::new(loc("tab_dns"), cur == NetTab::Dns, true, move || {
                        tab.set(NetTab::Dns)
                    }),
                    SegmentSpec::new(loc("tab_tun"), cur == NetTab::Tun, true, move || {
                        tab.set(NetTab::Tun)
                    }),
                ],
            )
            .into_element()
        }
    });

    let diagnostics = dynamic({
        let d = d.clone();
        move || {
            let (_, errs) = d.validate();
            if errs.is_empty() {
                return view().into_element();
            }
            let mut list = view().gap_1();
            for err in errs.into_iter().take(4) {
                let is_tun = err.path.starts_with("tun.");
                let is_adv = err.path.starts_with("dns.default_")
                    || err.path.starts_with("dns.proxy_")
                    || err.path.starts_with("dns.direct_")
                    || err.path.starts_with("dns.fallback_filter");
                let tab = d.tab;
                let adv = d.advanced_open;
                list = list.child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .on_press(move || {
                            tab.set(if is_tun { NetTab::Tun } else { NetTab::Dns });
                            if is_adv {
                                adv.set(true);
                            }
                        })
                        .child(
                            text(format!(
                                "{} · {}",
                                field_label(&err.path),
                                diagnostic_hint(err.code)
                            ))
                            .text_size(px(TEXT_SMALL))
                            .text_color(danger_color()),
                        ),
                );
            }
            view()
                .px_3()
                .py_2()
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(danger_color())
                .bg(surface_alt())
                .child(list)
                .into_element()
        }
    });

    let body = dynamic({
        let d = d.clone();
        move || match d.tab.get() {
            NetTab::Dns => dns_tab(d.clone()),
            NetTab::Tun => tun_tab(d.clone()),
        }
    });

    let footer = dynamic({
        let d = d.clone();
        let baseline = baseline.clone();
        move || {
            let (cfg, errs) = d.validate();
            let valid = errs.is_empty();
            let dirty = cfg != baseline;
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(action(loc("action_reset"), true, {
                            let d = d.clone();
                            move || d.reset_to(&NetworkConfig::default())
                        }))
                        .when(dirty, |v| {
                            let d = d.clone();
                            let baseline = baseline.clone();
                            v.child(action(loc("action_discard"), true, move || {
                                d.reset_to(&baseline)
                            }))
                        }),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(action(t().common.cancel, true, close))
                        .child(primary_action(loc("action_apply"), valid, {
                            let d = d.clone();
                            let saved_dns = saved_dns.clone();
                            move || {
                                let (cfg, errs) = d.validate();
                                if !errs.is_empty() {
                                    return;
                                }
                                if let Ok(next_dns) = cfg.into_dns(&saved_dns) {
                                    session::send(Message::Dns(next_dns));
                                    inputs.notify(loc("native_saved"));
                                    close();
                                }
                            }
                        })),
                )
                .into_element()
        }
    });

    view()
        .test_id("network-panel")
        .flex_col()
        .w_full()
        .max_w(px(NETWORK_DIALOG_WIDTH))
        .h_full()
        .max_h(px(NETWORK_DIALOG_HEIGHT))
        .min_h(px(0.))
        .rounded(px(16.))
        .border_1()
        .border_color(edge())
        .bg(surface())
        .text_color(ink())
        .shadow_lg()
        .overflow_hidden()
        .child(header)
        .child(divider())
        .child(
            view()
                .px_5()
                .pt_3()
                .pb_2()
                .gap_2()
                .child(tabs)
                .child(diagnostics),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .scrollbar(true)
                .child(view().px_5().pb_4().pt_1().child(body)),
        )
        .child(divider())
        .child(view().px_5().py_3().child(footer))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_codec_trims_blank_lines() {
        assert_eq!(
            parse_lines("203.0.113.1\n\n 203.0.113.2 \n"),
            vec!["203.0.113.1", "203.0.113.2"]
        );
    }

    #[test]
    fn locale_tables_are_parseable_and_have_identical_keys() {
        let table = clashlite::i18n::feature_locales::NETWORK;
        assert!(!table.is_empty());
        assert_eq!(
            clashlite::i18n::feature_lookup(table, "en", "title"),
            Some("DNS and TUN advanced settings")
        );
        assert!(
            table
                .iter()
                .all(|(_, en, zh)| !en.is_empty() && !zh.is_empty())
        );
    }
}
