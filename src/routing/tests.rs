use super::*;
#[test]
fn sites_are_scoped_ordered_and_safe() {
    let mut routes: Routes = serde_json::from_str(r#"{"app.exe":"DIRECT"}"#).unwrap();
    assert!(routes.sites.is_empty());
    assert_eq!(
        domain("https://GitHub.com/org/file?ref=x").as_deref(),
        Some("github.com")
    );
    for bad in [
        "foo.com,REJECT",
        "127.0.0.1",
        "a..b",
        "*.org",
        "a.b:443",
        "https://a:b@c.com",
    ] {
        assert!(domain(bad).is_none())
    }
    routes.sites.insert(GITHUB.into(), "A".into());
    routes.sites.insert(
        "release-assets.githubusercontent.com".into(),
        "DIRECT".into(),
    );
    let saved = serde_json::to_string(&routes).unwrap();
    let routes: Routes = serde_json::from_str(&saved).unwrap();
    let mut profile: Value =
        serde_yaml::from_str("proxies: [{name: A}]\nrules: ['MATCH,REJECT']").unwrap();
    overlay(&mut profile, &routes).unwrap();
    let lines = profile["rules"].as_sequence().unwrap();
    assert_eq!(lines[0], "PROCESS-NAME,app.exe,DIRECT");
    assert_eq!(
        lines[1],
        "DOMAIN-SUFFIX,release-assets.githubusercontent.com,DIRECT"
    );
    assert!(
        lines
            .iter()
            .any(|l| l == "DOMAIN-SUFFIX,githubusercontent.com,A")
    );
    assert_eq!(lines.last().unwrap(), "MATCH,REJECT");
}
#[test]
fn retarget_preserves_scope_and_conditions() {
    let raw = "rules: ['MATCH,DIRECT']\nsub-rules: {A: ['IP-CIDR,10.0.0.0/8,REJECT,no-resolve']}";
    let mut v: Value = serde_yaml::from_str(raw).unwrap();
    let rule = imported(&serde_yaml::from_str(raw).unwrap())[1].clone();
    let mut routes: Routes = serde_json::from_str(r#"{"example.exe":"DIRECT"}"#).unwrap();
    routes.overrides.push((rule.clone(), "DIRECT".into()));
    overlay(&mut v, &routes).unwrap();
    assert_eq!(
        v["sub-rules"]["A"][0].as_str(),
        Some("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve")
    );
    assert_eq!(v["rules"][1].as_str(), Some("MATCH,DIRECT"));
    assert!(!rule.matches(&v));
    routes.retain_matching("rules: ['MATCH,DIRECT']");
    assert!(routes.overrides.is_empty());
}
#[test]
fn reads_subscription_in_order() {
    let v=serde_yaml::from_str("rules: ['PROCESS-NAME, demo.exe,代理','DOMAIN-SUFFIX,example.org,DIRECT','MATCH,DIRECT']\nsub-rules: {A: ['PROCESS-PATH-REGEX,foo,REJECT','GEOSITE,cn,DIRECT']}").unwrap();
    let rules = imported(&v);
    assert_eq!(rules[0].process(), Some("demo.exe"));
    assert_eq!(rules[3].scope, "A");
    assert_eq!(rules[3].index, 1);
    assert_eq!(
        rules.iter().map(|r| r.category).collect::<Vec<_>>(),
        [1, 2, 3, 1, 2]
    );
    assert!(rules[3].process().is_none());
}
#[test]
fn owned_imported_matches_borrowed_and_keeps_other_fields() {
    // 81 multi-byte chars: truncation is by char, not by byte.
    let long_scope = "界".repeat(81);
    let mut value = serde_json::json!({
        "mode": "global",
        "rules": ["  PROCESS-NAME, demo.exe,DIRECT  ", 7, "   ", "MATCH,DIRECT"],
        "sub-rules": {"A": ["GEOSITE,cn,DIRECT"]}
    });
    value["sub-rules"].as_object_mut().unwrap().insert(
        long_scope,
        serde_json::json!([null, " DOMAIN,example.org,DIRECT "]),
    );
    let borrowed = imported(&value);
    let owned = imported_owned(&mut value);
    assert_eq!(owned, borrowed);
    assert_eq!(owned.len(), 5);
    assert_eq!(owned[0].line, "PROCESS-NAME, demo.exe,DIRECT");
    assert_eq!(owned[0].index, 1);
    assert_eq!(owned[0].category, 1);
    // The non-string entry still occupies index 2.
    assert_eq!(owned[1].line, "");
    assert_eq!(owned[1].index, 3);
    assert_eq!(owned[2].line, "MATCH,DIRECT");
    assert_eq!(owned[2].index, 4);
    assert_eq!(owned[3].scope, "A");
    assert_eq!(owned[3].index, 1);
    assert_eq!(owned[3].category, 2);
    assert_eq!(owned[4].scope, "界".repeat(80));
    assert_eq!(owned[4].index, 2);
    assert_eq!(owned[4].line, "DOMAIN,example.org,DIRECT");
    // Only rules/sub-rules were removed; other fields remain readable.
    assert_eq!(value["mode"], "global");
    assert!(value.get("rules").is_none());
    assert!(value.get("sub-rules").is_none());
    // Non-object / non-array shapes yield no rules, as in `imported`.
    assert!(imported_owned(&mut serde_json::Value::Null).is_empty());
    let mut odd = serde_json::json!({"rules": "x", "sub-rules": []});
    assert!(imported_owned(&mut odd).is_empty());
}
#[test]
fn missing_group_members_clear_when_reassigned() {
    let mut routes = Routes {
        apps: [("demo.exe".into(), "Local".into())].into(),
        sites: [("example.org".into(), "DIRECT".into())].into(),
        groups: vec![Group {
            name: "Local".into(),
            kind: "select".into(),
            members: vec!["Gone".into(), "Node".into()],
            url: String::new(),
            interval: 0,
        }],
        ..Default::default()
    };
    let mut missing = routes.missing_targets("proxies: [{name: Node}]");
    assert_eq!(missing, ["Gone"]);
    routes.groups[0].members.remove(0);
    routes.retain_missing(&mut missing);
    assert!(missing.is_empty());
}

#[test]
fn mobile_conditions_are_checked_before_rendering() {
    for (kind, good, invalid) in [
        ("NETWORK", "uDp", vec!["quic", "udp,tcp", ""]),
        (
            "DST-PORT",
            "0/80/443/8000-8090/65535",
            vec!["65536", "-1", "80/", "+3", "9-8", "1-2-3"],
        ),
        (
            "DOMAIN-WILDCARD",
            "*.a?.example",
            vec!["*.a..com", "*./x", "a,b", ""],
        ),
    ] {
        let render = |value: &str| {
            Custom {
                kind: kind.into(),
                value: value.into(),
                target: "DIRECT".into(),
            }
            .line(&Value::Null)
        };
        assert_eq!(render(good).unwrap(), format!("{kind},{good},DIRECT"));
        for value in invalid {
            assert!(render(value).is_err(), "{kind} {value}");
        }
    }
}

#[test]
fn custom_groups_rule_sets_and_rules() {
    let mut v: Value = serde_yaml::from_str(
            "proxies: [{name: A}, {name: B}]\nproxy-groups: [{name: P, type: select, proxies: [A]}]\nrules: ['MATCH,P']",
        )
        .unwrap();
    let routes = Routes {
        groups: vec![Group {
            name: "Fast".into(),
            kind: "url-test".into(),
            members: vec!["A".into(), "B".into(), "P".into()],
            url: String::new(),
            interval: 0,
        }],
        rule_sets: vec![RuleSet {
            name: "ads".into(),
            url: "https://example.org/ads.mrs".into(),
            behavior: "domain".into(),
            format: "mrs".into(),
        }],
        custom: vec![
            Custom {
                kind: "RULE-SET".into(),
                value: "ads".into(),
                target: "REJECT".into(),
            },
            Custom {
                kind: "IP-CIDR".into(),
                value: "10.0.0.0/8".into(),
                target: "Fast".into(),
            },
        ],
        ..Default::default()
    };
    overlay(&mut v, &routes).unwrap();
    assert_eq!(v["proxy-groups"][1]["name"], "Fast");
    assert_eq!(v["proxy-groups"][1]["url"], TEST_URL);
    assert_eq!(v["proxy-groups"][1]["interval"], 30);
    assert_eq!(
        v["rule-providers"]["ads"]["path"],
        "./providers/custom-rule-0.mrs"
    );
    assert_eq!(v["rules"][0], "RULE-SET,ads,REJECT");
    assert_eq!(v["rules"][1], "IP-CIDR,10.0.0.0/8,Fast,no-resolve");
    assert_eq!(v["rules"][2], "MATCH,P");

    let fresh = || -> Value { serde_yaml::from_str("proxies: [{name: A}]\nrules: []").unwrap() };
    let mut bad = routes.clone();
    bad.groups[0].name = "A".into();
    assert!(overlay(&mut fresh(), &bad).is_err());
    let mut bad = routes.clone();
    bad.groups[0].members = vec!["Missing".into()];
    assert!(overlay(&mut fresh(), &bad).is_err());
    let mut bad = routes.clone();
    bad.custom[1].value = "10.0.0.0/33".into();
    assert!(overlay(&mut fresh(), &bad).is_err());
    let mut bad = routes.clone();
    bad.rule_sets[0].behavior = "classical".into();
    assert!(overlay(&mut fresh(), &bad).is_err());
    let mut bad = routes;
    bad.custom[0].value = "absent".into();
    assert!(overlay(&mut fresh(), &bad).is_err());
}
#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_core_accepts_custom_overlay() {
    let raw = "proxies: [{name: A, type: socks5, server: 127.0.0.1, port: 9}]\nproxy-groups: [{name: P, type: select, proxies: [A]}]\nrules: ['MATCH,P']";
    let routes = Routes {
        overrides: vec![(
            Rule {
                scope: String::new(),
                index: 1,
                category: 0,
                line: "MATCH,P".into(),
            },
            "Pick".into(),
        )],
        groups: vec![Group {
            name: "Pick".into(),
            kind: "fallback".into(),
            members: vec!["P".into(), "DIRECT".into()],
            url: String::new(),
            interval: 300,
        }],
        rule_sets: vec![RuleSet {
            name: "lan".into(),
            url: "https://example.org/lan.txt".into(),
            behavior: "ipcidr".into(),
            format: "text".into(),
        }],
        custom: [
            "DOMAIN-SUFFIX,example.com",
            "GEOIP,private",
            "RULE-SET,lan",
            "GEOSITE,cn",
        ]
        .iter()
        .map(|line| {
            let (kind, value) = line.split_once(',').unwrap();
            Custom {
                kind: kind.into(),
                value: value.into(),
                target: "Pick".into(),
            }
        })
        .collect(),
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    assert_eq!(crate::core::inspect(&exe, dir.path(), raw, &routes), Ok(1));
}
#[test]
fn exact_process_rules_precede_subscription() {
    let mut v: Value =
        serde_yaml::from_str("proxy-groups: [{name: 手动}]\nrules: ['MATCH,REJECT']").unwrap();
    overlay(
        &mut v,
        &Routes::from([("浏览器.exe".into(), "手动".into())]),
    )
    .unwrap();
    assert_eq!(v["rules"][0].as_str(), Some("PROCESS-NAME,浏览器.exe,手动"));
    assert_eq!(v["rules"][1].as_str(), Some("MATCH,REJECT"));
    assert!(
        overlay(
            &mut v,
            &Routes::from([("bad,match".into(), "DIRECT".into())])
        )
        .is_err()
    );
    assert!(
        overlay(
            &mut v,
            &Routes::from([("browser.exe".into(), "absent".into())])
        )
        .is_err()
    );
}

#[test]
fn proxy_chains_generate_dialer_proxy_and_integrate_with_groups_and_rules() {
    let base_yaml = r#"
proxies:
  - {name: Entry, type: socks5, server: 127.0.0.1, port: 10001, udp: false}
  - {name: Mid, type: socks5, server: 127.0.0.1, port: 10002, udp: true}
  - {name: Exit, type: socks5, server: 127.0.0.1, port: 10003, udp: true}
  - {name: "ThreeHop #2", type: socks5, server: 127.0.0.1, port: 10004, udp: true}
proxy-groups:
  - {name: SubGroup, type: select, proxies: [Entry]}
rules:
  - DOMAIN,retarget.test,SubGroup
  - MATCH,SubGroup
"#;
    let fresh = || -> Value { serde_yaml::from_str(base_yaml).unwrap() };
    let retarget_rule = imported(&serde_yaml::from_str(base_yaml).unwrap())[0].clone();

    let routes = Routes {
        groups: vec![
            Group {
                name: "EntryGroup".into(),
                kind: "select".into(),
                members: vec!["Entry".into(), "Mid".into()],
                url: String::new(),
                interval: 0,
            },
            Group {
                name: "UseChain".into(),
                kind: "select".into(),
                members: vec!["TwoHop".into(), "ThreeHop".into(), "GroupEntry".into()],
                url: String::new(),
                interval: 0,
            },
        ],
        chains: vec![
            Chain {
                name: "TwoHop".into(),
                hops: vec!["Entry".into(), "Exit".into()],
            },
            Chain {
                name: "ThreeHop".into(),
                hops: vec!["Entry".into(), "Mid".into(), "Exit".into()],
            },
            Chain {
                name: "GroupEntry".into(),
                hops: vec!["EntryGroup".into(), "Exit".into()],
            },
        ],
        custom: vec![Custom {
            kind: "DOMAIN-SUFFIX".into(),
            value: "chain.test".into(),
            target: "TwoHop".into(),
        }],
        overrides: vec![(retarget_rule, "GroupEntry".into())],
        ..Default::default()
    };

    // Serialization round-trip and legacy profile compatibility (missing `:chains`).
    let saved = serde_json::to_string(&routes).unwrap();
    let loaded: Routes = serde_json::from_str(&saved).unwrap();
    assert!(loaded == routes);
    let legacy: Routes = serde_json::from_str(r#"{"app.exe":"DIRECT"}"#).unwrap();
    assert!(legacy.chains.is_empty());

    let mut v = fresh();
    overlay(&mut v, &routes).unwrap();
    let proxies = v["proxies"].as_sequence().unwrap();
    let find = |name: &str| {
        proxies
            .iter()
            .find(|p| p["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("missing generated proxy {name}"))
    };

    // Original nodes stay unmodified (no dialer-proxy attached).
    assert!(find("Entry").get("dialer-proxy").is_none());
    assert!(find("Exit").get("dialer-proxy").is_none());

    // Two-hop chain propagates `udp: false` from Entry to cloned Exit.
    let two = find("TwoHop");
    assert_eq!(two["dialer-proxy"].as_str(), Some("Entry"));
    assert_eq!(two["port"].as_u64(), Some(10003));
    assert_eq!(two["udp"].as_bool(), Some(false));

    // Three-hop chain avoids colliding with existing `"ThreeHop #2"` node.
    let three = find("ThreeHop");
    assert_eq!(three["dialer-proxy"].as_str(), Some("ThreeHop #2~2"));
    let mid = find("ThreeHop #2~2");
    assert_eq!(mid["dialer-proxy"].as_str(), Some("Entry"));
    assert_eq!(mid["port"].as_u64(), Some(10002));
    assert_eq!(mid["udp"].as_bool(), Some(false));

    // Group entry chain keeps Exit's UDP flag and can be targeted by rules & overrides.
    let group_entry = find("GroupEntry");
    assert_eq!(group_entry["dialer-proxy"].as_str(), Some("EntryGroup"));
    assert_eq!(group_entry["udp"].as_bool(), Some(true));
    let rules = v["rules"].as_sequence().unwrap();
    assert_eq!(rules[0].as_str(), Some("DOMAIN-SUFFIX,chain.test,TwoHop"));
    assert_eq!(rules[1].as_str(), Some("DOMAIN,retarget.test,GroupEntry"));

    // Table-driven rejection cases: invalid names, bad hops, missing nodes, and cycles.
    let cases: &[(&str, Routes)] = &[
        (
            "reserved chain name",
            Routes {
                chains: vec![Chain {
                    name: "DIRECT".into(),
                    hops: vec!["Entry".into(), "Exit".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "duplicate existing node name",
            Routes {
                chains: vec![Chain {
                    name: "Entry".into(),
                    hops: vec!["Mid".into(), "Exit".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "fewer than two hops",
            Routes {
                chains: vec![Chain {
                    name: "Single".into(),
                    hops: vec!["Entry".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "duplicate hop in chain",
            Routes {
                chains: vec![Chain {
                    name: "DupHop".into(),
                    hops: vec!["Entry".into(), "Entry".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "group used as non-entry hop",
            Routes {
                chains: vec![Chain {
                    name: "BadExit".into(),
                    hops: vec!["Entry".into(), "SubGroup".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "missing node after subscription update",
            Routes {
                chains: vec![Chain {
                    name: "Gone".into(),
                    hops: vec!["Entry".into(), "DeletedNode".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "circular chain -> custom group -> chain",
            Routes {
                groups: vec![Group {
                    name: "LoopGroup".into(),
                    kind: "select".into(),
                    members: vec!["LoopChain".into()],
                    url: String::new(),
                    interval: 0,
                }],
                chains: vec![Chain {
                    name: "LoopChain".into(),
                    hops: vec!["LoopGroup".into(), "Exit".into()],
                }],
                ..Default::default()
            },
        ),
    ];
    for (label, bad) in cases {
        assert!(
            overlay(&mut fresh(), bad).is_err(),
            "expected chain validation failure for case: {label}"
        );
    }
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_core_chains_two_local_hops() {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn spawn_socks5(hits: Arc<AtomicUsize>) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            while let Ok((mut client, _)) = listener.accept() {
                let hits = Arc::clone(&hits);
                std::thread::spawn(move || {
                    let mut head = [0u8; 2];
                    if client.read_exact(&mut head).is_err() || head[0] != 5 {
                        return;
                    }
                    let mut methods = vec![0u8; head[1] as usize];
                    if client.read_exact(&mut methods).is_err() {
                        return;
                    }
                    if client.write_all(&[5, 0]).is_err() {
                        return;
                    }
                    let mut req = [0u8; 4];
                    if client.read_exact(&mut req).is_err() || req[0] != 5 || req[1] != 1 {
                        return;
                    }
                    let dest = match req[3] {
                        1 => {
                            let mut addr = [0u8; 6];
                            if client.read_exact(&mut addr).is_err() {
                                return;
                            }
                            let ip = Ipv4Addr::new(addr[0], addr[1], addr[2], addr[3]);
                            let p = u16::from_be_bytes([addr[4], addr[5]]);
                            format!("{ip}:{p}")
                        }
                        3 => {
                            let mut len = [0u8; 1];
                            if client.read_exact(&mut len).is_err() {
                                return;
                            }
                            let mut host = vec![0u8; len[0] as usize + 2];
                            if client.read_exact(&mut host).is_err() {
                                return;
                            }
                            let p =
                                u16::from_be_bytes([host[host.len() - 2], host[host.len() - 1]]);
                            let name =
                                String::from_utf8_lossy(&host[..host.len() - 2]).into_owned();
                            format!("{name}:{p}")
                        }
                        _ => return,
                    };
                    let Ok(upstream) = TcpStream::connect(&dest) else {
                        let _ = client.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]);
                        return;
                    };
                    hits.fetch_add(1, Ordering::SeqCst);
                    let _ = client.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]);
                    let (mut cr, mut cw) = (client.try_clone().unwrap(), client);
                    let (mut ur, mut uw) = (upstream.try_clone().unwrap(), upstream);
                    let t1 = std::thread::spawn(move || {
                        let _ = std::io::copy(&mut cr, &mut uw);
                    });
                    let _ = std::io::copy(&mut ur, &mut cw);
                    let _ = t1.join();
                });
            }
        });
        port
    }

    let target_hits = Arc::new(AtomicUsize::new(0));
    let target_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let target_port = target_listener.local_addr().unwrap().port();
    {
        let target_hits = Arc::clone(&target_hits);
        std::thread::spawn(move || {
            while let Ok((mut s, _)) = target_listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                target_hits.fetch_add(1, Ordering::SeqCst);
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nchain-ok!",
                );
            }
        });
    }

    let hop1_hits = Arc::new(AtomicUsize::new(0));
    let hop2_hits = Arc::new(AtomicUsize::new(0));
    let hop1_port = spawn_socks5(Arc::clone(&hop1_hits));
    let hop2_port = spawn_socks5(Arc::clone(&hop2_hits));

    let raw = format!(
        "proxies:\n  - {{name: Hop1, type: socks5, server: 127.0.0.1, port: {hop1_port}}}\n  - {{name: Hop2, type: socks5, server: 127.0.0.1, port: {hop2_port}}}\nproxy-groups:\n  - {{name: Pick, type: select, proxies: [Hop1]}}\nrules:\n  - MATCH,TwoHop\n"
    );
    let routes = Routes {
        chains: vec![Chain {
            name: "TwoHop".into(),
            hops: vec!["Hop1".into(), "Hop2".into()],
        }],
        ..Default::default()
    };

    let dir = tempfile::tempdir().unwrap();
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    assert_eq!(crate::core::inspect(&exe, dir.path(), &raw, &routes), Ok(3));

    let yaml_path = dir.path().join("profile.yaml");
    std::fs::write(&yaml_path, &raw).unwrap();
    let mut catalog = crate::subscriptions::Catalog::default();
    catalog.migrate(&yaml_path);
    let id = catalog.cards()[0].id;
    catalog = catalog
        .apply(
            crate::subscriptions::Operation::Custom {
                id,
                rules: vec![],
                rule_sets: vec![],
                groups: vec![],
                chains: routes.chains.clone(),
            },
            dir.path(),
            &exe,
        )
        .unwrap();
    let files = crate::core::Files {
        exe: exe.clone(),
        yaml: yaml_path,
        profiles: catalog,
        prefs: crate::preferences::Preferences {
            mixed_port: None,
            fallback: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let core = crate::core::Core::start_raw(
        &files,
        dir.path(),
        Some(crate::proxy::ProxyMode::Rule),
        &raw,
    )
    .unwrap();
    let proxy_port = core.http_port.expect("mixed/http port");

    let mut client =
        TcpStream::connect(SocketAddrV4::new(Ipv4Addr::LOCALHOST, proxy_port)).unwrap();
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    let req = format!(
        "GET http://127.0.0.1:{target_port}/ping HTTP/1.1\r\nHost: 127.0.0.1:{target_port}\r\nConnection: close\r\n\r\n"
    );
    client.write_all(req.as_bytes()).unwrap();
    let mut resp = String::new();
    client.read_to_string(&mut resp).unwrap();

    assert!(resp.contains("chain-ok!"), "unexpected response: {resp}");
    assert!(
        hop1_hits.load(Ordering::SeqCst) >= 1,
        "traffic bypassed Hop1"
    );
    assert!(
        hop2_hits.load(Ordering::SeqCst) >= 1,
        "traffic bypassed Hop2"
    );
    assert!(
        target_hits.load(Ordering::SeqCst) >= 1,
        "traffic never reached Target"
    );
}

#[test]
fn matcher_follows_explicit_sites_globs_and_runtime_precedence() {
    let mut routes = Routes::default();
    routes.sites.insert(GITHUB.into(), "Preset".into());
    routes.sites.insert("github.com".into(), "Explicit".into());
    routes.sites.insert("docs.github.com".into(), "Docs".into());
    let mut config: Value =
        serde_yaml::from_str("proxy-groups: [{name: Preset}, {name: Explicit}, {name: Docs}]")
            .unwrap();
    overlay(&mut config, &routes).unwrap();
    for (host, want) in [
        ("github.com", "Explicit"),
        ("www.github.com", "Explicit"),
        ("docs.github.com", "Docs"),
        ("cdn.githubassets.com", "Preset"),
    ] {
        let hit = match_rule(host, &routes, &[]).unwrap();
        assert_eq!(hit.target, want);
        assert!(
            config["rules"]
                .as_sequence()
                .unwrap()
                .contains(&Value::String(hit.line))
        );
    }
    for (pattern, host, expected) in [
        ("*.edge.test", "two.one.edge.test", true),
        ("*.edge.test", "edge.test", false),
        ("pic?.media.test", "pic0.media.test", true),
        ("pic?.media.test", "pic10.media.test", false),
        ("node*.part.test", "node42.part.test", true),
        ("node*.part.test", "node.part.test", true),
        ("node*.part.test", "my-node.part.test", false),
        ("Ab**C*D", "aBCd", true),
    ] {
        assert_eq!(wildcard_matches(pattern, host), expected, "{host}");
    }
    routes.apps.insert("org.qa.alpha".into(), "DIRECT".into());
    assert!(match_rule("github.com", &routes, &[]).unwrap().saw_dynamic);
    routes.apps.clear();
    let fallback = Rule {
        line: "MATCH,Proxy".into(),
        index: 2,
        scope: String::new(),
        category: 0,
    };
    for prior in [
        "NETWORK,TCP,DIRECT",
        "PROCESS-NAME,org.qa.alpha,DIRECT",
        "DST-PORT,8080,DIRECT",
        "AND,((NETWORK,TCP),(DST-PORT,443)),REJECT",
    ] {
        let hit = match_rule(
            "demo.test",
            &routes,
            &[
                Rule {
                    line: prior.into(),
                    index: 1,
                    ..fallback.clone()
                },
                fallback.clone(),
            ],
        )
        .unwrap();
        assert_eq!(hit.target, "Proxy");
        assert!(hit.saw_dynamic, "{prior}");
    }
}

#[test]
fn batch_rules_and_match_rule_precedence() {
    let parsed = parse_custom_rules_batch(
        "# comment\n\nDOMAIN-SUFFIX,Example.com,DIRECT\nIP-CIDR,10.0.0.0/8,DIRECT,no-resolve\n",
    )
    .unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].kind, "DOMAIN-SUFFIX");
    assert_eq!(parsed[1].value, "10.0.0.0/8");
    assert!(parsed[0].line(&Value::Null).is_ok());
    assert_eq!(
        export_custom_rules(&parsed),
        "DOMAIN-SUFFIX,Example.com,DIRECT\nIP-CIDR,10.0.0.0/8,DIRECT"
    );
    assert_eq!(
        parse_custom_rules_batch("   \n# only comment"),
        Err(BatchRulesError::Empty)
    );
    assert_eq!(
        parse_custom_rules_batch("BOGUS,a.com,DIRECT"),
        Err(BatchRulesError::Line(1))
    );
    // The line named is the one in the pasted text, with its comments and blank lines.
    for (text, line) in [
        ("# c\n\nDOMAIN,x.com,DIRECT\nBOGUS,a.com,DIRECT\n", 4),
        (
            "\nDOMAIN,a.com,DIRECT\nIP-CIDR,10.0.0.0/8,DIRECT,extra\n",
            3,
        ),
        ("\n\nDOMAIN-SUFFIX,,DIRECT\n", 3),
        ("DOMAIN,x.com,\n", 1),
    ] {
        assert_eq!(
            parse_custom_rules_batch(text),
            Err(BatchRulesError::Line(line)),
            "{text:?}"
        );
    }

    let mut routes = Routes {
        custom: parsed,
        ..Default::default()
    };
    routes
        .sites
        .insert("api.example.com".into(), "Proxy".into());
    let profile_rules = vec![
        Rule {
            scope: String::new(),
            index: 1,
            line: "GEOSITE,cn,DIRECT".into(),
            category: 2,
        },
        Rule {
            scope: String::new(),
            index: 2,
            line: "DOMAIN-WILDCARD,*.corp.test,Work".into(),
            category: 2,
        },
        Rule {
            scope: String::new(),
            index: 3,
            line: "MATCH,Fallback".into(),
            category: 3,
        },
    ];

    // Site route beats custom rule.
    let m1 = match_rule("https://sub.api.example.com/v1", &routes, &profile_rules).unwrap();
    assert_eq!(m1.source, MatchSource::Site);
    assert_eq!(m1.target, "Proxy");
    assert!(!m1.saw_dynamic);

    // Custom rule matches sibling subdomain.
    let m2 = match_rule("www.example.com", &routes, &profile_rules).unwrap();
    assert_eq!(m2.source, MatchSource::Custom);
    assert_eq!(m2.target, "DIRECT");

    // IP-CIDR matches private IPv4.
    let m3 = match_rule("10.20.30.40", &routes, &profile_rules).unwrap();
    assert_eq!(m3.source, MatchSource::Custom);
    assert_eq!(m3.target, "DIRECT");

    // Wildcard profile rule matches and notes earlier GEOSITE rule.
    let m4 = match_rule("git.corp.test", &routes, &profile_rules).unwrap();
    assert_eq!(m4.source, MatchSource::Profile);
    assert_eq!(m4.target, "Work");
    assert!(m4.saw_dynamic);

    // Fallback MATCH catches unmatched domains.
    let m5 = match_rule("unknown.org", &routes, &profile_rules).unwrap();
    assert_eq!(m5.target, "Fallback");
    assert!(m5.saw_dynamic);
}

#[test]
fn node_transform_filters_renames_and_updates_groups() {
    let yaml = r#"
proxies:
  - {name: "HK-01 VIP", type: socks5, server: 127.0.0.1, port: 10001}
  - {name: "HK-02 Expire", type: socks5, server: 127.0.0.1, port: 10002}
  - {name: "US-01 VIP", type: socks5, server: 127.0.0.1, port: 10003}
proxy-groups:
  - {name: Select, type: select, proxies: ["HK-01 VIP", "HK-02 Expire", "US-01 VIP"]}
  - {name: OnlyExcluded, type: select, proxies: ["HK-02 Expire"]}
rules:
  - MATCH,Select
"#;
    let mut v: Value = serde_yaml::from_str(yaml).unwrap();
    let routes = Routes {
        transform: NodeTransform {
            include: NodeTransform::parse_keywords("HK, US"),
            exclude: NodeTransform::parse_keywords("Expire"),
            rename: NodeTransform::parse_renames("VIP=>Pro"),
        },
        ..Default::default()
    };
    overlay(&mut v, &routes).unwrap();
    let names: Vec<&str> = v["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert_eq!(names, ["HK-01 Pro", "US-01 Pro"]);
    let members: Vec<&str> = v["proxy-groups"][0]["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(members, ["HK-01 Pro", "US-01 Pro"]);
    let fallback_members: Vec<&str> = v["proxy-groups"][1]["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(fallback_members, ["DIRECT"]);

    let mut v2: Value = serde_yaml::from_str(yaml).unwrap();
    let empty = Routes {
        transform: NodeTransform {
            include: vec!["NoSuchNode".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(overlay(&mut v2, &empty).is_err());
}

#[test]
fn profile_patch_survives_roundtrip_with_node_transforms_and_chains() {
    let routes = Routes {
        transform: NodeTransform {
            exclude: vec!["Expired".into()],
            rename: NodeTransform::parse_renames("Old=>Entry"),
            ..Default::default()
        },
        chains: vec![Chain {
            name: "TwoHop".into(),
            hops: vec!["Entry".into(), "Exit".into()],
        }],
        patch: Some("dns:\n  ipv6: true\nsecret: replaced".into()),
        ..Default::default()
    };
    let saved = serde_json::to_vec(&routes).unwrap();
    let restored: Routes = serde_json::from_slice(&saved).unwrap();
    let mut config: Value = serde_yaml::from_str(
        r#"
secret: original
dns: {enable: true}
proxies:
  - {name: Old, type: socks5, server: 127.0.0.1, port: 10001}
  - {name: Exit, type: socks5, server: 127.0.0.1, port: 10002}
  - {name: Expired, type: socks5, server: 127.0.0.1, port: 10003}
rules: ["MATCH,DIRECT"]
"#,
    )
    .unwrap();
    overlay(&mut config, &restored).unwrap();
    let nodes = config["proxies"].as_sequence().unwrap();
    assert_eq!(nodes.len(), 3);
    assert!(nodes.iter().all(|p| p["name"] != "Expired"));
    assert!(
        nodes
            .iter()
            .any(|p| p["name"] == "TwoHop" && p["dialer-proxy"] == "Entry")
    );
    assert_eq!(config["secret"], "original");
    assert_eq!(config["dns"]["enable"], true);
    assert_eq!(config["dns"]["ipv6"], true);
}

/// The order and the merge rules the manage form states: the card's content, then
/// what the app routes add, then the YAML patch. A mapping is merged key by key at
/// any depth; a list, a scalar or a null replaces what was there. The patch being
/// last, a patch with `rules` replaces the app's rules as well.
#[test]
fn yaml_patch_comes_last_and_replaces_lists_and_scalars_wholesale() {
    let profile = || {
        serde_yaml::from_str::<Value>(
            "mode: rule\ndns: {enable: true, nameserver: [1.1.1.1]}\nrules: ['MATCH,DIRECT']\n\
                 feature: {a: 1, b: {c: 2}}\n",
        )
        .unwrap()
    };
    let mut v = profile();
    let routes = Routes {
        patch: Some(
            "mode: global\ndns:\n  nameserver: [9.9.9.9]\n  ipv6: null\nfeature:\n  b: {d: 4}\n"
                .into(),
        ),
        ..Default::default()
    };
    overlay(&mut v, &routes).unwrap();
    assert_eq!(v["mode"].as_str(), Some("global"));
    assert_eq!(v["dns"]["enable"].as_bool(), Some(true));
    assert_eq!(
        v["dns"]["nameserver"].as_sequence().unwrap()[0].as_str(),
        Some("9.9.9.9")
    );
    assert!(v["dns"]["ipv6"].is_null());
    assert_eq!(v["feature"]["a"].as_i64(), Some(1));
    assert_eq!(v["feature"]["b"]["c"].as_i64(), Some(2));
    assert_eq!(v["feature"]["b"]["d"].as_i64(), Some(4));

    // The app's rule is there, until a patch brings its own list.
    let mut v = profile();
    overlay(
        &mut v,
        &Routes {
            apps: [("chrome.exe".into(), "DIRECT".into())].into(),
            ..Default::default()
        },
    )
    .unwrap();
    let rules: Vec<&str> = v["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(rules, ["PROCESS-NAME,chrome.exe,DIRECT", "MATCH,DIRECT"]);
    let mut v = profile();
    overlay(
        &mut v,
        &Routes {
            apps: [("chrome.exe".into(), "DIRECT".into())].into(),
            patch: Some("rules: ['MATCH,REJECT']".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        v["rules"].as_sequence().unwrap()[0].as_str(),
        Some("MATCH,REJECT")
    );
}

#[test]
fn yaml_patch_deep_merges_and_protects_controller_keys() {
    let mut v: Value = serde_yaml::from_str(
        "external-controller: 127.0.0.1:9090\nsecret: keep\ndns:\n  enable: false\n  ipv6: false\n",
    )
    .unwrap();
    let routes = Routes {
            patch: Some(
                "external-controller: 0.0.0.0:1234\nsecret: hacked\ndns:\n  enable: true\nlog-level: debug\n"
                    .into(),
            ),
            ..Default::default()
        };
    overlay(&mut v, &routes).unwrap();
    assert_eq!(v["external-controller"].as_str(), Some("127.0.0.1:9090"));
    assert_eq!(v["secret"].as_str(), Some("keep"));
    assert_eq!(v["dns"]["enable"].as_bool(), Some(true));
    assert_eq!(v["dns"]["ipv6"].as_bool(), Some(false));
    assert_eq!(v["log-level"].as_str(), Some("debug"));

    let bad = Routes {
        patch: Some("- not-a-mapping".into()),
        ..Default::default()
    };
    assert!(overlay(&mut v, &bad).is_err());
}

/// P1 baseline: synthetic 1,000-node / 2,000-rule profile through the
/// parse + overlay + render pipeline. Correctness is asserted; elapsed
/// time is only printed (no hard threshold) so loaded CI cannot flake.
/// No files, sockets or kernel are involved.
#[test]
fn synthetic_overlay_baseline_1000_nodes_2000_rules() {
    let mut raw = String::from("proxies:\n");
    for i in 0..1000 {
        raw.push_str(&format!(
            "  - {{name: synthetic-node-{i}, type: socks5, server: 198.51.100.1, port: {}}}\n",
            10_000 + i
        ));
    }
    raw.push_str(
            "proxy-groups:\n  - {name: SyntheticGroup, type: select, proxies: [synthetic-node-0]}\nrules:\n",
        );
    for i in 0..2000 {
        raw.push_str(&format!(
            "  - DOMAIN-SUFFIX,synthetic-{i}.example,SyntheticGroup\n"
        ));
    }
    raw.push_str("  - MATCH,DIRECT\n");
    let routes = Routes {
        groups: vec![Group {
            name: "BaselineGroup".into(),
            kind: "select".into(),
            members: vec!["synthetic-node-999".into(), "SyntheticGroup".into()],
            url: String::new(),
            interval: 0,
        }],
        custom: (0..16)
            .map(|i| Custom {
                kind: "DOMAIN-SUFFIX".into(),
                value: format!("baseline-{i}.example"),
                target: "BaselineGroup".into(),
            })
            .collect(),
        ..Default::default()
    };

    let start = std::time::Instant::now();
    let mut v: Value = serde_yaml::from_str(&raw).unwrap();
    overlay(&mut v, &routes).unwrap();
    let rendered = serde_yaml::to_string(&v).unwrap();
    let elapsed_ms = start.elapsed().as_millis();

    assert_eq!(v["proxies"].as_sequence().unwrap().len(), 1000);
    assert_eq!(v["proxy-groups"][1]["name"], "BaselineGroup");
    let rules = v["rules"].as_sequence().unwrap();
    // 16 custom rules precede the 2,000 profile rules and terminal MATCH.
    assert_eq!(rules.len(), 2017);
    assert_eq!(
        rules[0].as_str(),
        Some("DOMAIN-SUFFIX,baseline-0.example,BaselineGroup")
    );
    assert_eq!(
        rules[16].as_str(),
        Some("DOMAIN-SUFFIX,synthetic-0.example,SyntheticGroup")
    );
    assert_eq!(rules.last().unwrap().as_str(), Some("MATCH,DIRECT"));
    assert!(rendered.contains("synthetic-node-999"));
    eprintln!(
        "synthetic_overlay_baseline: nodes=1000 profile_rules=2000 custom=16 \
             total_rules={} parse+overlay+render_ms={elapsed_ms}",
        rules.len()
    );
}

#[test]
fn convert_site_to_package_preserves_target_and_rejects_conflicts() {
    let mut routes = Routes::default();
    let host = "com.xingin.xhs";
    routes.sites.insert(host.into(), "Pick".into());
    for (pkg, target) in [(host, "old"), ("other.app", "Pick")] {
        assert!(routes.convert_site_to_app(host, pkg, target).is_err());
        assert_eq!(routes.sites[host], "Pick");
        assert!(routes.apps.is_empty());
    }
    routes.apps.insert(host.into(), "DIRECT".into());
    assert!(routes.convert_site_to_app(host, host, "Pick").is_err());
    assert_eq!(routes.apps[host], "DIRECT");
    routes.apps.clear();
    routes.convert_site_to_app(host, host, "Pick").unwrap();
    assert!(!routes.sites.contains_key(host));
    assert_eq!(routes.apps[host], "Pick");
}
