use super::*;
#[cfg(target_os = "macos")]
#[test]
fn macos_tun_pins_default_dns_before_hot_switch() {
    let (mut v, ..) = prepare(
        "mode: direct",
        1,
        "test",
        Preferences::default(),
        &Default::default(),
    )
    .unwrap();
    assert!(v.get("dns").is_none());
    prepare_tun_dns(&mut v, || {
        vec!["192.0.2.53".to_owned(), "2001:db8::53".to_owned()]
    });
    assert_eq!(v["dns"]["enable"], true);
    assert_eq!(
        v["dns"]["nameserver"],
        serde_yaml::to_value(TUN_DOMESTIC_DOH).unwrap()
    );
    assert_eq!(
        v["dns"]["default-nameserver"],
        serde_yaml::to_value(["192.0.2.53", "2001:db8::53", "223.5.5.5", "119.29.29.29"]).unwrap()
    );
    assert_eq!(
        v["dns"]["proxy-server-nameserver"],
        serde_yaml::to_value(["192.0.2.53", "2001:db8::53", "223.5.5.5", "119.29.29.29"]).unwrap()
    );
    assert_eq!(
        v["dns"]["direct-nameserver"],
        serde_yaml::to_value(["192.0.2.53", "2001:db8::53", "223.5.5.5", "119.29.29.29"]).unwrap()
    );
    assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
    assert_eq!(v["dns"]["fake-ip-range"], "198.18.0.1/16");
    assert!(v["dns"].get("fallback").is_none());
    assert_eq!(v["sniffer"]["enable"], true);
    assert_eq!(v["sniffer"]["override-destination"], true);
    assert!(v["dns"].get("listen").is_none());
    assert_eq!(v["tun"]["enable"], false);
    assert!(v["tun"].get("stack").is_none());
    assert_eq!(v["tun"]["strict-route"], true);
    assert_eq!(
        v["tun"]["dns-hijack"],
        serde_yaml::to_value(["any:53", "tcp://any:53"]).unwrap()
    );
}

#[cfg(not(target_os = "android"))]
#[test]
fn tun_excludes_tailscale_domains_and_routes_preserving_user_entries() {
    let mut v = Value::Mapping(Default::default());
    v["tun"]["route-exclude-address"] = serde_yaml::to_value(["192.0.2.0/24"]).unwrap();
    prepare_tun_dns(&mut v, Vec::new);
    let filter = v["dns"]["fake-ip-filter"].as_sequence().unwrap();
    for domain in ["+.tailscale.com", "+.tailscale.io", "+.ts.net"] {
        assert!(filter.contains(&Value::String(domain.into())), "{domain}");
    }
    assert_eq!(
        v["tun"]["route-exclude-address"],
        serde_yaml::to_value(["192.0.2.0/24", "100.64.0.0/10", "fd7a:115c:a1e0::/48"]).unwrap()
    );

    let mut v4_only = Value::Mapping(Default::default());
    v4_only["ipv6"] = false.into();
    prepare_tun_dns(&mut v4_only, Vec::new);
    assert_eq!(
        v4_only["tun"]["route-exclude-address"],
        serde_yaml::to_value(["100.64.0.0/10"]).unwrap()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_tun_falls_back_to_public_dns_without_system_resolver() {
    let mut v = Value::Mapping(Default::default());
    prepare_tun_dns(&mut v, Vec::new);
    assert_eq!(
        v["dns"]["direct-nameserver"],
        serde_yaml::to_value(FALLBACK_DNS).unwrap()
    );
    assert_eq!(
        v["dns"]["proxy-server-nameserver"],
        serde_yaml::to_value(FALLBACK_DNS).unwrap()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_scutil_dns_drops_tun_and_link_local_resolvers() {
    let text = "\
DNS configuration\n\nresolver #1\n  nameserver[0] : 198.18.0.2\n  if_index : 26 (utun7)\n  order : 1\n\nresolver #2\n  nameserver[0] : 198.18.0.2\n  if_index : 26 (utun7)\n  order : 200000\n\nDNS configuration (for scoped queries)\n\nresolver #1\n  nameserver[0] : fe80::1%en0\n  nameserver[1] : 192.168.3.1\n  nameserver[2] : 2001:db8::53%en0\n  if_index : 7 (en0)\n\nresolver #2\n  nameserver[0] : 198.18.0.2\n  if_index : 26 (utun7)\n";
    assert_eq!(
        parse_scutil_dns(text),
        vec!["192.168.3.1".to_owned(), "2001:db8::53".to_owned()]
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_physical_dns_stays_stable_across_tun_and_tailscale() {
    // Shape of scutil --dns with Tailscale on: utun11 carries MagicDNS,
    // while en0 still owns the physical network resolver.
    let scutil = "\
DNS configuration

resolver #1
  nameserver[0] : 100.100.100.100
  nameserver[1] : fd7a:115c:a1e0::53
  if_index : 32 (utun11)
  flags    : Supplemental, Request A records, Request AAAA records
  order    : 102400

resolver #2
  nameserver[0] : fe80::1c8e:2aff:feed:4064%en0
  nameserver[1] : 172.20.10.1
  if_index : 11 (en0)
  flags    : Request A records, Request AAAA records
  order    : 200000

DNS configuration (for scoped queries)

resolver #1
  nameserver[0] : fe80::1c8e:2aff:feed:4064%en0
  nameserver[1] : 172.20.10.1
  if_index : 11 (en0)
  flags    : Scoped, Request A records, Request AAAA records

resolver #2
  nameserver[0] : 100.100.100.100
  nameserver[1] : fd7a:115c:a1e0::53
  if_index : 32 (utun11)
  flags    : Scoped, Request A records, Request AAAA records
";
    // With TUN on, scutil adds Concord's global resolver; the physical
    // interface resolver and the filtered Tailscale one are unchanged.
    let with_tun = "\
DNS configuration

resolver #0
  nameserver[0] : 198.18.0.2
  nameserver[1] : fdfe:dcba:9876::2
  order : 100000

resolver #1
  nameserver[0] : 100.100.100.100
  nameserver[1] : fd7a:115c:a1e0::53
  if_index : 32 (utun11)
  order : 102400

resolver #2
  nameserver[0] : fe80::1c8e:2aff:feed:4064%en0
  nameserver[1] : 172.20.10.1
  if_index : 11 (en0)
  order : 200000
";
    assert_eq!(parse_scutil_dns(scutil), ["172.20.10.1"]);
    assert_eq!(parse_scutil_dns(with_tun), parse_scutil_dns(scutil));
    // The resolv.conf supplement holds Tailscale's primary resolver but
    // is not the physical-network watch set.
    assert_eq!(
        parse_resolv_conf("nameserver 100.100.100.100\nnameserver fd7a:115c:a1e0::53\n"),
        ["100.100.100.100", "fd7a:115c:a1e0::53"]
    );
    let switched_network = scutil.replace("172.20.10.1", "192.168.50.1");
    assert_ne!(
        parse_scutil_dns(&switched_network),
        parse_scutil_dns(scutil)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_resolv_conf_drops_self_and_link_local_resolvers() {
    let text = "nameserver 198.18.0.2\nnameserver fdfe:dcba:9876::2\nnameserver invalid\nnameserver 169.254.1.1\nnameserver 0.0.0.0\nnameserver 192.0.2.53\n";
    assert_eq!(parse_resolv_conf(text), vec!["192.0.2.53".to_owned()]);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_tun_preserves_explicit_dns_and_split_policy() {
    let raw = "mode: direct\ndns: {enable: true, nameserver-policy: {'+.corp.test': [192.0.2.1]}}";
    let (mut v, ..) = prepare(raw, 1, "test", Preferences::default(), &Default::default()).unwrap();
    prepare_tun_dns(&mut v, || vec!["192.0.2.53".to_owned()]);
    assert_eq!(v["dns"]["nameserver"][0], "192.0.2.53");
    assert_eq!(v["dns"]["nameserver-policy"]["+.corp.test"][0], "192.0.2.1");
    let original = v.clone();
    prepare_tun_dns(&mut v, || panic!("explicit DNS needs no snapshot"));
    assert_eq!(v, original);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_tun_pins_only_system_references_in_custom_dns() {
    let dns = crate::dns::Settings {
        custom: true,
        nameserver: vec!["https://dns.example/dns-query".into()],
        fallback: vec!["system".into(), "192.0.2.2".into()],
        ..Default::default()
    };
    let (mut v, ..) = prepare("mode: direct", 1, "test", Preferences::default(), &dns).unwrap();
    prepare_tun_dns(&mut v, || vec!["192.0.2.53".to_owned()]);
    assert_eq!(v["dns"]["nameserver"][0], "https://dns.example/dns-query");
    assert_eq!(v["dns"]["default-nameserver"][0], "192.0.2.53");
    assert_eq!(v["dns"]["fallback"][0], "192.0.2.53");
    assert_eq!(v["dns"]["fallback"][1], "192.0.2.2");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires pinned Concord; validates synthetic DNS without starting TUN"]
fn macos_tun_dns_passes_concord_validation() {
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    crate::service::verify_core(&exe).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let api = free().unwrap();
    let (mut v, ..) = prepare(
        "mode: direct",
        api.local_addr().unwrap().port(),
        "test",
        Preferences::default(),
        &Default::default(),
    )
    .unwrap();
    prepare_tun_dns(&mut v, || {
        vec!["192.0.2.53".to_owned(), "2001:db8::53".to_owned()]
    });
    validated(&exe, dir.path(), &v).unwrap();
}

#[test]
fn traffic_timeout_counts_only_observed_android_silence() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut watch = TrafficWatch::new(start);
    assert!(!watch.expired(at(650), true));
    // Android paused both the controller and the service. The first
    // post-resume read may beat the next one-second traffic sample.
    assert!(!watch.expired(at(18_650), true));
    assert!(!watch.expired(at(19_300), true));

    // Repeated gaps cannot keep a dead stream alive indefinitely.
    for i in 1..=7 {
        watch.expired(at(19_300 + i * 20_000), true);
    }
    assert!(watch.expired(at(160_000), true));

    // An actual sample resets the watchdog. While scheduled, the same
    // six-second limit applies on all platforms.
    for mobile in [false, true] {
        let mut watch = TrafficWatch::new(start);
        for i in 1..=12 {
            assert!(!watch.expired(at(i * 500), mobile));
        }
        assert!(watch.expired(at(6_001), mobile));
    }
    assert!(TrafficWatch::new(start).expired(at(18_650), false));
}

#[test]
fn android_bandwidth_uses_a_child_while_the_primary_owns_the_tunnel() {
    let probe = "mixed-port: 7891\nproxies: [{name: C, type: socks5, server: 127.0.0.1, port: 9000}]\nproxy-groups: [{name: Pick, type: select, proxies: [C]}]\nrules: ['MATCH,Pick']";
    for relay in [false, true] {
        let mut live: Value = serde_yaml::from_str(probe).unwrap();
        let mut auxiliary = live.clone();
        let embedded = Launch::Primary
            .android_runtime(&mut live, ProfileDnsHints::default(), || Ok((relay, true)))
            .unwrap();
        assert!(embedded && requires_android_tun(&live));
        let held = Launch::Bandwidth
            .android_runtime(&mut auxiliary, ProfileDnsHints::default(), || {
                panic!("a bandwidth child must not request a TUN")
            })
            .unwrap();
        assert!(!held);
        assert!(auxiliary.get("dns").is_none());
        assert_eq!(auxiliary["proxy-groups"], live["proxy-groups"]);
    }
}

#[test]
fn android_old_systems_never_silently_ignore_owner_rules_or_require_hev() {
    let parse = |s| serde_yaml::from_str::<Value>(s).unwrap();
    let plain = parse("rules: ['MATCH,DIRECT']");
    let dns = parse("dns: {enable: true}\nrules: ['MATCH,PROXY']");
    let owner = parse("rules: ['AND,((NETWORK,TCP),(UID,10495)),DIRECT']");
    let provider = parse(
        "rules: ['RULE-SET,x,PROXY']\nrule-providers:\n  x: {type: http, behavior: classical}",
    );
    for relay in [false, true] {
        for lookup in [false, true] {
            assert_eq!(android_backend(&plain, relay, lookup), Ok(!relay));
            assert_eq!(android_backend(&dns, relay, lookup), Ok(true));
            for rule in [&owner, &provider] {
                assert_eq!(android_backend(rule, relay, lookup).is_ok(), lookup);
                if lookup {
                    assert_eq!(android_backend(rule, relay, lookup), Ok(true));
                }
            }
        }
    }
    let sites =
        parse("rules: ['RULE-SET,x,PROXY']\nrule-providers:\n  x: {type: http, behavior: domain}");
    assert_eq!(android_backend(&sites, false, false), Ok(true));
}

#[test]
fn android_tun_detects_app_identity_in_sub_rules_and_rule_sets() {
    let needs = |raw: &str| requires_android_tun(&serde_yaml::from_str(raw).unwrap());
    assert!(needs(
        "rules: ['SUB-RULE,(NETWORK,tcp),inner','MATCH,DIRECT']\nsub-rules:\n  inner: ['PROCESS-NAME,app.qa,REJECT']"
    ));
    for field in [
        "UID,12345",
        "PROCESS-NAME-WILDCARD,app.*",
        "PROCESS-NAME-REGEX,^app",
    ] {
        assert!(needs(&format!(
            "rules: ['RULE-SET,apps,DIRECT']\nrule-providers:\n  apps: {{type: inline, behavior: classical, payload: ['{field}']}}"
        )));
    }
    let remote = "rule-providers:\n  apps: {type: http, behavior: classical, url: 'https://example.invalid/rules'}";
    assert!(needs(&format!(
        "{remote}\nrules: ['AND,((NETWORK,TCP),(RULE-SET,apps)),DIRECT']"
    )));
    assert!(!needs(&format!("{remote}\nrules: ['MATCH,DIRECT']")));
    for behavior in ["domain", "ipcidr"] {
        assert!(!needs(&format!(
            "{}\nrules: ['RULE-SET,apps,DIRECT']",
            remote.replace("classical", behavior)
        )));
    }
    assert!(!needs(
        "rules: ['RULE-SET,sites,UID']\nrule-providers:\n  sites: {type: inline, behavior: classical, payload: ['DOMAIN,example.test']}"
    ));
}

#[test]
fn android_dns_keeps_profile_intent_for_domain_only_groups() {
    for profile in [
        "dns: {enable: true, listen: '0.0.0.0:5353', use-hosts: false, nameserver: [192.0.2.73]}\nrules: ['MATCH,DIRECT']",
        "rules: ['DOMAIN,one.test,Proxy', 'MATCH,REJECT']",
        "rules: ['AND,((NETWORK,tcp),(DOMAIN-SUFFIX,example.test)),DIRECT']",
        "rules: ['RULE-SET,web,Proxy', 'MATCH,DIRECT']\nrule-providers:\n  web: {type: inline, behavior: domain, payload: [one.test]}",
    ] {
        let (mut v, hints) = sanitized_profile(profile, 1, "test").unwrap();
        prepare_android_dns(&mut v, hints);
        assert!(requires_android_tun(&v), "{profile}");
        assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
        assert!(v["dns"].get("listen").is_none());
        assert!(
            !v["dns"]["nameserver"]
                .as_sequence()
                .unwrap()
                .contains(&Value::from("192.0.2.73"))
        );
        assert_eq!(v["tun"]["enable"], false);
    }
}

#[test]
fn android_proxy_profiles_resolve_without_udp_or_domain_rules() {
    for profile in [
        "proxies: [{name: node, type: http, server: 127.0.0.1, port: 19281}]\nrules: ['MATCH,node']",
        "mode: global\nproxies: [{name: node, type: http, server: 127.0.0.1, port: 19281}]",
        "proxy-groups: [{name: Proxy, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,Proxy']",
    ] {
        let (mut v, hints) = sanitized_profile(profile, 1, "test").unwrap();
        prepare_android_dns(&mut v, hints);
        assert!(requires_android_tun(&v), "{profile}");
        assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
        assert!(v["dns"].get("listen").is_none());
    }
    let (mut plain, hints) = sanitized_profile("mode: direct", 1, "test").unwrap();
    prepare_android_dns(&mut plain, hints);
    assert!(!requires_android_tun(&plain));
}

#[test]
fn android_owner_tunnel_resolves_domains_without_exposing_profile_listeners() {
    let (mut v, _hints) = sanitized_profile(
            "dns: {enable: true, use-hosts: false, listen: '0.0.0.0:53'}\nrules: ['PROCESS-NAME,app.test,DIRECT']",
            1,
            "test",
        )
        .unwrap();
    assert!(requires_android_tun(&v));
    prepare_android_dns(&mut v, _hints);
    assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
    assert_eq!(v["dns"]["enable"], true);
    assert!(v["dns"].get("listen").is_none());
    assert_eq!(v["dns"]["use-hosts"], false);
    assert_eq!(v["tun"]["enable"], false);
    for yaml in [
        "mode: direct",
        "dns: {enable: true, enhanced-mode: redir-host, nameserver: [192.0.2.53]}",
    ] {
        let mut value: Value = serde_yaml::from_str(yaml).unwrap();
        let before = value.clone();
        prepare_android_dns(
            &mut value,
            ProfileDnsHints {
                use_hosts: Some(false),
                ..Default::default()
            },
        );
        assert_eq!(value, before);
    }
}

#[test]
fn android_advanced_dns_keeps_profile_ipv6_and_routes_direct_queries_by_name() {
    use crate::features::network::AdvancedDns;
    let custom = crate::dns::Settings {
        custom: true,
        fake_ip: true,
        explicit_mode: true,
        nameserver: vec!["127.0.0.1:15050".into()],
        policy: vec![("+.qa.test".into(), vec!["127.0.0.1:15051".into()])],
        ..Default::default()
    };
    let mut options = AdvancedDns::read(&custom);
    options.proxy = "127.0.0.1:15052".into();
    options.direct = "127.0.0.1:15053".into();
    options.respect_rules = true;
    options.fake_range = "198.19.0.1/16".into();
    let settings = options.apply(custom).unwrap();
    for (user, profile, expected) in [
        (true, false, false),
        (false, true, false),
        (true, true, true),
    ] {
        let raw = format!(
            "dns: {{enable: true, ipv6: {profile}, listen: '0.0.0.0:53', nameserver: [192.0.2.73]}}\nrules: ['MATCH,DIRECT']"
        );
        let (mut v, hints) = sanitized_profile(&raw, 1, "test").unwrap();
        let prefs = Preferences {
            ipv6: user,
            ..Default::default()
        };
        apply_profile_settings(&mut v, &prefs, &settings).unwrap();
        prepare_android_dns(&mut v, hints);
        let d = &v["dns"];
        assert_eq!(d["ipv6"], expected);
        assert_eq!(d["enhanced-mode"], "fake-ip");
        assert_eq!(d["fake-ip-range"], "198.19.0.1/16");
        assert_eq!(d["respect-rules"], true);
        assert_eq!(d["direct-nameserver-follow-policy"], true);
        assert_eq!(d["nameserver"][0], "127.0.0.1:15050");
        assert_eq!(d["nameserver-policy"]["+.qa.test"][0], "127.0.0.1:15051");
        assert_eq!(d["proxy-server-nameserver"][0], "127.0.0.1:15052");
        assert_eq!(d["direct-nameserver"][0], "127.0.0.1:15053");
        assert!(d.get("listen").is_none());
    }
}

#[test]
fn android_tun_dns_keeps_domain_mapping_with_explicit_upstreams() {
    let raw = "hosts: {direct.test: 127.0.0.1}\ndns: {enable: true, use-hosts: false, listen: '0.0.0.0:53', nameserver: [192.0.2.73], nameserver-policy: {'+.private.test': [192.0.2.5]}}\nrules: ['DOMAIN,one.test,Proxy', 'MATCH,REJECT']";
    let custom = crate::dns::Settings {
        custom: true,
        nameserver: vec!["tcp://127.0.0.1:19284".into()],
        ..Default::default()
    };
    for (secure_dns, settings) in [
        (true, custom.clone()),
        (false, custom),
        (false, Default::default()),
        (true, Default::default()),
    ] {
        let prefs = Preferences {
            secure_dns,
            ..Default::default()
        };
        let (mut v, _, hints) = prepare(raw, 1, "test", prefs, &settings).unwrap();
        let before = v["dns"].clone();
        prepare_android_dns(&mut v, hints);
        assert_eq!(
            v["dns"]["nameserver"][0],
            if settings.custom {
                "tcp://127.0.0.1:19284"
            } else if secure_dns {
                "https://1.1.1.1/dns-query"
            } else {
                // A subscription supplies its split policy, not a default resolver.
                "system"
            }
        );
        if !settings.custom {
            assert_eq!(
                v["dns"]["nameserver-policy"]["+.private.test"][0],
                "192.0.2.5"
            );
        }
        assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(v["dns"]["fake-ip-range"], "198.18.0.1/16");
        assert_eq!(v["dns"]["nameserver"], before["nameserver"]);
        assert_eq!(v["dns"]["use-hosts"], false);
        for key in [
            "nameserver-policy",
            "default-nameserver",
            "direct-nameserver",
            "fallback",
        ] {
            assert_eq!(v["dns"].get(key), before.get(key), "{key}");
        }
        assert!(v["dns"].get("listen").is_none());
        assert!(requires_android_tun(&v));
    }
}

#[test]
fn android_dns_distinguishes_legacy_defaults_from_a_saved_real_ip_choice() {
    let raw = "proxies: []\nrules: ['MATCH,DIRECT']";
    for (explicit, fake, expected) in [
        (false, false, "fake-ip"),
        (true, true, "fake-ip"),
        (true, false, "redir-host"),
    ] {
        let settings: crate::dns::Settings = serde_json::from_value(serde_json::json!({
            "custom": true, "nameserver":["192.0.2.1"], "fallback":["192.0.2.2"],
            "policy": [["+.corp.test",["tcp://127.0.0.1:19284"]]],
            "explicit_mode": explicit, "fake_ip": fake, "fake_ip_filter": ["+.lan"]
        }))
        .unwrap();
        let (mut config, _, hints) =
            prepare(raw, 1, "test", Preferences::default(), &settings).unwrap();
        prepare_android_dns(&mut config, hints);
        let dns = &config["dns"];
        assert_eq!(dns["enhanced-mode"], expected);
        assert_eq!(dns["nameserver"][0], "192.0.2.1");
        assert_eq!(dns["fallback"][0], "192.0.2.2");
        assert_eq!(
            dns["nameserver-policy"]["+.corp.test"][0],
            "tcp://127.0.0.1:19284"
        );
        if fake {
            assert_eq!(dns["fake-ip-filter"][0], "+.lan");
        } else if explicit {
            assert!(dns.get("fake-ip-range").is_none());
            assert!(dns.get("fake-ip-filter").is_none());
        }
    }
}

#[test]
fn android_tun_follows_effective_ipv6_not_the_dns_switch() {
    for (user, root, dns, expected) in [
        (false, "", "", false),
        (false, "ipv6: true", "ipv6: true", false),
        (true, "", "", true),
        (true, "ipv6: false", "ipv6: true", false),
        (true, "ipv6: true", "ipv6: false", true),
    ] {
        let prefs = Preferences {
            ipv6: user,
            ..Default::default()
        };
        let raw = format!(
            "{root}\ndns: {{enable: true, {dns}}}\nrules: ['PROCESS-NAME,app.test,DIRECT']"
        );
        let (mut config, _, hints) =
            prepare(&raw, 1, "test", prefs, &crate::dns::Settings::default()).unwrap();
        prepare_android_dns(&mut config, hints);
        assert_eq!(android_tun_ipv6(&config), expected, "{user} {raw}");
        if !expected {
            assert_eq!(config["dns"]["ipv6"], false);
        }
    }
}

#[test]
fn android_dns_respects_profile_and_user_ipv6_choices() {
    let custom = crate::dns::Settings {
        custom: true,
        nameserver: vec!["tcp://127.0.0.1:19284".into()],
        ..Default::default()
    };
    for (pref, root, dns, expected) in [
        (true, "true", "", true),
        (true, "true", "ipv6: false", false),
        (true, "false", "ipv6: true", false),
        (false, "true", "ipv6: true", false),
    ] {
        let raw = format!(
            "ipv6: {root}\ndns: {{enable: true, {dns}}}\nrules: ['PROCESS-NAME,app.test,DIRECT']"
        );
        for kind in ["custom", "secure", "automatic"] {
            let prefs = Preferences {
                ipv6: pref,
                secure_dns: kind == "secure",
                ..Default::default()
            };
            let default = crate::dns::Settings::default();
            let settings = if kind == "custom" { &custom } else { &default };
            let (mut value, _, hints) = prepare(&raw, 1, "test", prefs, settings).unwrap();
            prepare_android_dns(&mut value, hints);
            assert_eq!(value["dns"]["ipv6"], expected, "{kind} {pref} {raw}");
            if kind == "custom" {
                assert_eq!(value["dns"]["nameserver"][0], custom.nameserver[0]);
            }
        }
    }
}

#[test]
fn android_tun_selection_respects_effective_dns_and_process_rules() {
    let config = |raw: &str, prefs, dns: &crate::dns::Settings| {
        prepare(raw, 1, "test", prefs, dns).unwrap().0
    };
    let plain = config("mode: direct", Preferences::default(), &Default::default());
    assert!(!requires_android_tun(&plain));
    let secure = config(
        "mode: direct",
        Preferences {
            secure_dns: true,
            ..Default::default()
        },
        &Default::default(),
    );
    assert!(requires_android_tun(&secure));
    let custom = crate::dns::Settings {
        custom: true,
        nameserver: vec!["192.0.2.53".into()],
        ..Default::default()
    };
    let custom = config("mode: direct", Preferences::default(), &custom);
    assert_eq!(custom["dns"]["nameserver"][0], "192.0.2.53");
    assert!(requires_android_tun(&custom));
    for preset in [
        include_str!("../../assets/smart/mainland-dns.yaml"),
        include_str!("../../assets/smart/overseas-dns.yaml"),
    ] {
        assert!(requires_android_tun(&serde_yaml::from_str(preset).unwrap()));
    }
    let mut rule = plain;
    rule["rules"] = Value::Sequence(vec!["PROCESS-NAME,app.clashlite.qa.alpha,REJECT".into()]);
    assert!(requires_android_tun(&rule));
    rule["rules"] = Value::Sequence(vec![
        "AND,((NETWORK,TCP),(PROCESS-NAME,app.qa)),DIRECT".into(),
    ]);
    assert!(requires_android_tun(&rule));
}
#[test]
fn secure_dns_is_opt_in_and_does_not_start_tun() {
    let prefs = Preferences {
        secure_dns: true,
        ..Default::default()
    };
    let (v, ..) = prepare("mode: direct", 1, "test", prefs, &Default::default()).unwrap();
    assert_eq!(v["dns"]["nameserver"][1], "tls://1.0.0.1:853");
    assert!(v["dns"].get("listen").is_none());
    assert_eq!(v["tun"]["enable"], false);
    assert_eq!(v["tun"]["dns-hijack"][0], "any:53");
}
#[test]
fn ipv6_off_overrides_the_profile_and_on_keeps_it() {
    let raw = "mode: direct\nipv6: true\ndns: {enable: true, nameserver-policy: {'+.corp.test': [192.0.2.1]}}";
    let off = Preferences {
        ipv6: false,
        ..Default::default()
    };
    let (v, ..) = prepare(raw, 1, "test", off, &Default::default()).unwrap();
    assert_eq!(v["ipv6"], false);
    assert_eq!(v["dns"]["ipv6"], false);
    let (v, ..) = prepare("mode: direct", 1, "test", off, &Default::default()).unwrap();
    assert_eq!(v["ipv6"], false);
    assert!(v.get("dns").is_none());
    let on = Preferences {
        ipv6: true,
        ..Default::default()
    };
    let (v, ..) = prepare(raw, 1, "test", on, &Default::default()).unwrap();
    assert_eq!(v["ipv6"], true);
    assert!(v["dns"].get("ipv6").is_none());
    let (v, ..) = prepare("mode: direct", 1, "test", on, &Default::default()).unwrap();
    assert!(v.get("ipv6").is_none());
}
#[test]
fn split_dns_keeps_domain_policy_without_exposing_a_listener() {
    let raw = r#"rules: ['DOMAIN-SUFFIX,corp.test,DIRECT']
dns:
  enable: true
  listen: 0.0.0.0:1053
  enhanced-mode: fake-ip
  nameserver-policy:
    '+.corp.test': [192.0.2.1, 192.0.2.2]
"#;
    let v = sanitized(raw, 1, "test").unwrap();
    assert_eq!(v["dns"]["nameserver-policy"]["+.corp.test"][1], "192.0.2.2");
    assert_eq!(v["dns"]["nameserver"][0], "system");
    assert!(v["dns"].get("listen").is_none());
    assert!(v["dns"].get("enhanced-mode").is_none());
    let disabled = sanitized(&raw.replace("enable: true", "enable: false"), 1, "test").unwrap();
    assert!(disabled.get("dns").is_none());
}

#[test]
fn direct_dns_honors_custom_and_secure_upstreams_without_a_second_resolver() {
    let address = "127.0.0.1:19953";
    for secure in [false, true] {
        let settings = crate::dns::Settings {
            custom: !secure,
            nameserver: vec![address.into()],
            ..Default::default()
        };
        let prefs = Preferences {
            secure_dns: secure,
            ..Default::default()
        };
        for explicit in [false, true] {
            let (mut desktop, _, hints) =
                prepare("mode: direct", 1, "test", prefs, &settings).unwrap();
            if explicit {
                desktop["dns"]["direct-nameserver"] = Value::Sequence(vec!["192.0.2.1".into()]);
            }
            let mut mobile = desktop.clone();
            prepare_tun_dns(&mut desktop, || vec!["192.0.2.53".into()]);
            prepare_android_dns(&mut mobile, hints);
            for key in ["nameserver", "direct-nameserver"] {
                assert_eq!(
                    desktop["dns"][key], mobile["dns"][key],
                    "{key}, secure = {secure}, explicit = {explicit}"
                );
            }
            for dns in [&desktop["dns"], &mobile["dns"]] {
                assert_eq!(
                    dns["nameserver"][0],
                    if secure {
                        "https://1.1.1.1/dns-query"
                    } else {
                        address
                    }
                );
                if explicit {
                    assert_eq!(dns["direct-nameserver"][0], "192.0.2.1");
                } else {
                    assert!(dns.get("direct-nameserver").is_none());
                }
            }
        }
    }
}

#[test]
fn tun_direct_lookups_keep_split_dns_without_overriding_explicit_preferences() {
    let raw = "mode: direct\ndns: {enable: true, nameserver-policy: {'+.corp.test': [192.0.2.5]}}";
    let (v, hints) = sanitized_profile(raw, 1, "test").unwrap();
    let mut desktop = v.clone();
    prepare_tun_dns(&mut desktop, || vec!["192.0.2.53".into()]);
    let flag = "direct-nameserver-follow-policy";
    assert_eq!(desktop["dns"][flag], true);
    assert_eq!(desktop["dns"]["direct-nameserver"][0], "192.0.2.53");
    let mut mobile = v;
    prepare_android_dns(&mut mobile, hints);
    assert!(mobile["dns"].get(flag).is_none());
    mobile["dns"]["direct-nameserver"] = Value::Sequence(vec!["192.0.2.53".into()]);
    mobile["dns"]["enhanced-mode"] = "redir-host".into();
    prepare_android_dns(&mut mobile, Default::default());
    assert_eq!(mobile["dns"][flag], true);
    assert_eq!(mobile["dns"]["enhanced-mode"], "redir-host");
    mobile["dns"][flag] = false.into();
    prepare_android_dns(&mut mobile, Default::default());
    assert_eq!(mobile["dns"][flag], false);
    let mut plain = sanitized("mode: direct", 1, "test").unwrap();
    prepare_tun_dns(&mut plain, Vec::new);
    assert!(plain["dns"].get(flag).is_none());
}

#[test]
#[ignore = "requires packaged Concord; synthetic loopback DNS and HTTP"]
fn live_isolated_dns() {
    use std::net::UdpSocket;
    let dns = UdpSocket::bind((LOCAL, 0)).unwrap();
    let server = TcpListener::bind((LOCAL, 0)).unwrap();
    let port = server.local_addr().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("dns.yaml"),
        ..Default::default()
    };
    fs::write(&files.yaml,serde_json::json!({
            "mixed-port":free().unwrap().local_addr().unwrap().port(),
            "rules":["DOMAIN-SUFFIX,probe.test,DIRECT","MATCH,REJECT"],
            "dns":{"enable":true,"nameserver-policy":{"+.probe.test":[dns.local_addr().unwrap().to_string()]}}
        }).to_string()).unwrap();
    let core = Core::start(&files, dir.path()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    dns.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let resolver = std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        while let Ok((n, addr)) = dns.recv_from(&mut buf) {
            let Some(end) = buf[12..n].iter().position(|b| *b == 0).map(|i| i + 17) else {
                continue;
            };
            let missing = buf[12..].starts_with(b"\x07missing");
            let answer = !missing && buf[end - 3] == 1;
            let mut packet = buf[..end].to_vec();
            packet[2..12].copy_from_slice(&[
                0x81,
                if missing { 0x83 } else { 0x80 },
                0,
                1,
                0,
                u8::from(answer),
                0,
                0,
                0,
                0,
            ]);
            if answer {
                packet.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 127, 0, 0, 1]);
            }
            dns.send_to(&packet, addr).unwrap();
            let _ = tx.send(missing);
        }
    });
    let request = |name: &str| {
        let mut client = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        write!(client,"GET http://{name}.probe.test:{port}/ HTTP/1.1\r\nHost: {name}.probe.test:{port}\r\nConnection: close\r\n\r\n").unwrap();
        let mut buf = [0; 512];
        let _ = client.read(&mut buf);
        buf.starts_with(b"HTTP/1.1 200")
    };
    server.set_nonblocking(true).unwrap();
    let http = std::thread::spawn(move || {
        for _ in 0..400 {
            if let Ok((mut s, _)) = server.accept() {
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                assert!(s.read(&mut [0; 1024]).unwrap() > 0);
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .unwrap();
                return server;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("no loopback request")
    });
    assert!(request("ok"));
    let server = http.join().unwrap();
    assert!(!request("missing"));
    assert!(server.accept().is_err());
    resolver.join().unwrap();
    let hits: Vec<_> = rx.try_iter().collect();
    assert!(hits.contains(&true) && hits.contains(&false));
}

#[test]
fn mobile_listener_ignores_legacy_lan_and_uses_saved_port() {
    let raw = "mixed-port: 8888\nallow-lan: true\nbind-address: '*'\nlisteners: [{}]\nrules: [MATCH,DIRECT]";
    let mut v = sanitized(raw, 1, "test").unwrap();
    let prefs = Preferences {
        allow_lan: true,
        mixed_port: std::num::NonZeroU16::new(8123),
        ..Default::default()
    };
    apply_listener_settings(&mut v, &prefs, true);
    assert_eq!(v["mixed-port"], 8123);
    assert_eq!(v["allow-lan"], false);
    assert_eq!(v["bind-address"], "127.0.0.1");
    assert_eq!(v["external-controller"], "127.0.0.1:1");
    assert!(v.get("listeners").is_none());
}

#[test]
fn lan_access_is_opt_in_and_limited_to_private_ranges() {
    let (v, ..) = prepare(
        "mode: direct",
        1,
        "test",
        Preferences::default(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(v["allow-lan"], false);
    assert_eq!(v["bind-address"], "127.0.0.1");
    let prefs = Preferences {
        allow_lan: true,
        ..Default::default()
    };
    let (v, ..) = prepare("mode: direct", 1, "test", prefs, &Default::default()).unwrap();
    if cfg!(target_os = "android") {
        assert_eq!(v["allow-lan"], false);
        assert_eq!(v["bind-address"], "127.0.0.1");
        assert_eq!(v["external-controller"], "127.0.0.1:1");
        return;
    }
    assert_eq!(v["allow-lan"], true);
    assert_eq!(v["bind-address"], "*");
    assert_eq!(v["lan-allowed-ips"][1], "10.0.0.0/8");
    assert!(
        !v["lan-allowed-ips"]
            .as_sequence()
            .unwrap()
            .iter()
            .any(|r| r == "0.0.0.0/0")
    );
    assert_eq!(v["external-controller"], "127.0.0.1:1");
}

#[test]
#[ignore = "requires packaged Concord; synthetic loopback DNS"]
fn live_custom_dns_and_flush() {
    use std::net::UdpSocket;
    let dns = UdpSocket::bind((LOCAL, 0)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("dns.yaml"),
        ..Default::default()
    };
    files.dns = crate::dns::Settings {
        custom: true,
        nameserver: vec![dns.local_addr().unwrap().to_string()],
        ..Default::default()
    };
    fs::write(
        &files.yaml,
        format!(
            "mixed-port: {}\nrules: ['MATCH,DIRECT']\n",
            free().unwrap().local_addr().unwrap().port()
        ),
    )
    .unwrap();
    let core = Core::start(&files, dir.path()).unwrap();
    let resolver = answer_dns(dns, 77);
    let query = || {
        core.controller
            .call("GET", "/dns/query?name=custom.probe.test&type=A", None)
            .unwrap()
    };
    assert_eq!(query()["Answer"][0]["data"], "192.0.2.77");
    // A cached answer is served without asking the resolver again.
    query();
    core.controller
        .call("POST", "/cache/dns/flush", None)
        .unwrap();
    assert_eq!(query()["Answer"][0]["data"], "192.0.2.77");
    assert_eq!(resolver.join().unwrap(), 2);
}

fn answer_dns(dns: std::net::UdpSocket, last: u8) -> std::thread::JoinHandle<usize> {
    dns.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        let mut hits = 0;
        while let Ok((n, addr)) = dns.recv_from(&mut buf) {
            let Some(end) = buf[12..n].iter().position(|b| *b == 0).map(|i| i + 17) else {
                continue;
            };
            let a = buf[end - 3] == 1;
            let mut packet = buf[..end].to_vec();
            packet[2..12].copy_from_slice(&[0x81, 0x80, 0, 1, 0, u8::from(a), 0, 0, 0, 0]);
            if a {
                hits += 1;
                packet.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, last]);
            }
            dns.send_to(&packet, addr).unwrap();
        }
        hits
    })
}

#[test]
#[ignore = "requires packaged Concord and a split DNS test domain"]
fn live_split_dns() {
    let dir = tempfile::tempdir().unwrap();
    let port = free().unwrap().local_addr().unwrap().port();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("test.yaml"),
        ..Default::default()
    };
    let suffix = std::env::var("CLASHLITE_TEST_SUFFIX").unwrap();
    let dns: Vec<std::net::Ipv4Addr> = std::env::var("CLASHLITE_TEST_NS")
        .unwrap()
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let url = std::env::var("CLASHLITE_TEST_URL").unwrap();
    let raw = serde_json::json!({
        "port":port, "rules":[format!("DOMAIN-SUFFIX,{suffix},DIRECT"),"MATCH,REJECT".to_string()],
        "dns":{"enable":true,"nameserver-policy":{(format!("+.{suffix}")):dns}}
    });
    fs::write(&files.yaml, raw.to_string()).unwrap();
    let core = Core::start(&files, dir.path()).unwrap();
    let result = crate::subscriptions::curl()
        .unwrap()
        .args([
            "-q",
            "--silent",
            "--head",
            "--noproxy",
            "",
            "--proxy",
            &format!("http://127.0.0.1:{}", core.http_port.unwrap()),
            "--max-time",
            "10",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code}",
            "--url",
            &url,
        ])
        .output()
        .unwrap();
    assert_eq!(result.stdout, b"200");
}

#[test]
fn provider_paths_are_private() {
    let v = sanitized("rules: [MATCH]\nbase: &base {type: http, path: '../../config.yaml'}\nrule-providers:\n  '../foo': {<<: *base, url: 'https://example.org/list'}\nproxy-providers:\n  p: {type: inline, payload: [], path: /private}\nlisteners: [{}]\ndns: {enable: true}",1,"test").unwrap();
    assert_eq!(
        v["rule-providers"]["../foo"]["path"],
        "./providers/rule-providers-0.yaml"
    );
    assert!(v["proxy-providers"]["p"].get("path").is_none());
    assert!(v.get("dns").is_none() && v.get("listeners").is_none());
    for source in [
        "type: file, path: /private",
        "type: http, url: file:///private",
        "type: http",
        "type: inline",
    ] {
        assert!(
            sanitized(
                &format!("mode: rule\nrule-providers:\n  r: {{{source}}}"),
                1,
                "test"
            )
            .is_err()
        );
    }
}

#[test]
#[ignore = "requires packaged Concord"]
fn live_subscription_providers() {
    for bytes in [512 * 1024 - 1, 512 * 1024, 512 * 1024 + 1] {
        verify_multiple_providers(bytes);
    }
}

fn verify_multiple_providers(bytes: usize) {
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("test.yaml"),
        ..Default::default()
    };
    let server = free().unwrap();
    let addr = server.local_addr().unwrap();
    let port = free().unwrap().local_addr().unwrap().port();
    let raw = format!(
        "mixed-port: {port}
proxy-providers:
  p: {{type: http, url: 'http://{addr}/nodes', interval: 3600}}
  q: {{type: http, url: 'http://{addr}/nodes2', interval: 3600}}
rule-providers:
  r: {{type: http, behavior: classical, url: 'http://{addr}/rules', interval: 3600}}
  s: {{type: http, behavior: classical, url: 'http://{addr}/rules2', interval: 3600}}
proxy-groups:
  - {{name: Select, type: select, use: [p,q], proxies: [DIRECT]}}
rules:
  - RULE-SET,r,REJECT
  - RULE-SET,s,DIRECT
  - MATCH,Select
"
    );
    server.set_nonblocking(true).unwrap();
    let (hit, hits) = std::sync::mpsc::channel();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = stop.clone();
    let worker = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut rule_fetches = 0;
        let mut refreshed_nodes = false;
        while Instant::now() < deadline && !stopped.load(std::sync::atomic::Ordering::Relaxed) {
            let Ok((mut socket, _)) = server.accept() else {
                sleep(Duration::from_millis(10));
                continue;
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            let body = if line.contains("/nodes2") {
                "proxies:\n  - {name: Another, type: socks5, server: 127.0.0.1, port: 1081}\n"
            } else if line.contains("/rules2") {
                "payload:\n  - DOMAIN,other.invalid\n"
            } else if line.contains("/nodes") && refreshed_nodes {
                "proxies:\n  - {name: Recovered, type: socks5, server: 127.0.0.1, port: 1080}\n"
            } else if line.contains("/nodes") {
                refreshed_nodes = true;
                "proxies:\n  - {name: Fixture, type: socks5, server: 127.0.0.1, port: 1080}\n"
            } else {
                assert!(line.contains("/rules"));
                rule_fetches += 1;
                if rule_fetches == 1 {
                    "payload:\n  - DOMAIN,fixture.invalid\n"
                } else {
                    "payload:\n  - DOMAIN,fixture.invalid\n  - DOMAIN,second.invalid\n"
                }
            };
            let body = format!("{body}#{}", "x".repeat(bytes - body.len() - 1));
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            if hit.send(line.contains("/nodes")).is_err() {
                return;
            }
        }
    });
    inspect(&files.exe, dir.path(), &raw, &Default::default()).unwrap();
    fs::write(&files.yaml, raw).unwrap();
    let mut core = Core::start(&files, dir.path()).unwrap();
    let first: Vec<bool> = (0..4)
        .map(|_| hits.recv_timeout(Duration::from_secs(15)).unwrap())
        .collect();
    assert!(first.contains(&true) && first.contains(&false));
    let nodes = core.controller.call("GET", "/proxies", None).unwrap();
    assert!(
        nodes["proxies"]["Select"]["all"]
            .to_string()
            .contains("Fixture"),
        "{nodes}"
    );
    assert!(
        nodes["proxies"]["Select"]["all"]
            .to_string()
            .contains("Another")
    );
    let rules = core
        .controller
        .call("GET", "/providers/rules", None)
        .unwrap();
    assert_eq!(rules["providers"]["r"]["ruleCount"], 1, "{rules}");
    assert_eq!(rules["providers"]["s"]["ruleCount"], 1);
    use crate::proxy::ProviderKind;
    let listed = core.controller.providers().unwrap().providers.unwrap();
    let names: Vec<_> = listed.iter().map(|p| (p.kind, p.name.as_str())).collect();
    assert_eq!(
        names,
        [
            (ProviderKind::Proxy, "p"),
            (ProviderKind::Proxy, "q"),
            (ProviderKind::Rule, "r"),
            (ProviderKind::Rule, "s")
        ]
    );
    assert_eq!(listed[0].count, 1);
    assert_eq!(listed[0].vehicle, "HTTP");
    assert!(!listed[1].updated.is_empty());
    let refreshed = core
        .controller
        .update_provider(ProviderKind::Rule, "r")
        .unwrap()
        .providers
        .unwrap();
    assert!(!hits.recv_timeout(Duration::from_secs(5)).unwrap());
    assert_eq!(refreshed[2].count, 2);
    let reply = core.controller.update_provider(ProviderKind::Proxy, "p");
    let mut results = Vec::new();
    crate::service::publish_provider_result(Some(&mut core), reply, |r| results.push(r.unwrap()));
    assert!(hits.recv_timeout(Duration::from_secs(5)).unwrap());
    assert_eq!(results.len(), 2);
    assert!(results[0].providers.is_some());
    assert!(
        results[1]
            .groups
            .iter()
            .any(|g| g.name == "Select" && g.members.iter().any(|n| n == "Recovered"))
    );
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    drop(core);
    worker.join().unwrap();
}
#[test]
fn provider_missing_references_do_not_echo_source() {
    let errors = &crate::i18n::t().core;
    for (raw, message) in [
        (
            "proxy-groups: [{name: Select, type: select, use: ['https://private.invalid/key']}]",
            errors.missing_proxy_source,
        ),
        (
            "rules: ['RULE-SET,https://private.invalid/key,DIRECT']",
            errors.missing_rule_source,
        ),
        (
            "rules: ['MATCH,DIRECT']\nsub-rules: {nested: ['RULE-SET,missing,DIRECT']}",
            errors.missing_rule_source,
        ),
    ] {
        assert_eq!(sanitized(raw, 1, "test").unwrap_err(), message);
        assert!(!message.contains("private.invalid"));
    }
}

// Serve one body at a time without allocating a 64 MiB buffer. A held socket
// exercises Concord's real deadline; the test never contacts a public server.
#[test]
#[ignore = "requires packaged Concord; transfers ~400 MiB on loopback and waits for two deadlines"]
fn live_provider_failure_matrix() {
    use crate::proxy::ProviderKind;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    const LIMIT: usize = 64 * 1024 * 1024;
    const STALL: usize = usize::MAX;
    let dir = tempfile::tempdir().unwrap();
    let listener = free().unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let size = Arc::new(AtomicUsize::new(512));
    let bytes = size.clone();
    let (done, exit) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let mut stalled = Vec::new();
        let pad = [b'x'; 65536];
        while matches!(exit.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            let Ok((mut socket, _)) = listener.accept() else {
                sleep(Duration::from_millis(10));
                continue;
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&socket).lines();
            let request = reader.next().unwrap().unwrap();
            for line in reader {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let n = bytes.load(Ordering::Relaxed);
            if n == STALL {
                stalled.push(socket);
                continue;
            }
            let body = match (request.contains("/nodes"), n == 0) {
                (true, true) => "proxies: []\n",
                (false, true) => "payload: []\n",
                (true, false) => {
                    "proxies: [{name: Fixture, type: socks5, server: 127.0.0.1, port: 9}]\n#"
                }
                (false, false) => "payload: ['DOMAIN,local.invalid']\n#",
            };
            let len = n.max(body.len());
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
            let mut left = len - body.len();
            while left > 0 {
                let part = left.min(pad.len());
                if socket.write_all(&pad[..part]).is_err() {
                    break;
                }
                left -= part;
            }
        }
    });
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        ..Default::default()
    };
    let port = free().unwrap().local_addr().unwrap().port();
    let raw = format!(
        "mixed-port: {port}
proxy-providers:
  p: {{type: http, url: 'http://{addr}/nodes?private', interval: 3600}}
rule-providers:
  r: {{type: http, behavior: classical, url: 'http://{addr}/rules?private', interval: 3600}}
proxy-groups: [{{name: Pick, type: select, use: [p]}}]
rules: ['RULE-SET,r,REJECT','MATCH,DIRECT']
"
    );
    let core = Core::start_raw(&files, dir.path(), None, &raw).unwrap();
    let tr = crate::i18n::t();
    for (kind, name, label) in [
        (ProviderKind::Proxy, "p", tr.groups.proxy_provider),
        (ProviderKind::Rule, "r", tr.groups.rule_provider),
    ] {
        for n in [LIMIT - 1, LIMIT, LIMIT + 1, 0, STALL, 512] {
            size.store(n, Ordering::Relaxed);
            let result = core.controller.update_provider(kind, name);
            let expected = match n {
                0 => Some(tr.proxy.provider_empty(label)),
                STALL => Some(tr.proxy.provider_timeout(label)),
                n if n > LIMIT => Some(tr.proxy.provider_limit(label)),
                _ => None,
            };
            if let Some(error) = expected {
                assert_eq!(result.err(), Some(error), "{kind:?} {n}");
            } else {
                let providers = result.unwrap().providers.unwrap();
                assert!(
                    providers
                        .iter()
                        .any(|p| p.kind == kind && p.name == name && p.count == 1)
                );
            }
        }
    }
    drop(done);
    server.join().unwrap();
}

fn socks_request(core: &Core, request: &[u8]) -> (TcpStream, u16) {
    let timeout = Duration::from_secs(3);
    let mut socket = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
    socket.set_read_timeout(Some(timeout)).unwrap();
    socket.write_all(&[5, 1, 0]).unwrap();
    let mut auth = [0; 2];
    socket.read_exact(&mut auth).unwrap();
    assert_eq!(auth, [5, 0]);
    socket.write_all(request).unwrap();
    let mut header = [0; 4];
    socket.read_exact(&mut header).unwrap();
    assert_eq!(&header[..3], &[5, 0, 0]);
    let mut address = [0; 16];
    let len = match header[3] {
        1 => 4,
        4 => 16,
        _ => panic!("unexpected SOCKS address"),
    };
    socket.read_exact(&mut address[..len]).unwrap();
    let mut port = [0; 2];
    socket.read_exact(&mut port).unwrap();
    (socket, u16::from_be_bytes(port))
}

fn socks_frame(mut frame: Vec<u8>, dest: SocketAddr) -> Vec<u8> {
    match dest {
        SocketAddr::V4(a) => {
            frame.push(1);
            frame.extend(a.ip().octets());
        }
        SocketAddr::V6(a) => {
            frame.push(4);
            frame.extend(a.ip().octets());
        }
    }
    frame.extend(dest.port().to_be_bytes());
    frame
}

fn tcp_echo(core: &Core, dest: SocketAddr, check: impl FnOnce(SocketAddr)) {
    let timeout = Duration::from_secs(3);
    let echo = TcpListener::bind(dest).unwrap();
    let dst = echo.local_addr().unwrap();
    let request = socks_frame(vec![5, 1, 0], dst);
    let (mut client, _) = socks_request(core, &request);
    client.write_all(b"ping").unwrap();
    echo.set_nonblocking(true).unwrap();
    let start_time = Instant::now();
    let mut peer = loop {
        if let Ok((socket, _)) = echo.accept() {
            break socket;
        }
        assert!(start_time.elapsed() < timeout);
        sleep(Duration::from_millis(10));
    };
    // Winsock can inherit nonblocking mode from the listener.
    peer.set_nonblocking(false).unwrap();
    peer.set_read_timeout(Some(timeout)).unwrap();
    let mut data = [0; 4];
    peer.read_exact(&mut data).unwrap();
    assert_eq!(&data, b"ping");
    peer.write_all(b"pong").unwrap();
    client.read_exact(&mut data).unwrap();
    assert_eq!(&data, b"pong");
    check(dst);
}

fn udp_echo(core: &Core, dest: SocketAddr, check: impl FnOnce(SocketAddr)) {
    let timeout = Duration::from_secs(3);
    let echo = UdpSocket::bind(dest).unwrap();
    let client = UdpSocket::bind((LOCAL, 0)).unwrap();
    echo.set_read_timeout(Some(timeout)).unwrap();
    client.set_read_timeout(Some(timeout)).unwrap();
    let (_control, relay) = socks_request(core, &[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]);
    let dst = echo.local_addr().unwrap();
    let mut frame = socks_frame(vec![0, 0, 0], dst);
    frame.extend(b"ping");
    client.send_to(&frame, (LOCAL, relay)).unwrap();
    let mut buf = [0; 128];
    let (size, peer) = echo
        .recv_from(&mut buf)
        .unwrap_or_else(|e| panic!("UDP echo to {dst}: {e}"));
    assert_eq!(&buf[..size], b"ping");
    echo.send_to(b"pong", peer).unwrap();
    let n = client.recv(&mut buf).unwrap();
    assert!(buf[..n].ends_with(b"pong"));
    check(dst);
}

#[test]
#[ignore = "requires packaged Concord"]
fn live_chain_loopback() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        ..Default::default()
    };
    let start = |spec: &str| {
        let port = free().unwrap().local_addr().unwrap().port();
        let raw = format!("mixed-port: {port}\n{spec}\n");
        Core::start_raw(&files, dir.path(), None, &raw).unwrap()
    };
    let first = start("rules: ['MATCH,DIRECT']");
    let last = start("rules: ['MATCH,DIRECT']");
    let a = first.http_port.unwrap();
    let b = last.http_port.unwrap();
    let nodes = format!(
        "mode: rule\nproxies:\n - {{name: A, type: socks5, server: 127.0.0.1, port: {a}, udp: true}}\n - {{name: B, type: socks5, server: 127.0.0.1, port: {b}, udp: true}}"
    );
    let spec = format!(
        "{}\nrules: ['MATCH,B']",
        nodes.replace("name: B,", "name: B, dialer-proxy: A,")
    );
    let inspect_chain = |raw: &str| inspect(&files.exe, dir.path(), raw, &Default::default());
    assert_eq!(inspect_chain(&spec), Ok(2));
    for invalid in [
        spec.replace("dialer-proxy: A,", "dialer-proxy: Missing,"),
        format!(
            "{nodes}\nproxy-groups: [{{name: Chain, type: relay, proxies: [A, B]}}]\nrules: ['MATCH,Chain']"
        ),
    ] {
        assert_eq!(
            inspect_chain(&invalid),
            Err(crate::i18n::t().core.check_failed)
        );
    }
    let core = start(&spec);
    // Echo alone also passes if the dialer is silently ignored. Verify data in
    // both directions at each hop while its SOCKS association is still open.
    let check = |network: &str, dst: SocketAddr| {
        let since = Instant::now();
        loop {
            let carried = |hop: &Core, target: Option<SocketAddr>| {
                crate::connections::fetch(&hop.controller)
                    .unwrap()
                    .iter()
                    .any(|flow| {
                        flow.network == network
                            && flow.up >= 4
                            && flow.down >= 4
                            && target.is_none_or(|addr| flow.host == addr.to_string())
                    })
            };
            // SOCKS5 negotiates a separate UDP relay port on B.
            let next = (network == "TCP").then(|| SocketAddr::from((LOCAL, b)));
            if carried(&first, next) && carried(&last, Some(dst)) {
                break;
            }
            assert!(
                since.elapsed() < Duration::from_secs(3),
                "{network} did not cross both hops"
            );
            sleep(Duration::from_millis(40));
        }
    };
    let local = SocketAddr::from((LOCAL, 0));
    tcp_echo(&core, local, |dst| check("TCP", dst));
    udp_echo(&core, local, |dst| check("UDP", dst));

    // Keep B and the client running. Losing A must not turn the chain into
    // a single-hop connection or send fresh traffic directly to the target.
    drop(first);
    let tcp = TcpListener::bind(local).unwrap();
    tcp.set_nonblocking(true).unwrap();
    let dst = tcp.local_addr().unwrap();
    let mut client = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
    write!(client, "CONNECT {dst} HTTP/1.1\r\nHost: {dst}\r\n\r\n").unwrap();
    let udp = UdpSocket::bind(local).unwrap();
    let sender = UdpSocket::bind(local).unwrap();
    let (_control, relay) = socks_request(&core, &[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]);
    let mut frame = socks_frame(vec![0, 0, 0], udp.local_addr().unwrap());
    frame.extend(b"ping");
    sender.send_to(&frame, (LOCAL, relay)).unwrap();
    udp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    assert!(matches!(
        udp.recv(&mut [0; 32]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ));
    assert_eq!(
        tcp.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(crate::connections::fetch(&last.controller).is_ok());
    assert!(crate::connections::fetch(&core.controller).is_ok());
}

#[test]
#[ignore = "requires packaged Concord and IPv6 loopback"]
fn live_udp_and_ipv6_loopback() {
    use std::net::{Ipv6Addr, SocketAddrV6};
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("loopback.yaml"),
        // The client preference overrides the subscription's IPv6 flag.
        prefs: Preferences {
            ipv6: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let port = free().unwrap().local_addr().unwrap().port();
    fs::write(
            &files.yaml,
            format!("mixed-port: {port}\nipv6: true\nmode: rule\nrules: ['IP-CIDR6,::1/128,DIRECT,no-resolve','IP-CIDR,127.0.0.0/8,DIRECT,no-resolve','MATCH,REJECT']\n"),
        )
        .unwrap();
    let core = Core::start(&files, dir.path()).unwrap();
    let v6 = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 0, 0, 0));
    for dest in [SocketAddr::from((LOCAL, 0)), v6] {
        udp_echo(&core, dest, |_| {});
    }
    tcp_echo(&core, v6, |_| {});
}
#[test]
fn restricts_inbound_and_controller() {
    let (v, p, ..)=prepare("mode: Direct\nexternal-controller: 0.0.0.0:1\nsecret: old\nallow-lan: true\ntun: {enable: true}\nlisteners: [{}]\ndns: {listen: ':53'}",1,"new",Preferences::default(),&Default::default()).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(v["mode"], "direct");
    assert_eq!(v["secret"], "new");
    assert_eq!(v["external-controller"], "127.0.0.1:1");
    assert_eq!(v["allow-lan"], false);
    for k in ["tun", "listeners", "dns"] {
        assert!(v.get(k).is_none())
    }
}
#[test]
fn rejects_invalid_configuration() {
    for s in [
        "",
        "a: [",
        "[]",
        "mode: fake",
        "port: -1",
        "port: 65536",
        "proxy-providers: {a: {}}",
    ] {
        assert!(
            prepare(s, 1, "", Preferences::default(), &Default::default()).is_err(),
            "{s}"
        )
    }
}
#[test]
fn falls_forward_without_stealing_another_listener() {
    let busy = free().unwrap();
    let first = busy.local_addr().unwrap().port();
    let raw = format!("mixed-port: {first}\nport: {first}");
    let (v, guards, ..) =
        prepare(&raw, 1, "", Preferences::default(), &Default::default()).unwrap();
    assert!(guards[0].number > first);
    // HTTP only requires TCP. A lower port with busy UDP may still be usable.
    assert!(guards[1].number > first);
    assert_ne!(guards[1].number, guards[0].number);
    assert_eq!(v["mixed-port"], guards[0].number);
    assert_eq!(v["port"], guards[1].number);
    assert!(TcpListener::bind((LOCAL, guards[0].number)).is_err());
    assert!(UdpSocket::bind((LOCAL, guards[0].number)).is_err());
}
#[test]
fn skips_udp_conflicts_and_control_port() {
    let busy = UdpSocket::bind((LOCAL, 0)).unwrap();
    let first = busy.local_addr().unwrap().port();
    let held = reserve(first, first + 1, true, &[first + 2], true).unwrap();
    assert!(held.number >= first + 3);
    assert!(reserve(u16::MAX, u16::MAX, true, &[], true).is_err());
}
#[test]
fn merged_profile_snapshot_preserves_rule_and_local_setting_priority() {
    use crate::routing::{Group, Routes, Rule};
    let raw = "mode: rule\nipv6: true\nproxies: [{name: Node}]\nrules: ['DOMAIN,example.org,DIRECT', 'MATCH,DIRECT']";
    let prefs = Preferences {
        ipv6: false,
        secure_dns: true,
        ..Default::default()
    };
    let (mut config, _ports, ..) = prepare(raw, 0, "test", prefs, &Default::default()).unwrap();
    let routes = Routes {
        groups: vec![Group {
            name: "Office".into(),
            kind: "select".into(),
            members: vec!["Node".into()],
            url: String::new(),
            interval: 0,
        }],
        overrides: vec![(
            Rule {
                scope: String::new(),
                index: 1,
                category: 0,
                line: "DOMAIN,example.org,DIRECT".into(),
            },
            "Office".into(),
        )],
        apps: [("demo.exe".into(), "DIRECT".into())].into(),
        sites: [("example.org".into(), "Office".into())].into(),
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    crate::routing::overlay_in(&mut config, &routes, dir.path()).unwrap();
    let snapshot = serde_json::json!({
        "group": config["proxy-groups"][0]["name"],
        "rules": config["rules"],
        "ipv6": config["ipv6"],
        "dns": config["dns"]["enable"],
    });
    assert_eq!(
        snapshot,
        serde_json::json!({
            "group":"Office",
            "rules":["PROCESS-NAME,demo.exe,DIRECT","DOMAIN-SUFFIX,example.org,Office",
                     "DOMAIN,example.org,Office","MATCH,DIRECT"],
            "ipv6":false, "dns":true,
        })
    );
}
#[test]
fn occupied_port_and_invalid_yaml_have_distinct_remedies() {
    let busy = free().unwrap();
    let port = busy.local_addr().unwrap().port();
    assert_eq!(
        reserve(port, 0, false, &[], false).unwrap_err(),
        port_busy()
    );
    assert_eq!(
        prepare("bad: [", 0, "", Preferences::default(), &Default::default()).unwrap_err(),
        crate::i18n::t().core.invalid_yaml
    );
}
#[test]
fn preferred_port_overrides_yaml_and_fallback_can_be_disabled() {
    let prefs = Preferences {
        mixed_port: std::num::NonZeroU16::new(7890),
        fallback: false,
        ..Default::default()
    };
    assert!(prepare("mixed-port: 1080", 7890, "", prefs, &Default::default()).is_err());
    let (v, ..) = prepare(
        "mixed-port: 1080",
        7890,
        "",
        Preferences {
            fallback: true,
            ..prefs
        },
        &Default::default(),
    )
    .unwrap();
    assert!(v["mixed-port"].as_u64().unwrap() > 7890);
}
#[test]
fn timeout_terminates_child() {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--ignored", "--exact", "core::tests::sleeper"])
        .stdout(Stdio::null());
    let mut child = Process::spawn(&mut cmd).unwrap();
    assert!(
        child
            .verify(SHORT, "timed out", "failed")
            .unwrap_err()
            .contains("timed out")
    );
    drop(child);
}
#[test]
#[ignore]
fn sleeper() {
    sleep(Duration::from_secs(10))
}
#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_geo_repair() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("geo.yaml"),
        ..Default::default()
    };
    fs::write(dir.path().join("GeoSite.dat"), b"truncated").unwrap();
    fs::write(&files.yaml,"mode: rule\nrules: ['GEOSITE,github,DIRECT','GEOSITE,CN,DIRECT','GEOIP,LAN,DIRECT','GEOIP,CN,DIRECT','MATCH,DIRECT']").unwrap();
    let core = Core::start(&files, dir.path()).unwrap();
    assert_eq!(core.mode, crate::proxy::ProxyMode::Rule);
    assert!(dir.path().join("Country.mmdb").is_file());
}
mod mobile_dns;
mod mobile_groups;
mod route_probe;

fn marker_destination(stream: &mut TcpStream) -> String {
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut header = [0; 2];
    stream.read_exact(&mut header).unwrap();
    stream.read_exact(&mut vec![0; header[1] as usize]).unwrap();
    stream.write_all(&[5, 0]).unwrap();
    let mut req = [0; 5];
    stream.read_exact(&mut req).unwrap();
    assert_eq!(&req[..4], &[5, 1, 0, 3]);
    let mut host = vec![0; req[4] as usize];
    stream.read_exact(&mut host).unwrap();
    let host = String::from_utf8(host).unwrap();
    stream.read_exact(&mut header).unwrap();
    stream.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).unwrap();
    host
}

fn marker_reply(mut stream: TcpStream, marker: u8) -> String {
    let host = marker_destination(&mut stream);
    let mut ping = [0];
    stream.read_exact(&mut ping).unwrap();
    stream.write_all(&[marker]).unwrap();
    host
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_app_and_site_precedence() {
    // The test executable and a second local Concord process open the same
    // two domains. Neither synthetic exit ever dials outside loopback.
    fn exit(marker: u8) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let listener = free().unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let start = Instant::now();
            let mut hosts = Vec::new();
            while hosts.len() < 2 && start.elapsed() < Duration::from_secs(30) {
                let Ok((stream, _)) = listener.accept() else {
                    sleep(Duration::from_millis(10));
                    continue;
                };
                hosts.push(marker_reply(stream, marker));
            }
            hosts
        });
        (port, handle)
    }
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        ..Default::default()
    };
    let (app, app_requests) = exit(90);
    let (site, site_requests) = exit(91);
    let mixed = free().unwrap().local_addr().unwrap().port();
    let mut spec:Value=serde_yaml::from_str(&format!(
            "mixed-port: {mixed}\nmode: rule\nproxies:\n - {{name: AppExit, type: socks5, server: 127.0.0.1, port: {app}}}\n - {{name: WebExit, type: socks5, server: 127.0.0.1, port: {site}}}\nrules: ['MATCH,REJECT']"
        )).unwrap();
    let mut routes = crate::routing::Routes::default();
    let process = std::env::current_exe()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    routes.apps.insert(process.clone(), "AppExit".into());
    let hosts = ["one.test", "two.test"];
    for host in hosts {
        routes.sites.insert(host.into(), "WebExit".into());
    }
    crate::routing::overlay_in(&mut spec, &routes, dir.path()).unwrap();
    assert_eq!(
        spec["rules"][0].as_str().unwrap(),
        format!("PROCESS-NAME,{process},AppExit")
    );
    let core = Core::start_raw(
        &files,
        dir.path(),
        None,
        &serde_yaml::to_string(&spec).unwrap(),
    )
    .unwrap();
    let other = free().unwrap().local_addr().unwrap().port();
    let relay=Core::start_raw(&files,dir.path(),None,&format!("mixed-port: {other}\nmode: rule\nproxies: [{{name: Relay, type: socks5, server: 127.0.0.1, port: {}}}]\nrules: ['MATCH,Relay']",core.http_port.unwrap())).unwrap();
    for host in hosts {
        let mut req = vec![5, 1, 0, 3, host.len() as u8];
        req.extend_from_slice(host.as_bytes());
        req.extend_from_slice(&443u16.to_be_bytes());
        for (source, marker) in [(&core, 90), (&relay, 91)] {
            let (mut stream, _) = socks_request(source, &req);
            stream.write_all(&[1]).unwrap();
            let mut response = [0];
            stream.read_exact(&mut response).unwrap();
            assert_eq!(response, [marker], "{host}");
        }
    }
    for handle in [app_requests, site_requests] {
        assert_eq!(handle.join().unwrap(), hosts);
    }
}

#[test]
#[ignore = "requires the packaged core"]
fn live_process_routing() {
    use crate::subscriptions::Operation;
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("process.yaml"),
        ..Default::default()
    };
    let port = free().unwrap().local_addr().unwrap().port();
    let raw = format!(
        "mixed-port: {port}\nmode: rule\nproxy-groups: [{{name: TestGroup, type: select, proxies: [REJECT]}}]\nrules: ['MATCH,REJECT']\n"
    );
    fs::write(&files.yaml, &raw).unwrap();
    files.profiles.migrate(&files.yaml);
    let process = std::env::current_exe()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    for (target, manual) in [("DIRECT", false), ("DIRECT", true), ("TestGroup", true)] {
        // The fallback must give the opposite result in both cases.
        let raw = if !manual {
            raw.replace(
                "'MATCH,REJECT'",
                &format!("'PROCESS-NAME,{process},DIRECT','MATCH,REJECT'"),
            )
        } else if target == "DIRECT" {
            raw.clone()
        } else {
            raw.replace("MATCH,REJECT", "MATCH,DIRECT")
        };
        fs::write(&files.yaml, &raw).unwrap();
        files.profiles = files
            .profiles
            .apply(
                Operation::Route {
                    id: 1,
                    process: process.clone(),
                    target: manual.then(|| target.into()),
                },
                dir.path(),
                &files.exe,
            )
            .unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        let endpoint = core.endpoint.rsplit_once(' ').unwrap().1;
        let dst = free().unwrap();
        dst.set_nonblocking(true).unwrap();
        let mut client = TcpStream::connect(endpoint).unwrap();
        write!(
            client,
            "GET http://{0}/test HTTP/1.1\r\nHost: {0}\r\nConnection: close\r\n\r\n",
            dst.local_addr().unwrap()
        )
        .unwrap();
        let start = Instant::now();
        let reached = loop {
            if dst.accept().is_ok() {
                break true;
            }
            if start.elapsed() > Duration::from_secs(2) {
                break false;
            }
            sleep(Duration::from_millis(20));
        };
        assert_eq!(reached, target == "DIRECT", "{target}");
        assert_eq!(fs::read_to_string(&files.yaml).unwrap(), raw);
    }
}
#[test]
#[ignore = "requires the packaged core"]
fn live_reject_quarantined_node() {
    let dir = tempfile::tempdir().unwrap();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let raw = "proxies: [{name: sample, type: nonexistent, server: 127.0.0.1, port: 1234}]\nrules: ['MATCH,DIRECT']";
    let err = inspect(&exe, dir.path(), raw, &Default::default()).unwrap_err();
    assert!(err.contains(crate::i18n::t().core.warnings));
    assert!(!err.contains("sample"));
}
#[test]
#[ignore = "requires the packaged core"]
fn live() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("test.yaml"),
        ..Default::default()
    };
    let busy = free().unwrap();
    let first = busy.local_addr().unwrap().port();
    let raw = format!("mixed-port: {first}\nmode: direct\nrules: ['MATCH,DIRECT']\n");
    fs::write(&files.yaml, &raw).unwrap();
    let original = dir.path().join("config.yaml");
    fs::write(&original, "do not overwrite").unwrap();
    let mut c = Core::start(&files, dir.path()).unwrap();
    #[cfg(windows)]
    c.process.assert_throughput_policy();
    let runtime = c._home.path().to_owned();
    assert!(runtime.join("config.yaml").is_file());
    assert_eq!(fs::read_to_string(&original).unwrap(), "do not overwrite");
    assert_eq!(c.mode, crate::proxy::ProxyMode::Direct);
    assert_eq!(fs::read_to_string(&files.yaml).unwrap(), raw);
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        if c.poll().unwrap().is_some() {
            break;
        }
        assert!(Instant::now() < end);
        sleep(Duration::from_millis(50))
    }
    c.process.child.kill().unwrap();
    c.process.child.wait().unwrap();
    assert!(c.poll().is_err());
    drop(c);
    assert!(!runtime.exists());
    let c = Core::start(&files, dir.path()).unwrap();
    let p = c
        .endpoint
        .rsplit(':')
        .next()
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(p > first);
    drop(c);
    assert!(TcpListener::bind((LOCAL, p)).is_ok());
}

#[test]
#[ignore = "requires packaged Concord"]
fn live_connections() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("connections.yaml"),
        ..Default::default()
    };
    let port = TcpListener::bind((LOCAL, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    fs::write(&files.yaml,format!("mixed-port: {port}\nmode: rule\nproxy-groups: [{{name: Route, type: select, proxies: [DIRECT]}}]\nrules: ['MATCH,Route']\n")).unwrap();
    let core = Core::start(&files, dir.path()).unwrap();
    #[cfg(target_os = "macos")]
    {
        let listener = core.proxy_listener().unwrap();
        assert!(crate::network::listens(listener));
        assert!(!crate::network::listens((std::process::id(), listener.1)));
    }
    let dst = TcpListener::bind((LOCAL, 0)).unwrap();
    let mut client = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
    write!(
        client,
        "CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n\r\n",
        dst.local_addr().unwrap()
    )
    .unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut buf = [0; 256];
    assert!(client.read(&mut buf).unwrap() > 0);
    client.write_all(b"hello").unwrap();
    sleep(Duration::from_millis(300));
    let data = crate::connections::fetch(&core.controller).unwrap();
    let flow = data
        .iter()
        .find(|v| v.host == dst.local_addr().unwrap().to_string())
        .unwrap();
    assert_eq!(flow.chain, "Route → DIRECT");
    assert_eq!(flow.rule, "Match");
    assert_eq!(flow.up, 5);
    #[cfg(windows)]
    {
        assert!(flow.process.ends_with(".exe"));
        assert!(std::path::Path::new(&flow.path).is_file());
    }
    crate::connections::close(&core.controller, Some(&flow.id)).unwrap();
    sleep(Duration::from_millis(300));
    let remaining = crate::connections::fetch(&core.controller).unwrap();
    assert!(remaining.iter().all(|v| v.id != flow.id));
    assert_eq!(client.read(&mut buf).unwrap_or(0), 0);
    // Exercise Close All with live connections. An empty controller would
    // return success even if a broken implementation closed nothing.
    let mut open_client = || {
        let mut socket = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        write!(
            socket,
            "CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n\r\n",
            dst.local_addr().unwrap()
        )
        .unwrap();
        let n = socket.read(&mut buf).unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).contains("200"));
        socket.write_all(b"qa").unwrap();
        socket
    };
    let mut clients = [open_client(), open_client()];
    sleep(Duration::from_millis(300));
    let target = dst.local_addr().unwrap().to_string();
    let ids: Vec<_> = crate::connections::fetch(&core.controller)
        .unwrap()
        .into_iter()
        .filter(|f| f.host == target)
        .map(|f| f.id)
        .collect();
    assert_eq!(ids.len(), 2);
    crate::connections::close(&core.controller, None).unwrap();
    sleep(Duration::from_millis(300));
    let after = crate::connections::fetch(&core.controller).unwrap();
    assert!(after.iter().all(|f| !ids.contains(&f.id)));
    for client in &mut clients {
        match client.read(&mut buf) {
            Ok(0) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) => {}
            other => panic!("connection still active after Close All: {other:?}"),
        }
    }
}

#[test]
fn defaults_find_process_mode_on_windows_and_macos() {
    let base = "proxies: []\nproxy-groups: []\nrules:\n  - MATCH,DIRECT\n";
    let generated = sanitized(base, 9090, "secret").unwrap();
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(generated["find-process-mode"], "always");
    } else {
        assert!(generated.get("find-process-mode").is_none());
    }
    let custom = format!("find-process-mode: off\n{base}");
    assert_eq!(
        sanitized(&custom, 9090, "secret").unwrap()["find-process-mode"],
        "off"
    );
}

#[test]
fn config_previews_mask_headers_private_locations_and_tagged_values() {
    let text = "mode: rule\n\
            proxy-providers: {qa: {url: 'https://example.invalid/t/QA_URL', path: QA_FILE, header: {Authorization: [QA_HEADER]}}}\n\
            rules: ['MATCH,DIRECT']\n\
            external-controller: QA_CONTROLLER\n\
            other: ['https://example.invalid/QA_QUERY', !meta {COOKIE: QA_COOKIE}]\n\
            proxies: [{name: local, server: QA_HOST, type: ss, port: 9, password: QA_PASS, plugin-opts: {headers: {X-Value: QA_OTHER}}}]\n";
    let result = redacted_profile(text).unwrap();
    assert!(redacted_profile("broken: [").is_err());
    assert!(redacted_profile("not a configuration").is_err());
    assert!(!result.contains("QA_"));
    assert!(result.contains("mode: rule") && result.contains("MATCH,DIRECT"));
}

#[test]
fn sniffer_toggle_and_redacted_config_hide_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = dir.path().join("demo.yaml");
    std::fs::write(
            &yaml,
            "mode: rule\nauthentication: ['user:pass']\nproxies:\n  - {name: N1, type: vless, server: 198.51.100.1, port: 443, uuid: 11111111-2222-3333-4444-555555555555, password: secret-pw}\nproxy-groups:\n  - {name: P, type: select, proxies: [N1]}\nrules:\n  - MATCH,P\n",
        )
        .unwrap();
    let mut files = Files {
        yaml,
        prefs: Preferences {
            sniffer: true,
            ..Default::default()
        },
        ..Default::default()
    };
    files.profiles.migrate(&files.yaml);
    let rendered = render_redacted_config(&files, dir.path()).unwrap();
    let rendered2 = render_redacted_config(&files, dir.path()).unwrap();
    assert_eq!(rendered, rendered2, "rendered config must be deterministic");
    assert!(rendered.contains("sniffer:"));
    assert!(!rendered.contains("11111111-2222-3333-4444-555555555555"));
    assert!(!rendered.contains("secret-pw"));
    assert!(!rendered.contains("user:pass"));
    assert!(rendered.contains("<REDACTED>"));
}

#[test]
fn profile_geo_needs_detects_direct_sub_rules_and_providers() {
    let parse = |s: &str| serde_yaml::from_str::<Value>(s).unwrap();
    assert_eq!(
        profile_geo_needs(&parse(
            "rules:\n  - DOMAIN,example.com,DIRECT\n  - MATCH,PROXY\n"
        )),
        (false, false)
    );
    assert_eq!(
        profile_geo_needs(&parse("rules:\n  - geosite,cn,DIRECT\n  - MATCH,PROXY\n")),
        (true, false)
    );
    assert_eq!(
        profile_geo_needs(&parse("rules:\n  - GEOIP,CN,DIRECT\n  - MATCH,PROXY\n")),
        (false, true)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "sub-rules:\n  inner:\n    - GEOSITE,ads,REJECT\nrules:\n  - GEOIP,LAN,DIRECT\n"
        )),
        (true, true)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "rule-providers:\n  ads:\n    type: http\nrules:\n  - RULE-SET,ads,REJECT\n"
        )),
        (true, true)
    );
    assert_eq!(
        profile_geo_needs(&parse("rule-providers: {}\nrules:\n  - MATCH,DIRECT\n")),
        (false, false)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "rules:\n  - AND,((DOMAIN,a.com),(GEOIP,CN)),DIRECT\n"
        )),
        (true, true)
    );
}

#[test]
fn profile_geo_needs_includes_dns_matchers_and_fallback_filters() {
    let parse = |s: &str| serde_yaml::from_str::<Value>(s).unwrap();
    assert_eq!(
        profile_geo_needs(&parse("dns:\n  fake-ip-filter:\n    - geosite:cn\n")),
        (true, false)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "dns:\n  nameserver-policy:\n    'geosite:cn': 223.5.5.5\n"
        )),
        (true, false)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "dns:\n  proxy-server-nameserver-policy:\n    'GeoSite:ads,cn': 223.5.5.5\n"
        )),
        (true, false)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "dns:\n  fallback: [1.1.1.1]\n  fallback-filter:\n    geoip: true\n    geoip-code: CN\n"
        )),
        (false, true)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "dns:\n  fallback: [1.1.1.1]\n  fallback-filter:\n    geoip: true\n"
        )),
        (false, false)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "dns:\n  fallback-filter:\n    geosite: [cn]\n    geoip: true\n    geoip-code: CN\n"
        )),
        (false, false)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "dns:\n  fallback: [1.1.1.1]\n  fallback-filter:\n    geosite: [cn]\n"
        )),
        (true, false)
    );
    assert_eq!(
        profile_geo_needs(&parse(
            "dns:\n  fake-ip-filter-mode: rule\n  fake-ip-filter:\n    - 'GEOSITE,cn,real-ip'\n"
        )),
        (true, true)
    );
}

#[test]
fn redact_crash_tail_masks_secrets_urls_and_ips_and_bounds_utf8() {
    let raw = "panic: token=abc123 password=\"s3cr3t\" url=https://user:pass@example.com/sub?k=9 ip=192.168.10.25\n\
                   bind failed: 127.0.0.1:7890 address already in use\n\
                   authorization: Bearer xyz999\n";
    let out = redact_crash_tail(raw);
    for secret in [
        "abc123",
        "s3cr3t",
        "user:pass",
        "example.com",
        "192.168.10.25",
        "127.0.0.1",
        "xyz999",
    ] {
        assert!(!out.contains(secret), "leaked {secret} in: {out}");
    }
    assert!(out.contains("panic:"));
    assert!(out.contains("address already in use"));
    assert!(out.contains("[ip]:7890"));
    assert!(out.contains(REDACTED));

    let long = format!("prefix-{}中文尾部", "a".repeat(CRASH_TAIL_MAX_BYTES + 256));
    let trimmed = redact_crash_tail(&long);
    assert!(trimmed.len() <= CRASH_TAIL_MAX_BYTES);
    assert!(trimmed.ends_with("中文尾部"));
}

#[test]
fn append_crash_log_rotates_after_limit() {
    let dir = tempfile::tempdir().unwrap();
    let big = "x".repeat(CRASH_LOG_LIMIT as usize);
    append_crash_log(dir.path(), &big);
    append_crash_log(dir.path(), "second\n");
    let backup = fs::read_to_string(dir.path().join(CRASH_LOG_BACKUP)).unwrap();
    let current = fs::read_to_string(dir.path().join(CRASH_LOG_FILE)).unwrap();
    assert_eq!(backup.len(), CRASH_LOG_LIMIT as usize);
    assert_eq!(current, "second\n");
}

#[test]
fn core_worker_threads_stays_bounded_up_to_four() {
    let n = core_worker_threads();
    assert!((1..=4).contains(&n));
}
