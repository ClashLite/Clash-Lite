//! Actions on the current mobile subscription before a proxy or VPN is running.
//! No listener, route, provider download or grant request is needed to preselect a node.
use super::{Core, CoreTasks, DelayTask, DelayUpdate, Files, Status, measure_members, persist, t};
use crate::proxy::{Probe, Request, Snapshot};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

type Result<T> = std::result::Result<T, &'static str>;

pub(super) fn apply(
    request: Request,
    snapshot: &mut Snapshot,
    files: &mut Files,
    view: &mut Status,
    tasks: &mut CoreTasks,
    path: &Path,
) -> Result<()> {
    let invalid = t().studio.stale;
    let listed = |name: &str| {
        snapshot
            .groups
            .iter()
            .find(|g| g.shown(snapshot.mode) && g.name == name && g.can_preselect())
    };
    match &request {
        Request::Select(group, node)
            if listed(group)
                .is_some_and(|g| snapshot.listed_members(g).any(|member| member == node)) => {}
        Request::Unpin(group) if listed(group).is_some_and(|g| g.fixed && g.can_pin()) => {}
        Request::ToggleFavorite(node) if snapshot.nodes.contains_key(node) => {}
        Request::Delay(_) | Request::NodeDelay(_) => {
            if view.testing() {
                return Err(t().service.speed_busy);
            }
            let targets = match request {
                Request::NodeDelay(node)
                    if snapshot.nodes.get(&node).is_some_and(|n| n.is_endpoint()) =>
                {
                    view.delay_node = Some(node.clone());
                    vec![node]
                }
                Request::Delay(group) => {
                    let targets = snapshot.preview_targets(&group);
                    if targets.is_empty() {
                        return Err(t().bandwidth.no_nodes);
                    }
                    view.delay_group = Some(group);
                    targets
                }
                _ => return Err(invalid),
            };
            let probed = targets
                .iter()
                .map(|name| {
                    if let Some(node) = snapshot.nodes.get_mut(name) {
                        node.delay = None;
                    }
                    (name.clone(), None)
                })
                .collect();
            // No catalog, user ports, LAN policy, startup selection or TUN grant
            // crosses into the disposable probe. Use the same DNS and IPv6 choices.
            let mut local = Files {
                exe: files.exe.clone(),
                yaml: files.yaml.clone(),
                bundled_geo: files.bundled_geo.clone(),
                dns: files.dns.clone(),
                ..Default::default()
            };
            local.prefs.ipv6 = files.prefs.ipv6;
            local.prefs.secure_dns = files.prefs.secure_dns;
            // A dialer may point at a selector. Never guess an unpinned
            // automatic group's choice or silently bypass a missing first hop.
            let choices = snapshot
                .groups
                .iter()
                .filter_map(|group| {
                    let selected = if !group.now.is_empty() {
                        &group.now
                    } else if group.kind == "select" {
                        group.members.first()?
                    } else {
                        return None;
                    };
                    Some((group.name.clone(), selected.clone()))
                })
                .collect();
            let probe = files.prefs.probe();
            let cancel = Arc::<AtomicBool>::default();
            let (tx, rx) = mpsc::channel();
            tasks.delay = Some(DelayTask {
                epoch: tasks.epoch,
                rx,
                cancel: cancel.clone(),
                probed,
            });
            std::thread::spawn(move || {
                let result = run(local, targets, choices, probe, &tx, &cancel);
                if !cancel.load(Ordering::Relaxed) {
                    let _ = tx.send(DelayUpdate::Done(result.map_err(String::from)));
                }
            });
            return Ok(());
        }
        _ => return Err(invalid),
    }

    // Only acknowledge a selection that can be restored after a process restart.
    let mut next = files.clone();
    if !next.profiles.remember(request) {
        return Err(invalid);
    }
    view.save_failed = persist(path, &next).is_err();
    if view.save_failed {
        return Err(t().service.save_failed);
    }
    files.profiles = next.profiles;
    if let Some(choices) = files.profiles.choices() {
        choices.restore_preview(snapshot);
        view.favorites.clone_from(&choices.favorites);
    }
    Ok(())
}

// Loading even a lazy, zero-interval URLTest group causes Concord to contact
// other servers on startup. Keep only actual targets and their required dialers.
fn probe_config(
    raw: &str,
    targets: &[String],
    choices: &HashMap<String, String>,
) -> Result<String> {
    use serde_yaml::Value;
    let err = t().bandwidth.config_failed;
    let mut profile = crate::core::merged_profile(raw).map_err(|_| err)?;
    let config = profile.as_mapping_mut().ok_or(err)?;
    let Some(Value::Sequence(nodes)) = config.remove("proxies") else {
        return Err(err);
    };
    config.retain(|key, _| {
        matches!(
            key.as_str(),
            Some("ipv6" | "tcp-concurrent" | "global-client-fingerprint" | "hosts")
        )
    });
    let mut available = HashMap::with_capacity(nodes.len());
    for node in nodes {
        if let Some(name) = node["name"].as_str() {
            // Never silently pick one of two identically named servers.
            available
                .entry(name.to_owned())
                .and_modify(|v| *v = None)
                .or_insert(Some(node));
        }
    }
    let mut selected = Vec::with_capacity(targets.len());
    let mut done = HashSet::new();
    for target in targets {
        let mut name = target.clone();
        let mut path = HashSet::new();
        while !done.contains(&name) {
            if !path.insert(name.clone()) {
                return Err(err);
            }
            let mut node = available.remove(&name).flatten().ok_or(err)?;
            if let Some(via) = node.get_mut("dialer-proxy") {
                let mut hop = via.as_str().ok_or(err)?;
                while let Some(choice) = choices.get(hop) {
                    if !path.insert(hop.to_owned()) {
                        return Err(err);
                    }
                    hop = choice;
                }
                name = hop.to_owned();
                *via = name.clone().into();
            } else {
                name.clear();
            }
            selected.push(node);
            if name.is_empty() || name == "DIRECT" {
                break;
            }
        }
        done.extend(path);
    }
    if selected.is_empty() {
        return Err(err);
    }
    profile["proxies"] = Value::Sequence(selected);
    profile["rules"] = Value::Sequence(vec!["MATCH,REJECT".into()]);
    serde_yaml::to_string(&profile).map_err(|_| err)
}

fn run(
    files: Files,
    targets: Vec<String>,
    choices: HashMap<String, String>,
    probe: Probe,
    tx: &mpsc::Sender<DelayUpdate>,
    cancel: &Arc<AtomicBool>,
) -> Result<()> {
    let err = t().bandwidth.config_failed;
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let config = probe_config(
        &crate::subscriptions::read_snapshot(&files.yaml)?,
        &targets,
        &choices,
    )?;
    #[cfg(target_os = "android")]
    let dir =
        tempfile::tempdir_in(crate::platform::android::data_dir().ok_or(err)?).map_err(|_| err)?;
    #[cfg(not(target_os = "android"))]
    let dir = tempfile::tempdir().map_err(|_| err)?;
    super::verify_core(&files.exe)?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let core = Core::start_latency_probe(&files, dir.path(), &config)?;
    measure_members(core.controller.clone(), probe, targets, tx, cancel);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
base: &base {type: http, server: 127.0.0.1, port: 9001}
proxies:
  - {name: A, <<: *base}
  - {name: B, <<: *base, dialer-proxy: Entry}
  - {name: C, <<: *base, dialer-proxy: A}
  - {name: Unrelated, <<: *base, dialer-proxy: Missing}
proxy-groups:
  - {name: Entry, type: select, proxies: [A, C]}
  - {name: Auto, type: url-test, include-all-proxies: true}
proxy-providers: {unused: {type: http, url: "https://invalid.test/"}}
mixed-port: 7890
allow-lan: true
tun: {enable: true}
rules: [MATCH]
"#;

    #[test]
    fn probes_only_named_nodes_and_their_shared_dialers() {
        let choices = HashMap::from([("Entry".into(), "C".into())]);
        let raw = probe_config(SOURCE, &["B".into(), "C".into()], &choices).unwrap();
        let config = crate::core::merged_profile(&raw).unwrap();
        assert_eq!(config.as_mapping().unwrap().len(), 2);
        assert_eq!(config["rules"][0], "MATCH,REJECT");
        let nodes = config["proxies"].as_sequence().unwrap();
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0]["dialer-proxy"], "C");
        assert_eq!(nodes[1]["dialer-proxy"], "A");
        assert_eq!(nodes[2]["name"], "A");
        assert_eq!(nodes[2]["server"], "127.0.0.1");
        let one = probe_config(SOURCE, &["A".into()], &choices).unwrap();
        assert_eq!(
            crate::core::merged_profile(&one).unwrap()["proxies"]
                .as_sequence()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn ambiguous_missing_and_circular_dialers_do_not_fall_back_to_direct() {
        let target = ["B".into()];
        for next in ["B", "Entry", "Unrelated", "Missing"] {
            let choices = HashMap::from([("Entry".into(), next.into())]);
            assert!(probe_config(SOURCE, &target, &choices).is_err());
        }
        assert!(probe_config(SOURCE, &target, &HashMap::new()).is_err());
        let duplicated = SOURCE.replace("name: C,", "name: B,");
        assert!(probe_config(&duplicated, &target, &HashMap::new()).is_err());
    }
}
