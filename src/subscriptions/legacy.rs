//! Import an authenticated snapshot produced by this app's pre-NSH Android build.
//! No reads of another package, network requests, or changes to the old preferences.
use super::{Catalog, Exported, FetchVia, Source, links};
use crate::{
    core::Files,
    i18n::Language,
    proxy::{Choices, ProxyMode, Request},
    routing::{Chain, Custom, Group, Routes},
    smart::{Active, Preset, Settings},
};
use serde::Deserialize;
use serde_yaml::Value;
use std::{collections::BTreeMap, path::Path};

type Result<T> = std::result::Result<T, ()>;

#[derive(Deserialize)]
struct Snapshot {
    current: i32,
    mode: usize,
    theme: u8,
    language: u8,
    accent: i32,
    minimal: bool,
    profiles: Vec<OldProfile>,
}

#[derive(Deserialize)]
struct Selector {
    name: String,
    chosen: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldProfile {
    id: i32,
    name: String,
    config: String,
    url: Option<String>,
    node: usize,
    entries: Vec<(String, String, bool)>,
    stars: Vec<usize>,
    interval: u32,
    routes: BTreeMap<String, i32>,
    #[serde(default)]
    route_order: Vec<String>,
    #[serde(default)]
    selectors: Vec<Selector>,
    preset: u8,
    proxy: i32,
    auto: bool,
    smart_apps: Option<bool>,
    smart_dns: Option<bool>,
    prefer_smart: Option<bool>,
    #[serde(default)]
    overrides: BTreeMap<String, i32>,
    #[serde(default)]
    rule_sets: Vec<crate::routing::RuleSet>,
    #[serde(default)]
    groups: Vec<Pool>,
    #[serde(default)]
    active: i32,
}

#[derive(Deserialize)]
struct Pool {
    id: i32,
    name: String,
    kind: u8,
    selected: usize,
    members: Vec<usize>,
    seconds: u32,
    #[serde(default)]
    entry: bool,
}

fn convert(old: OldProfile, current: i32, mode: ProxyMode) -> Result<Exported> {
    let mut config = links::convert(&old.config).unwrap_or(old.config);
    let mut doc: Value = serde_yaml::from_str(&config).map_err(|_| ())?;
    doc.apply_merge().map_err(|_| ())?;
    let node = |i: usize| old.entries.get(i).map(|entry| entry.0.clone()).ok_or(());
    let selected = node(old.node)?;
    let mut choices = Choices::default();
    choices.record(Request::Mode(mode));
    for index in old.stars {
        choices.favorites.insert(node(index)?);
    }
    let groups = doc.get("proxy-groups").and_then(Value::as_sequence);
    let main = groups
        .into_iter()
        .flatten()
        .filter(|g| g["type"].as_str() == Some("select"))
        .filter(|g| {
            g["proxies"]
                .as_sequence()
                .is_some_and(|members| members.iter().any(|m| m.as_str() == Some(&selected)))
        })
        .filter_map(|g| g["name"].as_str())
        .min_by_key(|name| !name.eq_ignore_ascii_case("PROXY"));
    let primary = if let Some(name) = main {
        name.to_owned()
    } else {
        // Legacy node-only YAML had an implicit selector. Make it explicit.
        let names = doc
            .get("proxies")
            .and_then(Value::as_sequence)
            .ok_or(())?
            .iter()
            .map(|p| p["name"].clone())
            .collect::<Vec<_>>();
        if !names.iter().any(|m| m.as_str() == Some(&selected)) {
            return Err(());
        }
        let name = "ClashLite";
        if doc.get("proxy-groups").is_none() {
            doc["proxy-groups"] = Value::Sequence(vec![]);
        }
        let group =
            serde_yaml::to_value(serde_json::json!({"name":name,"type":"select","proxies":names}))
                .map_err(|_| ())?;
        doc["proxy-groups"].as_sequence_mut().ok_or(())?.push(group);
        if doc
            .get("rules")
            .is_none_or(|r| r.as_sequence().is_some_and(Vec::is_empty))
        {
            doc["rules"] = Value::Sequence(vec![format!("MATCH,{name}").into()]);
        }
        config = serde_yaml::to_string(&doc).map_err(|_| ())?;
        name.to_owned()
    };
    for group in &old.selectors {
        if let Some(chosen) = &group.chosen {
            choices.record(Request::Select(group.name.clone(), chosen.clone()));
        }
    }
    let mut routes = Routes {
        rule_sets: old.rule_sets,
        ..Default::default()
    };
    let mut unique = std::collections::HashSet::new();
    for set in &routes.rule_sets {
        if !unique.insert(&set.name)
            || doc["rule-providers"].get(&set.name).is_some()
            || !url::Url::parse(&set.url).is_ok_and(|url| url.scheme() == "https" && url.has_host())
            || !crate::routing::FORMATS.contains(&set.format.as_str())
            || !crate::routing::BEHAVIORS.contains(&set.behavior.as_str())
            || (set.format == "mrs" && set.behavior == "classical")
        {
            return Err(());
        }
    }
    let mut destinations = BTreeMap::new();
    for group in old.groups {
        if group.id < 3
            || !group.members.contains(&group.selected)
            || destinations.insert(group.id, group.name.clone()).is_some()
        {
            return Err(());
        }
        let mut members = group
            .members
            .into_iter()
            .map(node)
            .collect::<Result<Vec<_>>>()?;
        if group.kind == 4 {
            if group.entry {
                members.insert(0, selected.clone());
            }
            routes.chains.push(Chain {
                name: group.name,
                hops: members,
            });
        } else {
            let kind = match group.kind {
                0 => "select",
                1 => "url-test",
                2 => "fallback",
                3 | 5 => "load-balance",
                _ => return Err(()),
            };
            if group.kind == 0 {
                choices.record(Request::Select(group.name.clone(), node(group.selected)?));
            }
            routes.groups.push(Group {
                name: group.name,
                kind: kind.to_owned(),
                members,
                url: String::new(),
                interval: group.seconds,
            });
        }
    }
    let selection = if old.active == 0 {
        selected
    } else {
        let name = destinations.get(&old.active).ok_or(())?;
        let group = doc["proxy-groups"]
            .as_sequence_mut()
            .ok_or(())?
            .iter_mut()
            .find(|g| g["name"].as_str() == Some(&primary))
            .ok_or(())?;
        group["proxies"]
            .as_sequence_mut()
            .ok_or(())?
            .push(name.clone().into());
        config = serde_yaml::to_string(&doc).map_err(|_| ())?;
        name.clone()
    };
    choices.record(Request::Select(primary.clone(), selection));
    let target = |id: i32| match id {
        0 => Ok("DIRECT".to_owned()),
        1 => Ok(primary.clone()),
        2 => Ok("REJECT".to_owned()),
        -4096..=-1 => node((!id) as usize),
        ..=-4097 => old
            .selectors
            .get((-4097 - id) as usize)
            .map(|s| s.name.clone())
            .ok_or(()),
        _ => destinations.get(&id).cloned().ok_or(()),
    };
    if !old.overrides.is_empty() {
        let rules = crate::routing::imported(&serde_json::json!({"rules":doc.get("rules")}));
        for (key, id) in old.overrides {
            let (index, digest) = key.split_once(':').ok_or(())?;
            let index = index
                .parse::<usize>()
                .map_err(|_| ())?
                .checked_add(1)
                .ok_or(())?;
            let original = rules.iter().find(|rule| rule.index == index).ok_or(())?;
            if super::file_hash(&original.line) != digest {
                return Err(());
            }
            let dest = target(id)?;
            original.retarget(&dest).ok_or(())?;
            routes.overrides.push((original.clone(), dest));
        }
    }
    let mut remaining = old.routes;
    let mut order = old.route_order;
    order.extend(remaining.keys().cloned());
    for key in order {
        let Some(id) = remaining.remove(&key) else {
            continue;
        };
        let (kind, value) = key.split_once(':').ok_or(())?;
        let dest = target(id)?;
        match kind {
            "app" => {
                routes.apps.insert(value.to_owned(), dest);
            }
            "site" => {
                routes.sites.insert(value.to_owned(), dest);
            }
            _ => {
                let kind = match kind {
                    "host" => "DOMAIN",
                    "word" => "DOMAIN-KEYWORD",
                    "set" if routes.rule_sets.iter().any(|set| set.name == value) => "RULE-SET",
                    "port" => "DST-PORT",
                    "network" => "NETWORK",
                    "wild" => "DOMAIN-WILDCARD",
                    "v4" | "v6" => "IP-CIDR",
                    "geoip" => "GEOIP",
                    "geosite" => "GEOSITE",
                    _ => return Err(()),
                };
                routes.custom.push(Custom {
                    kind: kind.to_owned(),
                    value: value.to_owned(),
                    target: dest,
                });
            }
        }
    }
    if old.preset != 0 {
        routes.smart = Some(Active::new(Settings {
            preset: match old.preset {
                1 => Preset::Mainland,
                2 => Preset::Overseas,
                _ => return Err(()),
            },
            target: target(old.proxy)?,
            auto: old.auto,
            apps: old.smart_apps.unwrap_or(false),
            dns: old.smart_dns.unwrap_or(false),
            prefer: old.prefer_smart.unwrap_or(true),
        }));
    }
    Ok(Exported {
        name: old.name,
        config,
        link: old.url,
        choices,
        routes,
        active: old.id == current,
        interval: (1..=10080).contains(&old.interval).then_some(old.interval),
        via: FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
    })
}

/// Stage in a private temporary tree. Move only accepted snapshots, keeping
/// ownership until the catalog commit succeeds. Any failure removes staged data.
pub(crate) fn migrate(
    dir: &Path,
    exe: &Path,
    snapshot: impl FnOnce() -> Result<String>,
    verify: bool,
    commit: impl FnOnce(&mut Files) -> Result<()>,
) -> Result<()> {
    if dir.join("files.json").try_exists().map_err(|_| ())? {
        return Ok(());
    }
    let raw = snapshot()?;
    if raw.is_empty() {
        return Ok(());
    }
    let old: Snapshot = serde_json::from_str(&raw).map_err(|_| ())?;
    let mut files = Files::default();
    files.prefs.dark = match old.theme {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    };
    files.prefs.accent = (old.accent != 0).then_some(old.accent as u32 & 0x00ff_ffff);
    files.prefs.language = match old.language {
        1 => Language::fixed("zh-CN"),
        2 => Language::fixed("en"),
        _ => Language::SYSTEM,
    };
    files.prefs.startup_running = false;
    let mode = *ProxyMode::ALL.get(old.mode).ok_or(())?;
    let count = old.profiles.len();
    let saved = old
        .profiles
        .into_iter()
        .map(|p| convert(p, old.current, mode))
        .collect::<Result<Vec<_>>>()?;
    let work = tempfile::tempdir_in(dir).map_err(|_| ())?;
    if count != 0 {
        files.profiles = Catalog::default()
            .restore_with(saved, work.path(), exe, verify)
            .map_err(|_| ())?;
    }
    if files.profiles.items.len() != count {
        return Err(());
    }
    let mut staged = Vec::new();
    let mut stage = |folder: &str, prefix: &str, bytes: &[u8]| -> Result<std::path::PathBuf> {
        use std::io::Write;
        let folder = dir.join(folder);
        std::fs::create_dir_all(&folder).map_err(|_| ())?;
        let mut file = tempfile::Builder::new()
            .prefix(prefix)
            .suffix(".yaml")
            .tempfile_in(folder)
            .map_err(|_| ())?;
        file.write_all(bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|_| ())?;
        let path = file.path().to_owned();
        staged.push(file);
        Ok(path)
    };
    for profile in &mut files.profiles.items {
        let bytes = std::fs::read(&profile.path).map_err(|_| ())?;
        profile.path = stage("profiles", "profile-", &bytes)?;
        if let Source::Local(path) = &mut profile.source {
            *path = stage("restored", "restored-", &bytes)?;
        }
    }
    files.yaml = files.profiles.current();
    struct Pending(Vec<std::path::PathBuf>);
    impl Drop for Pending {
        fn drop(&mut self) {
            for path in &self.0 {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let mut pending = Pending(Vec::new());
    for file in staged {
        pending.0.push(file.keep().map_err(|_| ())?.1);
    }
    commit(&mut files)?;
    pending.0.clear();
    if old.minimal {
        let _ = std::fs::write(dir.join("minimal-home"), b"1");
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn live_migrated_set_retries_after_outage_and_routes_to_the_saved_node() {
        use crate::core::Core;
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::{TcpListener, TcpStream};
        use std::time::Duration;

        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let node = TcpListener::bind("127.0.0.1:0").unwrap();
        let rule_address = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let url = format!("https://{rule_address}/sample");
        let mut value = snapshot();
        let p = &mut value["profiles"][0];
        p["url"] = serde_json::Value::Null;
        p["preset"] = 0.into();
        // The saved default is JP. Only the migrated rule sends traffic to US.
        p["node"] = 0.into();
        p["routes"] = serde_json::json!({"set:sample":-2});
        p["ruleSets"] =
            serde_json::json!([{"name":"sample","url":url,"behavior":"domain","format":"text"}]);
        p["config"] = format!(
            "{}rules:\n  - IP-CIDR,127.0.0.1/32,DIRECT,no-resolve\n  - MATCH,REJECT\n",
            p["config"]
                .as_str()
                .unwrap()
                .replace("19182", &node.local_addr().unwrap().port().to_string())
        )
        .into();
        let saved = dir.join("files.json");
        migrate(
            dir,
            &exe,
            || Ok(value.to_string()),
            true,
            |files| std::fs::write(&saved, serde_json::to_vec(files).unwrap()).map_err(|_| ()),
        )
        .expect("offline migration");
        let bytes = std::fs::read(&saved).unwrap();
        let mut files: Files = serde_json::from_slice(&bytes).unwrap();
        files.exe = exe.clone();
        assert_eq!(files.profiles.routes().unwrap().rule_sets[0].url, url);
        let offline = Core::start(&files, dir).unwrap();
        let providers = offline.controller.providers().unwrap().providers.unwrap();
        assert!(
            providers
                .iter()
                .any(|item| item.name == "sample" && item.count == 0)
        );
        drop(offline);
        migrate(
            dir,
            &exe,
            || panic!("must not import twice"),
            true,
            |_| panic!(),
        )
        .unwrap();
        assert_eq!(bytes, std::fs::read(&saved).unwrap());
        // Only replace the transport in memory. The production importer requires HTTPS.
        files.profiles.items[0].routes.rule_sets[0].url = format!("http://{rule_address}/sample");
        let core = Core::start(&files, dir).unwrap();
        let retry = || {
            core.controller
                .update_provider(crate::proxy::ProviderKind::Rule, "sample")
        };
        assert!(retry().is_err());
        let rules = TcpListener::bind(rule_address).unwrap();
        let serve = |listener: TcpListener, prefix: &'static str, body: &'static str| {
            listener.set_nonblocking(true).unwrap();
            std::thread::spawn(move || {
                let end = std::time::Instant::now() + Duration::from_secs(15);
                let mut s = loop {
                    if let Ok((s, _)) = listener.accept() {
                        break s;
                    }
                    assert!(std::time::Instant::now() < end, "timeout {prefix}");
                    std::thread::sleep(Duration::from_millis(10));
                };
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
                let mut headers = BufReader::new(&s).lines();
                let request = headers.next().unwrap().unwrap();
                assert!(request.starts_with(prefix), "{request}");
                for line in headers {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            })
        };
        let download = serve(rules, "GET /sample ", "fixture.invalid\n");
        let providers = retry().unwrap().providers.unwrap();
        download.join().unwrap();
        assert!(
            providers
                .iter()
                .any(|item| item.name == "sample" && item.count == 1)
        );
        let reply = serve(node, "CONNECT fixture.invalid:443 ", "91");
        let mut proxy = TcpStream::connect(("127.0.0.1", core.http_port.unwrap())).unwrap();
        proxy
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        write!(
            proxy,
            "CONNECT fixture.invalid:443 HTTP/1.1\r\nHost: fixture.invalid:443\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        proxy.read_to_string(&mut response).unwrap();
        assert!(response.ends_with("91"), "{response}");
        reply.join().unwrap();
    }

    fn snapshot() -> serde_json::Value {
        serde_json::json!({"theme":2,"language":1,"mode":0,"current":3,"minimal":true,"accent":-65536,
            "profiles":[{"id":3,"name":"fixture","node":1,"entries":[["JP","http",false],["US","http",false]],
            "stars":[0],"interval":60,"preset":1,"proxy":1,"smartApps":true,"auto":false,
            "config":"proxies:\n  - {name: JP, type: http, server: 127.0.0.1, port: 19181}\n  - {name: US, type: http, server: 127.0.0.1, port: 19182}\n",
            "url":"https://example.invalid/profile","routes":{"app:app.clashlite.qa.alpha":-1,"site:example.org":0}}]})
    }

    #[test]
    fn migrates_authenticated_rule_set_sources_without_silent_fallback() {
        let mut value = snapshot();
        let p = &mut value["profiles"][0];
        p["routes"] = serde_json::json!({"set:sample":-2});
        let convert_profile = |p: &serde_json::Value| {
            convert(
                serde_json::from_value(p.clone()).unwrap(),
                3,
                ProxyMode::ALL[0],
            )
        };
        assert!(convert_profile(p).is_err());
        let set = serde_json::json!({"name":"sample","url":"https://example.invalid/set","behavior":"domain","format":"mrs"});
        p["ruleSets"] = serde_json::json!([set]);
        let converted = convert_profile(p).unwrap();
        assert_eq!(converted.routes.rule_sets[0].name, "sample");
        assert_eq!(converted.routes.custom[0].kind, "RULE-SET");
        assert_eq!(converted.routes.custom[0].target, "US");
        p["ruleSets"] = serde_json::json!([set, set]);
        assert!(convert_profile(p).is_err());
        p["ruleSets"] = serde_json::json!([set]);
        p["ruleSets"][0]["url"] = "file:///test".into();
        assert!(convert_profile(p).is_err());
    }

    #[test]
    fn keeps_android_conditions_in_saved_order() {
        let mut value = snapshot();
        let p = &mut value["profiles"][0];
        p["routes"] =
            serde_json::json!({"port:80/443":-1, "network:udp":0, "wild:*.example.org":2});
        p["routeOrder"] = serde_json::json!(["wild:*.example.org", "port:80/443", "network:udp"]);
        let converted = convert(
            serde_json::from_value(p.take()).unwrap(),
            3,
            ProxyMode::ALL[0],
        )
        .unwrap();
        let lines: Vec<_> = converted
            .routes
            .custom
            .iter()
            .map(|c| (c.kind.as_str(), c.value.as_str(), c.target.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("DOMAIN-WILDCARD", "*.example.org", "REJECT"),
                ("DST-PORT", "80/443", "JP"),
                ("NETWORK", "udp", "DIRECT")
            ]
        );
    }

    #[test]
    fn preserves_android_settings_and_package_rules_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        migrate(
            dir,
            Path::new("unused"),
            || Ok(snapshot().to_string()),
            false,
            |f| {
                assert_eq!(f.prefs.dark, Some(true));
                assert_eq!(f.prefs.accent, Some(0xff0000));
                assert_eq!(f.prefs.language, Language::fixed("zh-CN"));
                let profile = &f.profiles.items[0];
                assert_eq!(profile.routes.apps["app.clashlite.qa.alpha"], "JP");
                assert_eq!(profile.routes.sites["example.org"], "DIRECT");
                assert!(profile.routes.smart.as_ref().unwrap().settings.apps);
                assert!(profile.choices.favorites.contains("JP"));
                assert!(
                    serde_json::to_string(&profile.choices)
                        .unwrap()
                        .contains("\"ClashLite\":\"US\"")
                );
                assert_eq!(profile.interval, Some(60));
                assert!(profile.path.is_file());
                std::fs::write(dir.join("files.json"), "committed").unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert!(dir.join("minimal-home").is_file());
        migrate(
            dir,
            Path::new("unused"),
            || panic!("must not reread legacy secrets"),
            false,
            |_| panic!(),
        )
        .unwrap();
        assert_eq!(std::fs::read_dir(dir.join("profiles")).unwrap().count(), 1);
    }

    #[test]
    fn migrates_manual_group_chain_and_target_names() {
        let mut raw = snapshot();
        let profile = &mut raw["profiles"][0];
        profile["groups"] = serde_json::json!([
          {"id":3,"name":"Pool","kind":0,"members":[0,1],"selected":1,"seconds":300},
          {"id":4,"name":"Relay","kind":4,"members":[0,1],"selected":1,"seconds":300}
        ]);
        profile["active"] = 3.into();
        profile["routes"]["app:app.clashlite.qa.alpha"] = 4.into();
        let old: OldProfile = serde_json::from_value(profile.clone()).unwrap();
        let migrated = convert(old, 3, ProxyMode::Rule).unwrap();
        assert_eq!(migrated.routes.apps["app.clashlite.qa.alpha"], "Relay");
        assert_eq!(migrated.routes.chains[0].hops, ["JP", "US"]);
        let choices = serde_json::to_value(migrated.choices).unwrap();
        assert_eq!(choices["pinned"]["ClashLite"], "Pool");
        assert_eq!(choices["pinned"]["Pool"], "US");
        let mut doc: Value = serde_yaml::from_str(&migrated.config).unwrap();
        let dir = tempfile::tempdir().unwrap();
        crate::routing::overlay_in(&mut doc, &migrated.routes, dir.path()).unwrap();
    }

    #[test]
    fn keeps_only_exact_legacy_rule_overrides() {
        let mut raw = snapshot();
        let p = &mut raw["profiles"][0];
        let line = "DOMAIN,example.org,REJECT";
        let key = format!("0:{}", super::super::file_hash(line));
        p["overrides"] = serde_json::json!({(key):0});
        let convert_one = |p: &serde_json::Value| {
            convert(
                serde_json::from_value(p.clone()).unwrap(),
                3,
                ProxyMode::Rule,
            )
        };
        assert!(convert_one(p).is_err());
        p["config"] = format!("{}rules:\n  - {line}\n", p["config"].as_str().unwrap()).into();
        let mapped = convert_one(p).unwrap();
        assert_eq!(mapped.routes.overrides[0].0.index, 1);
        assert_eq!(mapped.routes.overrides[0].1, "DIRECT");
    }

    #[test]
    fn failed_upgrade_keeps_old_data_and_removes_staged_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("original"), "unchanged").unwrap();
        let mut bad = snapshot();
        bad["profiles"][0]["routes"]["app:app.clashlite.qa.alpha"] = (-999).into();
        assert!(
            migrate(
                dir,
                Path::new("unused"),
                || Ok(bad.to_string()),
                false,
                |_| panic!()
            )
            .is_err()
        );
        assert!(migrate(dir, Path::new("unused"), || Err(()), false, |_| panic!()).is_err());
        let mut local = snapshot();
        local["profiles"][0]["url"] = serde_json::Value::Null;
        assert!(
            migrate(
                dir,
                Path::new("unused"),
                || Ok(local.to_string()),
                false,
                |_| Err(())
            )
            .is_err()
        );
        for folder in ["profiles", "restored"] {
            assert_eq!(std::fs::read_dir(dir.join(folder)).unwrap().count(), 0);
        }
        assert!(!dir.join("files.json").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("original")).unwrap(),
            "unchanged"
        );
    }
}
