use crate::platform::{Process, executable};
use crate::preferences::Preferences;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
fn no_port() -> &'static str {
    crate::i18n::t().core.no_port
}
fn invalid() -> &'static str {
    crate::i18n::t().core.invalid_yaml
}
fn io() -> &'static str {
    crate::i18n::t().core.io
}
fn lost() -> &'static str {
    crate::i18n::t().core.lost
}
const SHORT: Duration = Duration::from_millis(150);
// Private, link-local and loopback ranges. Public addresses stay rejected.
const LAN_RANGES: [&str; 8] = [
    "127.0.0.0/8",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
];

/// The address other devices would use to reach this machine, if there is a route.
pub fn lan_address() -> Option<std::net::IpAddr> {
    // Connecting a UDP socket only selects a route; no packet is sent.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Files {
    #[serde(skip)]
    pub exe: PathBuf,
    #[serde(skip)]
    pub(crate) bundled_geo: Option<PathBuf>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[serde(skip)]
    pub(crate) tun_grant: Option<crate::platform::TunGrant>,
    pub yaml: PathBuf,
    #[serde(default)]
    pub profiles: crate::subscriptions::Catalog,
    #[serde(default)]
    pub prefs: Preferences,
    #[serde(default)]
    pub dns: crate::dns::Settings,
    /// Extra hosts that skip the system proxy.
    #[serde(default)]
    pub bypass: Vec<String>,
}

fn check(path: &Path, ext: &[&str]) -> Result<()> {
    if !path.is_absolute()
        || !path.is_file()
        || !ext
            .iter()
            .any(|e| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(e)))
    {
        return Err(crate::i18n::t().core.invalid_files);
    }
    Ok(())
}

impl Process {
    fn verify(
        &mut self,
        timeout: Duration,
        timeout_error: &'static str,
        error: &'static str,
    ) -> Result<()> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().map_err(|_| error)? {
                return if status.success() { Ok(()) } else { Err(error) };
            }
            if start.elapsed() > timeout {
                return Err(timeout_error);
            }
            sleep(Duration::from_millis(30))
        }
    }
}

/// Caps Concord's Tokio worker pool at 4 threads on high-core desktops so
/// per-worker stacks and allocator magazines do not inflate idle footprint
/// without starving TUN, DNS, and controller streams under concurrent load.
pub(crate) fn core_worker_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4))
}

fn command(exe: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir).stdout(Stdio::null());
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("CLASH_")
        {
            cmd.env_remove(name);
        }
    }
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        cmd.env("TOKIO_WORKER_THREADS", core_worker_threads().to_string());
    }
    #[cfg(target_os = "macos")]
    if std::env::var_os("MallocMaxMagazines").is_none() {
        cmd.env("MallocMaxMagazines", "2");
    }
    #[cfg(target_os = "macos")]
    crate::mac_lite::remove_injected_agent_malloc(
        &mut cmd,
        std::env::var_os(crate::mac_lite::AGENT_MALLOC_MARKER).as_deref(),
    );
    cmd
}

fn free() -> Result<TcpListener> {
    TcpListener::bind((LOCAL, 0)).map_err(|_| no_port())
}
pub const DEFAULT_PORT: u16 = 7890;
/// Top-level keys of a profile the app runs. Everything else (DNS, TUN, listeners,
/// controller, logging...) is owned by the app's own settings, so a profile value for it
/// never takes effect. The configuration check screens only these keys.
pub(crate) const PROFILE_KEYS: &[&str] = &[
    "mode",
    "port",
    "socks-port",
    "mixed-port",
    "ipv6",
    "proxies",
    "proxy-providers",
    "rule-providers",
    "proxy-groups",
    "rules",
    "sub-rules",
    "hosts",
    "authentication",
    "unified-delay",
    "tcp-concurrent",
    "find-process-mode",
    "global-client-fingerprint",
];

#[derive(Debug)]
struct Reservation {
    number: u16,
    _tcp: TcpListener,
    _udp: Option<UdpSocket>,
}

fn port_busy() -> &'static str {
    let text = &crate::i18n::t().core;
    if cfg!(target_os = "android") {
        text.android_port_busy
    } else {
        text.port_busy
    }
}

// Keep the candidates reserved until the validated config is handed to Concord.
fn reserve(
    first: u16,
    api: u16,
    udp: bool,
    preferred: &[u16],
    fallback: bool,
) -> Result<Reservation> {
    let mut error = port_busy();
    for number in first..=first.saturating_add(if fallback { 255 } else { 0 }) {
        if number == api || (number != first && preferred.contains(&number)) {
            continue;
        }
        let bind = || -> std::io::Result<Reservation> {
            let addr = (LOCAL, number);
            Ok(Reservation {
                number,
                _tcp: TcpListener::bind(addr)?,
                _udp: udp.then(|| UdpSocket::bind(addr)).transpose()?,
            })
        };
        match bind() {
            Ok(reservation) => return Ok(reservation),
            Err(e) => {
                error = match e.kind() {
                    std::io::ErrorKind::AddrInUse => port_busy(),
                    std::io::ErrorKind::PermissionDenied => crate::i18n::t().core.port_denied,
                    _ => no_port(),
                }
            }
        }
    }
    Err(error)
}

// Never let a subscription choose a file to read or overwrite.
fn providers(v: &mut Value) -> Result<()> {
    for key in ["rule-providers", "proxy-providers"] {
        let Some(entries) = v.get_mut(key) else {
            continue;
        };
        for (index, (name, entry)) in entries
            .as_mapping_mut()
            .ok_or(invalid())?
            .iter_mut()
            .enumerate()
        {
            name.as_str().filter(|s| !s.is_empty()).ok_or(invalid())?;
            let fields = entry.as_mapping_mut().ok_or(invalid())?;
            fields.remove("path");
            match fields.get("type").and_then(Value::as_str) {
                Some("http") => {
                    fields
                        .get("url")
                        .and_then(Value::as_str)
                        .and_then(|s| url::Url::parse(s).ok())
                        .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
                        .ok_or(crate::i18n::t().core.provider_url)?;
                    fields.insert(
                        "path".into(),
                        format!("./providers/{key}-{index}.yaml").into(),
                    );
                }
                Some("inline") => {
                    fields.remove("url");
                    fields
                        .get("payload")
                        .and_then(Value::as_sequence)
                        .ok_or(invalid())?;
                }
                Some("file") => {
                    return Err(crate::i18n::t().core.provider_local);
                }
                _ => return Err(crate::i18n::t().core.provider_type),
            }
        }
    }
    Ok(())
}

fn rule_lines(v: &Value) -> impl Iterator<Item = &str> {
    let sub_rules = v
        .get("sub-rules")
        .and_then(Value::as_mapping)
        .into_iter()
        .flat_map(|m| m.values());
    v.get("rules")
        .into_iter()
        .chain(sub_rules)
        .filter_map(Value::as_sequence)
        .flatten()
        .filter_map(Value::as_str)
}

/// Determines whether a parsed profile requires `(GeoSite.dat, Country.mmdb)`.
/// Conservatively returns `(true, true)` when `rule-providers` is non-empty or
/// when compound rules (`AND`/`OR`/`NOT`) are present, because those can
/// reference geo databases indirectly.
pub(crate) fn profile_geo_needs(v: &Value) -> (bool, bool) {
    if v.get("rule-providers")
        .and_then(Value::as_mapping)
        .is_some_and(|m| !m.is_empty())
    {
        return (true, true);
    }
    let mut need_site = false;
    let mut need_mmdb = false;
    for line in rule_lines(v) {
        let Some(kind) = line.split(',').next().map(str::trim) else {
            continue;
        };
        if kind.eq_ignore_ascii_case("GEOSITE") {
            need_site = true;
        } else if kind.eq_ignore_ascii_case("GEOIP") {
            need_mmdb = true;
        } else if kind.eq_ignore_ascii_case("AND")
            || kind.eq_ignore_ascii_case("OR")
            || kind.eq_ignore_ascii_case("NOT")
        {
            return (true, true);
        }
        if need_site && need_mmdb {
            break;
        }
    }
    // DNS matchers can load the same databases without any routing rule
    // mentioning them. Staging is shared, so missing one here makes a valid
    // profile fail during the engine's DNS setup.
    if let Some(dns) = v.get("dns") {
        let geosite = |text: &str| text.trim().to_ascii_lowercase().starts_with("geosite:");
        if dns
            .get("fake-ip-filter")
            .and_then(Value::as_sequence)
            .is_some_and(|filters| filters.iter().filter_map(Value::as_str).any(geosite))
        {
            need_site = true;
        }
        for policy in ["nameserver-policy", "proxy-server-nameserver-policy"] {
            if dns
                .get(policy)
                .and_then(Value::as_mapping)
                .is_some_and(|entries| entries.keys().filter_map(Value::as_str).any(geosite))
            {
                need_site = true;
            }
        }
        if dns
            .get("fake-ip-filter-mode")
            .and_then(Value::as_str)
            .is_some_and(|mode| mode.eq_ignore_ascii_case("rule"))
            && dns
                .get("fake-ip-filter")
                .and_then(Value::as_sequence)
                .is_some_and(|rules| !rules.is_empty())
        {
            return (true, true);
        }
        let fallback = dns
            .get("fallback")
            .and_then(Value::as_sequence)
            .is_some_and(|servers| !servers.is_empty());
        if fallback && let Some(filter) = dns.get("fallback-filter") {
            if filter.get("geoip").and_then(Value::as_bool) == Some(true)
                && filter
                    .get("geoip-code")
                    .and_then(Value::as_str)
                    .is_some_and(|code| !code.trim().is_empty())
            {
                need_mmdb = true;
            }
            if filter
                .get("geosite")
                .and_then(Value::as_sequence)
                .is_some_and(|sites| {
                    sites
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|site| !site.trim().is_empty())
                })
            {
                need_site = true;
            }
        }
    }
    (need_site, need_mmdb)
}

// Resolve explicit references only. Concord handles compound expressions and filters.
fn validate_provider_references(v: &Value) -> Result<()> {
    let errors = &crate::i18n::t().core;
    for group in v
        .get("proxy-groups")
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
    {
        if let Some(names) = group.get("use").and_then(Value::as_sequence) {
            for name in names.iter().filter_map(Value::as_str) {
                if v.get("proxy-providers")
                    .and_then(|providers| providers.get(name))
                    .is_none()
                {
                    return Err(errors.missing_proxy_source);
                }
            }
        }
    }
    for line in rule_lines(v) {
        let mut fields = line.split(',').map(str::trim);
        if fields
            .next()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("RULE-SET"))
            && let Some(name) = fields.next()
            && v.get("rule-providers")
                .and_then(|providers| providers.get(name))
                .is_none()
        {
            return Err(errors.missing_rule_source);
        }
    }
    Ok(())
}

#[cfg(test)]
fn sanitized(raw: &str, api: u16, secret: &str) -> Result<Value> {
    sanitized_profile(raw, api, secret).map(|(v, _)| v)
}

/// Scalar preferences for Android's generated resolver. No profile listeners
/// or upstream servers survive sanitization.
#[derive(Debug, Default)]
struct ProfileDnsHints {
    #[cfg(any(target_os = "android", test))]
    enabled: bool,
    #[cfg(any(target_os = "android", test))]
    use_hosts: Option<bool>,
    #[cfg(any(target_os = "android", test))]
    ipv6: Option<bool>,
}

/// Resolve inherited node fields before validating, filtering or masking a profile.
pub(crate) fn merged_profile(raw: &str) -> Result<Value> {
    let mut v: Value = serde_yaml::from_str(raw).map_err(|_| invalid())?;
    if !v.is_mapping() {
        return Err(invalid());
    }
    v.apply_merge().map_err(|_| invalid())?;
    Ok(v)
}

fn sanitized_profile(raw: &str, api: u16, secret: &str) -> Result<(Value, ProfileDnsHints)> {
    let mut v = merged_profile(raw)?;
    // Nodes and selectors share Concord's target namespace after YAML merges.
    let mut names = std::collections::HashSet::new();
    for key in ["proxies", "proxy-groups"] {
        for item in v
            .get(key)
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
        {
            if let Some(name) = item.get("name").and_then(Value::as_str)
                && !names.insert(name)
            {
                return Err(crate::i18n::t().core.duplicate_target);
            }
        }
    }
    providers(&mut v)?;
    validate_provider_references(&v)?;
    // Keep split DNS for internal domains without publishing the profile's
    // DNS listener or changing resolution for unrelated hosts. The policy is
    // moved out here because the retain below drops the profile's whole
    // `dns` subtree anyway.
    let hints = ProfileDnsHints {
        #[cfg(any(target_os = "android", test))]
        enabled: v["dns"]["enable"].as_bool() == Some(true),
        #[cfg(any(target_os = "android", test))]
        use_hosts: v["dns"]["use-hosts"].as_bool(),
        #[cfg(any(target_os = "android", test))]
        ipv6: v["dns"]["ipv6"].as_bool(),
    };
    let split_dns = match v.get_mut("dns") {
        Some(dns) if dns.get("enable").and_then(Value::as_bool) == Some(true) => dns
            .as_mapping_mut()
            .and_then(|m| m.remove("nameserver-policy"))
            .filter(|policy| policy.as_mapping().is_some_and(|m| !m.is_empty())),
        _ => None,
    };
    let map = v.as_mapping_mut().ok_or(invalid())?;
    map.retain(|key, _| key.as_str().is_some_and(|k| PROFILE_KEYS.contains(&k)));
    if ![
        "mode",
        "port",
        "mixed-port",
        "socks-port",
        "rules",
        "proxies",
        "proxy-groups",
    ]
    .iter()
    .any(|key| map.contains_key(*key))
    {
        return Err(invalid());
    }
    let mode = match v.get("mode") {
        None => crate::proxy::ProxyMode::Rule,
        Some(m) => crate::proxy::ProxyMode::parse(m.as_str().ok_or(invalid())?)
            .ok_or(crate::i18n::t().core.mode)?,
    };
    if let Some(policy) = split_dns {
        let mut dns = Value::Mapping(Default::default());
        dns["enable"] = true.into();
        dns["nameserver"] = Value::Sequence(vec!["system".into()]);
        dns["nameserver-policy"] = policy;
        v["dns"] = dns;
    }
    v["mode"] = mode.as_str().into();
    v["allow-lan"] = false.into();
    v["bind-address"] = "127.0.0.1".into();
    v["external-controller"] = format!("127.0.0.1:{api}").into();
    v["secret"] = secret.into();
    #[cfg(any(windows, target_os = "macos"))]
    if v.get("find-process-mode").is_none() {
        v["find-process-mode"] = "always".into();
    }
    v["log-level"] = "silent".into();
    Ok((v, hints))
}
const FALLBACK_DNS: [&str; 2] = ["223.5.5.5", "119.29.29.29"];
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn usable_dns(ip: std::net::IpAddr) -> bool {
    // Concord assigns these peers to its own DNS listener; using one as an
    // upstream would loop back into this process. Link-local addresses need
    // an interface zone to be dialled, which a plain nameserver entry lacks.
    let link_local = match ip {
        std::net::IpAddr::V4(v4) => v4.octets()[..2] == [169, 254],
        std::net::IpAddr::V6(v6) => v6.segments()[0] & 0xffc0 == 0xfe80,
    };
    !ip.is_unspecified()
        && !ip.is_multicast()
        && !link_local
        && !matches!(ip.to_string().as_str(), "198.18.0.2" | "fdfe:dcba:9876::2")
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn push_dns(servers: &mut Vec<String>, token: &str) {
    // Scoped resolvers carry a zone ("fe80::1%en0"); strip it. Global
    // addresses dial fine afterwards, link-local ones are dropped above.
    let Some(ip) = token
        .split('%')
        .next()
        .and_then(|s| s.parse::<std::net::IpAddr>().ok())
    else {
        return;
    };
    if usable_dns(ip) {
        let address = ip.to_string();
        if !servers.contains(&address) {
            servers.push(address);
        }
    }
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn parse_resolv_conf(text: &str) -> Vec<String> {
    let mut servers = Vec::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() == Some("nameserver")
            && let Some(token) = words.next()
        {
            push_dns(&mut servers, token);
        }
    }
    servers
}
#[cfg(target_os = "macos")]
fn parse_scutil_dns(text: &str) -> Vec<String> {
    fn flush(servers: &mut Vec<String>, iface: &Option<String>, tokens: &[String]) {
        if iface.as_deref().is_some_and(|i| i.starts_with("utun")) {
            return;
        }
        for token in tokens {
            push_dns(servers, token);
        }
    }
    let mut servers = Vec::new();
    let mut iface: Option<String> = None;
    let mut tokens: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("resolver #") || line.starts_with("DNS configuration") {
            flush(&mut servers, &iface, &tokens);
            iface = None;
            tokens.clear();
        } else if let Some(raw) = line.strip_prefix("if_index") {
            iface = raw.split(['(', ')']).nth(1).map(str::to_owned);
        } else if line.starts_with("nameserver[")
            && let Some((_, addr)) = line.split_once(':')
        {
            tokens.push(addr.trim().to_owned());
        }
    }
    flush(&mut servers, &iface, &tokens);
    servers
}
#[cfg(target_os = "macos")]
fn scutil_dns_servers() -> Vec<String> {
    let Ok(output) = Command::new("/usr/sbin/scutil").arg("--dns").output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_scutil_dns(&String::from_utf8_lossy(&output.stdout))
}
#[cfg(target_os = "macos")]
pub(crate) fn physical_dns_servers() -> Vec<String> {
    // Only scutil knows the physical interface resolvers. /etc/resolv.conf
    // is a supplement TUN replaces with its own listener and where Tailscale
    // publishes MagicDNS; treating it as part of the network would turn
    // those normal tunnel changes into an endless DNS-reload loop.
    scutil_dns_servers()
}
#[cfg(target_os = "macos")]
pub(crate) fn system_dns_servers() -> Vec<String> {
    // /etc/resolv.conf only lists the primary resolver, which TUN replaces
    // with its own listener. Scoped resolvers still carry the physical
    // interface DNS, so read those first and resolv.conf as a supplement.
    let mut servers = physical_dns_servers();
    let resolv = fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    for server in parse_resolv_conf(&resolv) {
        if !servers.contains(&server) {
            servers.push(server);
        }
    }
    servers
}
#[cfg(target_os = "linux")]
fn resolv_conf_dns_servers() -> Vec<String> {
    let resolv = fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    parse_resolv_conf(&resolv)
}
#[cfg(target_os = "linux")]
pub(crate) fn system_dns_servers() -> Vec<String> {
    resolv_conf_dns_servers()
}
#[cfg(target_os = "linux")]
pub(crate) fn physical_dns_servers() -> Vec<String> {
    // Concord's TUN does not rewrite resolv.conf on Linux. Ignore local
    // resolver stubs and Tailscale's MagicDNS; hijacking those as upstreams
    // can feed our own queries back into the TUN and make the DNS snapshot
    // oscillate on every tunnel change.
    resolv_conf_dns_servers()
        .into_iter()
        .filter(|server| {
            !matches!(
                server.as_str(),
                "127.0.0.53" | "127.0.0.54" | "100.100.100.100" | "fd7a:115c:a1e0::53"
            )
        })
        .collect()
}
#[cfg(any(windows, target_os = "android"))]
pub(crate) fn system_dns_servers() -> Vec<String> {
    Vec::new()
}
const TUN_DOMESTIC_DOH: [&str; 2] = [
    "https://doh.pub/dns-query",
    "https://dns.alidns.com/dns-query",
];

fn default_sniffer() -> Value {
    let mut sniff = serde_yaml::Mapping::new();
    for (kind, port) in [("HTTP", 80u16), ("TLS", 443), ("QUIC", 443)] {
        let mut entry = serde_yaml::Mapping::new();
        entry.insert("ports".into(), Value::Sequence(vec![port.into()]));
        sniff.insert(kind.into(), Value::Mapping(entry));
    }
    let mut map = serde_yaml::Mapping::new();
    map.insert("enable".into(), true.into());
    map.insert("parse-pure-ip".into(), true.into());
    map.insert("override-destination".into(), true.into());
    map.insert("sniff".into(), Value::Mapping(sniff));
    map.insert(
        "skip-domain".into(),
        Value::Sequence(vec!["Mijia Cloud".into(), "+.push.apple.com".into()]),
    );
    Value::Mapping(map)
}

// A TUN receives addresses, while the rules may need the original domain.
// Filling in the missing mode must never replace an explicit resolver or filter.
fn default_tun_mapping(dns: &mut Value) {
    // Concord builds a separate resolver when direct-nameserver is present.
    // Its default bypasses nameserver-policy, so a successful controller lookup
    // can still fail when the same domain is dialled through DIRECT.
    if dns.get("direct-nameserver-follow-policy").is_none()
        && dns["direct-nameserver"]
            .as_sequence()
            .is_some_and(|v| !v.is_empty())
        && dns["nameserver-policy"]
            .as_mapping()
            .is_some_and(|v| !v.is_empty())
    {
        dns["direct-nameserver-follow-policy"] = true.into();
    }
    if dns.get("enhanced-mode").is_some() {
        return;
    }
    dns["enhanced-mode"] = "fake-ip".into();
    if dns.get("fake-ip-range").is_none() {
        dns["fake-ip-range"] = "198.18.0.1/16".into();
    }
    if dns.get("fake-ip-filter").is_none() {
        dns["fake-ip-filter"] = Value::Sequence(crate::dns::FAKE_IP_FILTER.map(Into::into).into());
    }
}

fn prepare_tun_dns(v: &mut Value, snapshot: impl FnOnce() -> Vec<String>) {
    // Concord reads resolv.conf on demand. After a hot switch that file can
    // point back to the utun resolver, so resolve "system" before launch
    // from the snapshot instead. When nothing usable remains (e.g. only a
    // zoned link-local resolver), fall back to public DNS rather than
    // refusing to start; intranet names then need an explicit policy entry.
    // Lazy: a config without any "system" reference must not read the
    // system resolver snapshot at all.
    let servers = std::cell::LazyCell::new(|| {
        let mut servers = snapshot();
        if servers.is_empty() {
            servers = FALLBACK_DNS.iter().map(|s| (*s).to_owned()).collect();
        }
        servers
            .into_iter()
            .map(Value::String)
            .collect::<Vec<Value>>()
    });
    // Plain-IP bootstrap / proxy-node resolvers: physical NIC DNS first,
    // followed by domestic public IPs so DoH hostnames and proxy server
    // domains never deadlock when TUN takes over.
    let bootstrap = std::cell::LazyCell::new(|| {
        let mut list: Vec<Value> = servers.iter().cloned().collect();
        for fallback in FALLBACK_DNS {
            let val = Value::String(fallback.to_owned());
            if !list.contains(&val) {
                list.push(val);
            }
        }
        list
    });
    let pin = |value: &mut Value| {
        if value.as_str() == Some("system") {
            *value = Value::Sequence(vec!["system".into()]);
        }
        if let Some(list) = value.as_sequence_mut() {
            for index in (0..list.len()).rev() {
                if list[index] == "system" {
                    list.splice(index..=index, servers.iter().cloned());
                }
            }
        }
    };
    let had_explicit_dns = v.get("dns").is_some();
    // A separate direct resolver bypasses the main upstreams in Concord.
    // Pin one for automatic DNS and inherited system-only profiles. For an
    // explicit primary keep the normal resolver, fallback and policies unless
    // the user also supplied a dedicated direct resolver.
    let use_system_direct = !had_explicit_dns
        || v["dns"]["nameserver"]
            .as_sequence()
            .is_some_and(|values| !values.is_empty() && values.iter().all(|s| s == "system"));
    if !had_explicit_dns {
        v["dns"]["enable"] = true.into();
        // Use domestic encrypted DoH (reachable without proxy) alongside Fake-IP:
        // proxied domains are resolved remotely by the exit node, while DIRECT
        // and fake-ip-filter domains resolve cleanly without domestic ISP hijack.
        v["dns"]["nameserver"] = Value::Sequence(TUN_DOMESTIC_DOH.map(Into::into).into());
    }
    let dns = &mut v["dns"];
    for key in [
        "nameserver",
        "fallback",
        "default-nameserver",
        "proxy-server-nameserver",
        "direct-nameserver",
    ] {
        if let Some(list) = dns.get_mut(key) {
            pin(list);
        }
    }
    if let Some(policy) = dns
        .get_mut("nameserver-policy")
        .and_then(Value::as_mapping_mut)
    {
        for list in policy.values_mut() {
            pin(list);
        }
    }
    if dns.get("default-nameserver").is_none() {
        dns["default-nameserver"] = Value::Sequence((*bootstrap).clone());
    }
    if dns.get("proxy-server-nameserver").is_none() {
        dns["proxy-server-nameserver"] = Value::Sequence((*bootstrap).clone());
    }
    if use_system_direct && dns.get("direct-nameserver").is_none() {
        dns["direct-nameserver"] = Value::Sequence((*bootstrap).clone());
    }
    default_tun_mapping(dns);
    if v.get("sniffer").is_none() {
        v["sniffer"] = default_sniffer();
    }
    v["tun"]["enable"] = false.into();
    v["tun"]["auto-route"] = true.into();
    v["tun"]["auto-detect-interface"] = true.into();
    if v["tun"].get("strict-route").is_none() {
        v["tun"]["strict-route"] = true.into();
    }
    v["tun"]["dns-hijack"] = Value::Sequence(vec!["any:53".into(), "tcp://any:53".into()]);
    #[cfg(not(target_os = "android"))]
    ensure_tun_route_excludes(v);
}

#[cfg(not(target_os = "android"))]
fn ensure_tun_route_excludes(v: &mut Value) {
    let allow_ipv6 = v["ipv6"].as_bool() != Some(false);
    let mut list = v["tun"]["route-exclude-address"]
        .as_sequence()
        .cloned()
        .unwrap_or_default();
    for cidr in crate::dns::TAILSCALE_ROUTE_EXCLUDES {
        if !allow_ipv6 && cidr.contains(':') {
            continue;
        }
        let entry = Value::String(cidr.to_owned());
        if !list.contains(&entry) {
            list.push(entry);
        }
    }
    if !list.is_empty() {
        v["tun"]["route-exclude-address"] = Value::Sequence(list);
    }
}

fn apply_listener_settings(v: &mut Value, prefs: &Preferences, mobile: bool) {
    if let Some(port) = prefs.mixed_port {
        v["mixed-port"] = port.get().into();
    }
    if !mobile && prefs.allow_lan {
        v["allow-lan"] = true.into();
        v["bind-address"] = "*".into();
        v["lan-allowed-ips"] = Value::Sequence(LAN_RANGES.map(Into::into).into());
    }
}

// Both the running core and the redacted preview use these same defaults.
// Custom DNS wins even when a previously enabled secure preset is retained.
fn apply_profile_settings(
    v: &mut Value,
    prefs: &Preferences,
    dns: &crate::dns::Settings,
) -> Result<()> {
    if dns.custom {
        dns.validate()?;
        dns.apply(v);
        v["tun"]["enable"] = false.into();
    } else if prefs.secure_dns {
        v["dns"]["enable"] = true.into();
        v["dns"]["nameserver"] =
            Value::Sequence(crate::dns::SECURE_UPSTREAMS.map(Into::into).into());
        v["tun"]["enable"] = false.into();
        v["tun"]["dns-hijack"] = Value::Sequence(vec!["any:53".into()]);
    }
    if !prefs.ipv6 {
        v["ipv6"] = false.into();
        if let Some(dns) = v.get_mut("dns").and_then(Value::as_mapping_mut) {
            dns.insert("ipv6".into(), false.into());
        }
    }
    if prefs.sniffer {
        v["sniffer"] = default_sniffer();
    }
    apply_listener_settings(v, prefs, cfg!(target_os = "android"));
    Ok(())
}

/// Project only the edited DNS overlay. This is not a live lookup or a
/// claim about profile-specific policy, the OS resolver or tunnel ownership.
pub fn mobile_dns_preview(
    prefs: &Preferences,
    dns: &crate::dns::Settings,
) -> Result<serde_json::Value> {
    if !dns.custom {
        return Err(crate::i18n::t().dns.invalid_server);
    }
    let mut config = Value::Mapping(Default::default());
    apply_profile_settings(&mut config, prefs, dns)?;
    let d = &mut config["dns"];
    default_tun_mapping(d);
    let count = |name: &str| d[name].as_sequence().map_or(0, Vec::len);
    let filter = &d["fallback-filter"];
    Ok(serde_json::json!({
        "mode":d["enhanced-mode"].as_str(),
        "nameserver":count("nameserver"), "fallback":count("fallback"),
        "policies":d["nameserver-policy"].as_mapping().map_or(0, |m|m.len()),
        "filter":count("fake-ip-filter"), "bootstrap":count("default-nameserver"),
        "proxy":count("proxy-server-nameserver"), "direct":count("direct-nameserver"),
        "respect":d["respect-rules"].as_bool().unwrap_or(false),
        "follow":d["direct-nameserver-follow-policy"].as_bool().unwrap_or(false),
        "geoip":filter["geoip"].as_bool().unwrap_or(false),
        "domains":filter["domain"].as_sequence().map_or(0,Vec::len),
        "cidr":filter["ipcidr"].as_sequence().map_or(0,Vec::len)
    }))
}

fn apply_smart_dns(v: &mut Value, files: &Files) -> Result<()> {
    if !files.dns.custom
        && !files.prefs.secure_dns
        && let Some(active) = files.profiles.routes().and_then(|r| r.smart.as_ref())
    {
        active.apply_dns(v)?;
    }
    Ok(())
}

fn prepare(
    raw: &str,
    api: u16,
    secret: &str,
    prefs: Preferences,
    dns: &crate::dns::Settings,
) -> Result<(Value, Vec<Reservation>, ProfileDnsHints)> {
    let (mut v, hints) = sanitized_profile(raw, api, secret)?;
    apply_profile_settings(&mut v, &prefs, dns)?;
    let mut requested = vec![];
    for k in ["mixed-port", "port", "socks-port"] {
        if let Some(x) = v.get(k) {
            let p = x
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or(crate::i18n::t().core.port_range)?;
            if p == 0 {
                continue;
            }
            requested.push((k, p));
        }
    }
    if requested.is_empty() {
        requested.push(("mixed-port", DEFAULT_PORT));
    }
    let preferred: Vec<_> = requested.iter().map(|(_, p)| *p).collect();
    let mut ports = Vec::new();
    for (key, first) in requested {
        let guard = reserve(first, api, key != "port", &preferred, prefs.fallback)?;
        v[key] = guard.number.into();
        ports.push(guard);
    }
    Ok((v, ports, hints))
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub struct Rate {
    pub up: u64,
    pub down: u64,
}
// Android's SOCKS relay loses the original socket tuple. Give Concord the
// system tunnel directly when a profile needs process identity.
#[cfg(all(target_os = "android", not(test)))]
enum Runtime {
    Child(Process),
    Embedded(crate::platform::android::EmbeddedCore),
}

#[cfg(not(all(target_os = "android", not(test))))]
type Runtime = Process;

const CRASH_LOG_FILE: &str = "core-crash.log";
const CRASH_LOG_BACKUP: &str = "core-crash.log.1";
const CRASH_LOG_LIMIT: u64 = 64 * 1024;
const CRASH_TAIL_MAX_BYTES: usize = 2048;

fn is_crash_secret_key(key: &str) -> bool {
    is_sensitive_key(key)
        || matches!(
            key.to_ascii_lowercase().as_str(),
            "authorization"
                | "bearer"
                | "cookie"
                | "api-key"
                | "apikey"
                | "access_token"
                | "refresh_token"
        )
}

fn mask_ipv4_literals(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        let prev_is_ident = i > 0 && (bytes[i - 1].is_ascii_digit() || bytes[i - 1] == b'.');
        if !prev_is_ident && bytes[i].is_ascii_digit() {
            let mut j = i;
            let mut octets = 0usize;
            let mut valid = true;
            loop {
                let start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                let digits = &line[start..j];
                if digits.is_empty() || digits.len() > 3 || digits.parse::<u8>().is_err() {
                    valid = false;
                    break;
                }
                octets += 1;
                if octets == 4 {
                    break;
                }
                if j >= bytes.len() || bytes[j] != b'.' {
                    valid = false;
                    break;
                }
                j += 1;
            }
            let next_is_ident = j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.');
            if valid && octets == 4 && !next_is_ident {
                out.push_str("[ip]");
                i = j;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn mask_urls_in_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(idx) = rest.find("://") {
        out.push_str(&rest[..idx + 3]);
        let after = &rest[idx + 3..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | ']' | '}'))
            .unwrap_or(after.len());
        out.push_str(REDACTED);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn mask_secret_pairs_in_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(sep_idx) = rest.find(['=', ':']) {
        let sep = rest.as_bytes()[sep_idx] as char;
        let before = &rest[..sep_idx];
        let key_start = before
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
            .map_or(0, |i| i + 1);
        let key = &before[key_start..];
        out.push_str(&rest[..sep_idx + 1]);
        let mut after = &rest[sep_idx + 1..];
        if is_crash_secret_key(key) {
            let ws = after
                .find(|c: char| !c.is_whitespace())
                .unwrap_or(after.len());
            out.push_str(&after[..ws]);
            after = &after[ws..];
            if let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let inner = &after[1..];
                let end = inner.find(q).map_or(inner.len(), |i| i + 1);
                out.push(q);
                out.push_str(REDACTED);
                if end <= inner.len()
                    && inner.as_bytes().get(end.saturating_sub(1)) == Some(&(q as u8))
                {
                    out.push(q);
                }
                rest = &inner[end..];
            } else {
                let mut end = after
                    .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | ')' | ']'))
                    .unwrap_or(after.len());
                let scheme = &after[..end];
                if key.eq_ignore_ascii_case("authorization")
                    && (scheme.eq_ignore_ascii_case("bearer")
                        || scheme.eq_ignore_ascii_case("basic"))
                {
                    let tail = &after[end..];
                    let ws_len = tail
                        .find(|c: char| !c.is_whitespace())
                        .unwrap_or(tail.len());
                    let after_ws = &tail[ws_len..];
                    let tok_len = after_ws
                        .find(|c: char| {
                            c.is_whitespace() || matches!(c, ',' | ';' | '&' | ')' | ']')
                        })
                        .unwrap_or(after_ws.len());
                    if tok_len > 0 {
                        end += ws_len + tok_len;
                    }
                }
                if end > 0 {
                    out.push_str(REDACTED);
                }
                rest = &after[end..];
            }
        } else {
            rest = after;
        }
        let _ = sep;
    }
    out.push_str(rest);
    out
}

/// Strips control bytes, masks URLs/IPv4/secret fields, and keeps the last
/// `CRASH_TAIL_MAX_BYTES` on a UTF-8 boundary.
pub(crate) fn redact_crash_tail(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(CRASH_TAIL_MAX_BYTES));
    for line in raw.lines() {
        let safe: String = line
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .collect();
        let safe = mask_urls_in_line(&safe);
        let safe = mask_secret_pairs_in_line(&safe);
        let safe = mask_ipv4_literals(&safe);
        if !cleaned.is_empty() {
            cleaned.push('\n');
        }
        cleaned.push_str(safe.trim_end());
    }
    let trimmed = cleaned.trim();
    if trimmed.len() <= CRASH_TAIL_MAX_BYTES {
        return trimmed.to_owned();
    }
    let mut start = trimmed.len() - CRASH_TAIL_MAX_BYTES;
    while start < trimmed.len() && !trimmed.is_char_boundary(start) {
        start += 1;
    }
    trimmed[start..].to_owned()
}

fn format_exit_status(status: Option<std::process::ExitStatus>) -> String {
    match status {
        Some(st) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(sig) = st.signal() {
                    return format!("signal={sig}");
                }
            }
            st.code()
                .map_or_else(|| "unknown".to_owned(), |code| format!("code={code}"))
        }
        None => "running".to_owned(),
    }
}

pub(crate) fn append_crash_log(dir: &Path, entry: &str) {
    let path = dir.join(CRASH_LOG_FILE);
    if fs::metadata(&path).is_ok_and(|m| m.len() >= CRASH_LOG_LIMIT) {
        let backup = dir.join(CRASH_LOG_BACKUP);
        let _ = fs::rename(&path, backup);
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(&path) {
        let _ = file.write_all(entry.as_bytes());
    }
}

fn record_runtime_exit(dir: &Path, reason: &str, runtime: &mut Runtime) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    #[cfg(all(target_os = "android", not(test)))]
    let (pid, status, tail) = match runtime {
        Runtime::Child(proc) => {
            let status = if reason == "unresponsive" {
                proc.child.try_wait().ok().flatten()
            } else {
                proc.wait_brief_exit(Duration::from_millis(150))
            };
            (proc.child.id(), status, proc.stderr_tail())
        }
        Runtime::Embedded(_) => (std::process::id(), None, String::new()),
    };
    #[cfg(not(all(target_os = "android", not(test))))]
    let (pid, status, tail) = {
        #[cfg(unix)]
        let status = if reason == "unresponsive" {
            runtime.child.try_wait().ok().flatten()
        } else {
            runtime.wait_brief_exit(Duration::from_millis(150))
        };
        #[cfg(windows)]
        let status = runtime.child.try_wait().ok().flatten();
        #[cfg(unix)]
        let tail = runtime.stderr_tail();
        #[cfg(not(unix))]
        let tail = String::new();
        (runtime.child.id(), status, tail)
    };
    let redacted = redact_crash_tail(&tail);
    let body = if redacted.is_empty() {
        "(empty)"
    } else {
        redacted.as_str()
    };
    let entry = format!(
        "=== {now} pid={pid} reason={reason} exit={} ===\n{body}\n",
        format_exit_status(status)
    );
    append_crash_log(dir, &entry);
}

fn exited(runtime: &mut Runtime) -> Result<bool> {
    #[cfg(all(target_os = "android", not(test)))]
    let runtime = match runtime {
        Runtime::Child(child) => child,
        Runtime::Embedded(engine) => return Ok(engine.exited()),
    };
    Ok(runtime.child.try_wait().map_err(|_| lost())?.is_some())
}

struct TrafficWatch {
    checked: Instant,
    silent: Duration,
}

impl TrafficWatch {
    fn new(now: Instant) -> Self {
        Self {
            checked: now,
            silent: Duration::ZERO,
        }
    }

    fn expired(&mut self, now: Instant, mobile: bool) -> bool {
        let gap = now.saturating_duration_since(self.checked);
        self.checked = now;
        // A cached Android process can be paused along with its embedded
        // controller. Count at most one missed sample per empty poll. Hard
        // transport errors and process exit still fail immediately.
        let observed = if mobile {
            gap.min(Duration::from_secs(1))
        } else {
            gap
        };
        self.silent = self.silent.saturating_add(observed);
        self.silent > Duration::from_secs(6)
    }
}

pub struct Core {
    pub controller: crate::proxy::Controller,
    process: Runtime,
    // Drop after Process so Windows releases any open config or database handles.
    _home: tempfile::TempDir,
    stream: BufReader<TcpStream>,
    traffic_watch: TrafficWatch,
    pub version: String,
    pub mode: crate::proxy::ProxyMode,
    pub endpoint: String,
    pub http_port: Option<u16>,
    /// Actual mapping after subscription, user and platform preparation.
    pub(crate) uses_fake_ip: bool,
    #[cfg(target_os = "macos")]
    pub(crate) tun_route: Option<(String, String)>,
    #[cfg(target_os = "android")]
    pub(crate) tun_ipv6: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) tun_dns_snapshot: Vec<String>,
    #[cfg(target_os = "linux")]
    privileged: bool,
}
/// The SOCKS bridge sends DNS as ordinary UDP to public resolvers. Android
/// must hand its TUN to Concord for the configured resolver or UID rules.
#[cfg(any(target_os = "android", test))]
fn android_conditions(line: &str) -> impl Iterator<Item = (&str, &str)> {
    // Only condition heads count. A route target may itself be named UID.
    line.split('(').filter_map(|part| {
        let (kind, args) = part.split_once(',')?;
        Some((kind.trim(), args.split([',', ')']).next()?.trim()))
    })
}

// Concord defaults the top-level IPv6 flag to true. DNS AAAA filtering is
// separate: apps can dial literals even when they never ask the resolver.
#[cfg(any(target_os = "android", test))]
fn android_tun_ipv6(config: &Value) -> bool {
    config["ipv6"].as_bool().unwrap_or(true)
}

#[cfg(any(target_os = "android", test))]
fn prepare_android_dns(config: &mut Value, hints: ProfileDnsHints) {
    // A SOCKS relay sees the resolved IP and cannot recover the original domain.
    // Keep that identity for domain-only policies too, without restoring profile
    // listeners or untrusted upstreams. Explicit DNS settings still take priority.
    let routes_by_name = || {
        rule_lines(config)
            .flat_map(android_conditions)
            .any(|(kind, _)| {
                matches!(
                    kind.to_ascii_uppercase().as_str(),
                    "DOMAIN"
                        | "DOMAIN-SUFFIX"
                        | "DOMAIN-KEYWORD"
                        | "DOMAIN-REGEX"
                        | "DOMAIN-WILDCARD"
                        | "GEOSITE"
                        | "RULE-SET"
                )
            })
    };
    // MATCH-only and global profiles can select TCP-only proxies. Sending the
    // system's UDP DNS packets through that proxy leaves fresh names unresolved.
    let has_proxy = ["proxies", "proxy-groups"]
        .iter()
        .any(|key| config[*key].as_sequence().is_some_and(|v| !v.is_empty()))
        || config["proxy-providers"]
            .as_mapping()
            .is_some_and(|v| !v.is_empty());
    if config.get("dns").is_none()
        && (hints.enabled || has_proxy || requires_android_tun(config) || routes_by_name())
    {
        prepare_tun_dns(config, Vec::new);
    } else if config["dns"]["enable"].as_bool() == Some(true) {
        // Existing split, custom and preset resolvers skip prepare_tun_dns.
        // Keep their exact upstreams and bootstrap policy, including an empty fallback.
        default_tun_mapping(&mut config["dns"]);
    }
    // A custom resolver must not implicitly re-enable a profile's disabled
    // hosts answers, which can bypass domain routing before packets reach TUN.
    if config["dns"]["enable"].as_bool() == Some(true)
        && config["dns"]["enhanced-mode"].as_str() == Some("fake-ip")
        && config["dns"].get("use-hosts").is_none()
        && let Some(enabled) = hints.use_hosts
    {
        config["dns"]["use-hosts"] = enabled.into();
    }
    // Concord switches AAAA queries independently of IPv6 routing. Inherit
    // the profile unless advanced settings or the user's IPv6 switch override it.
    let ipv6 = config["ipv6"].as_bool();
    if config["dns"]["enable"].as_bool() == Some(true)
        && config["dns"].get("ipv6").is_none()
        && let Some(enabled) = hints.ipv6.or(ipv6)
    {
        config["dns"]["ipv6"] = (enabled && ipv6 != Some(false)).into();
    }
}

#[cfg(any(target_os = "android", test))]
fn requires_android_tun(config: &Value) -> bool {
    config
        .get("dns")
        .and_then(|v| v.get("enable"))
        .and_then(Value::as_bool)
        == Some(true)
        || android_needs_owner(config)
}

// VpnService allowlists work from Android 8. Connection ownership for a
// per-package route is a different API and cannot be inferred from that list.
#[cfg(any(target_os = "android", test))]
fn android_backend(config: &Value, relay: bool, lookup: bool) -> Result<bool> {
    if !lookup && android_needs_owner(config) {
        return Err(crate::i18n::t().core.android_owner_required);
    }
    Ok(!relay || requires_android_tun(config))
}

#[derive(Clone, Copy, PartialEq)]
enum Launch {
    Primary,
    Bandwidth,
    Latency,
}

#[cfg(any(target_os = "android", test))]
impl Launch {
    fn android_runtime(
        self,
        config: &mut Value,
        hints: ProfileDnsHints,
        capabilities: impl FnOnce() -> Result<(bool, bool)>,
    ) -> Result<bool> {
        // The disposable controller listens on loopback only. It never owns a
        // system interface or the process-wide engine of the running VPN.
        if self != Self::Primary {
            return Ok(false);
        }
        prepare_android_dns(config, hints);
        let (relay, lookup) = capabilities()?;
        android_backend(config, relay, lookup)
    }
}

#[cfg(any(target_os = "android", test))]
fn android_needs_owner(config: &Value) -> bool {
    fn identity(kind: &str) -> bool {
        [
            "PROCESS-NAME",
            "PROCESS-NAME-REGEX",
            "PROCESS-NAME-WILDCARD",
            "UID",
        ]
        .iter()
        .any(|name| kind.eq_ignore_ascii_case(name))
    }

    fn needs_owner(provider: &Value) -> bool {
        if matches!(
            provider.get("behavior").and_then(Value::as_str),
            Some("domain" | "ipcidr")
        ) {
            return false;
        }
        // A remote classical set can acquire app rules on refresh.
        provider.get("type").and_then(Value::as_str) == Some("http")
            || provider
                .get("payload")
                .and_then(Value::as_sequence)
                .is_some_and(|entries| {
                    entries
                        .iter()
                        .filter_map(Value::as_str)
                        .flat_map(android_conditions)
                        .any(|(kind, _)| identity(kind))
                })
    }

    rule_lines(config)
        .flat_map(android_conditions)
        .any(|(kind, name)| {
            identity(kind)
                || (kind.eq_ignore_ascii_case("RULE-SET")
                    && config
                        .get("rule-providers")
                        .and_then(|p| p.get(name))
                        .is_some_and(needs_owner))
        })
}

/// Starts the core once on candidate databases in `dir`. Downloads point at a closed loopback
/// port, so a bad file fails here instead of being replaced behind the user's back. `-t` alone
/// doesn't load geodata.
pub(crate) fn check_geo(exe: &Path, dir: &Path) -> Result<()> {
    let invalid = crate::i18n::t().geo.invalid;
    let port = free()?.local_addr().map_err(|_| no_port())?.port();
    let closed = "http://127.0.0.1:1/";
    let mut geox_url = serde_yaml::Mapping::new();
    for key in ["geosite", "mmdb", "geoip", "asn"] {
        geox_url.insert(key.into(), closed.into());
    }
    let mut config = serde_yaml::Mapping::new();
    config.insert("mode".into(), "rule".into());
    config.insert("mixed-port".into(), port.into());
    config.insert("bind-address".into(), "127.0.0.1".into());
    config.insert("allow-lan".into(), false.into());
    config.insert("log-level".into(), "error".into());
    config.insert("geo-auto-update".into(), false.into());
    config.insert("geox-url".into(), Value::Mapping(geox_url));
    config.insert(
        "rules".into(),
        Value::Sequence(vec![
            "GEOSITE,cn,DIRECT".into(),
            "GEOIP,CN,DIRECT,no-resolve".into(),
            "MATCH,DIRECT".into(),
        ]),
    );
    fs::write(
        dir.join("config.yaml"),
        serde_yaml::to_string(&Value::Mapping(config)).map_err(|_| io())?,
    )
    .map_err(|_| io())?;
    let mut cmd = command(exe, dir);
    cmd.args(["run", "-d"]).arg(dir).stderr(Stdio::null());
    let mut process = Process::spawn(&mut cmd)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if process.child.try_wait().map_err(|_| invalid)?.is_some() {
            return Err(invalid);
        }
        if TcpStream::connect((LOCAL, port)).is_ok() {
            return Ok(());
        }
        sleep(Duration::from_millis(100));
    }
    Err(invalid)
}

pub fn digest(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn validated(exe: &Path, dir: &Path, v: &Value) -> Result<tempfile::NamedTempFile> {
    let mut config = tempfile::NamedTempFile::new_in(dir).map_err(|_| io())?;
    serde_yaml::to_writer(&mut config, v).map_err(|_| io())?;
    config.flush().map_err(|_| io())?;
    let mut cmd = command(exe, dir);
    // Capture diagnostics in an anonymous file: large warning lists can fill a pipe.
    // Never forward the raw diagnostic text, which may contain credentials.
    use std::io::Seek;
    let mut report = tempfile::tempfile_in(dir).map_err(|_| io())?;
    cmd.args(["-t", "-c"])
        .arg(config.path())
        .stdout(report.try_clone().map_err(|_| io())?);
    let result = Process::spawn(&mut cmd)?.verify(
        Duration::from_secs(30),
        crate::i18n::t().core.check_timeout,
        crate::i18n::t().core.check_failed,
    );
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if result.is_err()
        && Command::new("getconf")
            .arg("GNU_LIBC_VERSION")
            .output()
            .is_ok_and(|out| {
                out.status.success()
                    && String::from_utf8_lossy(&out.stdout)
                        .trim()
                        .strip_prefix("glibc 2.")
                        .and_then(|minor| minor.parse::<u32>().ok())
                        .is_some_and(|minor| minor < 38)
            })
    {
        return Err(crate::i18n::t().core.glibc);
    }
    result?;
    report.rewind().map_err(|_| io())?;
    let diagnostics: serde_json::Value = serde_json::from_reader(report.take(8388608))
        .map_err(|_| crate::i18n::t().core.report_unreadable)?;
    let warnings = diagnostics["warnings"].as_array().ok_or(invalid())?;
    if warnings.iter().any(|w| w["level"] != "info") {
        return Err(crate::i18n::t().core.warnings);
    }
    Ok(config)
}
pub fn inspect(
    exe: &Path,
    dir: &Path,
    raw: &str,
    routes: &crate::routing::Routes,
) -> Result<usize> {
    let (mut v, _hints) = sanitized_profile(raw, 1, "validation")?;
    if let Some(active) = &routes.smart {
        active.apply_dns(&mut v)?;
    }
    crate::routing::overlay_in(&mut v, routes, dir)?;
    #[cfg(target_os = "android")]
    prepare_android_dns(&mut v, _hints);
    let (need_site, need_mmdb) = profile_geo_needs(&v);
    crate::geo::stage_needed(exe, dir, need_site, need_mmdb)?;
    validated(exe, dir, &v)?;
    Ok(v["proxies"].as_sequence().map_or(0, Vec::len))
}

const REDACTED: &str = "<REDACTED>";

fn is_sensitive_key(key: &str) -> bool {
    [
        "secret",
        "password",
        "uuid",
        "private-key",
        "private_key",
        "auth",
        "auth-str",
        "auth_str",
        "token",
        "psk",
        "key",
        "cipher-key",
        "external-controller",
        "external-controller-tls",
        "external-controller-unix",
        "external-controller-pipe",
        "obfs-password",
        "authentication",
        "short-id",
        "public-key",
        "username",
    ]
    .iter()
    .any(|sensitive| key.eq_ignore_ascii_case(sensitive))
}

fn redact_value(value: &mut Value) {
    match value {
        Value::Mapping(map) => {
            for (k, v) in map.iter_mut() {
                let key = k.as_str().unwrap_or_default();
                // A provider may carry its access key in a path segment, custom
                // header or query of any name. Keep the DNS structure for review.
                if is_sensitive_key(key)
                    || (!key.eq_ignore_ascii_case("dns")
                        && !key.eq_ignore_ascii_case("tls")
                        && crate::features::compat::redact::is_sensitive_path(key))
                {
                    *v = Value::String(REDACTED.into());
                } else {
                    redact_value(v);
                }
            }
        }
        Value::Sequence(items) => {
            for item in items {
                redact_value(item);
            }
        }
        Value::String(s) if s.contains("://") => *value = Value::String(REDACTED.into()),
        Value::Tagged(_) => *value = Value::String(REDACTED.into()),
        _ => {}
    }
}

/// A read-only view of a stored configuration. Never return the raw source on parse failure.
pub fn redacted_profile(raw: &str) -> Result<String> {
    if raw.len() > crate::subscriptions::document::MAX_BYTES {
        return Err(crate::i18n::t().proxy.too_large);
    }
    let mut value = merged_profile(raw)?;
    redact_value(&mut value);
    serde_yaml::to_string(&value).map_err(|_| invalid())
}

/// Builds the effective configuration YAML for the active profile and masks secrets
/// (controller secret, node credentials, authentication entries, tokenized URLs).
pub fn render_redacted_config(files: &Files, dir: &Path) -> Result<String> {
    if files.yaml.as_os_str().is_empty() {
        return Err(crate::i18n::t().core.invalid_files);
    }
    check(&files.yaml, &["yaml", "yml", "json"])?;
    let mut raw = String::new();
    fs::File::open(&files.yaml)
        .map_err(|_| io())?
        .take(8388609)
        .read_to_string(&mut raw)
        .map_err(|_| io())?;
    if raw.len() > 8388608 {
        return Err(crate::i18n::t().proxy.too_large);
    }
    let (mut v, _hints) = sanitized_profile(&raw, 0, REDACTED)?;
    apply_profile_settings(&mut v, &files.prefs, &files.dns)?;
    apply_smart_dns(&mut v, files)?;
    if let Some(routes) = files.profiles.routes() {
        crate::routing::overlay_in(&mut v, routes, dir)?;
    }
    #[cfg(target_os = "android")]
    prepare_android_dns(&mut v, _hints);
    redact_value(&mut v);
    serde_yaml::to_string(&v).map_err(|_| invalid())
}
impl Core {
    #[cfg(target_os = "macos")]
    pub(crate) fn set_tun(&self, enable: bool) -> Result<()> {
        self.process.set_tun(enable)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn privileged_session(&self) -> bool {
        self.process.privileged()
    }

    /// The running core can create TUN without another authorization.
    #[cfg(target_os = "linux")]
    pub(crate) fn privileged_session(&self) -> bool {
        self.privileged
    }

    #[cfg(test)]
    pub(crate) fn crash_for_test(&mut self) {
        self.process.child.kill().unwrap();
    }

    /// Persists a bounded, redacted snapshot of the core's exit status and
    /// stderr tail to `<dir>/core-crash.log` when the core fails unexpectedly.
    pub(crate) fn record_exit(&mut self, dir: &Path, reason: &str) {
        record_runtime_exit(dir, reason, &mut self.process);
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn proxy_listener(&self) -> Option<(u32, u16)> {
        Some((self.process.child.id(), self.http_port?))
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn verify_proxy_listener(&self) -> Option<(u16, crate::network::ListenerCheck)> {
        let port = self.http_port?;
        let pid = self.process.child.id();
        let check = match crate::network::macos::probe_listener((pid, port)) {
            crate::network::ListenerCheck::Unknown if self.privileged_session() => {
                self.process.verify_embedded_listener(port)
            }
            other => other,
        };
        Some((port, check))
    }

    pub fn start(files: &Files, dir: &Path) -> Result<Self> {
        let started = Self::start_with_mode(files, dir, None);
        // A crash during the initial /traffic handshake precedes the service's
        // runtime restart monitor. Retry once with fresh port reservations.
        #[cfg(windows)]
        if files.prefs.auto_restart && matches!(&started, Err(e) if *e == lost()) {
            return Self::start_with_mode(files, dir, None);
        }
        started
    }
    pub fn start_with_mode(
        files: &Files,
        dir: &Path,
        mode: Option<crate::proxy::ProxyMode>,
    ) -> Result<Self> {
        executable(&files.exe)?;
        check(&files.yaml, &["yaml", "yml", "json"])?;
        let mut raw = String::new();
        fs::File::open(&files.yaml)
            .map_err(|_| io())?
            .take(8388609)
            .read_to_string(&mut raw)
            .map_err(|_| io())?;
        if raw.len() > 8388608 {
            return Err(crate::i18n::t().proxy.too_large);
        }
        let choices = files.profiles.choices();
        let saved = choices.and_then(|c| c.saved_mode());
        let core = Self::start_raw(files, dir, mode.or(saved), &raw)?;
        if let Some(choices) = choices {
            choices.restore(&core.controller, core.mode)?;
        }
        if core.mode == crate::proxy::ProxyMode::Global {
            core.controller.bind_global(choices)?;
        }
        Ok(core)
    }
    pub(crate) fn start_raw(
        files: &Files,
        dir: &Path,
        mode: Option<crate::proxy::ProxyMode>,
        raw: &str,
    ) -> Result<Self> {
        Self::launch(files, dir, mode, raw, Launch::Primary)
    }

    pub(crate) fn start_bandwidth_probe(files: &Files, dir: &Path, raw: &str) -> Result<Self> {
        Self::launch(files, dir, None, raw, Launch::Bandwidth)
    }

    /// A short-lived authenticated controller only. No proxy listener or TUN.
    pub(crate) fn start_latency_probe(files: &Files, dir: &Path, raw: &str) -> Result<Self> {
        Self::launch(files, dir, None, raw, Launch::Latency)
    }

    fn launch(
        files: &Files,
        dir: &Path,
        mode: Option<crate::proxy::ProxyMode>,
        raw: &str,
        _purpose: Launch,
    ) -> Result<Self> {
        let guard = free()?;
        let addr = guard.local_addr().map_err(|_| no_port())?;
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| crate::i18n::t().core.secret_failed)?;
        let key: String = bytes.iter().map(|n| format!("{n:02x}")).collect();
        let (mut v, reservations, _hints) = if _purpose == Launch::Latency {
            let (mut v, hints) = sanitized_profile(raw, addr.port(), &key)?;
            apply_profile_settings(&mut v, &files.prefs, &files.dns)?;
            for listener in ["mixed-port", "port", "socks-port"] {
                v[listener] = 0.into();
            }
            (v, Vec::new(), hints)
        } else {
            prepare(raw, addr.port(), &key, files.prefs, &files.dns)?
        };
        apply_smart_dns(&mut v, files)?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut tun_dns_snapshot = Vec::new();
        #[cfg(target_os = "macos")]
        let apply_tun_dns = files.tun_grant.is_some();
        #[cfg(target_os = "android")]
        let apply_tun_dns = false;
        #[cfg(not(any(target_os = "macos", target_os = "android")))]
        let apply_tun_dns = crate::network::tun_supported();
        if apply_tun_dns {
            prepare_tun_dns(&mut v, || {
                let servers = system_dns_servers();
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                {
                    tun_dns_snapshot = physical_dns_servers();
                }
                servers
            });
        }
        if let Some(mode) = mode {
            v["mode"] = mode.as_str().into();
        }
        if let Some(routes) = files.profiles.routes() {
            crate::routing::overlay_in(&mut v, routes, dir)?;
        }
        #[cfg(all(target_os = "android", not(test)))]
        let native_tun = _purpose.android_runtime(&mut v, _hints, || {
            crate::platform::android::EmbeddedCore::tunnel_capabilities().map_err(|_| lost())
        })?;
        let bundled_geo = files
            .bundled_geo
            .as_deref()
            .unwrap_or_else(|| files.exe.parent().unwrap_or(dir));
        let (need_site, need_mmdb) = profile_geo_needs(&v);
        crate::geo::stage_needed_from_dir(bundled_geo, dir, need_site, need_mmdb)?;
        // Concord run copies the profile to config.yaml. Isolate its mutable files.
        let home = tempfile::Builder::new()
            .prefix("run-")
            .tempdir_in(dir)
            .map_err(|_| io())?;
        #[cfg(target_os = "macos")]
        let embedded = files.tun_grant.is_some();
        #[cfg(not(target_os = "macos"))]
        let embedded = false;
        for line in include_str!("../scripts/geodata.lock").lines() {
            let name = line.split_whitespace().next().unwrap();
            let needed = match name {
                crate::geo::SITE => need_site,
                crate::geo::MMDB => need_mmdb,
                _ => true,
            };
            if !needed {
                continue;
            }
            let src = dir.join(name);
            let dest = home.path().join(name);
            // Elevated Concord rejects multiply-linked files.
            if embedded || fs::hard_link(&src, &dest).is_err() {
                fs::copy(src, dest).map_err(|_| io())?;
            }
        }
        let version = env!("CONCORD_VERSION").to_owned();
        let config = validated(&files.exe, dir, &v)?;
        #[cfg(not(target_os = "macos"))]
        let mut cmd = {
            let mut cmd = command(&files.exe, dir);
            cmd.args(["run", "-d"])
                .arg(home.path())
                .arg("-c")
                .arg(config.path());
            cmd
        };
        let ports: Vec<_> = reservations.iter().map(|r| r.number).collect();
        drop(reservations);
        drop(guard);
        #[cfg(target_os = "macos")]
        let mut process = {
            fs::copy(config.path(), home.path().join("config.yaml")).map_err(|_| io())?;
            if let Some(grant) = &files.tun_grant {
                crate::platform::macos_tun::launch(&grant.exe, home.path(), addr, &key)?
            } else {
                crate::platform::macos_tun::launch_local(&files.exe, home.path(), addr, &key)?
            }
        };
        #[cfg(target_os = "linux")]
        let privileged = files.tun_grant.is_some();
        #[cfg(target_os = "linux")]
        let mut process = match &files.tun_grant {
            Some(grant) => {
                let mut privileged = command(&grant.exe, dir);
                privileged
                    .args(["run", "-d"])
                    .arg(home.path())
                    .arg("-c")
                    .arg(config.path());
                Process::spawn_capable(&mut privileged)?
            }
            None => Process::spawn_with_stderr_tail(&mut cmd)?,
        };
        #[cfg(all(target_os = "android", not(test)))]
        let mut process = if native_tun {
            Runtime::Embedded(
                crate::platform::android::EmbeddedCore::start(
                    home.path().to_str().ok_or_else(io)?,
                    config.path().to_str().ok_or_else(io)?,
                    &addr.to_string(),
                    &key,
                )
                .map_err(|_| lost())?,
            )
        } else {
            Runtime::Child(Process::spawn(&mut cmd)?)
        };
        #[cfg(not(any(
            target_os = "macos",
            target_os = "linux",
            all(target_os = "android", not(test))
        )))]
        let mut process = Process::spawn(&mut cmd)?;
        #[cfg(windows)]
        process.prefer_throughput();
        let start = Instant::now();
        loop {
            if exited(&mut process)? {
                record_runtime_exit(dir, "startup_exit", &mut process);
                return Err(lost());
            }
            if start.elapsed() > Duration::from_secs(10) {
                return Err(crate::i18n::t().core.start_timeout);
            }
            if let Ok(mut socket) = TcpStream::connect_timeout(&addr, SHORT) {
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .map_err(|_| lost())?;
                socket.set_write_timeout(Some(SHORT)).map_err(|_| lost())?;
                write!(
                    socket,
                    "GET /traffic HTTP/1.0\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\n\r\n"
                )
                .map_err(|_| lost())?;
                let mut stream = BufReader::new(socket);
                let mut line = String::new();
                stream.read_line(&mut line).map_err(|_| lost())?;
                if !line.starts_with("HTTP/1.") || !line.contains(" 200 ") {
                    return Err(lost());
                }
                // Consume headers before reporting the stream as ready.
                loop {
                    line.clear();
                    if stream.read_line(&mut line).map_err(|_| lost())? == 0
                        || start.elapsed() > Duration::from_secs(10)
                    {
                        return Err(lost());
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                for p in &ports {
                    TcpStream::connect_timeout(&SocketAddr::from((LOCAL, *p)), SHORT)
                        .map_err(|_| no_port())?;
                }
                let endpoint = ["mixed-port", "port", "socks-port"]
                    .into_iter()
                    .zip([crate::i18n::t().core.mixed, "HTTP", "SOCKS"])
                    .filter_map(|(k, name)| {
                        v[k].as_u64()
                            .filter(|p| *p > 0)
                            .map(|p| format!("{name} {LOCAL}:{p}"))
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                #[cfg(target_os = "macos")]
                let tun_route = v["dns"]["fake-ip-range"]
                    .as_str()
                    .and_then(crate::platform::macos_tun::fake_ip_route_target);
                return Ok(Self {
                    controller: crate::proxy::Controller {
                        address: addr,
                        secret: key,
                    },
                    process,
                    _home: home,
                    stream,
                    traffic_watch: TrafficWatch::new(Instant::now()),
                    version,
                    mode: v["mode"]
                        .as_str()
                        .and_then(crate::proxy::ProxyMode::parse)
                        .unwrap_or_default(),
                    endpoint,
                    #[cfg(target_os = "android")]
                    tun_ipv6: android_tun_ipv6(&v),
                    uses_fake_ip: v["dns"]["enable"].as_bool() == Some(true)
                        && v["dns"]["enhanced-mode"].as_str() == Some("fake-ip"),
                    http_port: ["mixed-port", "port"]
                        .into_iter()
                        .filter_map(|k| v[k].as_u64())
                        .find(|p| *p > 0)
                        .map(|p| p as u16),
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    tun_dns_snapshot,
                    #[cfg(target_os = "macos")]
                    tun_route,
                    #[cfg(target_os = "linux")]
                    privileged,
                });
            }
            sleep(Duration::from_millis(80))
        }
    }
    pub fn poll(&mut self) -> Result<Option<Rate>> {
        if exited(&mut self.process)? {
            return Err(lost());
        }
        if self.stream.buffer().is_empty() {
            let s = self.stream.get_ref();
            s.set_read_timeout(Some(Duration::from_millis(20)))
                .map_err(|_| lost())?;
            match s.peek(&mut [0]) {
                Ok(0) => return Err(lost()),
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    // A slow TUN transition may have queued several valid samples.
                    // Only expire a stream that has no data waiting.
                    if self
                        .traffic_watch
                        .expired(Instant::now(), cfg!(target_os = "android"))
                    {
                        return Err(lost());
                    }
                    return Ok(None);
                }
                Err(_) => return Err(lost()),
            }
        }
        self.stream
            .get_ref()
            .set_read_timeout(Some(SHORT))
            .map_err(|_| lost())?;
        let mut line = String::new();
        if self.stream.read_line(&mut line).map_err(|_| lost())? == 0 {
            return Err(lost());
        }
        if !line.starts_with('{') {
            return Ok(None);
        }
        let rate = serde_json::from_str(&line).map_err(|_| lost())?;
        self.traffic_watch = TrafficWatch::new(Instant::now());
        Ok(Some(rate))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tun_pins_default_dns_before_hot_switch() {
        let (mut v, ..) = prepare(
            "mode: direct",
            1,
            "test",
            Preferences::default(),
            &Default::default(),
        )
        .unwrap();
        assert!(v.get("dns").is_none());
        prepare_tun_dns(&mut v, || {
            vec!["192.0.2.53".to_owned(), "2001:db8::53".to_owned()]
        });
        assert_eq!(v["dns"]["enable"], true);
        assert_eq!(
            v["dns"]["nameserver"],
            serde_yaml::to_value(TUN_DOMESTIC_DOH).unwrap()
        );
        assert_eq!(
            v["dns"]["default-nameserver"],
            serde_yaml::to_value(["192.0.2.53", "2001:db8::53", "223.5.5.5", "119.29.29.29"])
                .unwrap()
        );
        assert_eq!(
            v["dns"]["proxy-server-nameserver"],
            serde_yaml::to_value(["192.0.2.53", "2001:db8::53", "223.5.5.5", "119.29.29.29"])
                .unwrap()
        );
        assert_eq!(
            v["dns"]["direct-nameserver"],
            serde_yaml::to_value(["192.0.2.53", "2001:db8::53", "223.5.5.5", "119.29.29.29"])
                .unwrap()
        );
        assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(v["dns"]["fake-ip-range"], "198.18.0.1/16");
        assert!(v["dns"].get("fallback").is_none());
        assert_eq!(v["sniffer"]["enable"], true);
        assert_eq!(v["sniffer"]["override-destination"], true);
        assert!(v["dns"].get("listen").is_none());
        assert_eq!(v["tun"]["enable"], false);
        assert!(v["tun"].get("stack").is_none());
        assert_eq!(v["tun"]["strict-route"], true);
        assert_eq!(
            v["tun"]["dns-hijack"],
            serde_yaml::to_value(["any:53", "tcp://any:53"]).unwrap()
        );
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn tun_excludes_tailscale_domains_and_routes_preserving_user_entries() {
        let mut v = Value::Mapping(Default::default());
        v["tun"]["route-exclude-address"] = serde_yaml::to_value(["192.0.2.0/24"]).unwrap();
        prepare_tun_dns(&mut v, Vec::new);
        let filter = v["dns"]["fake-ip-filter"].as_sequence().unwrap();
        for domain in ["+.tailscale.com", "+.tailscale.io", "+.ts.net"] {
            assert!(filter.contains(&Value::String(domain.into())), "{domain}");
        }
        assert_eq!(
            v["tun"]["route-exclude-address"],
            serde_yaml::to_value(["192.0.2.0/24", "100.64.0.0/10", "fd7a:115c:a1e0::/48"]).unwrap()
        );

        let mut v4_only = Value::Mapping(Default::default());
        v4_only["ipv6"] = false.into();
        prepare_tun_dns(&mut v4_only, Vec::new);
        assert_eq!(
            v4_only["tun"]["route-exclude-address"],
            serde_yaml::to_value(["100.64.0.0/10"]).unwrap()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tun_falls_back_to_public_dns_without_system_resolver() {
        let mut v = Value::Mapping(Default::default());
        prepare_tun_dns(&mut v, Vec::new);
        assert_eq!(
            v["dns"]["direct-nameserver"],
            serde_yaml::to_value(FALLBACK_DNS).unwrap()
        );
        assert_eq!(
            v["dns"]["proxy-server-nameserver"],
            serde_yaml::to_value(FALLBACK_DNS).unwrap()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_scutil_dns_drops_tun_and_link_local_resolvers() {
        let text = "\
DNS configuration\n\nresolver #1\n  nameserver[0] : 198.18.0.2\n  if_index : 26 (utun7)\n  order : 1\n\nresolver #2\n  nameserver[0] : 198.18.0.2\n  if_index : 26 (utun7)\n  order : 200000\n\nDNS configuration (for scoped queries)\n\nresolver #1\n  nameserver[0] : fe80::1%en0\n  nameserver[1] : 192.168.3.1\n  nameserver[2] : 2001:db8::53%en0\n  if_index : 7 (en0)\n\nresolver #2\n  nameserver[0] : 198.18.0.2\n  if_index : 26 (utun7)\n";
        assert_eq!(
            parse_scutil_dns(text),
            vec!["192.168.3.1".to_owned(), "2001:db8::53".to_owned()]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_physical_dns_stays_stable_across_tun_and_tailscale() {
        // Shape of scutil --dns with Tailscale on: utun11 carries MagicDNS,
        // while en0 still owns the physical network resolver.
        let scutil = "\
DNS configuration

resolver #1
  nameserver[0] : 100.100.100.100
  nameserver[1] : fd7a:115c:a1e0::53
  if_index : 32 (utun11)
  flags    : Supplemental, Request A records, Request AAAA records
  order    : 102400

resolver #2
  nameserver[0] : fe80::1c8e:2aff:feed:4064%en0
  nameserver[1] : 172.20.10.1
  if_index : 11 (en0)
  flags    : Request A records, Request AAAA records
  order    : 200000

DNS configuration (for scoped queries)

resolver #1
  nameserver[0] : fe80::1c8e:2aff:feed:4064%en0
  nameserver[1] : 172.20.10.1
  if_index : 11 (en0)
  flags    : Scoped, Request A records, Request AAAA records

resolver #2
  nameserver[0] : 100.100.100.100
  nameserver[1] : fd7a:115c:a1e0::53
  if_index : 32 (utun11)
  flags    : Scoped, Request A records, Request AAAA records
";
        // With TUN on, scutil adds Concord's global resolver; the physical
        // interface resolver and the filtered Tailscale one are unchanged.
        let with_tun = "\
DNS configuration

resolver #0
  nameserver[0] : 198.18.0.2
  nameserver[1] : fdfe:dcba:9876::2
  order : 100000

resolver #1
  nameserver[0] : 100.100.100.100
  nameserver[1] : fd7a:115c:a1e0::53
  if_index : 32 (utun11)
  order : 102400

resolver #2
  nameserver[0] : fe80::1c8e:2aff:feed:4064%en0
  nameserver[1] : 172.20.10.1
  if_index : 11 (en0)
  order : 200000
";
        assert_eq!(parse_scutil_dns(scutil), ["172.20.10.1"]);
        assert_eq!(parse_scutil_dns(with_tun), parse_scutil_dns(scutil));
        // The resolv.conf supplement holds Tailscale's primary resolver but
        // is not the physical-network watch set.
        assert_eq!(
            parse_resolv_conf("nameserver 100.100.100.100\nnameserver fd7a:115c:a1e0::53\n"),
            ["100.100.100.100", "fd7a:115c:a1e0::53"]
        );
        let switched_network = scutil.replace("172.20.10.1", "192.168.50.1");
        assert_ne!(
            parse_scutil_dns(&switched_network),
            parse_scutil_dns(scutil)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_resolv_conf_drops_self_and_link_local_resolvers() {
        let text = "nameserver 198.18.0.2\nnameserver fdfe:dcba:9876::2\nnameserver invalid\nnameserver 169.254.1.1\nnameserver 0.0.0.0\nnameserver 192.0.2.53\n";
        assert_eq!(parse_resolv_conf(text), vec!["192.0.2.53".to_owned()]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tun_preserves_explicit_dns_and_split_policy() {
        let raw =
            "mode: direct\ndns: {enable: true, nameserver-policy: {'+.corp.test': [192.0.2.1]}}";
        let (mut v, ..) =
            prepare(raw, 1, "test", Preferences::default(), &Default::default()).unwrap();
        prepare_tun_dns(&mut v, || vec!["192.0.2.53".to_owned()]);
        assert_eq!(v["dns"]["nameserver"][0], "192.0.2.53");
        assert_eq!(v["dns"]["nameserver-policy"]["+.corp.test"][0], "192.0.2.1");
        let original = v.clone();
        prepare_tun_dns(&mut v, || panic!("explicit DNS needs no snapshot"));
        assert_eq!(v, original);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tun_pins_only_system_references_in_custom_dns() {
        let dns = crate::dns::Settings {
            custom: true,
            nameserver: vec!["https://dns.example/dns-query".into()],
            fallback: vec!["system".into(), "192.0.2.2".into()],
            ..Default::default()
        };
        let (mut v, ..) = prepare("mode: direct", 1, "test", Preferences::default(), &dns).unwrap();
        prepare_tun_dns(&mut v, || vec!["192.0.2.53".to_owned()]);
        assert_eq!(v["dns"]["nameserver"][0], "https://dns.example/dns-query");
        assert_eq!(v["dns"]["default-nameserver"][0], "192.0.2.53");
        assert_eq!(v["dns"]["fallback"][0], "192.0.2.53");
        assert_eq!(v["dns"]["fallback"][1], "192.0.2.2");
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires pinned Concord; validates synthetic DNS without starting TUN"]
    fn macos_tun_dns_passes_concord_validation() {
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        crate::service::verify_core(&exe).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let api = free().unwrap();
        let (mut v, ..) = prepare(
            "mode: direct",
            api.local_addr().unwrap().port(),
            "test",
            Preferences::default(),
            &Default::default(),
        )
        .unwrap();
        prepare_tun_dns(&mut v, || {
            vec!["192.0.2.53".to_owned(), "2001:db8::53".to_owned()]
        });
        validated(&exe, dir.path(), &v).unwrap();
    }

    #[test]
    fn traffic_timeout_counts_only_observed_android_silence() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut watch = TrafficWatch::new(start);
        assert!(!watch.expired(at(650), true));
        // Android paused both the controller and the service. The first
        // post-resume read may beat the next one-second traffic sample.
        assert!(!watch.expired(at(18_650), true));
        assert!(!watch.expired(at(19_300), true));

        // Repeated gaps cannot keep a dead stream alive indefinitely.
        for i in 1..=7 {
            watch.expired(at(19_300 + i * 20_000), true);
        }
        assert!(watch.expired(at(160_000), true));

        // An actual sample resets the watchdog. While scheduled, the same
        // six-second limit applies on all platforms.
        for mobile in [false, true] {
            let mut watch = TrafficWatch::new(start);
            for i in 1..=12 {
                assert!(!watch.expired(at(i * 500), mobile));
            }
            assert!(watch.expired(at(6_001), mobile));
        }
        assert!(TrafficWatch::new(start).expired(at(18_650), false));
    }

    #[test]
    fn android_bandwidth_uses_a_child_while_the_primary_owns_the_tunnel() {
        let probe = "mixed-port: 7891\nproxies: [{name: C, type: socks5, server: 127.0.0.1, port: 9000}]\nproxy-groups: [{name: Pick, type: select, proxies: [C]}]\nrules: ['MATCH,Pick']";
        for relay in [false, true] {
            let mut live: Value = serde_yaml::from_str(probe).unwrap();
            let mut auxiliary = live.clone();
            let embedded = Launch::Primary
                .android_runtime(&mut live, ProfileDnsHints::default(), || Ok((relay, true)))
                .unwrap();
            assert!(embedded && requires_android_tun(&live));
            let held = Launch::Bandwidth
                .android_runtime(&mut auxiliary, ProfileDnsHints::default(), || {
                    panic!("a bandwidth child must not request a TUN")
                })
                .unwrap();
            assert!(!held);
            assert!(auxiliary.get("dns").is_none());
            assert_eq!(auxiliary["proxy-groups"], live["proxy-groups"]);
        }
    }

    #[test]
    fn android_old_systems_never_silently_ignore_owner_rules_or_require_hev() {
        let parse = |s| serde_yaml::from_str::<Value>(s).unwrap();
        let plain = parse("rules: ['MATCH,DIRECT']");
        let dns = parse("dns: {enable: true}\nrules: ['MATCH,PROXY']");
        let owner = parse("rules: ['AND,((NETWORK,TCP),(UID,10495)),DIRECT']");
        let provider = parse(
            "rules: ['RULE-SET,x,PROXY']\nrule-providers:\n  x: {type: http, behavior: classical}",
        );
        for relay in [false, true] {
            for lookup in [false, true] {
                assert_eq!(android_backend(&plain, relay, lookup), Ok(!relay));
                assert_eq!(android_backend(&dns, relay, lookup), Ok(true));
                for rule in [&owner, &provider] {
                    assert_eq!(android_backend(rule, relay, lookup).is_ok(), lookup);
                    if lookup {
                        assert_eq!(android_backend(rule, relay, lookup), Ok(true));
                    }
                }
            }
        }
        let sites = parse(
            "rules: ['RULE-SET,x,PROXY']\nrule-providers:\n  x: {type: http, behavior: domain}",
        );
        assert_eq!(android_backend(&sites, false, false), Ok(true));
    }

    #[test]
    fn android_tun_detects_app_identity_in_sub_rules_and_rule_sets() {
        let needs = |raw: &str| requires_android_tun(&serde_yaml::from_str(raw).unwrap());
        assert!(needs(
            "rules: ['SUB-RULE,(NETWORK,tcp),inner','MATCH,DIRECT']\nsub-rules:\n  inner: ['PROCESS-NAME,app.qa,REJECT']"
        ));
        for field in [
            "UID,12345",
            "PROCESS-NAME-WILDCARD,app.*",
            "PROCESS-NAME-REGEX,^app",
        ] {
            assert!(needs(&format!(
                "rules: ['RULE-SET,apps,DIRECT']\nrule-providers:\n  apps: {{type: inline, behavior: classical, payload: ['{field}']}}"
            )));
        }
        let remote = "rule-providers:\n  apps: {type: http, behavior: classical, url: 'https://example.invalid/rules'}";
        assert!(needs(&format!(
            "{remote}\nrules: ['AND,((NETWORK,TCP),(RULE-SET,apps)),DIRECT']"
        )));
        assert!(!needs(&format!("{remote}\nrules: ['MATCH,DIRECT']")));
        for behavior in ["domain", "ipcidr"] {
            assert!(!needs(&format!(
                "{}\nrules: ['RULE-SET,apps,DIRECT']",
                remote.replace("classical", behavior)
            )));
        }
        assert!(!needs(
            "rules: ['RULE-SET,sites,UID']\nrule-providers:\n  sites: {type: inline, behavior: classical, payload: ['DOMAIN,example.test']}"
        ));
    }

    #[test]
    fn android_dns_keeps_profile_intent_for_domain_only_groups() {
        for profile in [
            "dns: {enable: true, listen: '0.0.0.0:5353', use-hosts: false, nameserver: [192.0.2.73]}\nrules: ['MATCH,DIRECT']",
            "rules: ['DOMAIN,one.test,Proxy', 'MATCH,REJECT']",
            "rules: ['AND,((NETWORK,tcp),(DOMAIN-SUFFIX,example.test)),DIRECT']",
            "rules: ['RULE-SET,web,Proxy', 'MATCH,DIRECT']\nrule-providers:\n  web: {type: inline, behavior: domain, payload: [one.test]}",
        ] {
            let (mut v, hints) = sanitized_profile(profile, 1, "test").unwrap();
            prepare_android_dns(&mut v, hints);
            assert!(requires_android_tun(&v), "{profile}");
            assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
            assert!(v["dns"].get("listen").is_none());
            assert!(
                !v["dns"]["nameserver"]
                    .as_sequence()
                    .unwrap()
                    .contains(&Value::from("192.0.2.73"))
            );
            assert_eq!(v["tun"]["enable"], false);
        }
    }

    #[test]
    fn android_proxy_profiles_resolve_without_udp_or_domain_rules() {
        for profile in [
            "proxies: [{name: node, type: http, server: 127.0.0.1, port: 19281}]\nrules: ['MATCH,node']",
            "mode: global\nproxies: [{name: node, type: http, server: 127.0.0.1, port: 19281}]",
            "proxy-groups: [{name: Proxy, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,Proxy']",
        ] {
            let (mut v, hints) = sanitized_profile(profile, 1, "test").unwrap();
            prepare_android_dns(&mut v, hints);
            assert!(requires_android_tun(&v), "{profile}");
            assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
            assert!(v["dns"].get("listen").is_none());
        }
        let (mut plain, hints) = sanitized_profile("mode: direct", 1, "test").unwrap();
        prepare_android_dns(&mut plain, hints);
        assert!(!requires_android_tun(&plain));
    }

    #[test]
    fn android_owner_tunnel_resolves_domains_without_exposing_profile_listeners() {
        let (mut v, _hints) = sanitized_profile(
            "dns: {enable: true, use-hosts: false, listen: '0.0.0.0:53'}\nrules: ['PROCESS-NAME,app.test,DIRECT']",
            1,
            "test",
        )
        .unwrap();
        assert!(requires_android_tun(&v));
        prepare_android_dns(&mut v, _hints);
        assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(v["dns"]["enable"], true);
        assert!(v["dns"].get("listen").is_none());
        assert_eq!(v["dns"]["use-hosts"], false);
        assert_eq!(v["tun"]["enable"], false);
        for yaml in [
            "mode: direct",
            "dns: {enable: true, enhanced-mode: redir-host, nameserver: [192.0.2.53]}",
        ] {
            let mut value: Value = serde_yaml::from_str(yaml).unwrap();
            let before = value.clone();
            prepare_android_dns(
                &mut value,
                ProfileDnsHints {
                    use_hosts: Some(false),
                    ..Default::default()
                },
            );
            assert_eq!(value, before);
        }
    }

    #[test]
    fn android_advanced_dns_keeps_profile_ipv6_and_routes_direct_queries_by_name() {
        use crate::features::network::AdvancedDns;
        let custom = crate::dns::Settings {
            custom: true,
            fake_ip: true,
            explicit_mode: true,
            nameserver: vec!["127.0.0.1:15050".into()],
            policy: vec![("+.qa.test".into(), vec!["127.0.0.1:15051".into()])],
            ..Default::default()
        };
        let mut options = AdvancedDns::read(&custom);
        options.proxy = "127.0.0.1:15052".into();
        options.direct = "127.0.0.1:15053".into();
        options.respect_rules = true;
        options.fake_range = "198.19.0.1/16".into();
        let settings = options.apply(custom).unwrap();
        for (user, profile, expected) in [
            (true, false, false),
            (false, true, false),
            (true, true, true),
        ] {
            let raw = format!(
                "dns: {{enable: true, ipv6: {profile}, listen: '0.0.0.0:53', nameserver: [192.0.2.73]}}\nrules: ['MATCH,DIRECT']"
            );
            let (mut v, hints) = sanitized_profile(&raw, 1, "test").unwrap();
            let prefs = Preferences {
                ipv6: user,
                ..Default::default()
            };
            apply_profile_settings(&mut v, &prefs, &settings).unwrap();
            prepare_android_dns(&mut v, hints);
            let d = &v["dns"];
            assert_eq!(d["ipv6"], expected);
            assert_eq!(d["enhanced-mode"], "fake-ip");
            assert_eq!(d["fake-ip-range"], "198.19.0.1/16");
            assert_eq!(d["respect-rules"], true);
            assert_eq!(d["direct-nameserver-follow-policy"], true);
            assert_eq!(d["nameserver"][0], "127.0.0.1:15050");
            assert_eq!(d["nameserver-policy"]["+.qa.test"][0], "127.0.0.1:15051");
            assert_eq!(d["proxy-server-nameserver"][0], "127.0.0.1:15052");
            assert_eq!(d["direct-nameserver"][0], "127.0.0.1:15053");
            assert!(d.get("listen").is_none());
        }
    }

    #[test]
    fn android_tun_dns_keeps_domain_mapping_with_explicit_upstreams() {
        let raw = "hosts: {direct.test: 127.0.0.1}\ndns: {enable: true, use-hosts: false, listen: '0.0.0.0:53', nameserver: [192.0.2.73], nameserver-policy: {'+.private.test': [192.0.2.5]}}\nrules: ['DOMAIN,one.test,Proxy', 'MATCH,REJECT']";
        let custom = crate::dns::Settings {
            custom: true,
            nameserver: vec!["tcp://127.0.0.1:19284".into()],
            ..Default::default()
        };
        for (secure_dns, settings) in [
            (true, custom.clone()),
            (false, custom),
            (false, Default::default()),
            (true, Default::default()),
        ] {
            let prefs = Preferences {
                secure_dns,
                ..Default::default()
            };
            let (mut v, _, hints) = prepare(raw, 1, "test", prefs, &settings).unwrap();
            let before = v["dns"].clone();
            prepare_android_dns(&mut v, hints);
            assert_eq!(
                v["dns"]["nameserver"][0],
                if settings.custom {
                    "tcp://127.0.0.1:19284"
                } else if secure_dns {
                    "https://1.1.1.1/dns-query"
                } else {
                    // A subscription supplies its split policy, not a default resolver.
                    "system"
                }
            );
            if !settings.custom {
                assert_eq!(
                    v["dns"]["nameserver-policy"]["+.private.test"][0],
                    "192.0.2.5"
                );
            }
            assert_eq!(v["dns"]["enhanced-mode"], "fake-ip");
            assert_eq!(v["dns"]["fake-ip-range"], "198.18.0.1/16");
            assert_eq!(v["dns"]["nameserver"], before["nameserver"]);
            assert_eq!(v["dns"]["use-hosts"], false);
            for key in [
                "nameserver-policy",
                "default-nameserver",
                "direct-nameserver",
                "fallback",
            ] {
                assert_eq!(v["dns"].get(key), before.get(key), "{key}");
            }
            assert!(v["dns"].get("listen").is_none());
            assert!(requires_android_tun(&v));
        }
    }

    #[test]
    fn android_dns_distinguishes_legacy_defaults_from_a_saved_real_ip_choice() {
        let raw = "proxies: []\nrules: ['MATCH,DIRECT']";
        for (explicit, fake, expected) in [
            (false, false, "fake-ip"),
            (true, true, "fake-ip"),
            (true, false, "redir-host"),
        ] {
            let settings: crate::dns::Settings = serde_json::from_value(serde_json::json!({
                "custom": true, "nameserver":["192.0.2.1"], "fallback":["192.0.2.2"],
                "policy": [["+.corp.test",["tcp://127.0.0.1:19284"]]],
                "explicit_mode": explicit, "fake_ip": fake, "fake_ip_filter": ["+.lan"]
            }))
            .unwrap();
            let (mut config, _, hints) =
                prepare(raw, 1, "test", Preferences::default(), &settings).unwrap();
            prepare_android_dns(&mut config, hints);
            let dns = &config["dns"];
            assert_eq!(dns["enhanced-mode"], expected);
            assert_eq!(dns["nameserver"][0], "192.0.2.1");
            assert_eq!(dns["fallback"][0], "192.0.2.2");
            assert_eq!(
                dns["nameserver-policy"]["+.corp.test"][0],
                "tcp://127.0.0.1:19284"
            );
            if fake {
                assert_eq!(dns["fake-ip-filter"][0], "+.lan");
            } else if explicit {
                assert!(dns.get("fake-ip-range").is_none());
                assert!(dns.get("fake-ip-filter").is_none());
            }
        }
    }

    #[test]
    fn android_tun_follows_effective_ipv6_not_the_dns_switch() {
        for (user, root, dns, expected) in [
            (false, "", "", false),
            (false, "ipv6: true", "ipv6: true", false),
            (true, "", "", true),
            (true, "ipv6: false", "ipv6: true", false),
            (true, "ipv6: true", "ipv6: false", true),
        ] {
            let prefs = Preferences {
                ipv6: user,
                ..Default::default()
            };
            let raw = format!(
                "{root}\ndns: {{enable: true, {dns}}}\nrules: ['PROCESS-NAME,app.test,DIRECT']"
            );
            let (mut config, _, hints) =
                prepare(&raw, 1, "test", prefs, &crate::dns::Settings::default()).unwrap();
            prepare_android_dns(&mut config, hints);
            assert_eq!(android_tun_ipv6(&config), expected, "{user} {raw}");
            if !expected {
                assert_eq!(config["dns"]["ipv6"], false);
            }
        }
    }

    #[test]
    fn android_dns_respects_profile_and_user_ipv6_choices() {
        let custom = crate::dns::Settings {
            custom: true,
            nameserver: vec!["tcp://127.0.0.1:19284".into()],
            ..Default::default()
        };
        for (pref, root, dns, expected) in [
            (true, "true", "", true),
            (true, "true", "ipv6: false", false),
            (true, "false", "ipv6: true", false),
            (false, "true", "ipv6: true", false),
        ] {
            let raw = format!(
                "ipv6: {root}\ndns: {{enable: true, {dns}}}\nrules: ['PROCESS-NAME,app.test,DIRECT']"
            );
            for kind in ["custom", "secure", "automatic"] {
                let prefs = Preferences {
                    ipv6: pref,
                    secure_dns: kind == "secure",
                    ..Default::default()
                };
                let default = crate::dns::Settings::default();
                let settings = if kind == "custom" { &custom } else { &default };
                let (mut value, _, hints) = prepare(&raw, 1, "test", prefs, settings).unwrap();
                prepare_android_dns(&mut value, hints);
                assert_eq!(value["dns"]["ipv6"], expected, "{kind} {pref} {raw}");
                if kind == "custom" {
                    assert_eq!(value["dns"]["nameserver"][0], custom.nameserver[0]);
                }
            }
        }
    }

    #[test]
    fn android_tun_selection_respects_effective_dns_and_process_rules() {
        let config = |raw: &str, prefs, dns: &crate::dns::Settings| {
            prepare(raw, 1, "test", prefs, dns).unwrap().0
        };
        let plain = config("mode: direct", Preferences::default(), &Default::default());
        assert!(!requires_android_tun(&plain));
        let secure = config(
            "mode: direct",
            Preferences {
                secure_dns: true,
                ..Default::default()
            },
            &Default::default(),
        );
        assert!(requires_android_tun(&secure));
        let custom = crate::dns::Settings {
            custom: true,
            nameserver: vec!["192.0.2.53".into()],
            ..Default::default()
        };
        let custom = config("mode: direct", Preferences::default(), &custom);
        assert_eq!(custom["dns"]["nameserver"][0], "192.0.2.53");
        assert!(requires_android_tun(&custom));
        for preset in [
            include_str!("../assets/smart/mainland-dns.yaml"),
            include_str!("../assets/smart/overseas-dns.yaml"),
        ] {
            assert!(requires_android_tun(&serde_yaml::from_str(preset).unwrap()));
        }
        let mut rule = plain;
        rule["rules"] = Value::Sequence(vec!["PROCESS-NAME,app.clashlite.qa.alpha,REJECT".into()]);
        assert!(requires_android_tun(&rule));
        rule["rules"] = Value::Sequence(vec![
            "AND,((NETWORK,TCP),(PROCESS-NAME,app.qa)),DIRECT".into(),
        ]);
        assert!(requires_android_tun(&rule));
    }
    #[test]
    fn secure_dns_is_opt_in_and_does_not_start_tun() {
        let prefs = Preferences {
            secure_dns: true,
            ..Default::default()
        };
        let (v, ..) = prepare("mode: direct", 1, "test", prefs, &Default::default()).unwrap();
        assert_eq!(v["dns"]["nameserver"][1], "tls://1.0.0.1:853");
        assert!(v["dns"].get("listen").is_none());
        assert_eq!(v["tun"]["enable"], false);
        assert_eq!(v["tun"]["dns-hijack"][0], "any:53");
    }
    #[test]
    fn ipv6_off_overrides_the_profile_and_on_keeps_it() {
        let raw = "mode: direct\nipv6: true\ndns: {enable: true, nameserver-policy: {'+.corp.test': [192.0.2.1]}}";
        let off = Preferences {
            ipv6: false,
            ..Default::default()
        };
        let (v, ..) = prepare(raw, 1, "test", off, &Default::default()).unwrap();
        assert_eq!(v["ipv6"], false);
        assert_eq!(v["dns"]["ipv6"], false);
        let (v, ..) = prepare("mode: direct", 1, "test", off, &Default::default()).unwrap();
        assert_eq!(v["ipv6"], false);
        assert!(v.get("dns").is_none());
        let on = Preferences {
            ipv6: true,
            ..Default::default()
        };
        let (v, ..) = prepare(raw, 1, "test", on, &Default::default()).unwrap();
        assert_eq!(v["ipv6"], true);
        assert!(v["dns"].get("ipv6").is_none());
        let (v, ..) = prepare("mode: direct", 1, "test", on, &Default::default()).unwrap();
        assert!(v.get("ipv6").is_none());
    }
    #[test]
    fn split_dns_keeps_domain_policy_without_exposing_a_listener() {
        let raw = r#"rules: ['DOMAIN-SUFFIX,corp.test,DIRECT']
dns:
  enable: true
  listen: 0.0.0.0:1053
  enhanced-mode: fake-ip
  nameserver-policy:
    '+.corp.test': [192.0.2.1, 192.0.2.2]
"#;
        let v = sanitized(raw, 1, "test").unwrap();
        assert_eq!(v["dns"]["nameserver-policy"]["+.corp.test"][1], "192.0.2.2");
        assert_eq!(v["dns"]["nameserver"][0], "system");
        assert!(v["dns"].get("listen").is_none());
        assert!(v["dns"].get("enhanced-mode").is_none());
        let disabled = sanitized(&raw.replace("enable: true", "enable: false"), 1, "test").unwrap();
        assert!(disabled.get("dns").is_none());
    }

    #[test]
    fn direct_dns_honors_custom_and_secure_upstreams_without_a_second_resolver() {
        let address = "127.0.0.1:19953";
        for secure in [false, true] {
            let settings = crate::dns::Settings {
                custom: !secure,
                nameserver: vec![address.into()],
                ..Default::default()
            };
            let prefs = Preferences {
                secure_dns: secure,
                ..Default::default()
            };
            for explicit in [false, true] {
                let (mut desktop, _, hints) =
                    prepare("mode: direct", 1, "test", prefs, &settings).unwrap();
                if explicit {
                    desktop["dns"]["direct-nameserver"] = Value::Sequence(vec!["192.0.2.1".into()]);
                }
                let mut mobile = desktop.clone();
                prepare_tun_dns(&mut desktop, || vec!["192.0.2.53".into()]);
                prepare_android_dns(&mut mobile, hints);
                for key in ["nameserver", "direct-nameserver"] {
                    assert_eq!(
                        desktop["dns"][key], mobile["dns"][key],
                        "{key}, secure = {secure}, explicit = {explicit}"
                    );
                }
                for dns in [&desktop["dns"], &mobile["dns"]] {
                    assert_eq!(
                        dns["nameserver"][0],
                        if secure {
                            "https://1.1.1.1/dns-query"
                        } else {
                            address
                        }
                    );
                    if explicit {
                        assert_eq!(dns["direct-nameserver"][0], "192.0.2.1");
                    } else {
                        assert!(dns.get("direct-nameserver").is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn tun_direct_lookups_keep_split_dns_without_overriding_explicit_preferences() {
        let raw =
            "mode: direct\ndns: {enable: true, nameserver-policy: {'+.corp.test': [192.0.2.5]}}";
        let (v, hints) = sanitized_profile(raw, 1, "test").unwrap();
        let mut desktop = v.clone();
        prepare_tun_dns(&mut desktop, || vec!["192.0.2.53".into()]);
        let flag = "direct-nameserver-follow-policy";
        assert_eq!(desktop["dns"][flag], true);
        assert_eq!(desktop["dns"]["direct-nameserver"][0], "192.0.2.53");
        let mut mobile = v;
        prepare_android_dns(&mut mobile, hints);
        assert!(mobile["dns"].get(flag).is_none());
        mobile["dns"]["direct-nameserver"] = Value::Sequence(vec!["192.0.2.53".into()]);
        mobile["dns"]["enhanced-mode"] = "redir-host".into();
        prepare_android_dns(&mut mobile, Default::default());
        assert_eq!(mobile["dns"][flag], true);
        assert_eq!(mobile["dns"]["enhanced-mode"], "redir-host");
        mobile["dns"][flag] = false.into();
        prepare_android_dns(&mut mobile, Default::default());
        assert_eq!(mobile["dns"][flag], false);
        let mut plain = sanitized("mode: direct", 1, "test").unwrap();
        prepare_tun_dns(&mut plain, Vec::new);
        assert!(plain["dns"].get(flag).is_none());
    }

    #[test]
    #[ignore = "requires packaged Concord; synthetic loopback DNS and HTTP"]
    fn live_isolated_dns() {
        use std::net::UdpSocket;
        let dns = UdpSocket::bind((LOCAL, 0)).unwrap();
        let server = TcpListener::bind((LOCAL, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("dns.yaml"),
            ..Default::default()
        };
        fs::write(&files.yaml,serde_json::json!({
            "mixed-port":free().unwrap().local_addr().unwrap().port(),
            "rules":["DOMAIN-SUFFIX,probe.test,DIRECT","MATCH,REJECT"],
            "dns":{"enable":true,"nameserver-policy":{"+.probe.test":[dns.local_addr().unwrap().to_string()]}}
        }).to_string()).unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        dns.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let resolver = std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while let Ok((n, addr)) = dns.recv_from(&mut buf) {
                let Some(end) = buf[12..n].iter().position(|b| *b == 0).map(|i| i + 17) else {
                    continue;
                };
                let missing = buf[12..].starts_with(b"\x07missing");
                let answer = !missing && buf[end - 3] == 1;
                let mut packet = buf[..end].to_vec();
                packet[2..12].copy_from_slice(&[
                    0x81,
                    if missing { 0x83 } else { 0x80 },
                    0,
                    1,
                    0,
                    u8::from(answer),
                    0,
                    0,
                    0,
                    0,
                ]);
                if answer {
                    packet.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 127, 0, 0, 1]);
                }
                dns.send_to(&packet, addr).unwrap();
                let _ = tx.send(missing);
            }
        });
        let request = |name: &str| {
            let mut client = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            write!(client,"GET http://{name}.probe.test:{port}/ HTTP/1.1\r\nHost: {name}.probe.test:{port}\r\nConnection: close\r\n\r\n").unwrap();
            let mut buf = [0; 512];
            let _ = client.read(&mut buf);
            buf.starts_with(b"HTTP/1.1 200")
        };
        server.set_nonblocking(true).unwrap();
        let http = std::thread::spawn(move || {
            for _ in 0..400 {
                if let Ok((mut s, _)) = server.accept() {
                    s.set_nonblocking(false).unwrap();
                    s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                    assert!(s.read(&mut [0; 1024]).unwrap() > 0);
                    s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                    return server;
                }
                sleep(Duration::from_millis(10));
            }
            panic!("no loopback request")
        });
        assert!(request("ok"));
        let server = http.join().unwrap();
        assert!(!request("missing"));
        assert!(server.accept().is_err());
        resolver.join().unwrap();
        let hits: Vec<_> = rx.try_iter().collect();
        assert!(hits.contains(&true) && hits.contains(&false));
    }

    #[test]
    fn mobile_listener_ignores_legacy_lan_and_uses_saved_port() {
        let raw = "mixed-port: 8888\nallow-lan: true\nbind-address: '*'\nlisteners: [{}]\nrules: [MATCH,DIRECT]";
        let mut v = sanitized(raw, 1, "test").unwrap();
        let prefs = Preferences {
            allow_lan: true,
            mixed_port: std::num::NonZeroU16::new(8123),
            ..Default::default()
        };
        apply_listener_settings(&mut v, &prefs, true);
        assert_eq!(v["mixed-port"], 8123);
        assert_eq!(v["allow-lan"], false);
        assert_eq!(v["bind-address"], "127.0.0.1");
        assert_eq!(v["external-controller"], "127.0.0.1:1");
        assert!(v.get("listeners").is_none());
    }

    #[test]
    fn lan_access_is_opt_in_and_limited_to_private_ranges() {
        let (v, ..) = prepare(
            "mode: direct",
            1,
            "test",
            Preferences::default(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(v["allow-lan"], false);
        assert_eq!(v["bind-address"], "127.0.0.1");
        let prefs = Preferences {
            allow_lan: true,
            ..Default::default()
        };
        let (v, ..) = prepare("mode: direct", 1, "test", prefs, &Default::default()).unwrap();
        if cfg!(target_os = "android") {
            assert_eq!(v["allow-lan"], false);
            assert_eq!(v["bind-address"], "127.0.0.1");
            assert_eq!(v["external-controller"], "127.0.0.1:1");
            return;
        }
        assert_eq!(v["allow-lan"], true);
        assert_eq!(v["bind-address"], "*");
        assert_eq!(v["lan-allowed-ips"][1], "10.0.0.0/8");
        assert!(
            !v["lan-allowed-ips"]
                .as_sequence()
                .unwrap()
                .iter()
                .any(|r| r == "0.0.0.0/0")
        );
        assert_eq!(v["external-controller"], "127.0.0.1:1");
    }

    #[test]
    #[ignore = "requires packaged Concord; synthetic loopback DNS"]
    fn live_custom_dns_and_flush() {
        use std::net::UdpSocket;
        let dns = UdpSocket::bind((LOCAL, 0)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("dns.yaml"),
            ..Default::default()
        };
        files.dns = crate::dns::Settings {
            custom: true,
            nameserver: vec![dns.local_addr().unwrap().to_string()],
            ..Default::default()
        };
        fs::write(
            &files.yaml,
            format!(
                "mixed-port: {}\nrules: ['MATCH,DIRECT']\n",
                free().unwrap().local_addr().unwrap().port()
            ),
        )
        .unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        let resolver = answer_dns(dns, 77);
        let query = || {
            core.controller
                .call("GET", "/dns/query?name=custom.probe.test&type=A", None)
                .unwrap()
        };
        assert_eq!(query()["Answer"][0]["data"], "192.0.2.77");
        // A cached answer is served without asking the resolver again.
        query();
        core.controller
            .call("POST", "/cache/dns/flush", None)
            .unwrap();
        assert_eq!(query()["Answer"][0]["data"], "192.0.2.77");
        assert_eq!(resolver.join().unwrap(), 2);
    }

    fn answer_dns(dns: std::net::UdpSocket, last: u8) -> std::thread::JoinHandle<usize> {
        dns.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            let mut hits = 0;
            while let Ok((n, addr)) = dns.recv_from(&mut buf) {
                let Some(end) = buf[12..n].iter().position(|b| *b == 0).map(|i| i + 17) else {
                    continue;
                };
                let a = buf[end - 3] == 1;
                let mut packet = buf[..end].to_vec();
                packet[2..12].copy_from_slice(&[0x81, 0x80, 0, 1, 0, u8::from(a), 0, 0, 0, 0]);
                if a {
                    hits += 1;
                    packet.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, last]);
                }
                dns.send_to(&packet, addr).unwrap();
            }
            hits
        })
    }

    #[test]
    #[ignore = "requires packaged Concord and a split DNS test domain"]
    fn live_split_dns() {
        let dir = tempfile::tempdir().unwrap();
        let port = free().unwrap().local_addr().unwrap().port();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("test.yaml"),
            ..Default::default()
        };
        let suffix = std::env::var("CLASHLITE_TEST_SUFFIX").unwrap();
        let dns: Vec<std::net::Ipv4Addr> = std::env::var("CLASHLITE_TEST_NS")
            .unwrap()
            .split(',')
            .map(|s| s.parse().unwrap())
            .collect();
        let url = std::env::var("CLASHLITE_TEST_URL").unwrap();
        let raw = serde_json::json!({
            "port":port, "rules":[format!("DOMAIN-SUFFIX,{suffix},DIRECT"),"MATCH,REJECT".to_string()],
            "dns":{"enable":true,"nameserver-policy":{(format!("+.{suffix}")):dns}}
        });
        fs::write(&files.yaml, raw.to_string()).unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        let result = crate::subscriptions::curl()
            .unwrap()
            .args([
                "-q",
                "--silent",
                "--head",
                "--noproxy",
                "",
                "--proxy",
                &format!("http://127.0.0.1:{}", core.http_port.unwrap()),
                "--max-time",
                "10",
                "--output",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
                "--write-out",
                "%{http_code}",
                "--url",
                &url,
            ])
            .output()
            .unwrap();
        assert_eq!(result.stdout, b"200");
    }

    #[test]
    fn provider_paths_are_private() {
        let v = sanitized("rules: [MATCH]\nbase: &base {type: http, path: '../../config.yaml'}\nrule-providers:\n  '../foo': {<<: *base, url: 'https://example.org/list'}\nproxy-providers:\n  p: {type: inline, payload: [], path: /private}\nlisteners: [{}]\ndns: {enable: true}",1,"test").unwrap();
        assert_eq!(
            v["rule-providers"]["../foo"]["path"],
            "./providers/rule-providers-0.yaml"
        );
        assert!(v["proxy-providers"]["p"].get("path").is_none());
        assert!(v.get("dns").is_none() && v.get("listeners").is_none());
        for source in [
            "type: file, path: /private",
            "type: http, url: file:///private",
            "type: http",
            "type: inline",
        ] {
            assert!(
                sanitized(
                    &format!("mode: rule\nrule-providers:\n  r: {{{source}}}"),
                    1,
                    "test"
                )
                .is_err()
            );
        }
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_subscription_providers() {
        for bytes in [512 * 1024 - 1, 512 * 1024, 512 * 1024 + 1] {
            verify_multiple_providers(bytes);
        }
    }

    fn verify_multiple_providers(bytes: usize) {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("test.yaml"),
            ..Default::default()
        };
        let server = free().unwrap();
        let addr = server.local_addr().unwrap();
        let port = free().unwrap().local_addr().unwrap().port();
        let raw = format!(
            "mixed-port: {port}
proxy-providers:
  p: {{type: http, url: 'http://{addr}/nodes', interval: 3600}}
  q: {{type: http, url: 'http://{addr}/nodes2', interval: 3600}}
rule-providers:
  r: {{type: http, behavior: classical, url: 'http://{addr}/rules', interval: 3600}}
  s: {{type: http, behavior: classical, url: 'http://{addr}/rules2', interval: 3600}}
proxy-groups:
  - {{name: Select, type: select, use: [p,q], proxies: [DIRECT]}}
rules:
  - RULE-SET,r,REJECT
  - RULE-SET,s,DIRECT
  - MATCH,Select
"
        );
        server.set_nonblocking(true).unwrap();
        let (hit, hits) = std::sync::mpsc::channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        let worker = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut rule_fetches = 0;
            let mut refreshed_nodes = false;
            while Instant::now() < deadline && !stopped.load(std::sync::atomic::Ordering::Relaxed) {
                let Ok((mut socket, _)) = server.accept() else {
                    sleep(Duration::from_millis(10));
                    continue;
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut line = String::new();
                BufReader::new(&socket).read_line(&mut line).unwrap();
                let body = if line.contains("/nodes2") {
                    "proxies:\n  - {name: Another, type: socks5, server: 127.0.0.1, port: 1081}\n"
                } else if line.contains("/rules2") {
                    "payload:\n  - DOMAIN,other.invalid\n"
                } else if line.contains("/nodes") && refreshed_nodes {
                    "proxies:\n  - {name: Recovered, type: socks5, server: 127.0.0.1, port: 1080}\n"
                } else if line.contains("/nodes") {
                    refreshed_nodes = true;
                    "proxies:\n  - {name: Fixture, type: socks5, server: 127.0.0.1, port: 1080}\n"
                } else {
                    assert!(line.contains("/rules"));
                    rule_fetches += 1;
                    if rule_fetches == 1 {
                        "payload:\n  - DOMAIN,fixture.invalid\n"
                    } else {
                        "payload:\n  - DOMAIN,fixture.invalid\n  - DOMAIN,second.invalid\n"
                    }
                };
                let body = format!("{body}#{}", "x".repeat(bytes - body.len() - 1));
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                if hit.send(line.contains("/nodes")).is_err() {
                    return;
                }
            }
        });
        inspect(&files.exe, dir.path(), &raw, &Default::default()).unwrap();
        fs::write(&files.yaml, raw).unwrap();
        let mut core = Core::start(&files, dir.path()).unwrap();
        let first: Vec<bool> = (0..4)
            .map(|_| hits.recv_timeout(Duration::from_secs(15)).unwrap())
            .collect();
        assert!(first.contains(&true) && first.contains(&false));
        let nodes = core.controller.call("GET", "/proxies", None).unwrap();
        assert!(
            nodes["proxies"]["Select"]["all"]
                .to_string()
                .contains("Fixture"),
            "{nodes}"
        );
        assert!(
            nodes["proxies"]["Select"]["all"]
                .to_string()
                .contains("Another")
        );
        let rules = core
            .controller
            .call("GET", "/providers/rules", None)
            .unwrap();
        assert_eq!(rules["providers"]["r"]["ruleCount"], 1, "{rules}");
        assert_eq!(rules["providers"]["s"]["ruleCount"], 1);
        use crate::proxy::ProviderKind;
        let listed = core.controller.providers().unwrap().providers.unwrap();
        let names: Vec<_> = listed.iter().map(|p| (p.kind, p.name.as_str())).collect();
        assert_eq!(
            names,
            [
                (ProviderKind::Proxy, "p"),
                (ProviderKind::Proxy, "q"),
                (ProviderKind::Rule, "r"),
                (ProviderKind::Rule, "s")
            ]
        );
        assert_eq!(listed[0].count, 1);
        assert_eq!(listed[0].vehicle, "HTTP");
        assert!(!listed[1].updated.is_empty());
        let refreshed = core
            .controller
            .update_provider(ProviderKind::Rule, "r")
            .unwrap()
            .providers
            .unwrap();
        assert!(!hits.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(refreshed[2].count, 2);
        let reply = core.controller.update_provider(ProviderKind::Proxy, "p");
        let mut results = Vec::new();
        crate::service::publish_provider_result(Some(&mut core), reply, |r| {
            results.push(r.unwrap())
        });
        assert!(hits.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(results.len(), 2);
        assert!(results[0].providers.is_some());
        assert!(
            results[1]
                .groups
                .iter()
                .any(|g| g.name == "Select" && g.members.iter().any(|n| n == "Recovered"))
        );
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(core);
        worker.join().unwrap();
    }
    #[test]
    fn provider_missing_references_do_not_echo_source() {
        let errors = &crate::i18n::t().core;
        for (raw, message) in [
            (
                "proxy-groups: [{name: Select, type: select, use: ['https://private.invalid/key']}]",
                errors.missing_proxy_source,
            ),
            (
                "rules: ['RULE-SET,https://private.invalid/key,DIRECT']",
                errors.missing_rule_source,
            ),
            (
                "rules: ['MATCH,DIRECT']\nsub-rules: {nested: ['RULE-SET,missing,DIRECT']}",
                errors.missing_rule_source,
            ),
        ] {
            assert_eq!(sanitized(raw, 1, "test").unwrap_err(), message);
            assert!(!message.contains("private.invalid"));
        }
    }

    // Serve one body at a time without allocating a 64 MiB buffer. A held socket
    // exercises Concord's real deadline; the test never contacts a public server.
    #[test]
    #[ignore = "requires packaged Concord; transfers ~400 MiB on loopback and waits for two deadlines"]
    fn live_provider_failure_matrix() {
        use crate::proxy::ProviderKind;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        const LIMIT: usize = 64 * 1024 * 1024;
        const STALL: usize = usize::MAX;
        let dir = tempfile::tempdir().unwrap();
        let listener = free().unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let size = Arc::new(AtomicUsize::new(512));
        let bytes = size.clone();
        let (done, exit) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let mut stalled = Vec::new();
            let pad = [b'x'; 65536];
            while matches!(exit.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
                let Ok((mut socket, _)) = listener.accept() else {
                    sleep(Duration::from_millis(10));
                    continue;
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&socket).lines();
                let request = reader.next().unwrap().unwrap();
                for line in reader {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let n = bytes.load(Ordering::Relaxed);
                if n == STALL {
                    stalled.push(socket);
                    continue;
                }
                let body = match (request.contains("/nodes"), n == 0) {
                    (true, true) => "proxies: []\n",
                    (false, true) => "payload: []\n",
                    (true, false) => {
                        "proxies: [{name: Fixture, type: socks5, server: 127.0.0.1, port: 9}]\n#"
                    }
                    (false, false) => "payload: ['DOMAIN,local.invalid']\n#",
                };
                let len = n.max(body.len());
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
                let mut left = len - body.len();
                while left > 0 {
                    let part = left.min(pad.len());
                    if socket.write_all(&pad[..part]).is_err() {
                        break;
                    }
                    left -= part;
                }
            }
        });
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            ..Default::default()
        };
        let port = free().unwrap().local_addr().unwrap().port();
        let raw = format!(
            "mixed-port: {port}
proxy-providers:
  p: {{type: http, url: 'http://{addr}/nodes?private', interval: 3600}}
rule-providers:
  r: {{type: http, behavior: classical, url: 'http://{addr}/rules?private', interval: 3600}}
proxy-groups: [{{name: Pick, type: select, use: [p]}}]
rules: ['RULE-SET,r,REJECT','MATCH,DIRECT']
"
        );
        let core = Core::start_raw(&files, dir.path(), None, &raw).unwrap();
        let tr = crate::i18n::t();
        for (kind, name, label) in [
            (ProviderKind::Proxy, "p", tr.groups.proxy_provider),
            (ProviderKind::Rule, "r", tr.groups.rule_provider),
        ] {
            for n in [LIMIT - 1, LIMIT, LIMIT + 1, 0, STALL, 512] {
                size.store(n, Ordering::Relaxed);
                let result = core.controller.update_provider(kind, name);
                let expected = match n {
                    0 => Some(tr.proxy.provider_empty(label)),
                    STALL => Some(tr.proxy.provider_timeout(label)),
                    n if n > LIMIT => Some(tr.proxy.provider_limit(label)),
                    _ => None,
                };
                if let Some(error) = expected {
                    assert_eq!(result.err(), Some(error), "{kind:?} {n}");
                } else {
                    let providers = result.unwrap().providers.unwrap();
                    assert!(
                        providers
                            .iter()
                            .any(|p| p.kind == kind && p.name == name && p.count == 1)
                    );
                }
            }
        }
        drop(done);
        server.join().unwrap();
    }

    fn socks_request(core: &Core, request: &[u8]) -> (TcpStream, u16) {
        let timeout = Duration::from_secs(3);
        let mut socket = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
        socket.set_read_timeout(Some(timeout)).unwrap();
        socket.write_all(&[5, 1, 0]).unwrap();
        let mut auth = [0; 2];
        socket.read_exact(&mut auth).unwrap();
        assert_eq!(auth, [5, 0]);
        socket.write_all(request).unwrap();
        let mut header = [0; 4];
        socket.read_exact(&mut header).unwrap();
        assert_eq!(&header[..3], &[5, 0, 0]);
        let mut address = [0; 16];
        let len = match header[3] {
            1 => 4,
            4 => 16,
            _ => panic!("unexpected SOCKS address"),
        };
        socket.read_exact(&mut address[..len]).unwrap();
        let mut port = [0; 2];
        socket.read_exact(&mut port).unwrap();
        (socket, u16::from_be_bytes(port))
    }

    fn socks_frame(mut frame: Vec<u8>, dest: SocketAddr) -> Vec<u8> {
        match dest {
            SocketAddr::V4(a) => {
                frame.push(1);
                frame.extend(a.ip().octets());
            }
            SocketAddr::V6(a) => {
                frame.push(4);
                frame.extend(a.ip().octets());
            }
        }
        frame.extend(dest.port().to_be_bytes());
        frame
    }

    fn tcp_echo(core: &Core, dest: SocketAddr, check: impl FnOnce(SocketAddr)) {
        let timeout = Duration::from_secs(3);
        let echo = TcpListener::bind(dest).unwrap();
        let dst = echo.local_addr().unwrap();
        let request = socks_frame(vec![5, 1, 0], dst);
        let (mut client, _) = socks_request(core, &request);
        client.write_all(b"ping").unwrap();
        echo.set_nonblocking(true).unwrap();
        let start_time = Instant::now();
        let mut peer = loop {
            if let Ok((socket, _)) = echo.accept() {
                break socket;
            }
            assert!(start_time.elapsed() < timeout);
            sleep(Duration::from_millis(10));
        };
        // Winsock can inherit nonblocking mode from the listener.
        peer.set_nonblocking(false).unwrap();
        peer.set_read_timeout(Some(timeout)).unwrap();
        let mut data = [0; 4];
        peer.read_exact(&mut data).unwrap();
        assert_eq!(&data, b"ping");
        peer.write_all(b"pong").unwrap();
        client.read_exact(&mut data).unwrap();
        assert_eq!(&data, b"pong");
        check(dst);
    }

    fn udp_echo(core: &Core, dest: SocketAddr, check: impl FnOnce(SocketAddr)) {
        let timeout = Duration::from_secs(3);
        let echo = UdpSocket::bind(dest).unwrap();
        let client = UdpSocket::bind((LOCAL, 0)).unwrap();
        echo.set_read_timeout(Some(timeout)).unwrap();
        client.set_read_timeout(Some(timeout)).unwrap();
        let (_control, relay) = socks_request(core, &[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]);
        let dst = echo.local_addr().unwrap();
        let mut frame = socks_frame(vec![0, 0, 0], dst);
        frame.extend(b"ping");
        client.send_to(&frame, (LOCAL, relay)).unwrap();
        let mut buf = [0; 128];
        let (size, peer) = echo
            .recv_from(&mut buf)
            .unwrap_or_else(|e| panic!("UDP echo to {dst}: {e}"));
        assert_eq!(&buf[..size], b"ping");
        echo.send_to(b"pong", peer).unwrap();
        let n = client.recv(&mut buf).unwrap();
        assert!(buf[..n].ends_with(b"pong"));
        check(dst);
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_chain_loopback() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            ..Default::default()
        };
        let start = |spec: &str| {
            let port = free().unwrap().local_addr().unwrap().port();
            let raw = format!("mixed-port: {port}\n{spec}\n");
            Core::start_raw(&files, dir.path(), None, &raw).unwrap()
        };
        let first = start("rules: ['MATCH,DIRECT']");
        let last = start("rules: ['MATCH,DIRECT']");
        let a = first.http_port.unwrap();
        let b = last.http_port.unwrap();
        let nodes = format!(
            "mode: rule\nproxies:\n - {{name: A, type: socks5, server: 127.0.0.1, port: {a}, udp: true}}\n - {{name: B, type: socks5, server: 127.0.0.1, port: {b}, udp: true}}"
        );
        let spec = format!(
            "{}\nrules: ['MATCH,B']",
            nodes.replace("name: B,", "name: B, dialer-proxy: A,")
        );
        let inspect_chain = |raw: &str| inspect(&files.exe, dir.path(), raw, &Default::default());
        assert_eq!(inspect_chain(&spec), Ok(2));
        for invalid in [
            spec.replace("dialer-proxy: A,", "dialer-proxy: Missing,"),
            format!(
                "{nodes}\nproxy-groups: [{{name: Chain, type: relay, proxies: [A, B]}}]\nrules: ['MATCH,Chain']"
            ),
        ] {
            assert_eq!(
                inspect_chain(&invalid),
                Err(crate::i18n::t().core.check_failed)
            );
        }
        let core = start(&spec);
        // Echo alone also passes if the dialer is silently ignored. Verify data in
        // both directions at each hop while its SOCKS association is still open.
        let check = |network: &str, dst: SocketAddr| {
            let since = Instant::now();
            loop {
                let carried = |hop: &Core, target: Option<SocketAddr>| {
                    crate::connections::fetch(&hop.controller)
                        .unwrap()
                        .iter()
                        .any(|flow| {
                            flow.network == network
                                && flow.up >= 4
                                && flow.down >= 4
                                && target.is_none_or(|addr| flow.host == addr.to_string())
                        })
                };
                // SOCKS5 negotiates a separate UDP relay port on B.
                let next = (network == "TCP").then(|| SocketAddr::from((LOCAL, b)));
                if carried(&first, next) && carried(&last, Some(dst)) {
                    break;
                }
                assert!(
                    since.elapsed() < Duration::from_secs(3),
                    "{network} did not cross both hops"
                );
                sleep(Duration::from_millis(40));
            }
        };
        let local = SocketAddr::from((LOCAL, 0));
        tcp_echo(&core, local, |dst| check("TCP", dst));
        udp_echo(&core, local, |dst| check("UDP", dst));

        // Keep B and the client running. Losing A must not turn the chain into
        // a single-hop connection or send fresh traffic directly to the target.
        drop(first);
        let tcp = TcpListener::bind(local).unwrap();
        tcp.set_nonblocking(true).unwrap();
        let dst = tcp.local_addr().unwrap();
        let mut client = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
        write!(client, "CONNECT {dst} HTTP/1.1\r\nHost: {dst}\r\n\r\n").unwrap();
        let udp = UdpSocket::bind(local).unwrap();
        let sender = UdpSocket::bind(local).unwrap();
        let (_control, relay) = socks_request(&core, &[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]);
        let mut frame = socks_frame(vec![0, 0, 0], udp.local_addr().unwrap());
        frame.extend(b"ping");
        sender.send_to(&frame, (LOCAL, relay)).unwrap();
        udp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        assert!(matches!(
            udp.recv(&mut [0; 32]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ));
        assert_eq!(
            tcp.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(crate::connections::fetch(&last.controller).is_ok());
        assert!(crate::connections::fetch(&core.controller).is_ok());
    }

    #[test]
    #[ignore = "requires packaged Concord and IPv6 loopback"]
    fn live_udp_and_ipv6_loopback() {
        use std::net::{Ipv6Addr, SocketAddrV6};
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("loopback.yaml"),
            // The client preference overrides the subscription's IPv6 flag.
            prefs: Preferences {
                ipv6: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let port = free().unwrap().local_addr().unwrap().port();
        fs::write(
            &files.yaml,
            format!("mixed-port: {port}\nipv6: true\nmode: rule\nrules: ['IP-CIDR6,::1/128,DIRECT,no-resolve','IP-CIDR,127.0.0.0/8,DIRECT,no-resolve','MATCH,REJECT']\n"),
        )
        .unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        let v6 = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 0, 0, 0));
        for dest in [SocketAddr::from((LOCAL, 0)), v6] {
            udp_echo(&core, dest, |_| {});
        }
        tcp_echo(&core, v6, |_| {});
    }
    #[test]
    fn restricts_inbound_and_controller() {
        let (v, p, ..)=prepare("mode: Direct\nexternal-controller: 0.0.0.0:1\nsecret: old\nallow-lan: true\ntun: {enable: true}\nlisteners: [{}]\ndns: {listen: ':53'}",1,"new",Preferences::default(),&Default::default()).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(v["mode"], "direct");
        assert_eq!(v["secret"], "new");
        assert_eq!(v["external-controller"], "127.0.0.1:1");
        assert_eq!(v["allow-lan"], false);
        for k in ["tun", "listeners", "dns"] {
            assert!(v.get(k).is_none())
        }
    }
    #[test]
    fn rejects_invalid_configuration() {
        for s in [
            "",
            "a: [",
            "[]",
            "mode: fake",
            "port: -1",
            "port: 65536",
            "proxy-providers: {a: {}}",
        ] {
            assert!(
                prepare(s, 1, "", Preferences::default(), &Default::default()).is_err(),
                "{s}"
            )
        }
    }
    #[test]
    fn falls_forward_without_stealing_another_listener() {
        let busy = free().unwrap();
        let first = busy.local_addr().unwrap().port();
        let raw = format!("mixed-port: {first}\nport: {first}");
        let (v, guards, ..) =
            prepare(&raw, 1, "", Preferences::default(), &Default::default()).unwrap();
        assert!(guards[0].number > first);
        // HTTP only requires TCP. A lower port with busy UDP may still be usable.
        assert!(guards[1].number > first);
        assert_ne!(guards[1].number, guards[0].number);
        assert_eq!(v["mixed-port"], guards[0].number);
        assert_eq!(v["port"], guards[1].number);
        assert!(TcpListener::bind((LOCAL, guards[0].number)).is_err());
        assert!(UdpSocket::bind((LOCAL, guards[0].number)).is_err());
    }
    #[test]
    fn skips_udp_conflicts_and_control_port() {
        let busy = UdpSocket::bind((LOCAL, 0)).unwrap();
        let first = busy.local_addr().unwrap().port();
        let held = reserve(first, first + 1, true, &[first + 2], true).unwrap();
        assert!(held.number >= first + 3);
        assert!(reserve(u16::MAX, u16::MAX, true, &[], true).is_err());
    }
    #[test]
    fn merged_profile_snapshot_preserves_rule_and_local_setting_priority() {
        use crate::routing::{Group, Routes, Rule};
        let raw = "mode: rule\nipv6: true\nproxies: [{name: Node}]\nrules: ['DOMAIN,example.org,DIRECT', 'MATCH,DIRECT']";
        let prefs = Preferences {
            ipv6: false,
            secure_dns: true,
            ..Default::default()
        };
        let (mut config, _ports, ..) = prepare(raw, 0, "test", prefs, &Default::default()).unwrap();
        let routes = Routes {
            groups: vec![Group {
                name: "Office".into(),
                kind: "select".into(),
                members: vec!["Node".into()],
                url: String::new(),
                interval: 0,
            }],
            overrides: vec![(
                Rule {
                    scope: String::new(),
                    index: 1,
                    category: 0,
                    line: "DOMAIN,example.org,DIRECT".into(),
                },
                "Office".into(),
            )],
            apps: [("demo.exe".into(), "DIRECT".into())].into(),
            sites: [("example.org".into(), "Office".into())].into(),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        crate::routing::overlay_in(&mut config, &routes, dir.path()).unwrap();
        let snapshot = serde_json::json!({
            "group": config["proxy-groups"][0]["name"],
            "rules": config["rules"],
            "ipv6": config["ipv6"],
            "dns": config["dns"]["enable"],
        });
        assert_eq!(
            snapshot,
            serde_json::json!({
                "group":"Office",
                "rules":["PROCESS-NAME,demo.exe,DIRECT","DOMAIN-SUFFIX,example.org,Office",
                         "DOMAIN,example.org,Office","MATCH,DIRECT"],
                "ipv6":false, "dns":true,
            })
        );
    }
    #[test]
    fn occupied_port_and_invalid_yaml_have_distinct_remedies() {
        let busy = free().unwrap();
        let port = busy.local_addr().unwrap().port();
        assert_eq!(
            reserve(port, 0, false, &[], false).unwrap_err(),
            port_busy()
        );
        assert_eq!(
            prepare("bad: [", 0, "", Preferences::default(), &Default::default()).unwrap_err(),
            crate::i18n::t().core.invalid_yaml
        );
    }
    #[test]
    fn preferred_port_overrides_yaml_and_fallback_can_be_disabled() {
        let prefs = Preferences {
            mixed_port: std::num::NonZeroU16::new(7890),
            fallback: false,
            ..Default::default()
        };
        assert!(prepare("mixed-port: 1080", 7890, "", prefs, &Default::default()).is_err());
        let (v, ..) = prepare(
            "mixed-port: 1080",
            7890,
            "",
            Preferences {
                fallback: true,
                ..prefs
            },
            &Default::default(),
        )
        .unwrap();
        assert!(v["mixed-port"].as_u64().unwrap() > 7890);
    }
    #[test]
    fn timeout_terminates_child() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--ignored", "--exact", "core::tests::sleeper"])
            .stdout(Stdio::null());
        let mut child = Process::spawn(&mut cmd).unwrap();
        assert!(
            child
                .verify(SHORT, "timed out", "failed")
                .unwrap_err()
                .contains("timed out")
        );
        drop(child);
    }
    #[test]
    #[ignore]
    fn sleeper() {
        sleep(Duration::from_secs(10))
    }
    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn live_geo_repair() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("geo.yaml"),
            ..Default::default()
        };
        fs::write(dir.path().join("GeoSite.dat"), b"truncated").unwrap();
        fs::write(&files.yaml,"mode: rule\nrules: ['GEOSITE,github,DIRECT','GEOSITE,CN,DIRECT','GEOIP,LAN,DIRECT','GEOIP,CN,DIRECT','MATCH,DIRECT']").unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        assert_eq!(core.mode, crate::proxy::ProxyMode::Rule);
        assert!(dir.path().join("Country.mmdb").is_file());
    }
    mod mobile_dns;
    mod mobile_groups;
    mod route_probe;

    fn marker_destination(stream: &mut TcpStream) -> String {
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut header = [0; 2];
        stream.read_exact(&mut header).unwrap();
        stream.read_exact(&mut vec![0; header[1] as usize]).unwrap();
        stream.write_all(&[5, 0]).unwrap();
        let mut req = [0; 5];
        stream.read_exact(&mut req).unwrap();
        assert_eq!(&req[..4], &[5, 1, 0, 3]);
        let mut host = vec![0; req[4] as usize];
        stream.read_exact(&mut host).unwrap();
        let host = String::from_utf8(host).unwrap();
        stream.read_exact(&mut header).unwrap();
        stream.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).unwrap();
        host
    }

    fn marker_reply(mut stream: TcpStream, marker: u8) -> String {
        let host = marker_destination(&mut stream);
        let mut ping = [0];
        stream.read_exact(&mut ping).unwrap();
        stream.write_all(&[marker]).unwrap();
        host
    }

    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn live_app_and_site_precedence() {
        // The test executable and a second local Concord process open the same
        // two domains. Neither synthetic exit ever dials outside loopback.
        fn exit(marker: u8) -> (u16, std::thread::JoinHandle<Vec<String>>) {
            let listener = free().unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                let start = Instant::now();
                let mut hosts = Vec::new();
                while hosts.len() < 2 && start.elapsed() < Duration::from_secs(30) {
                    let Ok((stream, _)) = listener.accept() else {
                        sleep(Duration::from_millis(10));
                        continue;
                    };
                    hosts.push(marker_reply(stream, marker));
                }
                hosts
            });
            (port, handle)
        }
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            ..Default::default()
        };
        let (app, app_requests) = exit(90);
        let (site, site_requests) = exit(91);
        let mixed = free().unwrap().local_addr().unwrap().port();
        let mut spec:Value=serde_yaml::from_str(&format!(
            "mixed-port: {mixed}\nmode: rule\nproxies:\n - {{name: AppExit, type: socks5, server: 127.0.0.1, port: {app}}}\n - {{name: WebExit, type: socks5, server: 127.0.0.1, port: {site}}}\nrules: ['MATCH,REJECT']"
        )).unwrap();
        let mut routes = crate::routing::Routes::default();
        let process = std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        routes.apps.insert(process.clone(), "AppExit".into());
        let hosts = ["one.test", "two.test"];
        for host in hosts {
            routes.sites.insert(host.into(), "WebExit".into());
        }
        crate::routing::overlay_in(&mut spec, &routes, dir.path()).unwrap();
        assert_eq!(
            spec["rules"][0].as_str().unwrap(),
            format!("PROCESS-NAME,{process},AppExit")
        );
        let core = Core::start_raw(
            &files,
            dir.path(),
            None,
            &serde_yaml::to_string(&spec).unwrap(),
        )
        .unwrap();
        let other = free().unwrap().local_addr().unwrap().port();
        let relay=Core::start_raw(&files,dir.path(),None,&format!("mixed-port: {other}\nmode: rule\nproxies: [{{name: Relay, type: socks5, server: 127.0.0.1, port: {}}}]\nrules: ['MATCH,Relay']",core.http_port.unwrap())).unwrap();
        for host in hosts {
            let mut req = vec![5, 1, 0, 3, host.len() as u8];
            req.extend_from_slice(host.as_bytes());
            req.extend_from_slice(&443u16.to_be_bytes());
            for (source, marker) in [(&core, 90), (&relay, 91)] {
                let (mut stream, _) = socks_request(source, &req);
                stream.write_all(&[1]).unwrap();
                let mut response = [0];
                stream.read_exact(&mut response).unwrap();
                assert_eq!(response, [marker], "{host}");
            }
        }
        for handle in [app_requests, site_requests] {
            assert_eq!(handle.join().unwrap(), hosts);
        }
    }

    #[test]
    #[ignore = "requires the packaged core"]
    fn live_process_routing() {
        use crate::subscriptions::Operation;
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("process.yaml"),
            ..Default::default()
        };
        let port = free().unwrap().local_addr().unwrap().port();
        let raw = format!(
            "mixed-port: {port}\nmode: rule\nproxy-groups: [{{name: TestGroup, type: select, proxies: [REJECT]}}]\nrules: ['MATCH,REJECT']\n"
        );
        fs::write(&files.yaml, &raw).unwrap();
        files.profiles.migrate(&files.yaml);
        let process = std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        for (target, manual) in [("DIRECT", false), ("DIRECT", true), ("TestGroup", true)] {
            // The fallback must give the opposite result in both cases.
            let raw = if !manual {
                raw.replace(
                    "'MATCH,REJECT'",
                    &format!("'PROCESS-NAME,{process},DIRECT','MATCH,REJECT'"),
                )
            } else if target == "DIRECT" {
                raw.clone()
            } else {
                raw.replace("MATCH,REJECT", "MATCH,DIRECT")
            };
            fs::write(&files.yaml, &raw).unwrap();
            files.profiles = files
                .profiles
                .apply(
                    Operation::Route {
                        id: 1,
                        process: process.clone(),
                        target: manual.then(|| target.into()),
                    },
                    dir.path(),
                    &files.exe,
                )
                .unwrap();
            let core = Core::start(&files, dir.path()).unwrap();
            let endpoint = core.endpoint.rsplit_once(' ').unwrap().1;
            let dst = free().unwrap();
            dst.set_nonblocking(true).unwrap();
            let mut client = TcpStream::connect(endpoint).unwrap();
            write!(
                client,
                "GET http://{0}/test HTTP/1.1\r\nHost: {0}\r\nConnection: close\r\n\r\n",
                dst.local_addr().unwrap()
            )
            .unwrap();
            let start = Instant::now();
            let reached = loop {
                if dst.accept().is_ok() {
                    break true;
                }
                if start.elapsed() > Duration::from_secs(2) {
                    break false;
                }
                sleep(Duration::from_millis(20));
            };
            assert_eq!(reached, target == "DIRECT", "{target}");
            assert_eq!(fs::read_to_string(&files.yaml).unwrap(), raw);
        }
    }
    #[test]
    #[ignore = "requires the packaged core"]
    fn live_reject_quarantined_node() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let raw = "proxies: [{name: sample, type: nonexistent, server: 127.0.0.1, port: 1234}]\nrules: ['MATCH,DIRECT']";
        let err = inspect(&exe, dir.path(), raw, &Default::default()).unwrap_err();
        assert!(err.contains(crate::i18n::t().core.warnings));
        assert!(!err.contains("sample"));
    }
    #[test]
    #[ignore = "requires the packaged core"]
    fn live() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("test.yaml"),
            ..Default::default()
        };
        let busy = free().unwrap();
        let first = busy.local_addr().unwrap().port();
        let raw = format!("mixed-port: {first}\nmode: direct\nrules: ['MATCH,DIRECT']\n");
        fs::write(&files.yaml, &raw).unwrap();
        let original = dir.path().join("config.yaml");
        fs::write(&original, "do not overwrite").unwrap();
        let mut c = Core::start(&files, dir.path()).unwrap();
        #[cfg(windows)]
        c.process.assert_throughput_policy();
        let runtime = c._home.path().to_owned();
        assert!(runtime.join("config.yaml").is_file());
        assert_eq!(fs::read_to_string(&original).unwrap(), "do not overwrite");
        assert_eq!(c.mode, crate::proxy::ProxyMode::Direct);
        assert_eq!(fs::read_to_string(&files.yaml).unwrap(), raw);
        let end = Instant::now() + Duration::from_secs(6);
        loop {
            if c.poll().unwrap().is_some() {
                break;
            }
            assert!(Instant::now() < end);
            sleep(Duration::from_millis(50))
        }
        c.process.child.kill().unwrap();
        c.process.child.wait().unwrap();
        assert!(c.poll().is_err());
        drop(c);
        assert!(!runtime.exists());
        let c = Core::start(&files, dir.path()).unwrap();
        let p = c
            .endpoint
            .rsplit(':')
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        assert!(p > first);
        drop(c);
        assert!(TcpListener::bind((LOCAL, p)).is_ok());
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_connections() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("connections.yaml"),
            ..Default::default()
        };
        let port = TcpListener::bind((LOCAL, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        fs::write(&files.yaml,format!("mixed-port: {port}\nmode: rule\nproxy-groups: [{{name: Route, type: select, proxies: [DIRECT]}}]\nrules: ['MATCH,Route']\n")).unwrap();
        let core = Core::start(&files, dir.path()).unwrap();
        #[cfg(target_os = "macos")]
        {
            let listener = core.proxy_listener().unwrap();
            assert!(crate::network::listens(listener));
            assert!(!crate::network::listens((std::process::id(), listener.1)));
        }
        let dst = TcpListener::bind((LOCAL, 0)).unwrap();
        let mut client = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
        write!(
            client,
            "CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n\r\n",
            dst.local_addr().unwrap()
        )
        .unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut buf = [0; 256];
        assert!(client.read(&mut buf).unwrap() > 0);
        client.write_all(b"hello").unwrap();
        sleep(Duration::from_millis(300));
        let data = crate::connections::fetch(&core.controller).unwrap();
        let flow = data
            .iter()
            .find(|v| v.host == dst.local_addr().unwrap().to_string())
            .unwrap();
        assert_eq!(flow.chain, "Route → DIRECT");
        assert_eq!(flow.rule, "Match");
        assert_eq!(flow.up, 5);
        #[cfg(windows)]
        {
            assert!(flow.process.ends_with(".exe"));
            assert!(std::path::Path::new(&flow.path).is_file());
        }
        crate::connections::close(&core.controller, Some(&flow.id)).unwrap();
        sleep(Duration::from_millis(300));
        let remaining = crate::connections::fetch(&core.controller).unwrap();
        assert!(remaining.iter().all(|v| v.id != flow.id));
        assert_eq!(client.read(&mut buf).unwrap_or(0), 0);
        // Exercise Close All with live connections. An empty controller would
        // return success even if a broken implementation closed nothing.
        let mut open_client = || {
            let mut socket = TcpStream::connect((LOCAL, core.http_port.unwrap())).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            write!(
                socket,
                "CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n\r\n",
                dst.local_addr().unwrap()
            )
            .unwrap();
            let n = socket.read(&mut buf).unwrap();
            assert!(String::from_utf8_lossy(&buf[..n]).contains("200"));
            socket.write_all(b"qa").unwrap();
            socket
        };
        let mut clients = [open_client(), open_client()];
        sleep(Duration::from_millis(300));
        let target = dst.local_addr().unwrap().to_string();
        let ids: Vec<_> = crate::connections::fetch(&core.controller)
            .unwrap()
            .into_iter()
            .filter(|f| f.host == target)
            .map(|f| f.id)
            .collect();
        assert_eq!(ids.len(), 2);
        crate::connections::close(&core.controller, None).unwrap();
        sleep(Duration::from_millis(300));
        let after = crate::connections::fetch(&core.controller).unwrap();
        assert!(after.iter().all(|f| !ids.contains(&f.id)));
        for client in &mut clients {
            match client.read(&mut buf) {
                Ok(0) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                    ) => {}
                other => panic!("connection still active after Close All: {other:?}"),
            }
        }
    }

    #[test]
    fn defaults_find_process_mode_on_windows_and_macos() {
        let base = "proxies: []\nproxy-groups: []\nrules:\n  - MATCH,DIRECT\n";
        let generated = sanitized(base, 9090, "secret").unwrap();
        if cfg!(any(windows, target_os = "macos")) {
            assert_eq!(generated["find-process-mode"], "always");
        } else {
            assert!(generated.get("find-process-mode").is_none());
        }
        let custom = format!("find-process-mode: off\n{base}");
        assert_eq!(
            sanitized(&custom, 9090, "secret").unwrap()["find-process-mode"],
            "off"
        );
    }

    #[test]
    fn config_previews_mask_headers_private_locations_and_tagged_values() {
        let text = "mode: rule\n\
            proxy-providers: {qa: {url: 'https://example.invalid/t/QA_URL', path: QA_FILE, header: {Authorization: [QA_HEADER]}}}\n\
            rules: ['MATCH,DIRECT']\n\
            external-controller: QA_CONTROLLER\n\
            other: ['https://example.invalid/QA_QUERY', !meta {COOKIE: QA_COOKIE}]\n\
            proxies: [{name: local, server: QA_HOST, type: ss, port: 9, password: QA_PASS, plugin-opts: {headers: {X-Value: QA_OTHER}}}]\n";
        let result = redacted_profile(text).unwrap();
        assert!(redacted_profile("broken: [").is_err());
        assert!(redacted_profile("not a configuration").is_err());
        assert!(!result.contains("QA_"));
        assert!(result.contains("mode: rule") && result.contains("MATCH,DIRECT"));
    }

    #[test]
    fn sniffer_toggle_and_redacted_config_hide_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let yaml = dir.path().join("demo.yaml");
        std::fs::write(
            &yaml,
            "mode: rule\nauthentication: ['user:pass']\nproxies:\n  - {name: N1, type: vless, server: 198.51.100.1, port: 443, uuid: 11111111-2222-3333-4444-555555555555, password: secret-pw}\nproxy-groups:\n  - {name: P, type: select, proxies: [N1]}\nrules:\n  - MATCH,P\n",
        )
        .unwrap();
        let mut files = Files {
            yaml,
            prefs: Preferences {
                sniffer: true,
                ..Default::default()
            },
            ..Default::default()
        };
        files.profiles.migrate(&files.yaml);
        let rendered = render_redacted_config(&files, dir.path()).unwrap();
        let rendered2 = render_redacted_config(&files, dir.path()).unwrap();
        assert_eq!(rendered, rendered2, "rendered config must be deterministic");
        assert!(rendered.contains("sniffer:"));
        assert!(!rendered.contains("11111111-2222-3333-4444-555555555555"));
        assert!(!rendered.contains("secret-pw"));
        assert!(!rendered.contains("user:pass"));
        assert!(rendered.contains("<REDACTED>"));
    }

    #[test]
    fn profile_geo_needs_detects_direct_sub_rules_and_providers() {
        let parse = |s: &str| serde_yaml::from_str::<Value>(s).unwrap();
        assert_eq!(
            profile_geo_needs(&parse(
                "rules:\n  - DOMAIN,example.com,DIRECT\n  - MATCH,PROXY\n"
            )),
            (false, false)
        );
        assert_eq!(
            profile_geo_needs(&parse("rules:\n  - geosite,cn,DIRECT\n  - MATCH,PROXY\n")),
            (true, false)
        );
        assert_eq!(
            profile_geo_needs(&parse("rules:\n  - GEOIP,CN,DIRECT\n  - MATCH,PROXY\n")),
            (false, true)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "sub-rules:\n  inner:\n    - GEOSITE,ads,REJECT\nrules:\n  - GEOIP,LAN,DIRECT\n"
            )),
            (true, true)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "rule-providers:\n  ads:\n    type: http\nrules:\n  - RULE-SET,ads,REJECT\n"
            )),
            (true, true)
        );
        assert_eq!(
            profile_geo_needs(&parse("rule-providers: {}\nrules:\n  - MATCH,DIRECT\n")),
            (false, false)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "rules:\n  - AND,((DOMAIN,a.com),(GEOIP,CN)),DIRECT\n"
            )),
            (true, true)
        );
    }

    #[test]
    fn profile_geo_needs_includes_dns_matchers_and_fallback_filters() {
        let parse = |s: &str| serde_yaml::from_str::<Value>(s).unwrap();
        assert_eq!(
            profile_geo_needs(&parse("dns:\n  fake-ip-filter:\n    - geosite:cn\n")),
            (true, false)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "dns:\n  nameserver-policy:\n    'geosite:cn': 223.5.5.5\n"
            )),
            (true, false)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "dns:\n  proxy-server-nameserver-policy:\n    'GeoSite:ads,cn': 223.5.5.5\n"
            )),
            (true, false)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "dns:\n  fallback: [1.1.1.1]\n  fallback-filter:\n    geoip: true\n    geoip-code: CN\n"
            )),
            (false, true)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "dns:\n  fallback: [1.1.1.1]\n  fallback-filter:\n    geoip: true\n"
            )),
            (false, false)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "dns:\n  fallback-filter:\n    geosite: [cn]\n    geoip: true\n    geoip-code: CN\n"
            )),
            (false, false)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "dns:\n  fallback: [1.1.1.1]\n  fallback-filter:\n    geosite: [cn]\n"
            )),
            (true, false)
        );
        assert_eq!(
            profile_geo_needs(&parse(
                "dns:\n  fake-ip-filter-mode: rule\n  fake-ip-filter:\n    - 'GEOSITE,cn,real-ip'\n"
            )),
            (true, true)
        );
    }

    #[test]
    fn redact_crash_tail_masks_secrets_urls_and_ips_and_bounds_utf8() {
        let raw = "panic: token=abc123 password=\"s3cr3t\" url=https://user:pass@example.com/sub?k=9 ip=192.168.10.25\n\
                   bind failed: 127.0.0.1:7890 address already in use\n\
                   authorization: Bearer xyz999\n";
        let out = redact_crash_tail(raw);
        for secret in [
            "abc123",
            "s3cr3t",
            "user:pass",
            "example.com",
            "192.168.10.25",
            "127.0.0.1",
            "xyz999",
        ] {
            assert!(!out.contains(secret), "leaked {secret} in: {out}");
        }
        assert!(out.contains("panic:"));
        assert!(out.contains("address already in use"));
        assert!(out.contains("[ip]:7890"));
        assert!(out.contains(REDACTED));

        let long = format!("prefix-{}中文尾部", "a".repeat(CRASH_TAIL_MAX_BYTES + 256));
        let trimmed = redact_crash_tail(&long);
        assert!(trimmed.len() <= CRASH_TAIL_MAX_BYTES);
        assert!(trimmed.ends_with("中文尾部"));
    }

    #[test]
    fn append_crash_log_rotates_after_limit() {
        let dir = tempfile::tempdir().unwrap();
        let big = "x".repeat(CRASH_LOG_LIMIT as usize);
        append_crash_log(dir.path(), &big);
        append_crash_log(dir.path(), "second\n");
        let backup = fs::read_to_string(dir.path().join(CRASH_LOG_BACKUP)).unwrap();
        let current = fs::read_to_string(dir.path().join(CRASH_LOG_FILE)).unwrap();
        assert_eq!(backup.len(), CRASH_LOG_LIMIT as usize);
        assert_eq!(current, "second\n");
    }

    #[test]
    fn core_worker_threads_stays_bounded_up_to_four() {
        let n = core_worker_threads();
        assert!((1..=4).contains(&n));
    }
}
