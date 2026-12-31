pub mod editor;
mod selector;
pub use selector::ImportedSelector;

use crate::i18n::t;
use serde_yaml::Value;
use std::collections::BTreeMap;

#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Routes {
    #[serde(default, rename = ":smart", skip_serializing_if = "Option::is_none")]
    pub smart: Option<crate::smart::Active>,
    // The original on-disk map was keyed by executable. A colon cannot occur in one.
    #[serde(default, rename = ":rules", skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<(Rule, String)>,
    #[serde(default, rename = ":sites", skip_serializing_if = "BTreeMap::is_empty")]
    pub sites: BTreeMap<String, String>,
    #[serde(default, rename = ":custom", skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<Custom>,
    #[serde(default, rename = ":rule-sets", skip_serializing_if = "Vec::is_empty")]
    pub rule_sets: Vec<RuleSet>,
    #[serde(default, rename = ":groups", skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    #[serde(default, rename = ":chains", skip_serializing_if = "Vec::is_empty")]
    pub chains: Vec<Chain>,
    #[serde(
        default,
        rename = ":transform",
        skip_serializing_if = "NodeTransform::is_empty"
    )]
    pub transform: NodeTransform,
    #[serde(default, rename = ":patch", skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(
        default,
        rename = ":imported-selector",
        skip_serializing_if = "Option::is_none"
    )]
    pub imported_selector: Option<ImportedSelector>,
    #[serde(flatten)]
    pub apps: BTreeMap<String, String>,
}
pub struct SiteCorrection {
    pub host: String,
    pub package: String,
    pub target: String,
}

impl Routes {
    /// An Android package can also be a legitimate domain. Never move it
    /// automatically or when a case-insensitive comparison is ambiguous.
    pub fn site_correction<'a>(
        &self,
        host: &str,
        packages: impl IntoIterator<Item = &'a str>,
    ) -> Option<SiteCorrection> {
        let target = self.sites.get(host)?;
        if self.apps.keys().any(|name| name.eq_ignore_ascii_case(host)) {
            return None;
        }
        let mut found = packages
            .into_iter()
            .filter(|name| name.eq_ignore_ascii_case(host));
        let package = found.next()?;
        if found.next().is_some() || validate_process(package).is_err() {
            return None;
        }
        Some(SiteCorrection {
            host: host.to_owned(),
            package: package.into(),
            target: target.clone(),
        })
    }

    /// Only convert the exact mapping the user confirmed. Never overwrite an app rule.
    pub(crate) fn convert_site_to_app(
        &mut self,
        host: &str,
        package: &str,
        expected: &str,
    ) -> Result<()> {
        validate_process(package)?;
        if !host.eq_ignore_ascii_case(package)
            || self.sites.get(host).map(String::as_str) != Some(expected)
            || self
                .apps
                .keys()
                .any(|name| name.eq_ignore_ascii_case(package))
        {
            return Err(t().subscription.changed);
        }
        self.sites.remove(host);
        self.apps.insert(package.to_owned(), expected.to_owned());
        Ok(())
    }

    pub fn target(&self, rule: &Rule) -> Option<&str> {
        self.overrides
            .iter()
            .find(|(r, _)| r == rule)
            .map(|(_, v)| v.as_str())
    }
    fn targets(&self) -> impl Iterator<Item = &String> {
        self.apps
            .values()
            .chain(self.sites.values())
            .chain(self.overrides.iter().map(|(_, target)| target))
            .chain(self.custom.iter().map(|rule| &rule.target))
            .chain(self.smart.iter().map(|active| &active.settings.target))
            .chain(self.groups.iter().flat_map(|group| &group.members))
            .chain(self.chains.iter().flat_map(|chain| &chain.hops))
    }

    fn external_targets(&self) -> impl Iterator<Item = &String> {
        self.apps
            .values()
            .chain(self.sites.values())
            .chain(self.overrides.iter().map(|(_, target)| target))
            .chain(self.smart.iter().map(|active| &active.settings.target))
    }

    /// The custom editor must not silently redirect another feature's overrides.
    pub fn has_external_reference(&self, name: &str) -> bool {
        self.external_targets().any(|target| target == name)
    }

    // Only report names referenced by local rules. The rejected profile is never saved.
    pub fn missing_targets(&self, raw: &str) -> Vec<String> {
        let Ok(mut v) = serde_yaml::from_str::<Value>(raw) else {
            return vec![];
        };
        if v.apply_merge().is_err() || !v.is_mapping() {
            return vec![];
        }
        let mut known = std::collections::HashSet::with_capacity(
            2 + self.groups.len()
                + v["proxies"].as_sequence().map_or(0, Vec::len)
                + v["proxy-groups"].as_sequence().map_or(0, Vec::len),
        );
        known.insert("DIRECT");
        known.insert("REJECT");
        known.extend(self.groups.iter().map(|g| g.name.as_str()));
        known.extend(self.chains.iter().map(|c| c.name.as_str()));
        for key in ["proxies", "proxy-groups"] {
            if let Some(items) = v[key].as_sequence() {
                known.extend(items.iter().filter_map(|item| item["name"].as_str()));
            }
        }
        self.targets()
            .filter(|name| !known.contains(name.as_str()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect()
    }

    pub fn retain_missing(&self, missing: &mut Vec<String>) {
        if !missing.is_empty() {
            let targets: std::collections::HashSet<_> = self.targets().collect();
            let group_names: std::collections::HashSet<&str> = self
                .groups
                .iter()
                .map(|g| g.name.as_str())
                .chain(self.chains.iter().map(|c| c.name.as_str()))
                .collect();
            missing.retain(|name| targets.contains(name) && !group_names.contains(name.as_str()));
        }
    }

    pub fn retain_matching(&mut self, raw: &str) {
        if !self.overrides.is_empty()
            && let Ok(v) = serde_yaml::from_str(raw)
        {
            self.overrides.retain(|(rule, _)| rule.matches(&v))
        }
    }
}
#[cfg(test)]
impl<const N: usize> From<[(String, String); N]> for Routes {
    fn from(entries: [(String, String); N]) -> Self {
        Self {
            apps: entries.into(),
            ..Default::default()
        }
    }
}
type Result<T> = std::result::Result<T, &'static str>;

pub fn valid_field(value: &str) -> bool {
    !value.trim().is_empty()
        && value.trim() == value
        && value.len() <= 1024
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c, ',' | '(' | ')'))
}
/// An assignment alone cannot establish how an Android socket is routed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppWarning {
    Unknown,
    Shared,
    Bypass,
}

impl AppWarning {
    pub fn message(self) -> &'static str {
        let r = &t().rules;
        match self {
            Self::Shared => r.shared_uid,
            Self::Unknown => r.package_unknown,
            Self::Bypass => r.vpn_bypass,
        }
    }
}

pub fn app_warning(
    shared_uid: Option<bool>,
    enabled: bool,
    allowlist: bool,
    listed: bool,
) -> Option<AppWarning> {
    match shared_uid {
        None => Some(AppWarning::Unknown),
        Some(true) => Some(AppWarning::Shared),
        Some(false) if enabled && allowlist != listed => Some(AppWarning::Bypass),
        Some(false) => None,
    }
}

#[test]
fn app_assignment_uses_owner_then_android_scope() {
    use AppWarning::*;
    for list in [false, true] {
        for present in [false, true] {
            assert_eq!(app_warning(None, true, list, present), Some(Unknown));
            assert_eq!(app_warning(Some(true), true, list, present), Some(Shared));
            assert_eq!(app_warning(Some(false), false, list, present), None);
            assert_eq!(
                app_warning(Some(false), true, list, present),
                (list != present).then_some(Bypass)
            );
        }
    }
}

pub fn validate_process(name: &str) -> Result<()> {
    if !valid_field(name) || name.contains(['/', '\\', '*', '?', ':']) || matches!(name, "." | "..")
    {
        return Err(t().routing.process_name);
    }
    Ok(())
}

/// Names every rule may target, collected once per overlay instead of
/// rescanning `proxies`/`proxy-groups` for each checked target. Owned
/// because the overlay keeps mutating `v` while the set is in use.
fn target_names(v: &Value) -> std::collections::HashSet<String> {
    let cap = v["proxies"].as_sequence().map_or(0, Vec::len)
        + v["proxy-groups"].as_sequence().map_or(0, Vec::len);
    let mut known = std::collections::HashSet::with_capacity(cap);
    for key in ["proxies", "proxy-groups"] {
        if let Some(items) = v[key].as_sequence() {
            known.extend(
                items
                    .iter()
                    .filter_map(|item| item["name"].as_str().map(str::to_owned)),
            );
        }
    }
    known
}

fn check_target_in(known: &std::collections::HashSet<String>, target: &str) -> Result<()> {
    if matches!(target, "DIRECT" | "REJECT") {
        return Ok(());
    }
    if valid_field(target) && known.contains(target) {
        return Ok(());
    }
    Err(t().routing.missing_target)
}

fn sniff_ports(port: u16, sniff: &mut serde_yaml::Mapping, kind: &str) {
    let mut entry = serde_yaml::Mapping::new();
    entry.insert("ports".into(), Value::Sequence(vec![port.into()]));
    sniff.insert(kind.into(), Value::Mapping(entry));
}

fn sniffer_value() -> Value {
    let mut sniff = serde_yaml::Mapping::new();
    sniff_ports(80, &mut sniff, "HTTP");
    sniff_ports(443, &mut sniff, "TLS");
    sniff_ports(443, &mut sniff, "QUIC");
    let mut map = serde_yaml::Mapping::new();
    map.insert("enable".into(), true.into());
    map.insert("parse-pure-ip".into(), true.into());
    map.insert("override-destination".into(), false.into());
    map.insert("sniff".into(), Value::Mapping(sniff));
    Value::Mapping(map)
}
pub const GITHUB: &str = "GitHub";
pub fn domain(input: &str) -> Option<String> {
    let input = input.trim();
    let host = if input.contains("://") {
        let u = url::Url::parse(input).ok()?;
        if !matches!(u.scheme(), "http" | "https")
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return None;
        }
        u.domain()?.to_owned()
    } else {
        input.to_ascii_lowercase()
    };
    let host = host.strip_suffix('.').unwrap_or(&host);
    (host.len() <= 253
        && host.contains('.')
        && host.parse::<std::net::IpAddr>().is_err()
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }))
    .then(|| host.to_owned())
}

#[cfg(test)]
fn overlay(v: &mut Value, routes: &Routes) -> Result<()> {
    overlay_in(v, routes, std::path::Path::new("."))
}

const PROTECTED_PATCH_KEYS: [&str; 7] = [
    "external-controller",
    "external-controller-unix",
    "external-controller-pipe",
    "external-controller-tls",
    "external-ui",
    "external-ui-url",
    "secret",
];

fn merge_yaml(dst: &mut Value, src: Value, root: bool) {
    match (dst, src) {
        (Value::Mapping(dst_map), Value::Mapping(src_map)) => {
            for (k, v) in src_map {
                if root
                    && k.as_str()
                        .is_some_and(|name| PROTECTED_PATCH_KEYS.contains(&name))
                {
                    continue;
                }
                if let Some(existing) = dst_map.get_mut(&k) {
                    merge_yaml(existing, v, false);
                } else {
                    dst_map.insert(k, v);
                }
            }
        }
        (dst, src) => *dst = src,
    }
}

fn parsed_patch(raw: &str) -> Result<Option<Value>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let patch: Value = serde_yaml::from_str(trimmed).map_err(|_| t().routing.invalid_patch)?;
    if !patch.is_mapping() {
        return Err(t().routing.invalid_patch);
    }
    Ok(Some(patch))
}

pub fn validate_patch(raw: &str) -> Result<()> {
    parsed_patch(raw).map(|_| ())
}

pub fn apply_patch(v: &mut Value, raw: &str) -> Result<()> {
    if let Some(patch) = parsed_patch(raw)? {
        merge_yaml(v, patch, true);
    }
    Ok(())
}

pub fn overlay_in(v: &mut Value, routes: &Routes, dir: &std::path::Path) -> Result<()> {
    // Non-destructive node filtering and renaming runs before custom groups/chains
    // so downstream references see the final node names.
    apply_node_transform(v, &routes.transform)?;
    // Stage custom groups and chains before validating rule overrides so retargeted
    // subscription rules can also point at custom groups or proxy chains.
    stage_groups(v, &routes.groups)?;
    add_chains(v, &routes.chains)?;
    // Built once, after transforms/groups/chains have settled on their final
    // names, and reused by every later target check in this overlay.
    let known = if !routes.overrides.is_empty()
        || !routes.apps.is_empty()
        || !routes.sites.is_empty()
        || !routes.custom.is_empty()
        || routes.smart.is_some()
        || !routes.groups.is_empty()
    {
        target_names(v)
    } else {
        std::collections::HashSet::new()
    };
    verify_group_members(&known, &routes.groups)?;
    check_chain_cycles(v, &routes.chains)?;
    for (rule, target) in &routes.overrides {
        if !rule.matches(v) {
            return Err(t().routing.rules_changed);
        }
        check_target_in(&known, target)?;
        let replacement = rule.retarget(target).ok_or(t().routing.unsupported_rule)?;
        let lines = if rule.scope.is_empty() {
            &mut v["rules"]
        } else {
            &mut v["sub-rules"][&rule.scope]
        };
        lines[rule.index - 1] = replacement.into();
    }
    if routes.smart.is_none()
        && routes.apps.is_empty()
        && routes.sites.is_empty()
        && routes.custom.is_empty()
        && routes.rule_sets.is_empty()
        && routes.groups.is_empty()
        && routes.chains.is_empty()
        && routes.transform.is_empty()
    {
        if let Some(patch) = &routes.patch {
            apply_patch(v, patch)?;
        }
        return Ok(());
    }
    add_rule_sets(v, &routes.rule_sets)?;
    let mut rules =
        Vec::with_capacity(routes.apps.len() + routes.sites.len() + routes.custom.len());
    for (process, target) in &routes.apps {
        validate_process(process)?;
        check_target_in(&known, target)?;
        rules.push(Value::String(format!("PROCESS-NAME,{process},{target}")));
    }
    if routes
        .sites
        .keys()
        .any(|host| host != GITHUB && domain(host).as_ref() != Some(host))
    {
        return Err(t().routing.invalid_site);
    }
    let sites = expanded_sites(routes);
    for (host, target) in sites {
        check_target_in(&known, target)?;
        rules.push(Value::String(format!("DOMAIN-SUFFIX,{host},{target}")));
    }
    for rule in &routes.custom {
        check_target_in(&known, &rule.target)?;
        rules.push(rule.line(v)?.into());
    }
    if !routes.sites.is_empty() {
        v["sniffer"] = sniffer_value();
    }
    if let Some(active) = &routes.smart {
        let original = match v.get("rules").filter(|v| !v.is_null()) {
            Some(lines) => lines
                .as_sequence()
                .ok_or(t().routing.invalid_rules)?
                .as_slice(),
            None => &[],
        };
        check_target_in(&known, &active.settings.target)?;
        active.append(dir, &mut rules, original, &routes.overrides)?;
    } else {
        // `v["rules"]` is overwritten below, so move its entries into the new
        // sequence instead of cloning every profile rule.
        let original = match v.get_mut("rules").filter(|v| !v.is_null()) {
            Some(lines) => {
                let seq = lines.as_sequence_mut().ok_or(t().routing.invalid_rules)?;
                std::mem::take(seq)
            }
            None => Vec::new(),
        };
        rules.reserve(original.len());
        rules.extend(original);
    }
    v["rules"] = Value::Sequence(rules);
    if !routes.apps.is_empty() || routes.smart.as_ref().is_some_and(|s| s.settings.apps) {
        v["find-process-mode"] = "always".into();
    }
    if let Some(patch) = &routes.patch {
        apply_patch(v, patch)?;
    }
    Ok(())
}

/// Explicit entries supersede presets at the same suffix. Keep the editor
/// preview and the actual config on exactly the same expansion and ordering.
fn expanded_sites(routes: &Routes) -> Vec<(&str, &str)> {
    let mut sites = BTreeMap::new();
    if let Some(target) = routes.sites.get(GITHUB) {
        for host in [
            "github.com",
            "githubusercontent.com",
            "githubassets.com",
            "ghcr.io",
        ] {
            sites.insert(host, target.as_str());
        }
    }
    for (host, target) in &routes.sites {
        if host == GITHUB {
            continue;
        }
        sites.insert(host.as_str(), target.as_str());
    }
    let mut sites: Vec<_> = sites.into_iter().collect();
    sites.sort_by_key(|(host, _)| std::cmp::Reverse(host.len()));
    sites
}

/// Rule types a user can add on top of the profile.
pub const KINDS: [&str; 11] = [
    "DOMAIN-SUFFIX",
    "DOMAIN",
    "DOMAIN-KEYWORD",
    "IP-CIDR",
    "GEOSITE",
    "GEOIP",
    "PROCESS-NAME",
    "RULE-SET",
    "DOMAIN-WILDCARD",
    "DST-PORT",
    "NETWORK",
];
pub const GROUP_KINDS: [&str; 4] = ["select", "url-test", "fallback", "load-balance"];
pub const BEHAVIORS: [&str; 3] = ["domain", "ipcidr", "classical"];
pub const FORMATS: [&str; 3] = ["yaml", "text", "mrs"];
pub const TEST_URL: &str = "https://www.gstatic.com/generate_204";

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Custom {
    pub kind: String,
    pub value: String,
    pub target: String,
}
fn port_ranges(value: &str) -> bool {
    let port = |s: &str| {
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse::<u16>().ok())
            .flatten()
    };
    value.len() <= 512
        && value.split('/').all(|part| {
            let (start, end) = part.split_once('-').unwrap_or((part, part));
            matches!((port(start), port(end)), (Some(a), Some(b)) if a <= b)
        })
}

impl Custom {
    fn line(&self, v: &Value) -> Result<String> {
        let value = self.value.trim();
        let ok = valid_field(value)
            && match self.kind.as_str() {
                "DOMAIN" | "DOMAIN-SUFFIX" => {
                    domain(value).is_some_and(|d| d.eq_ignore_ascii_case(value))
                }
                "DOMAIN-KEYWORD" => !value.contains(char::is_whitespace),
                "IP-CIDR" => value.split_once('/').is_some_and(|(ip, bits)| {
                    let max = match ip.parse::<std::net::IpAddr>() {
                        Ok(std::net::IpAddr::V4(_)) => 32,
                        Ok(std::net::IpAddr::V6(_)) => 128,
                        Err(_) => return false,
                    };
                    bits.parse::<u8>().is_ok_and(|b| b <= max)
                }),
                "GEOSITE" | "GEOIP" => value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '!' | '@')),
                "DOMAIN-WILDCARD" => {
                    value.chars().count() <= 253
                        && value.split('.').all(|part| {
                            (1..=63).contains(&part.chars().count())
                                && part.chars().all(|c| {
                                    c.is_alphanumeric() || matches!(c, '-' | '_' | '*' | '?')
                                })
                        })
                }
                "NETWORK" => value.eq_ignore_ascii_case("tcp") || value.eq_ignore_ascii_case("udp"),
                "DST-PORT" => port_ranges(value),
                "PROCESS-NAME" => validate_process(value).is_ok(),
                "RULE-SET" => v["rule-providers"].get(value).is_some(),
                _ => false,
            };
        if !ok {
            return Err(t().routing.invalid_custom);
        }
        let suffix = if self.kind == "IP-CIDR" || self.kind == "GEOIP" {
            ",no-resolve"
        } else {
            ""
        };
        Ok(format!("{},{value},{}{suffix}", self.kind, self.target))
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RuleSet {
    pub name: String,
    pub url: String,
    pub behavior: String,
    pub format: String,
}

impl RuleSet {
    /// Shared by the editor and the final YAML overlay, which also checks the profile's names.
    pub fn valid_definition(&self) -> bool {
        valid_field(&self.name)
            && url::Url::parse(self.url.trim())
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
            && BEHAVIORS.contains(&self.behavior.as_str())
            && FORMATS.contains(&self.format.as_str())
            && !(self.format == "mrs" && self.behavior == "classical")
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Group {
    pub name: String,
    pub kind: String,
    pub members: Vec<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub interval: u32,
}

/// Maximum hops allowed in one user-defined proxy chain to avoid accidental deep recursion.
pub const MAX_CHAIN_HOPS: usize = 8;

/// Ordered proxy chain stored per profile: `hops[0]` is the entry proxy or group,
/// and `hops[1..]` are concrete profile nodes chained via Concord's `dialer-proxy`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Chain {
    pub name: String,
    pub hops: Vec<String>,
}

/// Non-destructive per-profile node keyword filters and rename rules applied at config generation.
#[derive(Default, Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NodeTransform {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rename: Vec<(String, String)>,
}

impl NodeTransform {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty() && self.rename.is_empty()
    }
    pub fn parse_keywords(raw: &str) -> Vec<String> {
        raw.split([',', '，', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    }
    pub fn format_keywords(items: &[String]) -> String {
        items.join(", ")
    }
    pub fn parse_renames(raw: &str) -> Vec<(String, String)> {
        raw.split([',', '，', '\n'])
            .filter_map(|entry| {
                let (from, to) = entry.split_once("=>")?;
                let from = from.trim();
                if from.is_empty() {
                    return None;
                }
                Some((from.to_owned(), to.trim().to_owned()))
            })
            .collect()
    }
    pub fn format_renames(items: &[(String, String)]) -> String {
        items
            .iter()
            .map(|(a, b)| format!("{a}=>{b}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn apply_node_transform(v: &mut Value, transform: &NodeTransform) -> Result<()> {
    if transform.is_empty() {
        return Ok(());
    }
    let Some(proxies) = v.get_mut("proxies").and_then(Value::as_sequence_mut) else {
        return Ok(());
    };
    if proxies.is_empty() {
        return Ok(());
    }
    let inc: Vec<String> = transform
        .include
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let exc: Vec<String> = transform
        .exclude
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let mut kept = Vec::with_capacity(proxies.len());
    let mut removed = std::collections::HashSet::new();
    let mut renamed = std::collections::HashMap::new();
    let mut used = std::collections::HashSet::with_capacity(proxies.len());

    for mut node in std::mem::take(proxies) {
        let Some(orig) = node["name"].as_str() else {
            kept.push(node);
            continue;
        };
        // Lowercasing allocates per node; only filters need it.
        if !inc.is_empty() || !exc.is_empty() {
            let lower = orig.to_ascii_lowercase();
            let pass_inc = inc.is_empty() || inc.iter().any(|k| lower.contains(k));
            let pass_exc = !exc.iter().any(|k| lower.contains(k));
            if !pass_inc || !pass_exc {
                removed.insert(orig.to_owned());
                continue;
            }
        }
        let applied = if transform.rename.is_empty() {
            None
        } else {
            let mut next = orig.to_owned();
            for (from, to) in &transform.rename {
                if !from.is_empty() {
                    next = next.replace(from, to);
                }
            }
            Some(next)
        };
        let candidate = applied.as_deref().unwrap_or(orig).trim();
        let base = if candidate.is_empty() || !valid_field(candidate) {
            orig.to_owned()
        } else {
            candidate.to_owned()
        };
        let final_name = if used.insert(base.clone()) {
            base
        } else {
            let mut chosen = base.clone();
            for n in 2u32.. {
                let cand = format!("{base} #{n}");
                if used.insert(cand.clone()) {
                    chosen = cand;
                    break;
                }
            }
            chosen
        };
        if final_name != orig {
            let orig_owned = orig.to_owned();
            node["name"] = final_name.clone().into();
            renamed.insert(orig_owned, final_name);
        }
        kept.push(node);
    }
    if kept.is_empty() {
        return Err(t().routing.transform_empty);
    }
    if !renamed.is_empty() {
        for node in &mut kept {
            if let Some(next) = node["dialer-proxy"]
                .as_str()
                .and_then(|dialer| renamed.get(dialer))
            {
                let next = next.clone();
                node["dialer-proxy"] = next.into();
            }
        }
    }
    *proxies = kept;

    if let Some(groups) = v.get_mut("proxy-groups").and_then(Value::as_sequence_mut) {
        for group in groups {
            if let Some(members) = group.get_mut("proxies").and_then(Value::as_sequence_mut) {
                if members.is_empty() {
                    members.push(Value::String("DIRECT".into()));
                    continue;
                }
                if removed.is_empty() && renamed.is_empty() {
                    continue;
                }
                let mut next_members = Vec::with_capacity(members.len());
                for item in members.drain(..) {
                    if let Some(name) = item.as_str() {
                        if removed.contains(name) {
                            continue;
                        }
                        if let Some(mapped) = renamed.get(name) {
                            next_members.push(Value::String(mapped.clone()));
                        } else {
                            next_members.push(item);
                        }
                    } else {
                        next_members.push(item);
                    }
                }
                if next_members.is_empty() {
                    next_members.push(Value::String("DIRECT".into()));
                }
                *members = next_members;
            }
        }
    }
    Ok(())
}

/// Custom groups are added to the profile's own; a name the profile already uses is refused.
/// Member existence is verified after proxy chains are registered so groups may include chains.
fn stage_groups(v: &mut Value, groups: &[Group]) -> Result<()> {
    if groups.is_empty() {
        return Ok(());
    }
    let existing: std::collections::HashSet<&str> = ["proxies", "proxy-groups"]
        .into_iter()
        .flat_map(|key| v[key].as_sequence().into_iter().flatten())
        .filter_map(|item| item["name"].as_str())
        .collect();
    let mut seen = std::collections::HashSet::with_capacity(groups.len());
    for g in groups {
        if !valid_field(&g.name)
            || matches!(g.name.as_str(), "DIRECT" | "REJECT" | "GLOBAL")
            || existing.contains(g.name.as_str())
            || !seen.insert(g.name.as_str())
        {
            return Err(t().routing.group_name);
        }
        if !GROUP_KINDS.contains(&g.kind.as_str()) || g.members.is_empty() {
            return Err(t().routing.group_members);
        }
    }
    let mut added = Vec::with_capacity(groups.len());
    for g in groups {
        let mut group = serde_yaml::Mapping::new();
        group.insert("name".into(), g.name.clone().into());
        group.insert("type".into(), g.kind.clone().into());
        group.insert(
            "proxies".into(),
            g.members
                .iter()
                .cloned()
                .map(Value::from)
                .collect::<Vec<_>>()
                .into(),
        );
        if g.kind != "select" {
            let url = if g.url.trim().is_empty() {
                TEST_URL
            } else {
                g.url.trim()
            };
            url::Url::parse(url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
                .ok_or(t().routing.group_url)?;
            group.insert("url".into(), url.into());
            group.insert("interval".into(), g.interval.clamp(30, 86400).into());
        }
        added.push(Value::Mapping(group));
    }
    match v["proxy-groups"].as_sequence_mut() {
        Some(list) => list.extend(added),
        None => v["proxy-groups"] = Value::Sequence(added),
    }
    Ok(())
}

fn verify_group_members(known: &std::collections::HashSet<String>, groups: &[Group]) -> Result<()> {
    for g in groups {
        for member in &g.members {
            if member == &g.name {
                return Err(t().routing.group_members);
            }
            check_target_in(known, member).map_err(|_| t().routing.group_members)?;
        }
    }
    Ok(())
}

fn unique_hop_name(
    base: &str,
    index: usize,
    used: &mut std::collections::HashSet<String>,
) -> String {
    let candidate = format!("{base} #{index}");
    if used.insert(candidate.clone()) {
        return candidate;
    }
    for suffix in 2u32.. {
        let alt = format!("{base} #{index}~{suffix}");
        if used.insert(alt.clone()) {
            return alt;
        }
    }
    unreachable!()
}

/// Converts user-defined proxy chains into cloned Concord `proxies` entries wired with
/// `dialer-proxy` (Concord removed `type: relay`). Original profile nodes are left untouched.
fn add_chains(v: &mut Value, chains: &[Chain]) -> Result<()> {
    if chains.is_empty() {
        return Ok(());
    }
    // Index the profile proxies by name instead of cloning every node up
    // front; only the few templates actually used as hops are cloned below.
    let proxies_seq: &[Value] = v["proxies"].as_sequence().map(Vec::as_slice).unwrap_or(&[]);
    let mut proxy_index: std::collections::HashMap<&str, &serde_yaml::Mapping> =
        std::collections::HashMap::with_capacity(proxies_seq.len());
    let mut used_names: std::collections::HashSet<String> =
        std::collections::HashSet::with_capacity(
            proxies_seq.len() + v["proxy-groups"].as_sequence().map_or(0, Vec::len),
        );
    for p in proxies_seq {
        if let Some(name) = p["name"].as_str() {
            used_names.insert(name.to_owned());
            if let Some(mapping) = p.as_mapping() {
                proxy_index.entry(name).or_insert(mapping);
            }
        }
    }
    let group_names: std::collections::HashSet<&str> = v["proxy-groups"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(|g| g["name"].as_str())
        .collect();
    used_names.extend(group_names.iter().map(|name| (*name).to_owned()));
    // Reserve every chain's public name upfront so an intermediate hop can never collide with it.
    for chain in chains {
        if !valid_field(&chain.name)
            || matches!(chain.name.as_str(), "DIRECT" | "REJECT" | "GLOBAL")
            || !used_names.insert(chain.name.clone())
        {
            return Err(t().routing.chain_name);
        }
        if chain.hops.len() < 2 || chain.hops.len() > MAX_CHAIN_HOPS {
            return Err(t().routing.chain_hops);
        }
        let mut hop_seen = std::collections::HashSet::new();
        for hop in &chain.hops {
            if !valid_field(hop)
                || hop == &chain.name
                || matches!(hop.as_str(), "DIRECT" | "REJECT" | "GLOBAL")
                || !hop_seen.insert(hop.as_str())
            {
                return Err(t().routing.chain_hops);
            }
        }
    }
    let mut added: Vec<Value> =
        Vec::with_capacity(chains.iter().map(|c| c.hops.len().saturating_sub(1)).sum());
    let mut defined_chains = std::collections::HashSet::with_capacity(chains.len());
    let mut added_index: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for chain in chains {
        let entry = &chain.hops[0];
        let entry_mapping = proxy_index
            .get(entry.as_str())
            .copied()
            .or_else(|| added_index.get(entry).and_then(|&i| added[i].as_mapping()));
        let entry_exists = entry_mapping.is_some()
            || group_names.contains(entry.as_str())
            || defined_chains.contains(entry.as_str());
        if !entry_exists {
            return Err(t().routing.chain_missing);
        }
        let mut prev_name = entry.clone();
        let mut prev_udp_disabled =
            entry_mapping.is_some_and(|m| m.get("udp") == Some(&Value::Bool(false)));
        for (offset, hop) in chain.hops[1..].iter().enumerate() {
            let Some(template) = proxy_index.get(hop.as_str()).copied() else {
                if group_names.contains(hop.as_str()) || defined_chains.contains(hop.as_str()) {
                    return Err(t().routing.chain_hops);
                }
                return Err(t().routing.chain_missing);
            };
            let is_exit = offset + 2 == chain.hops.len();
            let hop_name = if is_exit {
                chain.name.clone()
            } else {
                unique_hop_name(&chain.name, offset + 2, &mut used_names)
            };
            let mut cloned = template.clone();
            cloned.insert("name".into(), hop_name.clone().into());
            cloned.insert("dialer-proxy".into(), prev_name.into());
            let hop_udp_disabled = cloned.get("udp") == Some(&Value::Bool(false));
            if prev_udp_disabled {
                cloned.insert("udp".into(), Value::Bool(false));
            }
            prev_udp_disabled = prev_udp_disabled || hop_udp_disabled;
            added_index.insert(hop_name.clone(), added.len());
            prev_name = hop_name;
            added.push(Value::Mapping(cloned));
        }
        defined_chains.insert(chain.name.as_str());
    }
    match v["proxies"].as_sequence_mut() {
        Some(list) => list.extend(added),
        None => v["proxies"] = Value::Sequence(added),
    }
    Ok(())
}

/// Rejects circular references across chains, groups, and dialer-proxy links before invoking Concord.
fn check_chain_cycles(v: &Value, chains: &[Chain]) -> Result<()> {
    if chains.is_empty() {
        return Ok(());
    }
    let mut edges: std::collections::HashMap<&str, Vec<&str>> =
        std::collections::HashMap::with_capacity(
            v["proxies"].as_sequence().map_or(0, Vec::len)
                + v["proxy-groups"].as_sequence().map_or(0, Vec::len),
        );
    for p in v["proxies"].as_sequence().into_iter().flatten() {
        if let (Some(name), Some(dialer)) = (p["name"].as_str(), p["dialer-proxy"].as_str()) {
            edges.entry(name).or_default().push(dialer);
        }
    }
    for g in v["proxy-groups"].as_sequence().into_iter().flatten() {
        if let Some(name) = g["name"].as_str() {
            edges.entry(name).or_default().extend(
                g["proxies"]
                    .as_sequence()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            );
        }
    }
    // 0 = unvisited, 1 = visiting (on stack), 2 = finished
    let mut state: std::collections::HashMap<&str, u8> = std::collections::HashMap::new();
    fn dfs<'a>(
        node: &'a str,
        edges: &std::collections::HashMap<&'a str, Vec<&'a str>>,
        state: &mut std::collections::HashMap<&'a str, u8>,
    ) -> bool {
        match state.get(node).copied().unwrap_or(0) {
            1 => return true,
            2 => return false,
            _ => {}
        }
        state.insert(node, 1);
        if let Some(nexts) = edges.get(node) {
            for &next in nexts {
                if dfs(next, edges, state) {
                    return true;
                }
            }
        }
        state.insert(node, 2);
        false
    }
    for chain in chains {
        if dfs(chain.name.as_str(), &edges, &mut state) {
            return Err(t().routing.chain_cycle);
        }
    }
    Ok(())
}

fn add_rule_sets(v: &mut Value, sets: &[RuleSet]) -> Result<()> {
    if sets.is_empty() {
        return Ok(());
    }
    if v["rule-providers"].is_null() {
        v["rule-providers"] = Value::Mapping(Default::default());
    }
    let providers = v["rule-providers"]
        .as_mapping_mut()
        .ok_or(t().routing.invalid_rule_set)?;
    for (index, set) in sets.iter().enumerate() {
        if !set.valid_definition() || providers.contains_key(set.name.as_str()) {
            return Err(t().routing.invalid_rule_set);
        }
        let ext = if set.format == "text" {
            "txt"
        } else {
            &set.format
        };
        let mut entry = serde_yaml::Mapping::new();
        entry.insert("type".into(), "http".into());
        entry.insert("url".into(), set.url.trim().into());
        entry.insert("behavior".into(), set.behavior.clone().into());
        entry.insert("format".into(), set.format.clone().into());
        entry.insert("interval".into(), 86400.into());
        entry.insert(
            "path".into(),
            format!("./providers/custom-rule-{index}.{ext}").into(),
        );
        providers.insert(set.name.clone().into(), Value::Mapping(entry));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Rule {
    pub scope: String,
    pub index: usize,
    pub line: String,
    pub category: usize,
}
impl Rule {
    pub fn matches(&self, v: &Value) -> bool {
        let lines = if self.scope.is_empty() {
            &v["rules"]
        } else {
            &v["sub-rules"][&self.scope]
        };
        self.index > 0
            && lines
                .get(self.index - 1)
                .and_then(Value::as_str)
                .map(str::trim)
                == Some(&self.line)
    }
    fn target_slot(parts: &[&str]) -> Option<usize> {
        let kind = parts.first()?.trim().to_ascii_uppercase();
        let i = match kind.as_str() {
            "MATCH" | "FINAL" => 1,
            "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "GEOSITE"
            | "GEOIP" | "IP-CIDR" | "IP-CIDR6" | "DST-PORT" | "SRC-PORT" | "NETWORK"
            | "PROCESS-PATH" | "RULE-SET" | "IN-NAME" | "IN-PORT" | "SRC-IP-CIDR" | "IP-ASN"
            | "UID" => 2,
            _ => return None,
        };
        if parts.len() != i + 1
            && !(parts.len() == i + 2 && parts[i + 1].trim().eq_ignore_ascii_case("no-resolve"))
        {
            return None;
        }
        Some(i)
    }
    pub fn original_target(&self) -> Option<&str> {
        let parts: Vec<_> = self.line.split(',').collect();
        Some(parts[Self::target_slot(&parts)?].trim())
    }
    // Keep the original condition, position and optional no-resolve flag intact.
    pub fn retarget(&self, target: &str) -> Option<String> {
        let mut parts: Vec<_> = self.line.split(',').collect();
        let i = Self::target_slot(&parts)?;
        parts[i] = target;
        Some(parts.join(","))
    }
    fn category(line: &str) -> usize {
        fn starts_with_ci(s: &str, prefix: &str) -> bool {
            s.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        }
        fn contains_ci(s: &str, needle: &str) -> bool {
            !needle.is_empty()
                && needle.len() <= s.len()
                && s.as_bytes()
                    .windows(needle.len())
                    .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
        }
        if contains_ci(line, "PROCESS-NAME")
            || contains_ci(line, "PROCESS-PATH")
            || starts_with_ci(line, "UID,")
        {
            1
        } else if [
            "DOMAIN", "GEOSITE", "RULE-SET", "DST-PORT", "NETWORK", "IN-NAME", "IN-PORT", "SERVICE",
        ]
        .iter()
        .any(|k| {
            starts_with_ci(line, k)
                || line
                    .as_bytes()
                    .iter()
                    .enumerate()
                    .any(|(i, &b)| b == b'(' && starts_with_ci(&line[i + 1..], k))
        }) {
            2
        } else {
            3
        }
    }
    pub fn process(&self) -> Option<&str> {
        let mut parts = self.line.split(',').map(str::trim);
        if !parts.next()?.eq_ignore_ascii_case("PROCESS-NAME") {
            return None;
        }
        parts.next().filter(|name| validate_process(name).is_ok())
    }
}
/// Borrowed-prefix view of `scope`: its first 80 chars, without allocating.
fn rule_scope(scope: &str) -> &str {
    scope
        .char_indices()
        .nth(80)
        .map_or(scope, |(byte, _)| &scope[..byte])
}

fn push_rule(out: &mut Vec<Rule>, scope: &str, index: usize, line: String) {
    out.push(Rule {
        scope: scope.to_owned(),
        index: index + 1,
        category: Rule::category(&line),
        line,
    });
}

fn rule_capacity(value: &serde_json::Value) -> usize {
    let count = |v: &serde_json::Value| v.as_array().map_or(0, Vec::len);
    count(&value["rules"])
        + value["sub-rules"]
            .as_object()
            .map_or(0, |sub| sub.values().map(count).sum::<usize>())
}

pub fn imported(value: &serde_json::Value) -> Vec<Rule> {
    let capacity = rule_capacity(value);
    let mut out = Vec::with_capacity(capacity);
    let mut add = |scope: &str, lines: &serde_json::Value| {
        let scope = rule_scope(scope);
        for (index, line) in lines.as_array().into_iter().flatten().enumerate() {
            if let Some(line) = line.as_str() {
                push_rule(&mut out, scope, index, line.trim().to_owned());
            }
        }
    };
    add("", &value["rules"]);
    if let Some(sub) = value["sub-rules"].as_object() {
        for (scope, lines) in sub {
            add(scope, lines)
        }
    }
    out
}

/// Owned counterpart of [`imported`] for an exclusively owned profile value:
/// the `rules`/`sub-rules` entries are removed and their strings moved into
/// the returned rules instead of copied. All other fields stay in `value`
/// for the caller to read afterwards.
pub(crate) fn imported_owned(value: &mut serde_json::Value) -> Vec<Rule> {
    let capacity = rule_capacity(value);
    let Some(map) = value.as_object_mut() else {
        return Vec::new();
    };
    let top = map.remove("rules");
    let sub = map.remove("sub-rules");
    let mut out = Vec::with_capacity(capacity);
    if let Some(top) = top {
        add_owned(&mut out, "", top);
    }
    if let Some(serde_json::Value::Object(sub_map)) = sub {
        for (scope, lines) in sub_map {
            add_owned(&mut out, &scope, lines);
        }
    }
    out
}

fn add_owned(out: &mut Vec<Rule>, scope: &str, lines: serde_json::Value) {
    let scope = rule_scope(scope);
    if let serde_json::Value::Array(lines) = lines {
        for (index, line) in lines.into_iter().enumerate() {
            if let serde_json::Value::String(line) = line {
                // Avoid retaining padding from very large quoted scalars.
                let trimmed = line.trim();
                let line = if trimmed.len() == line.len() {
                    line
                } else {
                    trimmed.to_owned()
                };
                push_rule(out, scope, index, line);
            }
        }
    }
}

/// Formats custom rules as one `TYPE,VALUE,TARGET` rule per line for export.
pub fn export_custom_rules(rules: &[Custom]) -> String {
    rules
        .iter()
        .map(|r| format!("{},{},{}", r.kind, r.value, r.target))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Why a batch of custom rules is refused as a whole, so that a half-understood batch never
/// lands behind the rules the user already has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchRulesError {
    /// The 1-based line of the pasted text, comments and blank lines included, that is no rule.
    Line(usize),
    /// No line holds a rule.
    Empty,
}

/// Parses newline-separated `TYPE,VALUE,TARGET[,no-resolve]` custom rules, ignoring blank lines and `#` comments.
/// A line that is not a rule refuses the batch and names that line.
pub fn parse_custom_rules_batch(input: &str) -> std::result::Result<Vec<Custom>, BatchRulesError> {
    let mut out = Vec::new();
    for (number, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        let valid_len =
            parts.len() == 3 || (parts.len() == 4 && parts[3].eq_ignore_ascii_case("no-resolve"));
        let kind = parts[0].to_ascii_uppercase();
        if !valid_len
            || !KINDS.contains(&kind.as_str())
            || !valid_field(parts[1])
            || !valid_field(parts[2])
        {
            return Err(BatchRulesError::Line(number + 1));
        }
        out.push(Custom {
            kind,
            value: parts[1].to_owned(),
            target: parts[2].to_owned(),
        });
    }
    if out.is_empty() {
        return Err(BatchRulesError::Empty);
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSource {
    Site,
    Custom,
    Profile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleMatch {
    pub source: MatchSource,
    pub line: String,
    pub target: String,
    pub saw_dynamic: bool,
}

fn ip_in_cidr(ip: std::net::IpAddr, cidr: &str) -> bool {
    let Some((net_str, bits_str)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(net), Ok(bits)) = (
        net_str.trim().parse::<std::net::IpAddr>(),
        bits_str.trim().parse::<u8>(),
    ) else {
        return false;
    };
    match (ip, net) {
        (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) if bits <= 32 => {
            if bits == 0 {
                return true;
            }
            let mask = u32::MAX << (32 - bits);
            (u32::from(a) & mask) == (u32::from(b) & mask)
        }
        (std::net::IpAddr::V6(a), std::net::IpAddr::V6(b)) if bits <= 128 => {
            if bits == 0 {
                return true;
            }
            let mask = u128::MAX << (128 - bits);
            (u128::from(a) & mask) == (u128::from(b) & mask)
        }
        _ => false,
    }
}

// Concord applies a case-insensitive glob to the full ASCII hostname. A
// star can cross dots and match zero characters. A question mark matches one.
// Track only the last star, avoiding recursion on repeated wildcards.
fn wildcard_matches(pattern: &str, host: &str) -> bool {
    let (p, h) = (pattern.as_bytes(), host.as_bytes());
    let (mut i, mut j) = (0, 0);
    let mut star = None;
    while j < h.len() {
        if p.get(i) == Some(&b'*') {
            i += 1;
            star = Some((i, j));
        } else if p
            .get(i)
            .is_some_and(|v| *v == b'?' || v.eq_ignore_ascii_case(&h[j]))
        {
            i += 1;
            j += 1;
        } else if let Some((resume, previous)) = star {
            i = resume;
            j = previous + 1;
            star = Some((resume, j));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|v| *v == b'*')
}

fn domain_suffix_matches(host: &str, suffix: &str) -> bool {
    let suffix = suffix.trim().trim_start_matches('.');
    host.eq_ignore_ascii_case(suffix)
        || (host.len() > suffix.len()
            && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
            && host[host.len() - suffix.len()..].eq_ignore_ascii_case(suffix))
}

fn eval_rule_line(
    kind: &str,
    value: &str,
    host: Option<&str>,
    ip: Option<std::net::IpAddr>,
) -> Option<bool> {
    match kind {
        "DOMAIN" => Some(host.is_some_and(|h| h.eq_ignore_ascii_case(value))),
        "DOMAIN-SUFFIX" => Some(host.is_some_and(|h| domain_suffix_matches(h, value))),
        "DOMAIN-KEYWORD" => {
            Some(host.is_some_and(|h| h.to_ascii_lowercase().contains(&value.to_ascii_lowercase())))
        }
        "DOMAIN-WILDCARD" => Some(host.is_some_and(|h| wildcard_matches(value, h))),
        "IP-CIDR" | "IP-CIDR6" => Some(ip.is_some_and(|addr| ip_in_cidr(addr, value))),
        "MATCH" | "FINAL" => Some(true),
        // Process, port, network, Geo and logical rules need runtime context.
        _ => None,
    }
}

/// Simulates static rule evaluation for a user-supplied domain, URL, or IP address
/// in the exact precedence order used by `overlay_in`: site routes -> custom rules -> profile rules.
pub fn match_rule(input: &str, routes: &Routes, profile_rules: &[Rule]) -> Option<RuleMatch> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let ip = trimmed.parse::<std::net::IpAddr>().ok();
    let host = if ip.is_some() {
        None
    } else {
        domain(trimmed).or_else(|| {
            let bare = trimmed
                .split_once(':')
                .map_or(trimmed, |(h, _)| h)
                .trim_matches('.');
            domain(bare)
        })
    };
    if ip.is_none() && host.is_none() {
        return None;
    }
    let host_ref = host.as_deref();

    // 1. Site routes (longest suffix first, expanding built-in GitHub preset).
    let sites = expanded_sites(routes);
    // The query lacks an application identity. A package override or a patch
    // that replaces the generated rules can change the live outcome.
    let mut saw_dynamic =
        !routes.apps.is_empty() || routes.patch.as_ref().is_some_and(|v| !v.trim().is_empty());
    for (suffix, target) in sites {
        if host_ref.is_some_and(|h| domain_suffix_matches(h, suffix)) {
            return Some(RuleMatch {
                source: MatchSource::Site,
                line: format!("DOMAIN-SUFFIX,{suffix},{target}"),
                target: target.to_owned(),
                saw_dynamic,
            });
        }
    }

    // 2. Custom rules in user order.
    for rule in &routes.custom {
        let kind = rule.kind.to_ascii_uppercase();
        match eval_rule_line(&kind, rule.value.trim(), host_ref, ip) {
            Some(true) => {
                return Some(RuleMatch {
                    source: MatchSource::Custom,
                    line: format!("{},{},{}", rule.kind, rule.value, rule.target),
                    target: rule.target.clone(),
                    saw_dynamic,
                });
            }
            None => saw_dynamic = true,
            Some(false) => {}
        }
    }

    saw_dynamic |= routes.smart.is_some();
    // 3. Main-scope profile rules, applying any saved retarget override.
    // Indexed once so each profile rule is an O(1) lookup instead of a scan
    // over every saved override; first saved target wins, as in `target`.
    let mut override_targets: std::collections::HashMap<&Rule, &str> =
        std::collections::HashMap::with_capacity(routes.overrides.len());
    for (saved, target) in &routes.overrides {
        override_targets.entry(saved).or_insert(target.as_str());
    }
    for rule in profile_rules.iter().filter(|r| r.scope.is_empty()) {
        let line = override_targets
            .get(rule)
            .copied()
            .and_then(|target| rule.retarget(target))
            .unwrap_or_else(|| rule.line.clone());
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        let Some(kind_raw) = parts.first() else {
            continue;
        };
        let kind = kind_raw.to_ascii_uppercase();
        if matches!(kind.as_str(), "MATCH" | "FINAL") {
            let target = parts.get(1).copied().unwrap_or_default().to_owned();
            return Some(RuleMatch {
                source: MatchSource::Profile,
                line,
                target,
                saw_dynamic,
            });
        }
        if parts.len() < 3 {
            continue;
        }
        match eval_rule_line(&kind, parts[1], host_ref, ip) {
            Some(true) => {
                let target = parts[2].to_owned();
                return Some(RuleMatch {
                    source: MatchSource::Profile,
                    line,
                    target,
                    saw_dynamic,
                });
            }
            None => saw_dynamic = true,
            Some(false) => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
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
        let raw =
            "rules: ['MATCH,DIRECT']\nsub-rules: {A: ['IP-CIDR,10.0.0.0/8,REJECT,no-resolve']}";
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

        let fresh =
            || -> Value { serde_yaml::from_str("proxies: [{name: A}]\nrules: []").unwrap() };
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
                                let p = u16::from_be_bytes([
                                    host[host.len() - 2],
                                    host[host.len() - 1],
                                ]);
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
