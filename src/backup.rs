use crate::i18n::t;
use crate::{core::Files, preferences::Preferences, subscriptions::Exported};
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

type Result<T> = std::result::Result<T, &'static str>;
const FORMAT: &str = "clash-lite-backup";
const VERSION: u32 = 1;
const MAX: u64 = 256 * 1024 * 1024;
const PROFILES: usize = 200;
pub mod mobile;

#[derive(Serialize, Deserialize)]
pub struct Bundle {
    format: String,
    version: u32,
    #[serde(default)]
    created: u64,
    #[serde(default)]
    prefs: Preferences,
    #[serde(default)]
    dns: crate::dns::Settings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bypass: Vec<String>,
    #[serde(default)]
    pub profiles: Vec<Exported>,
}

impl Bundle {
    /// Link protection keys and run state belong to this machine and are never exported.
    pub fn new(files: &Files, links: bool) -> (Self, usize) {
        let (profiles, skipped) = files.profiles.export(links);
        (Self::with_profiles(files, profiles), skipped)
    }
    fn with_profiles(files: &Files, profiles: Vec<Exported>) -> Self {
        let mut prefs = files.prefs.chosen();
        prefs.vault = None;
        Self {
            format: FORMAT.into(),
            version: VERSION,
            created: crate::subscriptions::now(),
            prefs,
            dns: files.dns.clone(),
            bypass: files.bypass.clone(),
            profiles,
        }
    }
    /// Constructs a validated native backup bundle from migration sources.
    pub(crate) fn from_parts(
        mut prefs: Preferences,
        dns: crate::dns::Settings,
        profiles: Vec<Exported>,
    ) -> Self {
        prefs.vault = None;
        Self {
            format: FORMAT.into(),
            version: VERSION,
            created: crate::subscriptions::now(),
            prefs,
            dns,
            bypass: Vec::new(),
            profiles,
        }
    }
    /// Validated system-proxy bypass list from the backup, when present.
    pub fn bypass(&self) -> Option<Vec<String>> {
        if self.bypass.is_empty() {
            return None;
        }
        crate::network::parse_bypass(&self.bypass.join(", ")).ok()
    }
    /// Settings from the backup, keeping what only makes sense on this machine.
    pub fn settings(&self, current: Preferences) -> (Preferences, crate::dns::Settings) {
        let mut prefs = self.prefs;
        prefs.vault = current.vault;
        #[cfg(unix)]
        {
            prefs.previous_vault = current.previous_vault;
        }
        prefs.startup_running = current.startup_running;
        prefs.startup_tun = current.startup_tun;
        prefs.startup_proxy = current.startup_proxy;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            prefs.tun_authorized = current.tun_authorized;
        }
        prefs.apply(crate::preferences::Change::AllowLan(prefs.allow_lan));
        #[cfg(target_os = "android")]
        {
            prefs.allow_lan = false;
        }
        prefs.apply(crate::preferences::Change::Probe(
            prefs.probe_target,
            prefs.probe_timeout_ms,
        ));
        let dns = if self.dns.validate().is_ok() {
            self.dns.clone()
        } else {
            Default::default()
        };
        (prefs, dns)
    }
}

pub fn write(path: &Path, bundle: &Bundle) -> Result<()> {
    let io = t().backup.write_failed;
    let dir = path.parent().ok_or(io)?;
    // A new temporary file is private to the current user on Unix.
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| io)?;
    serde_json::to_writer(&mut tmp, bundle).map_err(|_| io)?;
    tmp.as_file().sync_all().map_err(|_| io)?;
    tmp.persist(path).map_err(|_| io)?;
    Ok(())
}

pub fn from_slice(data: &[u8]) -> Result<Bundle> {
    let invalid = t().backup.invalid;
    if data.len() as u64 > MAX {
        return Err(t().backup.too_large);
    }
    let bundle: Bundle = serde_json::from_slice(data).map_err(|_| invalid)?;
    if bundle.format != FORMAT {
        return Err(invalid);
    }
    if bundle.version > VERSION {
        return Err(t().backup.newer_version);
    }
    if bundle.profiles.len() > PROFILES {
        return Err(t().backup.too_many);
    }
    Ok(bundle)
}

pub fn read(path: &Path) -> Result<Bundle> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut data))
        .map_err(|_| t().backup.read_failed)?;
    from_slice(&data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_leaves_out_machine_keys_and_respects_limits() {
        let mut files = Files::default();
        files.prefs.vault = Some([7; 16]);
        files.prefs.mixed_port = std::num::NonZeroU16::new(7999);
        files.prefs.startup_running = false;
        files.prefs.startup_tun = true;
        let (bundle, skipped) = Bundle::new(&files, true);
        assert_eq!(skipped, 0);
        let text = serde_json::to_string(&bundle).unwrap();
        assert!(!text.contains("vault"));
        assert!(!bundle.prefs.startup_tun && !bundle.prefs.startup_running);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.json");
        write(&path, &bundle).unwrap();
        let loaded = read(&path).unwrap();
        let current = Preferences {
            vault: Some([9; 16]),
            startup_proxy: true,
            ..Default::default()
        };
        let (prefs, dns) = loaded.settings(current);
        assert_eq!(prefs.vault, Some([9; 16]));
        assert!(prefs.startup_proxy);
        assert_eq!(prefs.mixed_port, std::num::NonZeroU16::new(7999));
        assert!(prefs.startup_running);
        assert_eq!(dns, files.dns);

        std::fs::write(&path, br#"{"format":"other","version":1}"#).unwrap();
        assert!(read(&path).is_err());
        std::fs::write(&path, br#"{"format":"clash-lite-backup","version":9}"#).unwrap();
        assert_eq!(read(&path).err(), Some(t().backup.newer_version));
        std::fs::write(&path, b"<html>").unwrap();
        assert!(read(&path).is_err());
    }

    // Frozen v0.4.1 format. Using today's exporter would hide incompatible changes.
    fn legacy_backup(dir: &Path) -> Bundle {
        let path = dir.join("legacy.json");
        std::fs::write(&path, r#"{
            "format":"clash-lite-backup","version":1,
            "prefs":{"mixed_port":17891,"startup_proxy":true,"startup_running":true},
            "profiles":[{
                "name":"legacy","active":true,
                "routes":{"demo.exe":"DIRECT",":sites":{"example.org":"DIRECT"}},
                "choices":{"mode":"rule","pinned":{"group":"node"}},
                "config":"mode: rule\nproxies: [{name: node, type: socks5, server: 127.0.0.1, port: 9}]\nproxy-groups: [{name: group, type: select, proxies: [node]}]\nrules: ['MATCH,DIRECT']\n"
            }]
        }"#).unwrap();
        read(&path).unwrap()
    }

    #[test]
    fn legacy_settings_preserve_local_run_state_and_default_new_fields() {
        let dir = tempfile::tempdir().unwrap();
        let old = legacy_backup(dir.path());
        let (prefs, _) = old.settings(Preferences {
            startup_proxy: false,
            startup_running: false,
            ..Default::default()
        });
        assert!(!prefs.startup_proxy && !prefs.startup_running);
        assert_eq!(prefs.mixed_port.unwrap().get(), 17891);
        assert!(old.profiles[0].routes.smart.is_none());
        assert_eq!(old.profiles[0].routes.apps["demo.exe"], "DIRECT");
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_import_v041_profile() {
        let dir = tempfile::tempdir().unwrap();
        let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let old = legacy_backup(dir.path());
        let catalog = crate::subscriptions::Catalog::default()
            .restore(old.profiles, dir.path(), &exe)
            .unwrap();
        let cards = catalog.cards();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].active);
        assert_eq!(cards[0].name, "legacy");
        assert_eq!(catalog.routes().unwrap().sites["example.org"], "DIRECT");
        assert_eq!(catalog.routes().unwrap().apps["demo.exe"], "DIRECT");
        let choices = serde_json::to_value(catalog.choices().unwrap()).unwrap();
        assert_eq!(choices["pinned"]["group"], "node");
    }

    #[test]
    fn restored_settings_are_sanitized() {
        let mut bundle = Bundle::new(&Files::default(), false).0;
        bundle.prefs.probe_timeout_ms = 60000;
        bundle.prefs.allow_lan = true;
        bundle.dns.custom = true;
        bundle.dns.nameserver = vec!["not a server".into()];
        let (prefs, dns) = bundle.settings(Preferences::default());
        assert_eq!(prefs.probe_timeout_ms, 8000);
        assert!(prefs.allow_lan);
        assert_eq!(dns, Default::default());
    }

    #[test]
    fn backup_preserves_custom_rules_groups_and_chains_and_loads_legacy_json() {
        let dir = tempfile::tempdir().unwrap();
        let yaml = dir.path().join("demo.yaml");
        std::fs::write(
            &yaml,
            "proxies:\n  - {name: A, type: socks5, server: 127.0.0.1, port: 10001}\n  - {name: B, type: socks5, server: 127.0.0.1, port: 10002}\nrules: ['MATCH,A']\n",
        )
        .unwrap();
        let routes = crate::routing::Routes {
            custom: vec![crate::routing::Custom {
                kind: "DOMAIN-SUFFIX".into(),
                value: "example.test".into(),
                target: "AB".into(),
            }],
            rule_sets: vec![crate::routing::RuleSet {
                name: "lan".into(),
                url: "https://example.org/lan.txt".into(),
                behavior: "ipcidr".into(),
                format: "text".into(),
            }],
            groups: vec![crate::routing::Group {
                name: "MyGroup".into(),
                kind: "select".into(),
                members: vec!["AB".into(), "DIRECT".into()],
                url: String::new(),
                interval: 0,
            }],
            chains: vec![crate::routing::Chain {
                name: "AB".into(),
                hops: vec!["A".into(), "B".into()],
            }],
            transform: crate::routing::NodeTransform {
                include: vec!["A".into()],
                exclude: vec!["Expired".into()],
                rename: vec![("A".into(), "Entry".into())],
            },
            patch: Some("dns:\n  ipv6: false\n".into()),
            ..Default::default()
        };
        let exported = Exported {
            name: "Demo".into(),
            link: None,
            interval: None,
            via: crate::subscriptions::FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            routes: routes.clone(),
            choices: Default::default(),
            active: true,
            config: std::fs::read_to_string(&yaml).unwrap(),
        };
        let mut bundle =
            Bundle::from_parts(Preferences::default(), Default::default(), vec![exported]);
        bundle.bypass = vec!["localhost".into(), "10.0.0.0/8".into()];
        let path = dir.path().join("full-backup.json");
        write(&path, &bundle).unwrap();
        let loaded = read(&path).unwrap();
        assert_eq!(loaded.profiles.len(), 1);
        assert!(loaded.profiles[0].routes == routes);
        assert_eq!(
            loaded.bypass(),
            Some(vec!["localhost".into(), "10.0.0.0/8".into()])
        );

        // Legacy backup without `:chains` field still imports cleanly.
        let mut raw_json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw_json["profiles"][0]["routes"]
            .as_object_mut()
            .unwrap()
            .remove(":chains");
        let legacy_path = dir.path().join("legacy-backup.json");
        std::fs::write(&legacy_path, serde_json::to_vec(&raw_json).unwrap()).unwrap();
        let legacy_loaded = read(&legacy_path).unwrap();
        assert!(legacy_loaded.profiles[0].routes.chains.is_empty());
        assert_eq!(legacy_loaded.profiles[0].routes.groups, routes.groups);
    }
}
