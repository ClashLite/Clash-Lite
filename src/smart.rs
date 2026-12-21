//! Local-first routing presets. Only the rule list is replaceable over the network.
use crate::i18n::t;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

type Result<T> = std::result::Result<T, &'static str>;
const BASE: &str = "https://raw.githubusercontent.com/ClashLite/ClashLite-Rules/main";
const LIMIT: usize = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Mainland,
    Overseas,
}

impl Preset {
    fn name(self) -> &'static str {
        match self {
            Self::Mainland => "mainland",
            Self::Overseas => "overseas",
        }
    }

    fn builtin(self) -> &'static str {
        match self {
            Self::Mainland => include_str!("../assets/smart/mainland.yaml"),
            Self::Overseas => include_str!("../assets/smart/overseas.yaml"),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub preset: Preset,
    pub target: String,
    pub dns: bool,
    pub auto: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Active {
    pub settings: Settings,
    pub checked: u64,
    pub revision: String,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn same_runtime(a: Option<&Active>, b: Option<&Active>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            a.settings.preset == b.settings.preset
                && a.settings.target == b.settings.target
                && a.settings.dns == b.settings.dns
                && a.revision == b.revision
        }
        (None, None) => true,
        _ => false,
    }
}

impl Active {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            checked: 0,
            revision: String::new(),
        }
    }

    pub fn due(&self) -> Option<u64> {
        self.settings
            .auto
            .then(|| self.checked.saturating_add(86400))
    }

    // DNS endpoints are shipped with the app. Updates cannot install listeners or resolvers.
    pub fn apply_dns(&self, v: &mut Value) -> Result<()> {
        if !self.settings.dns {
            return Ok(());
        }
        let raw = match self.settings.preset {
            Preset::Mainland => include_str!("../assets/smart/mainland-dns.yaml"),
            Preset::Overseas => include_str!("../assets/smart/overseas-dns.yaml"),
        };
        let mut preset: Value = serde_yaml::from_str(raw).map_err(|_| t().smart.invalid)?;
        let mut dns = std::mem::take(&mut preset["dns"]);
        if let Some(policy) = v["dns"]["nameserver-policy"].as_mapping() {
            for (key, value) in policy {
                dns["nameserver-policy"][key.clone()] = value.clone();
            }
        }
        if v["dns"]["ipv6"] == false {
            dns["ipv6"] = false.into();
        }
        v["dns"] = dns;
        v["tun"]["dns-hijack"] = Value::Sequence(vec!["any:53".into()]);
        Ok(())
    }

    fn cached(&self, dir: &Path) -> Option<String> {
        if !valid_hash(&self.revision) {
            return None;
        }
        let path = dir.join(format!("smart-{}.yaml", self.revision));
        if fs::metadata(&path).ok()?.len() > LIMIT as u64 {
            return None;
        }
        let data = fs::read_to_string(path).ok()?;
        (digest(data.as_bytes()) == self.revision).then_some(data)
    }

    pub fn append(&self, dir: &Path, rules: &mut Vec<Value>, original: &[Value]) -> Result<()> {
        let target = &self.settings.target;
        if matches!(
            target.as_str(),
            "DIRECT" | "REJECT" | "PASS" | "REJECT-DROP"
        ) {
            return Err(t().routing.missing_target);
        }
        let cache = self.cached(dir);
        let raw = cache
            .as_deref()
            .unwrap_or_else(|| self.settings.preset.builtin());
        let parsed = parse(self.settings.preset, raw)?;
        // Keep subscription exceptions in their original order, before the preset fallback.
        let end = original
            .iter()
            .position(|line| {
                line.as_str()
                    .and_then(|s| s.split_once(','))
                    .is_some_and(|(kind, _)| {
                        matches!(kind.trim().to_ascii_uppercase().as_str(), "MATCH" | "FINAL")
                    })
            })
            .unwrap_or(original.len());
        rules.extend_from_slice(&original[..end]);
        for line in parsed {
            let value = match line.strip_suffix(",PROXY") {
                Some(prefix) => format!("{prefix},{target}"),
                None => line.to_owned(),
            };
            rules.push(Value::String(value));
        }
        Ok(())
    }

    pub fn refresh(&mut self, dir: &Path, port: Option<u16>) -> Result<()> {
        let manifest: serde_json::Value = serde_json::from_slice(&fetch("manifest.json", port)?)
            .map_err(|_| t().smart.invalid)?;
        let preset = self.settings.preset;
        let path = format!("presets/{}.yaml", preset.name());
        let entry = &manifest["presets"][preset.name()];
        let hash = entry["sha256"]
            .as_str()
            .filter(|s| valid_hash(s))
            .ok_or(t().smart.invalid)?;
        if manifest["schema"] != 1 || entry["path"] != path {
            return Err(t().smart.invalid);
        }
        if digest(preset.builtin().replace("\r\n", "\n").as_bytes()) == hash {
            self.revision.clear();
        } else if self.revision != hash || self.cached(dir).is_none() {
            let data = fetch(&path, port)?;
            self.install(dir, &data, hash, entry["count"].as_u64())?;
        }
        self.checked = crate::subscriptions::now();
        Ok(())
    }

    fn install(&mut self, dir: &Path, data: &[u8], hash: &str, count: Option<u64>) -> Result<()> {
        if data.len() > LIMIT || digest(data) != hash {
            return Err(t().smart.invalid);
        }
        let raw = std::str::from_utf8(data).map_err(|_| t().smart.invalid)?;
        if Some(parse(self.settings.preset, raw)?.len() as u64) != count {
            return Err(t().smart.invalid);
        }
        // The catalog switches to this immutable file only after core validation and save.
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| t().subscription.io)?;
        file.write_all(data).map_err(|_| t().subscription.io)?;
        file.persist(dir.join(format!("smart-{hash}.yaml")))
            .map_err(|_| t().subscription.io)?;
        self.revision = hash.to_owned();
        Ok(())
    }
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn fetch(path: &str, port: Option<u16>) -> Result<Vec<u8>> {
    let mut curl = crate::subscriptions::curl()?;
    curl.args([
        "-q",
        "--silent",
        "--fail",
        "--proto",
        "=https",
        "--connect-timeout",
        "5",
        "--max-time",
        "15",
        "--max-filesize",
        &LIMIT.to_string(),
    ]);
    if let Some(port) = port {
        curl.args([
            "--noproxy",
            "",
            "--proxy",
            &format!("http://127.0.0.1:{port}"),
        ]);
    }
    let output = curl
        .arg(format!("{BASE}/{path}"))
        .output()
        .map_err(|_| t().smart.failed)?;
    if !output.status.success() || output.stdout.len() > LIMIT {
        return Err(t().smart.failed);
    }
    Ok(output.stdout)
}

// Only accept the generated rules format. The local-network prefix and Geo fallback
// stay pinned so a rules update cannot inject arbitrary Clash configuration.
fn parse(preset: Preset, raw: &str) -> Result<Vec<&str>> {
    let bad = t().smart.invalid;
    let mut lines = raw.lines();
    if lines.next() != Some("rules:") {
        return Err(bad);
    }
    let entries = lines
        .map(|s| s.strip_prefix("- ").ok_or(bad))
        .collect::<Result<Vec<_>>>()?;
    let reference: Vec<_> = preset.builtin().lines().skip(1).map(|s| &s[2..]).collect();
    let prefix = Preset::Mainland
        .builtin()
        .lines()
        .zip(Preset::Overseas.builtin().lines())
        .skip(1)
        .take_while(|(a, b)| a == b)
        .count();
    if entries.len() <= prefix + 3
        || !entries.starts_with(&reference[..prefix])
        || !entries.ends_with(&reference[reference.len() - 3..])
    {
        return Err(bad);
    }
    for line in &entries[prefix..entries.len() - 3] {
        let (host, policy) = line
            .strip_prefix("DOMAIN-SUFFIX,")
            .and_then(|s| s.split_once(','))
            .ok_or(bad)?;
        if !matches!(policy, "DIRECT" | "PROXY")
            || crate::routing::domain(host).as_deref() != Some(host)
        {
            return Err(bad);
        }
    }
    Ok(entries)
}
#[cfg(test)]
mod tests;
