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
mod tests;
