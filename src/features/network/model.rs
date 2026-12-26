//! Data shapes for the network feature. All user-visible text goes through
//! locales/features/network; diagnostics carry stable codes, never raw input.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const SECURE_SERVERS: [&str; 2] = ["https://1.1.1.1/dns-query", "tls://1.0.0.1:853"];
pub const FAKE_IP_FILTER_DEFAULT: [&str; 6] = [
    "*.lan",
    "+.local",
    "+.home.arpa",
    "+.msftconnecttest.com",
    "+.msftncsi.com",
    "time.*.com",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Recommended,
    Inherit,
    Custom,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Recommended => "recommended",
            Source::Inherit => "inherit",
            Source::Custom => "custom",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "recommended" => Some(Source::Recommended),
            "inherit" => Some(Source::Inherit),
            "custom" => Some(Source::Custom),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct Capabilities {
    pub platform: String,
    pub tun: bool,
    pub fake_ip: bool,
    pub ipv6: bool,
    pub requires_elevation: bool,
    /// Interface IDs are machine-local. Only confirmed IDs are shown; none are logged.
    pub known_interfaces: Vec<String>,
}

impl Capabilities {
    /// Probe the current machine. The candidate list and validation use this
    /// same source so a name shown in the picker is never rejected as unknown.
    pub fn probe_os() -> Self {
        let mut names = os_interface_names();
        names.sort();
        names.dedup();
        let mut caps = Self::probe(names);
        // Pure module validation must agree with the shared DNS writer about
        // which enhanced modes can actually be emitted on this host.
        caps.fake_ip = crate::dns::FAKE_IP_SUPPORTED;
        caps
    }

    pub fn probe(known_interfaces: Vec<String>) -> Self {
        let platform = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else {
            "other"
        };
        // These describe what the *simulated* backend can model on this build.
        // Host takeover still needs the lead integration; it is never claimed here.
        // Both TUN and Fake-IP are core Mihomo features on every supported desktop
        // OS, so capability parity must not depend on the host build target.
        let desktop = cfg!(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos"
        ));
        Self {
            platform: platform.into(),
            tun: desktop,
            fake_ip: desktop,
            ipv6: true,
            requires_elevation: true,
            known_interfaces,
        }
    }
}

#[cfg(unix)]
fn os_interface_names() -> Vec<String> {
    use std::ffi::CStr;
    let mut names = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs initializes `list` on success; entries are walked
    // until null and freed once, and names are copied before freeing.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return names;
        }
        let mut cur = list;
        while !cur.is_null() {
            let item = &*cur;
            if !item.ifa_name.is_null()
                && !item.ifa_addr.is_null()
                && item.ifa_flags & libc::IFF_LOOPBACK as u32 == 0
            {
                let name = CStr::from_ptr(item.ifa_name).to_string_lossy();
                if !name.is_empty() {
                    names.push(name.into_owned());
                }
            }
            cur = item.ifa_next;
        }
        libc::freeifaddrs(list);
    }
    names
}

#[cfg(windows)]
fn os_interface_names() -> Vec<String> {
    use std::ffi::c_void;
    #[repr(C)]
    struct AdapterAddresses {
        length: u32,
        if_index: u32,
        next: *const AdapterAddresses,
        adapter_name: *const std::ffi::c_char,
        first_unicast: *const c_void,
        first_anycast: *const c_void,
        first_multicast: *const c_void,
        first_dns: *const c_void,
        dns_suffix: *const u16,
        description: *const u16,
        friendly_name: *const u16,
        if_type: u32,
        oper_status: u32,
    }
    // AF_UNSPEC requests addresses of every family; GAA_FLAGS are the
    // GetAdaptersAddresses flags this probe has always passed.
    const AF_UNSPEC: u32 = 0;
    const GAA_FLAGS: u32 = 0x1E;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    // IF_TYPE_SOFTWARE_LOOPBACK from RFC 2863 (MIB-II ifType 24).
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const _: () = assert!(align_of::<AdapterAddresses>() <= align_of::<u64>());
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetAdaptersAddresses(
            family: u32,
            flags: u32,
            reserved: *mut c_void,
            addresses: *mut u8,
            size: *mut u32,
        ) -> u32;
    }
    std::thread_local! {
        static CACHE: std::cell::RefCell<Option<(std::time::Instant, Vec<String>)>> =
            const { std::cell::RefCell::new(None) };
    }
    CACHE.with(|cache| {
        if let Some((at, list)) = cache.borrow().as_ref()
            && at.elapsed() < std::time::Duration::from_secs(5)
        {
            return list.clone();
        }
        let mut names = Vec::new();
        let mut size = 16 * 1024u32;
        // Vec<u64> storage stays 8-byte aligned, satisfying AdapterAddresses
        // alignment on 32- and 64-bit Windows (asserted above); length is the
        // byte capacity rounded up to whole u64s, passed back as buf.len() * 8.
        let mut buf = vec![0u64; size.div_ceil(8) as usize];
        debug_assert_eq!(buf.len() * 8, size as usize);
        // SAFETY: buf has 8-byte alignment (see above) and capacity of at
        // least `size` bytes, which is passed by pointer and updated by the
        // API to the required byte count on overflow; that grows the buffer
        // before retrying. Only parsing happens after ERROR_SUCCESS, and the
        // struct layout matches IP_ADAPTER_ADDRESSES up through IfType on
        // 32/64-bit Windows. The buffer outlives every address walked below.
        unsafe {
            size = (buf.len() * 8) as u32;
            let mut rc = GetAdaptersAddresses(
                AF_UNSPEC,
                GAA_FLAGS,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut u8,
                &mut size,
            );
            if rc == ERROR_BUFFER_OVERFLOW {
                buf = vec![0u64; (size as usize).div_ceil(8)];
                debug_assert!(buf.len() * 8 >= size as usize);
                size = (buf.len() * 8) as u32;
                rc = GetAdaptersAddresses(
                    AF_UNSPEC,
                    GAA_FLAGS,
                    std::ptr::null_mut(),
                    buf.as_mut_ptr() as *mut u8,
                    &mut size,
                );
            }
            if rc == ERROR_SUCCESS {
                let mut ptr = buf.as_ptr() as *const AdapterAddresses;
                while !ptr.is_null() {
                    let a = &*ptr;
                    if a.if_type != IF_TYPE_SOFTWARE_LOOPBACK {
                        if !a.friendly_name.is_null() {
                            let mut len = 0;
                            while *a.friendly_name.add(len) != 0 {
                                len += 1;
                            }
                            let slice = std::slice::from_raw_parts(a.friendly_name, len);
                            let name = String::from_utf16_lossy(slice);
                            if !name.is_empty() && !name.contains("Loopback") {
                                names.push(name);
                            }
                        }
                    }
                    ptr = a.next;
                }
            }
        }
        CACHE.with(|c| *c.borrow_mut() = Some((std::time::Instant::now(), names.clone())));
        names
    })
}

#[cfg(not(any(unix, windows)))]
fn os_interface_names() -> Vec<String> {
    Vec::new()
}

pub fn default_filter() -> Vec<Value> {
    FAKE_IP_FILTER_DEFAULT
        .iter()
        .map(|s| Value::String((*s).into()))
        .collect()
}

pub fn default_fallback_filter() -> Value {
    json!({"geoip": false, "geoip_code": "CN", "ipcidr": [], "domain": []})
}

/// A complete settings document. Unknown user keys are preserved so validation
/// can name them instead of silently dropping them.
pub fn recommended(_caps: &Capabilities) -> Value {
    json!({
        "dns": {
            "nameserver": ["system"],
            "fallback": [],
            "policy": [],
            "enhanced_mode": "inherit",
            "fake_ip_range": "198.18.0.1/16",
            "fake_ip_filter": default_filter(),
            "default_nameserver": [],
            "proxy_server_nameserver": [],
            "direct_nameserver": [],
            "respect_rules": false,
            "fallback_filter": default_fallback_filter(),
        },
        "tun": {
            "stack": "mixed",
            "auto_route": true,
            "auto_detect_interface": true,
            "strict_route": true,
            "dns_hijack": ["any:53"],
            "route_exclude_address": [],
            "mtu": 1500,
            "interface": "auto",
            "ipv6_route": false,
            "device": "ClashLite",
        },
        "ipv6": Value::Null,
    })
}

/// Fields where provenance is shown.
pub fn field_paths() -> Vec<(&'static str, &'static str)> {
    let dns = [
        "nameserver",
        "fallback",
        "policy",
        "enhanced_mode",
        "fake_ip_range",
        "fake_ip_filter",
        "default_nameserver",
        "proxy_server_nameserver",
        "direct_nameserver",
        "respect_rules",
        "fallback_filter",
        "ipv6",
    ];
    let tun = [
        "stack",
        "auto_route",
        "auto_detect_interface",
        "strict_route",
        "dns_hijack",
        "route_exclude_address",
        "mtu",
        "interface",
        "ipv6_route",
        "device",
    ];
    dns.iter()
        .map(|k| (*k, "dns"))
        .chain(tun.iter().map(|k| (*k, "tun")))
        .collect()
}

/// Partial layer confirmed from an upstream candidate. Only DNS values plus
/// the top-level IPv6 switch can be inherited; TUN and listening settings never
/// become inherited authority.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Inherited {
    #[serde(default)]
    pub dns: Map<String, Value>,
    #[serde(default)]
    pub ipv6: Option<bool>,
}

/// Extract the inheritable layer from a standard candidate JSON object.
pub fn inherited_from_candidate(candidate: &Value) -> Result<Inherited, &'static str> {
    let tree = candidate
        .get("tree")
        .and_then(Value::as_object)
        .ok_or("candidate.tree_invalid")?;
    let dns = tree
        .get("dns")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    let lists = [
        "nameserver",
        "fallback",
        "fake-ip-filter",
        "default-nameserver",
        "proxy-server-nameserver",
        "direct-nameserver",
    ];
    for key in lists {
        if let Some(v) = dns.get(key) {
            let name = key.replace('-', "_");
            match v {
                Value::Array(items) if items.iter().all(Value::is_string) => {
                    out.insert(name, v.clone());
                }
                _ => return Err("candidate.dns_field_invalid"),
            }
        }
    }
    if let Some(v) = dns.get("enhanced-mode") {
        if !v.is_string() {
            return Err("candidate.dns_field_invalid");
        }
        out.insert("enhanced_mode".into(), v.clone());
    }
    if let Some(v) = dns.get("fake-ip-range") {
        if !v.is_string() {
            return Err("candidate.dns_field_invalid");
        }
        out.insert("fake_ip_range".into(), v.clone());
    }
    if let Some(v) = dns.get("nameserver-policy") {
        let rows = policy_from_tree(v).ok_or("candidate.dns_field_invalid")?;
        out.insert("policy".into(), rows);
    }
    if let Some(v) = dns.get("respect-rules") {
        if !v.is_boolean() {
            return Err("candidate.dns_field_invalid");
        }
        out.insert("respect_rules".into(), v.clone());
    }
    if let Some(v) = dns.get("fallback-filter") {
        out.insert(
            "fallback_filter".into(),
            fallback_filter_from_tree(v).ok_or("candidate.dns_field_invalid")?,
        );
    }
    let ipv6 = tree
        .get("ipv6")
        .and_then(Value::as_bool)
        .or_else(|| dns.get("ipv6").and_then(Value::as_bool));
    Ok(Inherited { dns: out, ipv6 })
}

/// Convert the core's nameserver-policy object into ordered editable rows.
/// Accepts both string and array values as mihomo does.
pub fn policy_from_tree(v: &Value) -> Option<Value> {
    let obj = v.as_object()?;
    let mut rows = Vec::new();
    for (pattern, servers) in obj {
        let arr: Vec<String> = match servers {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a
                .iter()
                .map(|x| x.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        rows.push(json!({"pattern": pattern, "servers": arr}));
    }
    Some(Value::Array(rows))
}

pub fn fallback_filter_from_tree(v: &Value) -> Option<Value> {
    let obj = v.as_object()?;
    let geoip = obj.get("geoip").and_then(Value::as_bool).unwrap_or(false);
    let geoip_code = obj
        .get("geoip-code")
        .or_else(|| obj.get("geoip_code"))
        .cloned()
        .unwrap_or_else(|| json!("CN"));
    let ipcidr = obj.get("ipcidr").cloned().unwrap_or_else(|| json!([]));
    let domain = obj.get("domain").cloned().unwrap_or_else(|| json!([]));
    Some(json!({"geoip": geoip, "geoip_code": geoip_code, "ipcidr": ipcidr, "domain": domain}))
}

pub fn diff_values(path: &str, before: &Value, after: &Value, out: &mut Vec<Value>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort_unstable();
            keys.dedup();
            for key in keys {
                let p = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                let av = a.get(key).unwrap_or(&Value::Null);
                let bv = b.get(key).unwrap_or(&Value::Null);
                diff_values(&p, av, bv, out);
            }
        }
        _ => out.push(json!({"path": path, "before": before, "after": after})),
    }
}

pub fn diff(before: &Value, after: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    diff_values("", before, after, &mut out);
    out
}

pub fn digest(value: &Value) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
