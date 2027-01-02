//! Local-first routing presets. Remote updates can replace domains and per-platform process names, never DNS.
use crate::i18n::t;
mod applications;
// The upstream manifest currently publishes desktop process lists only.
// Android uses its packaged list independently of remote domain revisions.
const REMOTE_APP_LISTS: bool = !cfg!(target_os = "android");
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
        const MAINLAND: &str = include_str!("../assets/smart/mainland.yaml");
        const LOCAL_PREFIX_LINES: usize = 15;
        match self {
            Self::Mainland => MAINLAND,
            Self::Overseas => {
                static OVERSEAS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
                OVERSEAS.get_or_init(|| {
                    let mut out = String::with_capacity(MAINLAND.len());
                    for (idx, line) in MAINLAND.lines().enumerate() {
                        if idx > 0 {
                            out.push('\n');
                        }
                        if idx < LOCAL_PREFIX_LINES {
                            out.push_str(line);
                        } else if let Some(prefix) = line.strip_suffix(",DIRECT") {
                            out.push_str(prefix);
                            out.push_str(",PROXY");
                        } else if let Some(prefix) = line.strip_suffix(",PROXY") {
                            out.push_str(prefix);
                            out.push_str(",DIRECT");
                        } else {
                            out.push_str(line);
                        }
                    }
                    if MAINLAND.ends_with('\n') {
                        out.push('\n');
                    }
                    out
                })
            }
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub preset: Preset,
    pub target: String,
    pub dns: bool,
    pub auto: bool,
    #[serde(default)]
    // Missing switches in existing profiles must keep subscription-first, domain-only routing.
    pub apps: bool,
    #[serde(default)]
    pub prefer: bool,
}

impl Settings {
    /// Defaults apply only to new presets. A different routing direction
    /// requires an explicit exit, even if the previous one is still available.
    pub fn draft(preset: Preset, current: Option<&Self>) -> Self {
        Self {
            preset,
            target: String::new(),
            dns: current.is_some_and(|s| s.dns),
            auto: current.is_none_or(|s| s.auto),
            apps: current.is_none_or(|s| s.apps),
            prefer: current.is_none_or(|s| s.prefer),
        }
    }
}

/// In source order, followed by profile groups and chains. A group follows
/// its current selection. A node or a chain is a fixed destination.
pub fn proxy_targets<'a>(
    routes: &'a crate::routing::Routes,
    available: &'a [(String, bool)],
) -> impl Iterator<Item = (&'a str, bool)> {
    let mut seen = std::collections::HashSet::new();
    available
        .iter()
        .map(|(name, group)| (name.as_str(), *group))
        .chain(routes.groups.iter().map(|g| (g.name.as_str(), true)))
        .chain(routes.chains.iter().map(|c| (c.name.as_str(), false)))
        .filter(move |&(name, _)| {
            crate::routing::valid_field(name)
                && !name.eq_ignore_ascii_case("DIRECT")
                && !name.eq_ignore_ascii_case("PASS")
                && !is_reject_policy(name)
                && seen.insert(name)
        })
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Active {
    pub settings: Settings,
    pub checked: u64,
    pub revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_revision: String,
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
                && a.settings.prefer == b.settings.prefer
                && a.settings.apps == b.settings.apps
                && (!a.settings.apps || a.app_revision == b.app_revision)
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
            app_revision: String::new(),
        }
    }

    pub fn has_saved_revision(&self) -> bool {
        !self.revision.is_empty() || (self.settings.apps && !self.app_revision.is_empty())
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
        cached(dir, &self.revision)
    }

    pub fn append(
        &self,
        dir: &Path,
        rules: &mut Vec<Value>,
        original: &[Value],
        overrides: &[(crate::routing::Rule, String)],
    ) -> Result<()> {
        let target = &self.settings.target;
        if target.eq_ignore_ascii_case("DIRECT")
            || target.eq_ignore_ascii_case("PASS")
            || is_reject_policy(target)
        {
            return Err(t().routing.missing_target);
        }
        let cache = self.cached(dir);
        let raw = cache
            .as_deref()
            .unwrap_or_else(|| self.settings.preset.builtin());
        let parsed = parse(self.settings.preset, raw)?;
        // Keep manual overrides and explicit blocks ahead of preferred presets.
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
        let mut remaining = Vec::new();
        let mut broad_geo = Vec::new();
        for (index, rule) in original[..end].iter().enumerate() {
            let edited = overrides
                .iter()
                .any(|(r, _)| r.scope.is_empty() && r.index == index + 1);
            let blocked = rule.as_str().is_some_and(|s| {
                s.rsplit(',')
                    .map(str::trim)
                    .find(|v| !v.eq_ignore_ascii_case("no-resolve"))
                    .is_some_and(is_reject_policy)
            });
            if !self.settings.prefer || edited || blocked {
                rules.push(rule.clone());
            } else if rule.as_str().is_some_and(is_broad_geo_rule) {
                // Keep broad subscription GEOSITE/GEOIP rules behind the preset's
                // GEOSITE/GEOIP fallback so Overseas/Mainland presets cannot be
                // shadowed by a subscription's own GEOSITE,cn or GEOIP,CN lines.
                broad_geo.push(rule.clone());
            } else {
                remaining.push(rule.clone());
            }
        }
        let bind = |line: &&str| {
            Value::String(match line.strip_suffix(",PROXY") {
                Some(prefix) => format!("{prefix},{target}"),
                None => line.to_string(),
            })
        };
        // Concord stops at the first match. A known mirror must beat its downloader's
        // process rule, and the validated GEOSITE/GEOIP/MATCH tail must remain last.
        let (explicit, fallback) = parsed.split_at(parsed.len() - 3);
        rules.extend(explicit.iter().map(bind));
        if self.settings.apps {
            applications::append(self, dir, rules)?;
        }
        rules.extend(remaining);
        rules.extend(fallback[..2].iter().map(bind));
        rules.extend(broad_geo);
        rules.push(bind(&fallback[2]));
        Ok(())
    }

    pub fn refresh(&mut self, dir: &Path, port: Option<u16>) -> Result<()> {
        let manifest: serde_json::Value = serde_json::from_slice(&fetch("manifest.json", port)?)
            .map_err(|_| t().smart.invalid)?;
        self.refresh_from(dir, &manifest, |path| fetch(path, port))
    }

    fn refresh_from(
        &mut self,
        dir: &Path,
        manifest: &serde_json::Value,
        download: impl Fn(&str) -> Result<Vec<u8>>,
    ) -> Result<()> {
        self.refresh_for_platform(dir, manifest, download, REMOTE_APP_LISTS)
    }

    fn refresh_for_platform(
        &mut self,
        dir: &Path,
        manifest: &serde_json::Value,
        download: impl Fn(&str) -> Result<Vec<u8>>,
        remote_app_lists: bool,
    ) -> Result<()> {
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
        // A v0.5.2 manifest predates the expanded built-in domains. Clear any stale
        // pre-expansion cache revision so upgraded profiles use the built-in rules.
        if remote_app_lists
            && manifest
                .get("applications")
                .and_then(|v| v.as_object())
                .is_none()
        {
            self.revision.clear();
            self.checked = crate::subscriptions::now();
            return Ok(());
        }
        let apps = if remote_app_lists && self.settings.apps {
            Some(applications::refresh(
                dir,
                &manifest["applications"][std::env::consts::OS],
                &self.app_revision,
                &download,
            )?)
        } else {
            None
        };
        if digest(preset.builtin().replace("\r\n", "\n").as_bytes()) == hash {
            self.revision.clear();
        } else if self.revision != hash || self.cached(dir).is_none() {
            let data = download(&path)?;
            self.install(dir, &data, hash, entry["count"].as_u64())?;
        }
        if let Some(hash) = apps {
            self.app_revision = hash;
        } else if !remote_app_lists {
            self.app_revision.clear();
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
        store(dir, data, hash)?;
        self.revision = hash.to_owned();
        Ok(())
    }
}

fn cached(dir: &Path, hash: &str) -> Option<String> {
    if !valid_hash(hash) {
        return None;
    }
    let path = dir.join(format!("smart-{hash}.yaml"));
    if fs::metadata(&path).ok()?.len() > LIMIT as u64 {
        return None;
    }
    let data = fs::read_to_string(path).ok()?;
    (digest(data.as_bytes()) == hash).then_some(data)
}

// The catalog switches to this immutable file only after core validation and save.
fn store(dir: &Path, data: &[u8], hash: &str) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| t().subscription.io)?;
    file.write_all(data).map_err(|_| t().subscription.io)?;
    file.persist(dir.join(format!("smart-{hash}.yaml")))
        .map_err(|_| t().subscription.io)?;
    Ok(())
}

fn is_reject_policy(policy: &str) -> bool {
    policy.eq_ignore_ascii_case("REJECT")
        || policy.eq_ignore_ascii_case("REJECT-DROP")
        || policy.eq_ignore_ascii_case("REJECT-TINYGIF")
}

fn is_broad_geo_rule(line: &str) -> bool {
    line.split_once(',').is_some_and(|(kind, _)| {
        matches!(
            kind.trim().to_ascii_uppercase().as_str(),
            "GEOSITE" | "GEOIP"
        )
    })
}

/// Removes cached `smart-<sha256>.yaml` files no longer referenced by any profile.
pub fn prune_unused<'a>(dir: &Path, active: impl IntoIterator<Item = &'a Active>) {
    let mut keep = std::collections::HashSet::new();
    for item in active {
        if valid_hash(&item.revision) {
            keep.insert(item.revision.as_str());
        }
        if valid_hash(&item.app_revision) {
            keep.insert(item.app_revision.as_str());
        }
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(hash) = name
            .strip_prefix("smart-")
            .and_then(|rest| rest.strip_suffix(".yaml"))
        else {
            continue;
        };
        if valid_hash(hash) && !keep.contains(hash) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(target_os = "android")]
fn fetch(path: &str, port: Option<u16>) -> Result<Vec<u8>> {
    let response = crate::platform::android::request(
        &format!("{BASE}/{path}"),
        port,
        port.is_none(),
        concat!("ClashLite/", env!("CARGO_PKG_VERSION")),
        15,
        LIMIT,
        Some(crate::platform::android::progress::Kind::Smart),
    )
    .map_err(|_| t().smart.failed)?;
    if !(200..=299).contains(&response.status) {
        return Err(t().smart.failed);
    }
    fs::read(response.body.path()).map_err(|_| t().smart.failed)
}

#[cfg(not(target_os = "android"))]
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
