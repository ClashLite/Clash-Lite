use super::*;
use clashlite::proxy::{Group, Snapshot};

#[test]
fn migration_only_accepts_a_retry_for_the_visible_failure() {
    let retry = Call::RetryLegacy {
        attempt: 2,
        skip_history: false,
    };
    let current_only = Call::RetryLegacy {
        attempt: 2,
        skip_history: true,
    };
    assert_eq!(
        startup_guard(Some(LegacyLoad::Failed(2)), &current_only),
        Err("stale")
    );
    assert_eq!(
        startup_guard(Some(LegacyLoad::HistoryFailed(2)), &current_only),
        Ok(())
    );
    assert_eq!(
        startup_guard(Some(LegacyLoad::HistoryFailed(1)), &current_only),
        Err("stale")
    );
    let status = Call::Status {
        traffic: false,
        cached_day: None,
    };
    for progress in [
        LegacyLoad::Reading,
        LegacyLoad::Failed(2),
        LegacyLoad::HistoryFailed(2),
    ] {
        let state = Some(progress);
        for action in [
            Call::Import {
                text: "invalid".into(),
            },
            Call::Connect {},
            Call::Refresh {},
            Call::Port { value: None },
            Call::ClearLogs { confirmed: true },
        ] {
            assert_eq!(startup_guard(state, &action), Err("busy"));
        }
        assert_eq!(startup_guard(state, &status), Ok(()));
        assert_eq!(startup_guard(state, &Call::Diagnostic {}), Ok(()));
    }
    for state in [None, Some(LegacyLoad::Failed(1)), Some(LegacyLoad::Reading)] {
        assert_eq!(startup_guard(state, &retry), Err("stale"));
    }
    assert_eq!(startup_guard(Some(LegacyLoad::Failed(2)), &retry), Ok(()));
    assert_eq!(startup_guard(None, &Call::Refresh {}), Ok(()));
}

fn nodes(
    s: &Snapshot,
    group: &str,
    search: &str,
    offset: usize,
    sort: bool,
    hide: bool,
    pinned: bool,
) -> Result<Value> {
    node_page(
        s,
        group,
        search,
        offset,
        NodeFilters {
            sort,
            hide,
            pinned,
            ..Default::default()
        },
    )
}

#[test]
fn mobile_node_choices_follow_the_shared_group_and_keep_profile_favorites() {
    let mut snapshot = Snapshot::default();
    let names = ["香港 Alpha", "香港 Beta", "日本 Gamma"];
    for name in names {
        snapshot.nodes.insert(
            name.into(),
            clashlite::proxy::Node {
                kind: "HTTP".into(),
                delay: Some(35),
                ..Default::default()
            },
        );
    }
    let mut status = Status::default();
    status
        .favorites
        .extend([names[1].to_string(), names[2].to_string()]);
    for (kind, fixed, manual, reset) in [
        ("URLTest", true, true, true),
        ("URLTest", false, true, false),
        ("Fallback", true, true, true),
        ("Selector", false, true, false),
        ("LoadBalance", false, false, false),
    ] {
        snapshot.groups = vec![Group {
            kind: kind.into(),
            name: "Pick".into(),
            now: names[0].into(),
            fixed,
            members: names.into_iter().map(String::from).collect(),
        }];
        let view = node_page(
            &snapshot,
            "Pick",
            "",
            0,
            NodeFilters {
                favorites: Some(&status.favorites),
                favorites_only: true,
                country: Some("HK"),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(view["fixed"], fixed);
        assert_eq!(view["selectable"], manual);
        assert_eq!(view["current"], names[0]);
        assert_eq!(view["count"], 1);
        assert_eq!(view["rows"][0]["name"], names[1]);
        assert_eq!(view["rows"][0]["favorite"], true);
        assert_eq!(view["countries"], json!(["HK", "JP"]));
        assert_eq!(can_unpin(&snapshot, "Pick"), reset);
        assert!(!can_unpin(&snapshot, "stale"));
        assert!(has_member(&snapshot, "Pick", names[1]));
        assert!(!has_member(&snapshot, "Pick", "Not in profile"));
    }
}

#[test]
fn unknown_region_is_distinct_from_unfiltered_and_from_a_group() {
    let mut snapshot = Snapshot::default();
    snapshot.groups.push(Group {
        name: "P".into(),
        members: vec!["AppExit".into(), "香港 1".into(), "DIRECT".into()],
        ..Default::default()
    });
    for (name, kind) in [
        ("AppExit", "HTTP"),
        ("香港 1", "HTTP"),
        ("DIRECT", "Direct"),
    ] {
        snapshot.nodes.insert(
            name.into(),
            clashlite::proxy::Node {
                kind: kind.into(),
                ..Default::default()
            },
        );
    }
    let all = node_page(&snapshot, "", "", 0, NodeFilters::default()).unwrap();
    assert_eq!(all["count"], 3);
    let other = node_page(
        &snapshot,
        "",
        "",
        0,
        NodeFilters {
            country: Some(""),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(other["count"], 1);
    assert_eq!(other["rows"][0]["name"], "AppExit");
}

#[test]
fn background_status_omits_traffic_days() {
    let s = Status::default();
    let view = overview(&s, None);
    for field in ["today", "month", "days", "traffic"] {
        assert!(view.get(field).is_none(), "unexpected {field}");
    }
    assert!(view.get("rate").is_some());
}

#[test]
fn task_success_must_match_the_completed_operation() {
    let mut status = Status::default();
    status.geo.result = Some(Ok("ready".into()));
    status.geo.scheduled = true;
    assert_eq!(completed_task(&status, "ready"), Some("geo_next"));
    status.geo.busy = true;
    assert_eq!(completed_task(&status, "ready"), None);
    status.library.result = Some(Ok("done".into()));
    assert_eq!(completed_task(&status, "connected"), None);
    assert_eq!(completed_task(&status, "done"), Some("catalog"));
    status.library.updates = Some(Default::default());
    status.library.updates.as_mut().unwrap().cancelled.push(1);
    assert_eq!(completed_task(&status, "done"), None);
}

#[test]
fn status_preserves_notice_and_level_together() {
    use session::ToastLevel::*;
    let mut empty = json!({});
    put_notice(&mut empty, None);
    assert_eq!(empty, json!({}));
    for (level, code) in [(Working, 0), (Info, 1), (Success, 2), (Warn, 3), (Error, 4)] {
        let mut output = json!({});
        put_notice(&mut output, Some((level, "result".to_string())));
        assert_eq!(output, json!({"notice":"result","notice_level":code}));
    }
}

#[test]
fn invalid_site_input_stays_in_the_editor() {
    assert_eq!(site_key("bad..domain".into(), false), Err("invalid_domain"));
    assert_eq!(
        site_key("https://user@host.test/".into(), false),
        Err("invalid_domain")
    );
    assert_eq!(
        site_key("https://Sub.Example.test/path?key=private".into(), false).unwrap(),
        "sub.example.test"
    );
    assert_eq!(site_key("Legacy.KEY".into(), true).unwrap(), "Legacy.KEY");
}

#[test]
fn ipc_rejects_raw_messages_paths_and_oversized_inputs() {
    for raw in [
        r#"{"op":"quit"}"#,
        r#"{"op":"status","yaml":"data"}"#,
        r#"{"op":"import","path":"config.yml"}"#,
        r#"{"op":"select_profile","id":"-1"}"#,
    ] {
        assert!(exchange(raw).contains("failure"), "{raw}");
    }
    assert!(exchange(&"x".repeat(65537)).contains("too_large"));
}

#[test]
fn summary_does_not_transfer_configuration_or_controller_secrets() {
    let status = Status {
        yaml: "SENSITIVE".into(),
        endpoint: "PRIVATE".into(),
        bypass: vec!["EXCLUDED".into()],
        ..Default::default()
    };
    let data = overview(&status, None).to_string();
    for secret in [
        "SENSITIVE",
        "PRIVATE",
        "EXCLUDED",
        "yaml",
        "endpoint",
        "bypass",
    ] {
        assert!(!data.contains(secret));
    }
}

#[test]
fn settings_do_not_stop_a_tunnel_or_lock_an_idle_profile() {
    let mut status = Status {
        phase: Phase::Idle,
        ..Default::default()
    };
    assert_eq!(overview(&status, None)["port_locked"], false);
    assert!(!can_stop_local_core(&status));
    status.phase = Phase::Running;
    assert_eq!(overview(&status, None)["port_locked"], true);
    assert!(can_stop_local_core(&status));
    status.tun_authorizing = true;
    assert!(!can_stop_local_core(&status));
    status.tun_authorizing = false;
    status.network = network::Mode::Tun;
    assert!(!can_stop_local_core(&status));
    for raw in [
        r#"{"op":"port","value":0}"#,
        r#"{"op":"port","value":65536}"#,
    ] {
        assert!(serde_json::from_str::<Call>(raw).is_err());
    }
    assert!(serde_json::from_str::<Call>(r#"{"op":"port","value":null}"#).is_ok());
}

#[test]
fn a_loaded_snapshot_is_ready_even_without_a_visible_selector() {
    let mut s = Status {
        phase: Phase::Running,
        ..Default::default()
    };
    let empty = clashlite::proxy::Snapshot::default();
    assert_eq!(overview(&s, None)["groups_ready"], false);
    assert_eq!(overview(&s, Some(&empty))["groups_ready"], true);
    s.phase = Phase::Idle;
    assert_eq!(overview(&s, Some(&empty))["groups_ready"], false);
}

#[test]
fn large_log_rows_fit_and_close_all_requires_confirmation() {
    let line = "测试".repeat(300);
    let mut offset = 0;
    while offset < 140 {
        let data = projected_page(0..140, offset, |i| json!({"time":i, "message":line}));
        assert!(data.to_string().len() < LIMIT);
        assert_eq!(data["rows"][0]["time"], offset);
        let count = data["rows"].as_array().unwrap().len();
        assert!((1..PAGE_SIZE).contains(&count));
        offset += count;
    }
    assert_eq!(offset, 140);
    for invalid in [
        r#"{"op":"close_all","profile":"1"}"#,
        r#"{"op":"close_all","profile":"1","confirmed":false}"#,
        r#"{"op":"close_connection","id":""}"#,
        r#"{"op":"connections","search":"","route":3,"offset":0}"#,
    ] {
        assert!(exchange(invalid).contains("failure"));
    }
}

#[test]
fn large_policy_lists_search_and_page_before_binder_encoding() {
    let mut routes = clashlite::routing::Routes::default();
    let mut targets: Vec<_> = (0..5000)
        .map(|i| (format!("测试出口 / Example region {i:04}"), false))
        .collect();
    for (i, (target, _)) in targets.iter().enumerate() {
        routes
            .sites
            .insert(format!("site{i:04}.test"), target.clone());
        routes
            .apps
            .insert(format!("app.clashlite.qa.x{i}"), target.clone());
    }
    targets.extend([targets[0].clone(), ("DIRECT".into(), false)]);
    assert!(json!(&targets).to_string().len() > LIMIT);
    let first = target_page(&routes, &targets, "", 0);
    assert!(first.to_string().len() < LIMIT);
    assert_eq!(first["count"], 5000);
    assert_eq!(first["rows"].as_array().unwrap().len(), PAGE_SIZE);
    assert_eq!(
        smart_group(&routes, &targets, &targets[4999].0),
        Some(false)
    );
    assert_eq!(smart_group(&routes, &targets, "DIRECT"), None);
    let last = target_page(&routes, &targets, "", 4999);
    assert_eq!(last["rows"], json!([targets[4999].0]));
    let search = target_page(&routes, &targets, "REGION 499", 1);
    assert_eq!(search["count"], 10);
    assert_eq!(search["rows"][0], targets[4991].0);
    let sites = override_page(&routes.sites, "", 4999);
    assert_eq!(sites["rows"], json!([["site4999.test", targets[4999].0]]));
    let apps = override_page(&routes.apps, "app.clashlite.qa.x4", 0);
    assert!(apps.to_string().len() < LIMIT);
    assert_eq!(apps["count"], 1111);
    assert_eq!(override_page(&routes.sites, "absent", 0)["rows"], json!([]));
}

#[test]
fn provider_placeholders_are_not_real_nodes() {
    use clashlite::proxy::{Group, Node, Snapshot};
    let name = "COMPATIBLE";
    let mut snapshot = Snapshot::default();
    snapshot.groups.push(Group {
        name: "feed".into(),
        kind: "Selector".into(),
        now: name.into(),
        members: vec![name.into()],
        ..Default::default()
    });
    snapshot.nodes.insert(
        name.into(),
        Node {
            kind: "Compatible".into(),
            ..Default::default()
        },
    );
    let result = nodes(&snapshot, "", "", 0, false, false, false).unwrap();
    assert_eq!(result["empty"], true);
    assert_eq!(result["selectable"], false);
    assert!(result["current"].is_null());
    assert!(result["exit"].is_null());
    assert_eq!(result["rows"], json!([]));
    assert!(primary(&snapshot, ProxyMode::Rule).is_none());
    snapshot.nodes.get_mut(name).unwrap().kind = "Shadowsocks".into();
    assert_eq!(
        nodes(&snapshot, "", "", 0, false, false, false).unwrap()["rows"][0]["name"],
        name
    );
    assert_eq!(primary(&snapshot, ProxyMode::Rule).unwrap().now, name);
    assert!(primary(&snapshot, ProxyMode::Direct).is_none());
    snapshot.groups.push(Group {
        name: "GLOBAL".into(),
        kind: "Selector".into(),
        now: "B".into(),
        ..Default::default()
    });
    assert_eq!(primary(&snapshot, ProxyMode::Global).unwrap().now, "B");
    snapshot.groups[1].now = "feed".into();
    assert_eq!(
        selected_exit(&snapshot, ProxyMode::Global).as_deref(),
        Some(name)
    );
    assert!(selected_exit(&snapshot, ProxyMode::Direct).is_none());
}

#[test]
fn qr_scans_and_files_share_a_validated_draft() {
    use clashlite::qr::Payload;
    let url = "https://example.invalid/qa.yaml";
    assert_eq!(qr_draft(Payload::Remote(url.into())).as_deref(), Ok(url));
    assert!(qr_draft(Payload::Remote("file:///invalid".into())).is_err());
}

#[test]
fn default_tab_prefers_a_manual_selector_without_changing_the_route() {
    use clashlite::proxy::{Group, Snapshot};
    let mut snapshot = Snapshot::default();
    for (name, kind, now) in [
        ("GLOBAL", "Selector", "Manual"),
        ("Balance", "LoadBalance", "A"),
        ("Manual", "Selector", "B"),
        ("Auto", "URLTest", "C"),
    ] {
        snapshot.groups.push(Group {
            name: name.into(),
            kind: kind.into(),
            now: now.into(),
            members: vec![now.into()],
            ..Default::default()
        });
    }
    for pinned in [false, true] {
        for tab in ["", "removed"] {
            let view = nodes(&snapshot, tab, "", 0, false, false, pinned).unwrap();
            assert_eq!(view["group"], "Manual");
            assert_eq!(view["groups"][0]["name"], view["group"]);
        }
    }
    let summary = overview(&Status::default(), Some(&snapshot));
    assert_eq!(summary["group"], "Manual");
    assert_eq!(summary["node"], "B");
    let manual = nodes(&snapshot, "Manual", "", 0, false, false, false).unwrap();
    assert_eq!(manual["current"], "B");
    snapshot.mode = ProxyMode::Global;
    let global = nodes(&snapshot, "", "", 0, false, false, false).unwrap();
    assert_eq!(global["group"], "GLOBAL");
}

#[test]
fn offline_nodes_use_the_real_yaml_groups_and_preserve_explicit_tabs() {
    let yaml = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        yaml.path(),
        r#"
proxies:
  - {name: JP, type: http, server: private.invalid, password: private-token}
  - {name: HK, type: ss}
proxy-groups:
  - {name: Pool, type: load-balance, proxies: [HK, JP]}
  - {name: Auto, type: url-test, proxies: [JP, HK]}
  - {name: 🌍 选择代理节点, type: select, proxies: [Auto, HK, JP]}
  - {name: Backup, type: fallback, proxies: [JP]}
"#,
    )
    .unwrap();
    let preview = clashlite::proxy::preview(yaml.path()).unwrap();
    for quick in [false, true] {
        let view = nodes(&preview, "", "", 0, false, false, quick).unwrap();
        assert_eq!(view["group"], "🌍 选择代理节点");
        assert_eq!(view["count"], 3);
        assert_eq!(view["selectable"], true);
        assert_eq!(view["endpoints"], true);
        assert!(!view.to_string().contains("private"));
        assert_eq!(view["groups"][1]["name"], "Pool");
        assert_eq!(view["groups"][2]["name"], "Auto");
        assert_eq!(view["groups"][3]["name"], "Backup");
        let pool = nodes(&preview, "Pool", "hk", 0, false, false, quick).unwrap();
        assert_eq!(pool["group"], "Pool");
        assert_eq!(pool["count"], 1);
        assert_eq!(pool["rows"][0]["name"], "HK");
        assert_eq!(pool["rows"][0]["selected"], false);
    }
    assert_eq!(preview.groups[0].name, "Pool");
}

#[test]
fn offline_local_collections_follow_merged_yaml_without_expanding_remote_feeds() {
    let yaml = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        yaml.path(),
        r#"
template: &manual { type: select, include-all: true }
proxies:
  - { name: Osaka, type: http, server: private.invalid }
  - { name: Berlin, type: http }
proxy-groups:
  - { name: Pool, type: load-balance, proxies: [Osaka, Berlin] }
  - { name: PROXY, <<: *manual }
  - { name: Combined, type: select, include-all-proxies: true, proxies: [Pool, Osaka] }
  - { name: Remote, type: select, include-all-providers: true }
  - { name: Filtered, <<: *manual, filter: "^Osaka" }
  - { name: Excluded, <<: *manual, exclude-filter: "Osaka" }
  - { name: NoHttp, <<: *manual, exclude-type: "HTTP|ss" }
  - { name: Unsupported, <<: *manual, exclude-filter: "(?=all)" }
"#,
    )
    .unwrap();
    let preview = clashlite::proxy::preview(yaml.path()).unwrap();
    for quick in [false, true] {
        let page = nodes(&preview, "", "", 0, false, false, quick).unwrap();
        assert_eq!(page["group"], "PROXY");
        assert_eq!(page["count"], 2);
        assert_eq!(page["rows"][0]["name"], "Osaka");
        assert_eq!(page["rows"][1]["name"], "Berlin");
        assert_eq!(page["selectable"], true);
        assert!(has_member(&preview, "PROXY", "Berlin"));
        assert!(!has_member(&preview, "Filtered", "Berlin"));
        let mixed = nodes(&preview, "Combined", "", 0, false, false, quick).unwrap();
        assert_eq!(mixed["count"], 3);
        assert_eq!(mixed["rows"][0]["name"], "Pool");
        for (group, name) in [("Filtered", "Osaka"), ("Excluded", "Berlin")] {
            let page = nodes(&preview, group, "", 0, false, false, quick).unwrap();
            assert_eq!(page["count"], 1);
            assert_eq!(page["rows"][0]["name"], name);
        }
        for group in ["Remote", "NoHttp", "Unsupported"] {
            let group = nodes(&preview, group, "", 0, false, false, quick).unwrap();
            assert_eq!(group["count"], 0);
            assert_eq!(group["empty"], true);
        }
    }
}

#[test]
fn offline_include_all_pages_keep_original_order_and_hide_credentials() {
    let mut data = String::from("proxies:\n");
    for i in (0..1200).rev() {
        data.push_str(&format!(
                "  - {{name: QA-{i:04}, type: http, server: private.invalid, password: private-token}}\n"
            ));
    }
    data.push_str("proxy-groups: [{name: PROXY, type: select, include-all: true}]\n");
    let yaml = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(yaml.path(), data).unwrap();
    let snapshot = clashlite::proxy::preview(yaml.path()).unwrap();
    let mut offset = 0;
    while offset < 1200 {
        let page = nodes(&snapshot, "", "", offset, false, false, false).unwrap();
        assert_eq!(page["count"], 1200);
        let rows = page["rows"].as_array().unwrap();
        assert!(!rows.is_empty() && rows.len() <= PAGE_SIZE);
        assert!(!page.to_string().contains("private"));
        for row in rows {
            assert_eq!(row["name"], format!("QA-{:04}", 1199 - offset));
            offset += 1;
        }
    }
    assert_eq!(offset, 1200);
    let quick = nodes(&snapshot, "", "qa-0856", 0, false, false, true).unwrap();
    assert_eq!(quick["count"], 1);
    assert_eq!(quick["rows"][0]["name"], "QA-0856");
}

#[test]
fn named_selector_breaks_ties_only_among_nonempty_real_selectors() {
    let mut snapshot = Snapshot::default();
    for (name, kind) in [
        ("General", "Selector"),
        ("选择代理节点", "LoadBalance"),
        ("🌍 选择代理节点", "Selector"),
    ] {
        snapshot.groups.push(Group {
            name: name.into(),
            kind: kind.into(),
            members: vec!["A".into()],
            ..Default::default()
        });
    }
    let page = nodes(&snapshot, "", "", 0, false, false, false).unwrap();
    assert_eq!(page["group"], "🌍 选择代理节点");
    assert_eq!(page["groups"][1]["name"], "General");
    assert_eq!(page["groups"][2]["name"], "选择代理节点");
    snapshot.groups[2].members.clear();
    assert_eq!(
        nodes(&snapshot, "", "", 0, false, false, false).unwrap()["group"],
        "General"
    );
}

#[test]
fn offline_nodes_without_a_group_are_browsable_but_never_a_selector() {
    let yaml = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        yaml.path(),
        "proxies: [{name: Tokyo, type: socks5}, {name: London, type: http}]",
    )
    .unwrap();
    let preview = clashlite::proxy::preview(yaml.path()).unwrap();
    let page = nodes(&preview, "", "", 0, false, false, false).unwrap();
    assert_eq!(page["count"], 2);
    assert_eq!(page["selectable"], false);
    assert!(selected_exit(&preview, ProxyMode::Rule).is_none());
    let mut automatic = preview;
    automatic.groups.push(Group {
        name: "Pool".into(),
        kind: "LoadBalance".into(),
        members: vec!["Tokyo".into()],
        ..Default::default()
    });
    let page = nodes(&automatic, "", "", 0, false, false, false).unwrap();
    assert_eq!(page["group"], "Pool");
    assert_eq!(page["selectable"], false);
}

#[test]
fn nodes_keep_selected_group_and_resolve_its_exit_for_display() {
    use clashlite::proxy::{Group, Snapshot};
    let mut snapshot = Snapshot {
        mode: ProxyMode::Global,
        ..Default::default()
    };
    for (name, now) in [("GLOBAL", "Proxy"), ("Proxy", "AppExit")] {
        snapshot.groups.push(Group {
            name: name.into(),
            kind: "Selector".into(),
            now: now.into(),
            members: vec![now.into()],
            ..Default::default()
        });
    }
    let page = |s: &Snapshot| nodes(s, "GLOBAL", "", 0, false, false, false).unwrap();
    let first = page(&snapshot);
    assert_eq!(first["current"], "Proxy");
    assert_eq!(first["rows"][0]["selected"], true);
    assert_eq!(first["exit"], "AppExit");
    snapshot.nodes.insert(
        "AppExit".into(),
        clashlite::proxy::Node {
            kind: "Shadowsocks".into(),
            delay: Some(24),
            udp: true,
        },
    );
    let mut status = Status {
        mode: ProxyMode::Global,
        ..Default::default()
    };
    let home = overview(&status, Some(&snapshot));
    assert_eq!(home["node"], "AppExit");
    assert_eq!(home["node_kind"], "Shadowsocks");
    assert_eq!(home["node_delay"], 24);
    assert_eq!(home["node_udp"], true);
    status.mode = ProxyMode::Direct;
    let direct = overview(&status, Some(&snapshot));
    assert!(direct["node"].is_null());
    assert!(direct["node_kind"].is_null());
    assert!(direct["node_delay"].is_null());
    assert_eq!(direct["node_udp"], false);
    snapshot.groups[1].now = "WebExit".into();
    assert_eq!(page(&snapshot)["exit"], "WebExit");
    snapshot.groups[1].now = "GLOBAL".into();
    assert!(page(&snapshot)["exit"].is_null());
}

#[test]
fn provider_page_counts_only_empty_remote_feeds() {
    use clashlite::proxy::{Provider, ProviderKind};
    let mut sources = (0..53)
        .map(|n| Provider {
            name: n.to_string(),
            kind: ProviderKind::Proxy,
            vehicle: "HTTP".into(),
            count: 1,
            updated: String::new(),
        })
        .collect::<Vec<_>>();
    sources[2].count = 0;
    sources[2].vehicle = "File".into();
    sources[50].count = 0;
    sources[50].kind = ProviderKind::Rule;
    let routes = Default::default();
    let result = provider_page(&sources, 0, &routes);
    assert_eq!(result["count"], 53);
    assert_eq!(result["rows"].as_array().unwrap().len(), PAGE_SIZE);
    assert_eq!(result["empty"], 1);
    assert!(result["warning"].is_string());
    assert!(provider_page(&sources[..50], 0, &routes)["warning"].is_null());
    let second = provider_page(&sources, PAGE_SIZE, &routes);
    assert_eq!(second["rows"][2]["kind"], "Rule");
    assert_eq!(second["rows"][2]["name"], "50");
}

#[test]
fn quick_pick_matches_regions_protocols_and_specific_servers() {
    let mut s = Snapshot::default();
    let mut group = Group {
        name: "QA".into(),
        kind: "Selector".into(),
        now: "Tokyo 01".into(),
        ..Default::default()
    };
    for (name, kind) in [
        ("Tokyo 01", "Shadowsocks"),
        ("JP 02", "Vless"),
        ("HK 01", "Vless"),
    ] {
        group.members.push(name.into());
        s.nodes.insert(
            name.into(),
            clashlite::proxy::Node {
                kind: kind.into(),
                delay: Some(24),
                udp: true,
            },
        );
    }
    s.groups.push(group);
    let search = |query| nodes(&s, "QA", query, 0, false, false, true).unwrap();
    let page = search("日本");
    assert_eq!(page["count"], 2);
    assert_eq!(page["rows"][0]["name"], "Tokyo 01");
    assert_eq!(page["rows"][0]["udp"], true);
    assert_eq!(search("JP 02")["count"], 1);
    assert_eq!(search("vLeSs")["count"], 2);
    assert_eq!(search("unknown")["count"], 0);
}

#[test]
fn mobile_pages_bound_long_labels_and_deduplicate_repeated_members() {
    let labels = (0..120)
        .map(|index| format!("JP {index} {}", "东京".repeat(263)))
        .collect::<Vec<_>>();
    let mut members = labels.clone();
    members.insert(0, labels[70].clone());
    let snapshot = Snapshot {
        groups: (0..220)
            .map(|i| Group {
                name: format!("地区 {i} {}", "分组".repeat(60)),
                kind: "Selector".into(),
                now: labels[70].clone(),
                members: if i == 0 { members.clone() } else { vec![] },
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let mut found = std::collections::BTreeSet::new();
    while found.len() < labels.len() {
        let i = found.len();
        let view = nodes(&snapshot, "", "", i, false, false, false).unwrap();
        assert!(
            view.to_string().len() + 128 < LIMIT,
            "reply = {} bytes",
            view.to_string().len()
        );
        assert_eq!(view["count"], 120);
        if i == 0 {
            assert_eq!(view["group_count"], 220);
            assert!(!view["groups"].as_array().unwrap().is_empty());
        } else {
            assert_eq!(view["groups"], json!([]));
        }
        for item in view["rows"].as_array().unwrap() {
            assert!(found.insert(item["name"].as_str().unwrap().to_owned()));
        }
        assert!(found.len() > i);
    }
    assert_eq!(found, labels.into_iter().collect());
}

#[test]
fn mobile_delay_order_matches_desktop_before_paging_and_pinning() {
    let mut s = Snapshot::default();
    let mut group = Group {
        name: "QA".into(),
        kind: "Selector".into(),
        now: "JP 0".into(),
        ..Default::default()
    };
    for i in 0..120 {
        let name = format!("JP {i}");
        let delay = [None, Some(0), Some(85), Some(12), Some(85)][i % 5];
        s.nodes.insert(
            name.clone(),
            clashlite::proxy::Node {
                kind: "VLESS".into(),
                delay,
                ..Default::default()
            },
        );
        group.members.push(name);
    }
    s.groups.push(group);
    // Include untested entries before each timeout, equal delays across pages,
    // and a selected untested server. Home pins only after filtering and sorting.
    let collect = |hide, pinned| {
        let mut result = Vec::new();
        for at in (0..120).step_by(PAGE_SIZE) {
            let v = nodes(&s, "QA", " vLeSS ", at, true, hide, pinned).unwrap();
            for row in v["rows"].as_array().unwrap() {
                result.push(row["name"].as_str().unwrap()[3..].parse::<usize>().unwrap());
            }
        }
        result
    };
    let mut expected = (0..120).collect::<Vec<usize>>();
    expected.sort_by_key(|&i| [3, 2, 1, 0, 1][i % 5]);
    assert_eq!(collect(false, false), expected);
    expected.retain(|i| i % 5 != 1);
    assert_eq!(collect(true, false), expected);
    expected.retain(|&i| i != 0);
    expected.insert(0, 0);
    assert_eq!(collect(true, true), expected);
    assert_eq!(
        nodes(&s, "QA", "", 0, false, false, false).unwrap()["rows"][0]["name"],
        "JP 0"
    );
    assert_eq!(
        nodes(&s, "QA", "JP 1", 0, true, true, true).unwrap()["rows"][0]["selected"],
        false
    );
}

#[test]
fn mobile_region_options_follow_the_full_group_and_ignore_internal_or_duplicate_targets() {
    let mut s = Snapshot::default();
    let mut g = Group {
        name: "QA".into(),
        kind: "Selector".into(),
        ..Default::default()
    };
    for (name, kind) in [
        ("日本 1", "HTTP"),
        ("香港 1", "HTTP"),
        ("香港 1", "HTTP"),
        ("日本 2", "VLESS"),
        ("法国 1", "HTTP"),
        ("法国 2", "HTTP"),
        ("新加坡 1", "HTTP"),
        ("AppExit", "HTTP"),
        ("俄罗斯 1", "HTTP"),
        ("东京", "Selector"),
        ("DIRECT", "Direct"),
        ("JP tmp", "Compatible"),
    ] {
        s.nodes.insert(
            name.into(),
            clashlite::proxy::Node {
                kind: kind.into(),
                ..Default::default()
            },
        );
        g.members.push(name.into());
    }
    s.groups.push(g);
    let all = nodes(&s, "QA", "", 0, false, false, false).unwrap();
    assert_eq!(all["countries"], json!(["HK", "SG", "JP", "FR", "RU", ""]));
    assert_eq!(
        all["country_counts"],
        json!({"HK":1,"JP":2,"SG":1,"FR":2,"RU":1,"":1})
    );
    let filtered = nodes(&s, "QA", "vless", 0, true, true, false).unwrap();
    assert_eq!(filtered["country_counts"], all["country_counts"]);
    assert_eq!(filtered["countries"], all["countries"]);
    assert_eq!(filtered["count"], 1);
    assert_eq!(filtered["rows"][0]["name"], "日本 2");
    assert_eq!(
        nodes(&s, "QA", "", 1, false, false, false).unwrap()["country_counts"],
        json!({})
    );
    assert_eq!(
        nodes(&s, "QA", "", 0, false, false, true).unwrap()["country_counts"],
        json!({})
    );
}

#[test]
fn pages_filter_before_slicing_and_keep_selection() {
    let group = Group {
        name: "QA".into(),
        kind: "Selector".into(),
        now: "HK 50".into(),
        members: (0..1200).map(|i| format!("HK {i}")).collect(),
        ..Default::default()
    };
    let snapshot = Snapshot {
        groups: vec![group],
        ..Default::default()
    };
    let first = nodes(&snapshot, "", "", 0, false, false, false).unwrap();
    assert_eq!(first["rows"].as_array().unwrap().len(), PAGE_SIZE);
    let second = nodes(&snapshot, "QA", "", PAGE_SIZE, false, false, false).unwrap();
    assert_eq!(second["rows"][2]["selected"], true);
    assert_eq!(second["count"], 1200);
    let pinned = nodes(&snapshot, "QA", "", 0, false, false, true).unwrap();
    assert_eq!(pinned["rows"][0]["name"], "HK 50");
    let next = nodes(&snapshot, "QA", "", PAGE_SIZE, false, false, true).unwrap();
    assert_eq!(next["rows"][0]["name"], "HK 47");
    assert!(
        !next["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["selected"] == true)
    );
    let filtered = nodes(&snapshot, "QA", "hk 50", 0, false, false, false).unwrap();
    assert_eq!(filtered["rows"][0]["name"], "HK 50");
    assert_eq!(filtered["count"], 11);
    let end = nodes(&snapshot, "QA", "", usize::MAX, false, false, false).unwrap();
    assert_eq!(end["rows"], json!([]));
}
