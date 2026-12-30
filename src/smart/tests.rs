use super::*;
use crate::routing::{Routes, overlay_in};
use crate::subscriptions::{Catalog, Operation};

const PROFILE: &str = "proxies: [{name: A, type: socks5, server: 127.0.0.1, port: 9}]
proxy-groups: [{name: Pick, type: select, proxies: [A]}]
rules: ['DOMAIN,internal.test,DIRECT','DOMAIN,blocked.test,REJECT','MATCH,A']";

fn active(preset: Preset) -> Active {
    Active::new(Settings {
        preset,
        target: "Pick".into(),
        dns: true,
        auto: true,
        apps: false,
        prefer: false,
    })
}

#[test]
fn smart_drafts_never_change_saved_options_or_reuse_the_previous_exit() {
    let defaults = Settings::draft(Preset::Mainland, None);
    assert!(defaults.auto && defaults.prefer && defaults.apps);
    assert!(!defaults.dns && defaults.target.is_empty());
    let legacy: Settings =
        serde_json::from_str(r#"{"preset":"mainland","target":"Pick","dns":true,"auto":false}"#)
            .unwrap();
    let next = Settings::draft(Preset::Overseas, Some(&legacy));
    assert!(next.preset == Preset::Overseas && next.target.is_empty());
    assert!(next.dns && !next.prefer && !next.auto && !next.apps);
    assert_eq!(legacy.target, "Pick");
    assert!(legacy.preset == Preset::Mainland);
    let mut active = Active::new(legacy);
    assert!(!active.has_saved_revision());
    active.app_revision = "old".into();
    assert!(!active.has_saved_revision());
    active.settings.apps = true;
    assert!(active.has_saved_revision());
    active.settings.apps = false;
    active.revision = "domains".into();
    assert!(active.has_saved_revision());
}

#[test]
fn smart_exits_keep_groups_and_fixed_hops_distinct_without_fallback_policies() {
    use crate::routing::{Chain, Group};
    let mut routes = Routes::default();
    routes.groups.push(Group {
        name: "Local".into(),
        kind: "select".into(),
        members: vec!["A".into()],
        url: String::new(),
        interval: 0,
    });
    routes.chains.push(Chain {
        name: "Chain".into(),
        hops: vec!["Pick".into(), "A".into()],
    });
    let mut available = vec![
        ("Pick".into(), true),
        ("A".into(), false),
        ("Pick".into(), false),
    ];
    available.extend(
        [
            "direct",
            "PASS",
            "reject",
            "REJECT-DROP",
            "Reject-TinyGif",
            "",
            "bad,line",
        ]
        .map(|s| (s.to_owned(), false)),
    );
    assert_eq!(
        proxy_targets(&routes, &available).collect::<Vec<_>>(),
        [
            ("Pick", true),
            ("A", false),
            ("Local", true),
            ("Chain", false)
        ]
    );
}

#[test]
fn default_and_legacy_profiles_keep_their_rules() {
    let routes: Routes = serde_json::from_str("{}").unwrap();
    assert!(routes.smart.is_none());
    let mut v: Value = serde_yaml::from_str(PROFILE).unwrap();
    let original = v.clone();
    overlay_in(&mut v, &routes, Path::new(".")).unwrap();
    assert_eq!(v, original);
    assert_eq!(serde_json::to_string(&routes).unwrap(), "{}");
}

#[test]
fn presets_keep_exceptions_and_bind_the_selected_group() {
    for (preset, cn, other) in [
        (Preset::Mainland, "DIRECT", "Pick"),
        (Preset::Overseas, "Pick", "DIRECT"),
    ] {
        let mut routes = Routes::from([("editor.exe".into(), "DIRECT".into())]);
        routes.smart = Some(active(preset));
        let encoded = serde_json::to_string(&routes).unwrap();
        let routes: Routes = serde_json::from_str(&encoded).unwrap();
        let mut v: Value = serde_yaml::from_str(PROFILE).unwrap();
        overlay_in(&mut v, &routes, Path::new(".")).unwrap();
        let lines: Vec<String> = serde_yaml::from_value(v["rules"].clone()).unwrap();
        assert_eq!(
            &lines[..3],
            [
                "PROCESS-NAME,editor.exe,DIRECT",
                "DOMAIN,internal.test,DIRECT",
                "DOMAIN,blocked.test,REJECT"
            ]
        );
        assert!(lines.contains(&format!("DOMAIN-SUFFIX,qq.com,{cn}")));
        assert!(lines.contains(&format!("DOMAIN-SUFFIX,github.com,{other}")));
        assert_eq!(lines.iter().filter(|r| r.starts_with("MATCH,")).count(), 1);
        assert_eq!(lines.last().unwrap(), &format!("MATCH,{other}"));
        assert!(lines.iter().all(|r| !r.ends_with(",PROXY")));
    }
}

#[test]
fn dns_is_optional_and_keeps_private_policy() {
    for preset in [Preset::Mainland, Preset::Overseas] {
        let mut a = active(preset);
        let mut v: Value =
            serde_yaml::from_str("dns: {ipv6: false, nameserver-policy: {corp.test: [system]}}")
                .unwrap();
        let original = v.clone();
        a.settings.dns = false;
        a.apply_dns(&mut v).unwrap();
        assert_eq!(v, original);
        a.settings.dns = true;
        a.apply_dns(&mut v).unwrap();
        let dns = &v["dns"];
        assert_eq!(dns["ipv6"], false);
        assert_eq!(dns["nameserver-policy"]["corp.test"][0], "system");
        assert_eq!(dns["respect-rules"], true);
        assert_eq!(
            dns["proxy-server-nameserver"],
            if preset == Preset::Mainland {
                &dns["nameserver-policy"]["geosite:cn"]
            } else {
                &dns["nameserver"]
            }
            .clone()
        );
        assert!(dns.get("listen").is_none());
    }
}

#[test]
fn bad_download_cannot_replace_cached_rules() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = active(Preset::Mainland);
    let raw = a.settings.preset.builtin().replace("qq.com", "sample.test");
    let count = Some((raw.lines().count() - 1) as u64);
    a.install(dir.path(), raw.as_bytes(), &digest(raw.as_bytes()), count)
        .unwrap();
    let old = a.revision.clone();
    for bad in [
        raw.replace("sample.test", "bad,REJECT"),
        raw.replace("MATCH,PROXY", "MATCH,DIRECT"),
        raw.replace("rules:", "dns:"),
    ] {
        assert!(
            a.install(dir.path(), bad.as_bytes(), &digest(bad.as_bytes()), count)
                .is_err()
        );
    }
    assert!(a.install(dir.path(), raw.as_bytes(), "bad", count).is_err());
    assert_eq!(a.revision, old);
    assert_eq!(a.cached(dir.path()).unwrap(), raw);
    let mut rules = vec![];
    a.append(dir.path(), &mut rules, &[], &[]).unwrap();
    assert!(rules.contains(&Value::from("DOMAIN-SUFFIX,sample.test,DIRECT")));
    fs::write(dir.path().join(format!("smart-{old}.yaml")), b"broken").unwrap();
    rules.clear();
    a.append(dir.path(), &mut rules, &[], &[]).unwrap();
    assert!(rules.contains(&Value::from("DOMAIN-SUFFIX,qq.com,DIRECT")));
}

#[test]
fn checking_unchanged_rules_does_not_restart() {
    let a = active(Preset::Mainland);
    let mut b = a.clone();
    b.checked = 100;
    assert_eq!(b.due(), Some(86500));
    b.settings.auto = false;
    assert_eq!(b.due(), None);
    assert!(same_runtime(Some(&a), Some(&b)));
    b.settings.dns = false;
    assert!(!same_runtime(Some(&a), Some(&b)));
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE and bundled Geo databases"]
fn live_profile_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let path = dir.path().join("sample.yaml");
    fs::write(&path, PROFILE).unwrap();
    let mut catalog = Catalog::default();
    catalog.migrate(&path);
    assert!(catalog.smart_due().is_none());
    for preset in [Preset::Mainland, Preset::Overseas] {
        let mut settings = active(preset).settings;
        settings.apps = true;
        settings.prefer = true;
        catalog = catalog
            .apply(
                Operation::Smart {
                    id: 1,
                    settings: Some(settings),
                },
                dir.path(),
                &exe,
            )
            .unwrap();
        assert!(catalog.smart_due().is_some());
        let mut bad = active(preset).settings;
        bad.target = "missing".into();
        assert!(
            catalog
                .clone()
                .apply(
                    Operation::Smart {
                        id: 1,
                        settings: Some(bad)
                    },
                    dir.path(),
                    &exe
                )
                .is_err()
        );
        catalog = catalog
            .apply(
                Operation::Smart {
                    id: 1,
                    settings: None,
                },
                dir.path(),
                &exe,
            )
            .unwrap();
        assert!(catalog.routes().unwrap().smart.is_none());
        assert_eq!(fs::read_to_string(&path).unwrap(), PROFILE);
    }
}

/// Standalone Android tests run outside the JVM. Replay the native HTTP
/// bridge's files, with only the two known preset paths allowed.
#[cfg(target_os = "android")]
#[test]
#[ignore = "requires manifest.json and presets-{mainland,overseas}.yaml in the ADB test directory"]
fn live_android_downloaded_presets() {
    let manifest = serde_json::from_slice(&fs::read("manifest.json").unwrap()).unwrap();
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    for preset in [Preset::Mainland, Preset::Overseas] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = active(preset);
        let name = preset.name();
        let data = fs::read(format!("presets-{name}.yaml")).unwrap();
        a.refresh_from(dir.path(), &manifest, |path| {
            assert_eq!(path, format!("presets/{name}.yaml"));
            Ok(data.clone())
        })
        .unwrap();
        let effective = a
            .cached(dir.path())
            .unwrap_or_else(|| preset.builtin().replace("\r\n", "\n"));
        assert_eq!(digest(effective.as_bytes()), digest(&data));
        let routes = Routes {
            smart: Some(a),
            ..Default::default()
        };
        assert_eq!(
            crate::core::inspect(&exe, dir.path(), PROFILE, &routes).unwrap(),
            1
        );
    }
}

#[test]
#[ignore = "contacts the public ClashLite-Rules repository"]
fn live_public_manifest() {
    let dir = tempfile::tempdir().unwrap();
    for preset in [Preset::Mainland, Preset::Overseas] {
        let mut a = active(preset);
        a.refresh(dir.path(), None).unwrap();
        assert!(a.checked > 0);
    }
}

#[test]
#[ignore = "uses an isolated catalog and checks the public rules manifest"]
fn live_scheduled_check() {
    use crate::service::{self, Message};
    use std::{sync::mpsc, time::Duration};
    let root = tempfile::tempdir().unwrap();
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let mut files = crate::core::Files::default();
    files.prefs.auto_update_check = false;
    files.yaml = root.path().join("sample.yaml");
    fs::write(&files.yaml, PROFILE).unwrap();
    files.profiles.migrate(&files.yaml);
    files.profiles = files
        .profiles
        .apply(
            Operation::Smart {
                id: 1,
                settings: Some(active(Preset::Mainland).settings),
            },
            root.path(),
            &exe,
        )
        .unwrap();
    let path = root.path().join("files.json");
    fs::write(&path, serde_json::to_vec(&files).unwrap()).unwrap();
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = service::serve(
        root.path().into(),
        exe,
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let recv = || rx.recv_timeout(Duration::from_secs(40)).unwrap();
    assert!(!recv().library.busy);
    let next = recv();
    assert!(next.library.busy && next.library.automatic);
    let result = recv();
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        matches!(result.library.result, Some(Ok(_))),
        "{:?}",
        result.library.result
    );
    let saved: crate::core::Files = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert!(saved.profiles.smart_due().unwrap().1 > crate::subscriptions::now());
    assert_eq!(fs::read_to_string(&files.yaml).unwrap(), PROFILE);
}

#[test]
fn priority_and_process_switches_preserve_existing_profiles() {
    let old: Active = serde_json::from_value(serde_json::json!({
        "settings": {"preset":"mainland","target":"Pick","dns":false,"auto":true},
        "checked": 10, "revision":""
    }))
    .unwrap();
    assert!(!old.settings.apps && !old.settings.prefer);
    let dir = tempfile::tempdir().unwrap();
    let original = [
        "DOMAIN-SUFFIX,douyin.com,Pick",
        "DOMAIN-SUFFIX,github.com,DIRECT",
        "DOMAIN,blocked.douyin.com,REJECT",
        "DOMAIN,edited.douyin.com,Pick",
        "MATCH,DIRECT",
    ]
    .map(Value::from);
    let mut rules = Vec::new();
    old.append(dir.path(), &mut rules, &original, &[]).unwrap();
    assert_eq!(rules[..4], original[..4]);
    let mut new = old.clone();
    new.settings.prefer = true;
    assert!(!same_runtime(Some(&old), Some(&new)));
    assert!(
        !rules
            .iter()
            .any(|r| r.as_str().unwrap().starts_with("PROCESS-NAME,"))
    );
    let mut with_apps = new.clone();
    with_apps.settings.apps = true;
    assert!(!same_runtime(Some(&new), Some(&with_apps)));
    for preset in [Preset::Mainland, Preset::Overseas] {
        with_apps.settings.preset = preset;
        let mut v: Value = serde_yaml::from_str(PROFILE).unwrap();
        v["rules"] = Value::Sequence(original.to_vec());
        v["find-process-mode"] = "off".into();
        let mut routes = Routes::default();
        routes.sites.insert("personal.test".into(), "DIRECT".into());
        routes.smart = Some(with_apps.clone());
        routes.overrides.push((
            crate::routing::Rule {
                scope: String::new(),
                index: 4,
                line: "DOMAIN,edited.douyin.com,Pick".into(),
                category: 2,
            },
            "DIRECT".into(),
        ));
        overlay_in(&mut v, &routes, dir.path()).unwrap();
        assert_eq!(v["find-process-mode"], "always");
        let lines: Vec<String> = serde_yaml::from_value(v["rules"].clone()).unwrap();
        assert_eq!(
            &lines[..3],
            [
                "DOMAIN-SUFFIX,personal.test,DIRECT",
                "DOMAIN,blocked.douyin.com,REJECT",
                "DOMAIN,edited.douyin.com,DIRECT"
            ]
        );
        let (cn, other) = if preset == Preset::Mainland {
            ("DIRECT", "Pick")
        } else {
            ("Pick", "DIRECT")
        };
        let (local, foreign) = match std::env::consts::OS {
            "windows" => ("Douyin.exe", "Codex.exe"),
            "android" => ("com.tencent.mm", "org.telegram.messenger"),
            "macos" => ("WeChat", "Claude"),
            _ => ("wechat", "codex"),
        };
        let pos = |s: String| lines.iter().position(|l| l == &s).unwrap();
        let app = pos(format!("PROCESS-NAME,{local},{cn}"));
        for (domain, policy) in [
            ("douyin.com", cn),
            ("github.com", other),
            ("bigmodel.cn", cn),
            ("z.ai", other),
            ("pythonhosted.org", other),
            ("gradle.org", other),
            ("npmmirror.com", cn),
        ] {
            assert!(pos(format!("DOMAIN-SUFFIX,{domain},{policy}")) < app);
        }
        assert!(pos(format!("PROCESS-NAME,{foreign},{other}")) < lines.len() - 5);
        assert_eq!(
            &lines[lines.len() - 5..lines.len() - 3],
            [
                "DOMAIN-SUFFIX,douyin.com,Pick",
                "DOMAIN-SUFFIX,github.com,DIRECT"
            ]
        );
    }
}

#[cfg(target_os = "android")]
#[test]
fn android_apps_use_bundled_packages_without_a_remote_list() {
    let dir = tempfile::tempdir().unwrap();
    for preset in [Preset::Mainland, Preset::Overseas] {
        let mut a = active(preset);
        a.settings.apps = true;
        let name = preset.name();
        let manifest = serde_json::json!({"schema":1,"presets":{(name):{
            "path":format!("presets/{name}.yaml"),
            "sha256":digest(preset.builtin().replace("\r\n", "\n").as_bytes())
        }}});
        a.refresh_from(dir.path(), &manifest, |_| panic!("unexpected download"))
            .unwrap();
        let mut rules = Vec::new();
        a.append(dir.path(), &mut rules, &[], &[]).unwrap();
        let (china, overseas) = if preset == Preset::Mainland {
            ("DIRECT", "Pick")
        } else {
            ("Pick", "DIRECT")
        };
        for (pkg, target) in [
            ("com.tencent.mm", china),
            ("org.telegram.messenger", overseas),
        ] {
            assert!(rules.contains(&Value::String(format!("PROCESS-NAME,{pkg},{target}"))));
        }
        a.settings.apps = false;
        rules.clear();
        a.append(dir.path(), &mut rules, &[], &[]).unwrap();
        assert!(
            !rules
                .iter()
                .any(|v| v.as_str().unwrap().starts_with("PROCESS-NAME,"))
        );
    }
}

#[cfg(not(target_os = "android"))]
#[test]
fn application_refresh_checks_platform_integrity_and_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = active(Preset::Mainland);
    a.settings.apps = true;
    let os = std::env::consts::OS;
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let data = format!("china:\n  - LocalApp{ext}\ninternational:\n  - RemoteApp{ext}\n");
    let path = format!("applications/{os}.yaml");
    let domain_hash = digest(Preset::Mainland.builtin().replace("\r\n", "\n").as_bytes());
    let mut m = serde_json::json!({"schema":1,"presets":{"mainland":{"path":"presets/mainland.yaml","sha256":domain_hash}},
        "applications":{(os):{"path":path,"count":2,"sha256":digest(data.as_bytes())}}});
    a.refresh_from(dir.path(), &m, |p| {
        assert_eq!(p, path);
        Ok(data.as_bytes().to_vec())
    })
    .unwrap();
    let saved = a.clone();
    let mut rules = Vec::new();
    a.append(dir.path(), &mut rules, &[], &[]).unwrap();
    assert!(rules.contains(&Value::String(format!("PROCESS-NAME,LocalApp{ext},DIRECT"))));
    a.refresh_from(dir.path(), &m, |_| panic!("already cached"))
        .unwrap();
    assert!(same_runtime(Some(&a), Some(&saved)));
    for bad in [
        "node",
        "../app",
        "bad,REJECT",
        "remoteapp",
        "*",
        "python",
        "chrome",
    ] {
        let raw = data.replace("LocalApp", bad);
        m["applications"][os]["sha256"] = digest(raw.as_bytes()).into();
        assert!(
            a.refresh_from(dir.path(), &m, |_| Ok(raw.as_bytes().to_vec()))
                .is_err()
        );
        assert_eq!(a.app_revision, saved.app_revision);
    }
    m["applications"][os]["sha256"] = digest(b"tampered").into();
    assert!(
        a.refresh_from(dir.path(), &m, |_| Ok(data.as_bytes().to_vec()))
            .is_err()
    );
    assert_eq!(a.app_revision, saved.app_revision);
    m["applications"][os]["path"] = "applications/other.yaml".into();
    assert!(
        a.refresh_from(dir.path(), &m, |_| panic!("wrong platform"))
            .is_err()
    );
    fs::remove_file(dir.path().join(format!("smart-{}.yaml", a.app_revision))).unwrap();
    rules.clear();
    a.append(dir.path(), &mut rules, &[], &[]).unwrap();
    assert!(
        rules
            .iter()
            .filter(|l| l.as_str().unwrap().starts_with("PROCESS-NAME,"))
            .count()
            > 2
    );
}

#[test]
fn prefer_mode_places_subscription_geo_after_preset_geo_and_keeps_reject_variants() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = active(Preset::Overseas);
    a.settings.prefer = true;
    let original = [
        "DOMAIN,ads.test,reject",
        "DOMAIN,pixel.test,REJECT-TINYGIF,no-resolve",
        "DOMAIN,custom.test,DIRECT",
        "GEOSITE,cn,DIRECT",
        "GEOIP,CN,DIRECT,no-resolve",
        "GEOSITE,geolocation-!cn,DIRECT",
        "MATCH,DIRECT",
    ]
    .map(Value::from);
    let mut rules = Vec::new();
    a.append(dir.path(), &mut rules, &original, &[]).unwrap();
    let lines: Vec<&str> = rules.iter().map(|v| v.as_str().unwrap()).collect();
    let pos = |needle: &str| lines.iter().position(|&l| l == needle).unwrap();

    // Case-insensitive reject policies stay ahead of preset rules.
    assert_eq!(
        &lines[..2],
        [
            "DOMAIN,ads.test,reject",
            "DOMAIN,pixel.test,REJECT-TINYGIF,no-resolve"
        ]
    );
    // Specific subscription rules stay before preset GEOSITE/GEOIP fallback.
    assert!(pos("DOMAIN,custom.test,DIRECT") < pos("GEOSITE,cn,Pick"));
    // Preset GEOSITE/GEOIP beats broad subscription GEOSITE/GEOIP, which stays before MATCH.
    assert!(pos("GEOSITE,cn,Pick") < pos("GEOSITE,cn,DIRECT"));
    assert!(pos("GEOIP,CN,Pick") < pos("GEOIP,CN,DIRECT,no-resolve"));
    assert!(pos("GEOSITE,geolocation-!cn,DIRECT") < pos("MATCH,DIRECT"));
    assert_eq!(lines.last(), Some(&"MATCH,DIRECT"));
}

#[test]
fn legacy_manifest_clears_stale_cache_and_prune_removes_unreferenced_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = active(Preset::Mainland);
    let raw = a.settings.preset.builtin().replace("qq.com", "stale.test");
    let count = Some((raw.lines().count() - 1) as u64);
    let old_hash = digest(raw.as_bytes());
    a.install(dir.path(), raw.as_bytes(), &old_hash, count)
        .unwrap();
    assert_eq!(a.revision, old_hash);

    // Legacy v0.5.2 manifest (missing or null `applications`) must clear stale revision.
    for apps_field in [None, Some(serde_json::Value::Null)] {
        a.revision = old_hash.clone();
        let mut manifest = serde_json::json!({
            "schema": 1,
            "presets": {
                "mainland": {
                    "path": "presets/mainland.yaml",
                    "sha256": old_hash,
                    "count": count
                }
            }
        });
        if let Some(val) = apps_field {
            manifest["applications"] = val;
        }
        a.refresh_from(dir.path(), &manifest, |_| panic!("must not download"))
            .unwrap();
        assert!(a.revision.is_empty());
    }

    // `prune_unused` drops orphaned `smart-<hash>.yaml` while keeping active & unrelated files.
    let keep_hash = digest(b"keep-domain");
    let keep_app = digest(b"keep-app");
    let orphan_hash = digest(b"orphan");
    for h in [&keep_hash, &keep_app, &orphan_hash] {
        fs::write(dir.path().join(format!("smart-{h}.yaml")), b"rules: []").unwrap();
    }
    fs::write(dir.path().join("smart-custom.yaml"), b"keep").unwrap();
    a.revision = keep_hash.clone();
    a.app_revision = keep_app.clone();
    prune_unused(dir.path(), [&a]);
    assert!(dir.path().join(format!("smart-{keep_hash}.yaml")).exists());
    assert!(dir.path().join(format!("smart-{keep_app}.yaml")).exists());
    assert!(
        !dir.path()
            .join(format!("smart-{orphan_hash}.yaml"))
            .exists()
    );
    assert!(dir.path().join("smart-custom.yaml").exists());
}

#[test]
fn unix_application_lists_omit_ambiguous_et_binary() {
    let linux = include_str!("../../assets/smart/linux.yaml");
    let macos = include_str!("../../assets/smart/macos.yaml");
    let windows = include_str!("../../assets/smart/windows.yaml");
    assert!(!linux.lines().any(|l| l.trim() == "- et"));
    assert!(!macos.lines().any(|l| l.trim() == "- et"));
    assert!(windows.lines().any(|l| l.trim() == "- et.exe"));
}

#[test]
fn android_domain_refresh_is_independent_of_application_lists() {
    for apps in [
        None,
        Some(serde_json::json!({"linux":{},"windows":{},"macos":{}})),
        Some(serde_json::json!({"android":{"path":"applications/android.yaml"}})),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = active(Preset::Mainland);
        a.settings.apps = true;
        a.app_revision = "stale".into();
        let rules = a.settings.preset.builtin().replace("qq.com", "mobile.test");
        let mut manifest = serde_json::json!({"schema":1,"presets":{"mainland":{
            "path":"presets/mainland.yaml","sha256":digest(rules.as_bytes()),"count":rules.lines().count()-1
        }}});
        if let Some(apps) = apps {
            manifest["applications"] = apps;
        }
        a.refresh_for_platform(
            dir.path(),
            &manifest,
            |path| {
                assert_eq!(path, "presets/mainland.yaml");
                Ok(rules.as_bytes().to_vec())
            },
            false,
        )
        .unwrap();
        assert!(a.app_revision.is_empty());
        assert_eq!(a.cached(dir.path()).as_deref(), Some(rules.as_str()));
    }
}

#[test]
fn android_refresh_keeps_last_valid_domains_for_both_presets() {
    for preset in [Preset::Mainland, Preset::Overseas] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = active(preset);
        let mut rules = Vec::new();
        a.append(dir.path(), &mut rules, &[], &[]).unwrap();
        assert!(!rules.is_empty());
        let line = preset
            .builtin()
            .lines()
            .find(|s| s.starts_with("- DOMAIN-SUFFIX,") && s.contains("qq.com,"))
            .unwrap();
        let data = preset
            .builtin()
            .replace(line, &line.replace("qq.com", "fixture.test"));
        let path = format!("presets/{}.yaml", preset.name());
        let mut m = serde_json::json!({"schema":1,"presets":{(preset.name()):{"path":path,"sha256":digest(data.as_bytes()),"count":data.lines().count()-1}}});
        a.refresh_for_platform(
            dir.path(),
            &m,
            |p| {
                assert_eq!(p, path);
                Ok(data.as_bytes().to_vec())
            },
            false,
        )
        .unwrap();
        rules.clear();
        a.append(dir.path(), &mut rules, &[], &[]).unwrap();
        assert!(
            rules
                .iter()
                .any(|r| r.as_str().unwrap().contains("fixture.test"))
        );
        let previous = a.revision.clone();
        m["presets"][preset.name()]["sha256"] = digest(b"expected").into();
        for result in [Err(t().smart.failed), Ok(b"truncated".to_vec())] {
            assert!(
                a.refresh_for_platform(dir.path(), &m, |_| result.clone(), false)
                    .is_err()
            );
            assert_eq!(a.revision, previous);
            assert_eq!(a.cached(dir.path()).unwrap(), data);
        }
    }
}

#[test]
fn smart_boundary_digest_and_rollback() {
    check_smart_boundaries(|_, _| {});
}

#[test]
#[ignore = "requires packaged Concord and Geo data"]
fn live_smart_boundary_load() {
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    check_smart_boundaries(|dir, active| {
        let routes = Routes {
            smart: Some(active.clone()),
            ..Default::default()
        };
        assert_eq!(
            crate::core::inspect(&exe, dir, PROFILE, &routes).unwrap(),
            1
        );
    });
}

fn check_smart_boundaries(check: impl Fn(&Path, &Active)) {
    let dir = tempfile::tempdir().unwrap();
    for preset in [Preset::Mainland, Preset::Overseas] {
        let mut a = active(preset);
        let base = preset.builtin();
        let mut lines: Vec<_> = base.lines().collect();
        let tail = lines.split_off(lines.len() - 3).join("\n");
        let head = lines.join("\n");
        for size in LIMIT - 1..=LIMIT + 1 {
            let mut raw = format!("{head}\n");
            let row = "- DOMAIN-SUFFIX,example.org,DIRECT\n";
            let remaining = size - raw.len() - tail.len();
            let n = remaining / row.len() - 1;
            raw.push_str(&row.repeat(n));
            raw.push_str(&row.replace("example", &"a".repeat(7 + remaining % row.len())));
            raw.push_str(&tail);
            assert_eq!(raw.len(), size);
            let hash = digest(raw.as_bytes());
            let prev = a.revision.clone();
            let result = a.install(
                dir.path(),
                raw.as_bytes(),
                &hash,
                Some(raw.lines().count() as u64 - 1),
            );
            if size > LIMIT {
                assert!(result.is_err());
                assert_eq!(a.revision, prev);
                assert!(cached(dir.path(), &prev).is_some());
            } else {
                result.unwrap();
                assert_eq!(cached(dir.path(), &hash).unwrap(), raw);
                check(dir.path(), &a);
            }
        }
    }
}

/// Replace DIRECT with a recording loopback peer to avoid contacting public destinations.
/// The real kernel still chooses, opens and writes to the selected outbound socket.
#[test]
#[ignore = "requires packaged Concord and Geo data"]
fn live_route_matrix() {
    use crate::core::{Core, Files};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};
    for (preset, expected) in [
        (None, [0, 1, 1, 2]),
        (Some(Preset::Mainland), [0, 1, 1, 2]),
        (Some(Preset::Overseas), [1, 0, 0, 2]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut raw = String::from("proxies:\n");
        let listeners = ["Local", "Pick", "Manual"].map(|name| {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            server.set_nonblocking(true).unwrap();
            raw.push_str(&format!(
                "  - {{name: {name}, type: http, server: 127.0.0.1, port: {}}}\n",
                server.local_addr().unwrap().port()
            ));
            server
        });
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        raw.push_str(&format!(
            "mixed-port: {port}\nrules: ['DOMAIN-SUFFIX,qq.com,DIRECT','MATCH,Pick']\n"
        ));
        let mut v: Value = serde_yaml::from_str(&raw).unwrap();
        let mut routes = Routes::default();
        routes
            .sites
            .insert("manual.invalid".into(), "Manual".into());
        if let Some(preset) = preset {
            let mut a = active(preset);
            a.settings.prefer = true;
            routes.smart = Some(a);
        }
        overlay_in(&mut v, &routes, dir.path()).unwrap();
        for line in v["rules"].as_sequence_mut().unwrap() {
            let mut rule = line.as_str().unwrap().replace(",DIRECT", ",Local");
            if rule.starts_with("GEOIP,") && !rule.ends_with(",no-resolve") {
                rule.push_str(",no-resolve");
            }
            *line = rule.into();
        }
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            ..Default::default()
        };
        let core = Core::start_raw(
            &files,
            dir.path(),
            None,
            &serde_yaml::to_string(&v).unwrap(),
        )
        .unwrap();
        for (domain, want) in ["qq.com", "github.com", "fallback.invalid", "manual.invalid"]
            .into_iter()
            .zip(expected)
        {
            let mut client = TcpStream::connect(("127.0.0.1", core.http_port.unwrap())).unwrap();
            write!(
                client,
                "CONNECT {domain}:443 HTTP/1.1\r\nHost: {domain}:443\r\n\r\n"
            )
            .unwrap();
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                if let Some((actual, peer)) = listeners
                    .iter()
                    .enumerate()
                    .find_map(|(i, l)| l.accept().ok().map(|(p, _)| (i, p)))
                {
                    assert_eq!(actual, want, "{domain}");
                    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                    let mut line = String::new();
                    std::io::BufRead::read_line(&mut std::io::BufReader::new(peer), &mut line)
                        .unwrap();
                    assert!(line.contains(domain), "{line}");
                    break;
                }
                assert!(Instant::now() < deadline, "no outbound for {domain}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
