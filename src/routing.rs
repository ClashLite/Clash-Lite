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
    #[serde(default, rename = ":patch", skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(flatten)]
    pub apps: BTreeMap<String, String>,
}
impl Routes {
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
    }

    // Only report names referenced by local rules. The rejected profile is never saved.
    pub fn missing_targets(&self, raw: &str) -> Vec<String> {
        let Ok(mut v) = serde_yaml::from_str::<Value>(raw) else {
            return vec![];
        };
        if v.apply_merge().is_err() || !v.is_mapping() {
            return vec![];
        }
        let mut known = std::collections::HashSet::from(["DIRECT", "REJECT"]);
        known.extend(self.groups.iter().map(|g| g.name.as_str()));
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
            missing.retain(|name| {
                targets.contains(name) && !self.groups.iter().any(|g| g.name == *name)
            });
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
pub fn validate_process(name: &str) -> Result<()> {
    if !valid_field(name) || name.contains(['/', '\\', '*', '?', ':']) || matches!(name, "." | "..")
    {
        return Err(t().routing.process_name);
    }
    Ok(())
}

fn check_target(v: &Value, target: &str) -> Result<()> {
    if !matches!(target, "DIRECT" | "REJECT")
        && (!valid_field(target)
            || !["proxy-groups", "proxies"].iter().any(|key| {
                v[*key]
                    .as_sequence()
                    .is_some_and(|groups| groups.iter().any(|g| g["name"].as_str() == Some(target)))
            }))
    {
        return Err(t().routing.missing_target);
    }
    Ok(())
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

pub fn apply_patch(v: &mut Value, raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let patch: Value = serde_yaml::from_str(trimmed).map_err(|_| t().routing.invalid_patch)?;
    if !patch.is_mapping() {
        return Err(t().routing.invalid_patch);
    }
    merge_yaml(v, patch, true);
    Ok(())
}

pub fn overlay_in(v: &mut Value, routes: &Routes, dir: &std::path::Path) -> Result<()> {
    // Retargeted subscription rules can reference a group created in this overlay.
    add_groups(v, &routes.groups)?;
    for (rule, target) in &routes.overrides {
        if !rule.matches(v) {
            return Err(t().routing.rules_changed);
        }
        check_target(v, target)?;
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
    {
        if let Some(patch) = &routes.patch {
            apply_patch(v, patch)?;
        }
        return Ok(());
    }
    add_rule_sets(v, &routes.rule_sets)?;
    let mut rules = Vec::new();
    for (process, target) in &routes.apps {
        validate_process(process)?;
        check_target(v, target)?;
        rules.push(Value::String(format!("PROCESS-NAME,{process},{target}")));
    }
    let mut sites = BTreeMap::new();
    if let Some(target) = routes.sites.get(GITHUB) {
        for host in [
            "github.com",
            "githubusercontent.com",
            "githubassets.com",
            "ghcr.io",
        ] {
            sites.insert(host, target);
        }
    }
    for (host, target) in &routes.sites {
        if host == GITHUB {
            continue;
        }
        if domain(host).as_ref() != Some(host) {
            return Err(t().routing.invalid_site);
        }
        sites.insert(host.as_str(), target);
    }
    let mut sites: Vec<_> = sites.into_iter().collect();
    sites.sort_by_key(|(host, _)| std::cmp::Reverse(host.len()));
    for (host, target) in sites {
        check_target(v, target)?;
        rules.push(Value::String(format!("DOMAIN-SUFFIX,{host},{target}")));
    }
    for rule in &routes.custom {
        check_target(v, &rule.target)?;
        rules.push(rule.line(v)?.into());
    }
    if !routes.sites.is_empty() {
        v["sniffer"] = serde_yaml::to_value(serde_json::json!({
            "enable":true, "parse-pure-ip":true, "override-destination":false,
            "sniff":{"HTTP":{"ports":[80]},"TLS":{"ports":[443]},"QUIC":{"ports":[443]}}
        }))
        .map_err(|_| t().routing.sniffer_failed)?;
    }
    let original = match v.get("rules").filter(|v| !v.is_null()) {
        Some(lines) => lines
            .as_sequence()
            .ok_or(t().routing.invalid_rules)?
            .as_slice(),
        None => &[],
    };
    if let Some(active) = &routes.smart {
        check_target(v, &active.settings.target)?;
        active.append(dir, &mut rules, original, &routes.overrides)?;
    } else {
        rules.extend_from_slice(original);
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

/// Rule types a user can add on top of the profile.
pub const KINDS: [&str; 8] = [
    "DOMAIN-SUFFIX",
    "DOMAIN",
    "DOMAIN-KEYWORD",
    "IP-CIDR",
    "GEOSITE",
    "GEOIP",
    "PROCESS-NAME",
    "RULE-SET",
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
impl Custom {
    fn line(&self, v: &Value) -> Result<String> {
        let value = self.value.trim();
        let ok = valid_field(value)
            && match self.kind.as_str() {
                "DOMAIN" | "DOMAIN-SUFFIX" => domain(value).is_some_and(|d| d == value),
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

fn named(v: &Value, key: &str, name: &str) -> bool {
    v[key]
        .as_sequence()
        .is_some_and(|items| items.iter().any(|g| g["name"].as_str() == Some(name)))
}

/// Custom groups are added to the profile's own; a name the profile already uses is refused.
fn add_groups(v: &mut Value, groups: &[Group]) -> Result<()> {
    if groups.is_empty() {
        return Ok(());
    }
    let mut seen = std::collections::HashSet::new();
    for g in groups {
        if !valid_field(&g.name)
            || matches!(g.name.as_str(), "DIRECT" | "REJECT" | "GLOBAL")
            || named(v, "proxies", &g.name)
            || named(v, "proxy-groups", &g.name)
            || !seen.insert(g.name.as_str())
        {
            return Err(t().routing.group_name);
        }
        if !GROUP_KINDS.contains(&g.kind.as_str()) || g.members.is_empty() {
            return Err(t().routing.group_members);
        }
    }
    let mut added = Vec::new();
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
    for g in groups {
        for member in &g.members {
            if member == &g.name {
                return Err(t().routing.group_members);
            }
            check_target(v, member).map_err(|_| t().routing.group_members)?;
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
        let url_ok = url::Url::parse(set.url.trim())
            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
        if !valid_field(&set.name)
            || providers.contains_key(set.name.as_str())
            || !url_ok
            || !BEHAVIORS.contains(&set.behavior.as_str())
            || !FORMATS.contains(&set.format.as_str())
            || (set.format == "mrs" && set.behavior == "classical")
        {
            return Err(t().routing.invalid_rule_set);
        }
        let ext = if set.format == "text" {
            "txt"
        } else {
            &set.format
        };
        let entry = serde_json::json!({
            "type": "http",
            "url": set.url.trim(),
            "behavior": set.behavior,
            "format": set.format,
            "interval": 86400,
            "path": format!("./providers/custom-rule-{index}.{ext}"),
        });
        providers.insert(
            set.name.clone().into(),
            serde_yaml::to_value(entry).map_err(|_| t().routing.invalid_rule_set)?,
        );
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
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
    // Keep the original condition, position and optional no-resolve flag intact.
    pub fn retarget(&self, target: &str) -> Option<String> {
        let mut parts: Vec<_> = self.line.split(',').collect();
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
        parts[i] = target;
        Some(parts.join(","))
    }
    fn category(line: &str) -> usize {
        let upper = line.to_ascii_uppercase();
        if upper.contains("PROCESS-NAME")
            || upper.contains("PROCESS-PATH")
            || upper.starts_with("UID,")
        {
            1
        } else if [
            "DOMAIN", "GEOSITE", "RULE-SET", "DST-PORT", "NETWORK", "IN-NAME", "IN-PORT", "SERVICE",
        ]
        .iter()
        .any(|k| upper.starts_with(k) || upper.contains(&format!("({k}")))
        {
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
pub fn imported(value: &serde_json::Value) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut add = |scope: &str, lines: &serde_json::Value| {
        for (index, line) in lines.as_array().into_iter().flatten().enumerate() {
            if let Some(line) = line.as_str() {
                out.push(Rule {
                    scope: scope.chars().take(80).collect(),
                    index: index + 1,
                    line: line.trim().to_owned(),
                    category: Rule::category(line.trim()),
                });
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
}
