use crate::i18n::t;
use crate::{core::Files, preferences::Preferences, subscriptions::Exported};
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

type Result<T> = std::result::Result<T, &'static str>;
const FORMAT: &str = "clash-lite-backup";
const VERSION: u32 = 1;
const MAX: u64 = 256 * 1024 * 1024;
const PROFILES: usize = 200;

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
    #[serde(default)]
    pub profiles: Vec<Exported>,
}

impl Bundle {
    /// Link protection keys and run state belong to this machine and are never exported.
    pub fn new(files: &Files, links: bool) -> (Self, usize) {
        let (profiles, skipped) = files.profiles.export(links);
        let mut prefs = files.prefs.chosen();
        prefs.vault = None;
        let bundle = Self {
            format: FORMAT.into(),
            version: VERSION,
            created: crate::subscriptions::now(),
            prefs,
            dns: files.dns.clone(),
            profiles,
        };
        (bundle, skipped)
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

pub fn read(path: &Path) -> Result<Bundle> {
    let invalid = t().backup.invalid;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut data))
        .map_err(|_| t().backup.read_failed)?;
    if data.len() as u64 > MAX {
        return Err(t().backup.too_large);
    }
    let bundle: Bundle = serde_json::from_slice(&data).map_err(|_| invalid)?;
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
        assert_eq!(prefs.allow_lan, cfg!(not(target_os = "macos")));
        assert_eq!(dns, Default::default());
    }
}
