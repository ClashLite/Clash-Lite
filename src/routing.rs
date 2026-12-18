use crate::i18n::t;
use serde_yaml::Value;
use std::collections::BTreeMap;

#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Routes {
    // The original on-disk map was keyed by executable. A colon cannot occur in one.
    #[serde(default, rename = ":rules", skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<(Rule, String)>,
    #[serde(default, rename = ":sites", skip_serializing_if = "BTreeMap::is_empty")]
    pub sites: BTreeMap<String, String>,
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
    if target != "DIRECT"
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

pub fn overlay(v: &mut Value, routes: &Routes) -> Result<()> {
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
    if routes.apps.is_empty() && routes.sites.is_empty() {
        return Ok(());
    }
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
    if !routes.sites.is_empty() {
        v["sniffer"] = serde_yaml::to_value(serde_json::json!({
            "enable":true, "parse-pure-ip":true, "override-destination":false,
            "sniff":{"HTTP":{"ports":[80]},"TLS":{"ports":[443]},"QUIC":{"ports":[443]}}
        }))
        .map_err(|_| t().routing.sniffer_failed)?;
    }
    if let Some(original) = v.get("rules").filter(|v| !v.is_null()) {
        rules.extend_from_slice(original.as_sequence().ok_or(t().routing.invalid_rules)?);
    }
    v["rules"] = Value::Sequence(rules);
    if !routes.apps.is_empty() {
        v["find-process-mode"] = "always".into();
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
}
