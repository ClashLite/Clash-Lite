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
mod tests;
