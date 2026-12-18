//! Per-service HTTP/HTTPS ownership. The native layer holds the preferences
//! lock while comparing the snapshot and committing all edits together.
use super::SystemProxy;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) type Services = BTreeMap<String, Value>;
const PROTOCOLS: [&str; 2] = ["HTTP", "HTTPS"];

fn enabled(value: &Value) -> bool {
    value.as_bool() == Some(true) || value.as_u64() == Some(1)
}

fn active(row: &Value) -> bool {
    enabled(&row["active"])
}

pub(super) fn occupied(rows: &Services) -> bool {
    rows.values().filter(|r| active(r)).any(|r| {
        [
            "HTTPEnable",
            "HTTPSEnable",
            "ProxyAutoConfigEnable",
            "ProxyAutoDiscoveryEnable",
            "SOCKSEnable",
        ]
        .iter()
        .any(|key| enabled(&r[*key]))
    })
}

fn local(port: u16) -> [Value; 3] {
    [json!(1), json!("127.0.0.1"), json!(port)]
}

fn keys(protocol: &str) -> [String; 3] {
    ["Enable", "Proxy", "Port"].map(|suffix| format!("{protocol}{suffix}"))
}

pub(super) fn enable(before: &Services, port: u16) -> super::Result<Services> {
    if !before.values().any(active) {
        return Err(crate::i18n::t().proxy_settings.macos_no_service);
    }
    if occupied(before) {
        return Err(crate::i18n::t().proxy_settings.macos_existing);
    }
    let mut result = before.clone();
    for row in result.values_mut().filter(|r| active(r)) {
        for protocol in PROTOCOLS {
            for (key, value) in keys(protocol).into_iter().zip(local(port)) {
                row[key] = value;
            }
        }
    }
    Ok(result)
}

// A service may have been renamed, disabled or removed while we ran.
// Restore each endpoint independently, preserving later edits and other keys.
pub(super) fn restore(before: &Services, current: &Services, port: u16) -> (Services, bool) {
    let mut result = current.clone();
    let mut changed = false;
    for (id, original) in before.iter().filter(|(_, r)| active(r)) {
        let Some(row) = result.get_mut(id) else {
            changed = true;
            continue;
        };
        for protocol in PROTOCOLS {
            let fields = keys(protocol);
            if fields.iter().zip(local(port)).all(|(k, v)| row[k] == v) {
                for k in fields {
                    if let Some(v) = original.get(&k) {
                        row[k] = v.clone();
                    } else if let Some(map) = row.as_object_mut() {
                        map.remove(&k);
                    }
                }
            } else if fields.iter().any(|k| row[k] != original[k]) {
                changed = true;
            }
        }
    }
    (result, changed)
}

fn effective_endpoint(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

// Keep this pure so numeric/boolean JSON, duplicate endpoints and listener
// ownership can be tested without touching system proxy settings.
fn summarize(value: &Value, own_port: Option<u16>, is_listening: bool) -> SystemProxy {
    let mut proxy = SystemProxy::default();
    let mut endpoints: Vec<(String, u16)> = Vec::new();
    for (flag, host, port) in [
        ("HTTPEnable", "HTTPProxy", "HTTPPort"),
        ("HTTPSEnable", "HTTPSProxy", "HTTPSPort"),
        ("SOCKSEnable", "SOCKSProxy", "SOCKSPort"),
    ] {
        if !enabled(&value[flag]) {
            continue;
        }
        proxy.active = true;
        let host = value[host]
            .as_str()
            .map(str::trim)
            .filter(|host| !host.is_empty());
        let port = value[port]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p != 0);
        match (host, port) {
            (Some(host), Some(port)) => {
                if !endpoints.iter().any(|(h, p)| h == host && *p == port) {
                    endpoints.push((host.to_owned(), port));
                }
            }
            _ => proxy.incomplete = true,
        }
    }
    for flag in ["ProxyAutoConfigEnable", "ProxyAutoDiscoveryEnable"] {
        if enabled(&value[flag]) {
            proxy.active = true;
            proxy.automatic = true;
        }
    }
    let matching = own_port.is_some()
        && enabled(&value["HTTPEnable"])
        && enabled(&value["HTTPSEnable"])
        && !enabled(&value["SOCKSEnable"])
        && !proxy.automatic
        && !proxy.incomplete
        && !endpoints.is_empty()
        && endpoints
            .iter()
            .all(|(host, port)| host == "127.0.0.1" && Some(*port) == own_port);
    proxy.managed_by_us = matching && is_listening;
    proxy.endpoints = endpoints
        .into_iter()
        .map(|(host, port)| effective_endpoint(&host, port))
        .collect();
    proxy
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::network::{Result, Settings};
    unsafe extern "C" {
        fn lite_proxy_listens(pid: i32, port: u16) -> i32;
        fn lite_proxy_read() -> *mut std::ffi::c_char;
        fn lite_proxy_effective() -> *mut std::ffi::c_char;
        fn lite_proxy_free(data: *mut std::ffi::c_char);
        fn lite_proxy_apply(bytes: *const u8, length: usize) -> i32;
    }

    pub(in crate::network) fn read() -> Result<Settings> {
        // SAFETY: read returns NULL or a strdup-owned NUL-terminated JSON
        // string. Parsing produces owned data before the matching free.
        let ptr = unsafe { lite_proxy_read() };
        if ptr.is_null() {
            return Err(crate::i18n::t().proxy_settings.macos_read);
        }
        let parsed =
            unsafe { serde_json::from_slice::<Services>(std::ffi::CStr::from_ptr(ptr).to_bytes()) };
        // SAFETY: ptr was allocated by lite_proxy_read and is no longer borrowed.
        unsafe { lite_proxy_free(ptr) };
        let rows = parsed.map_err(|_| crate::i18n::t().proxy_settings.macos_parse)?;
        Ok(Settings {
            flags: if occupied(&rows) { 3 } else { 1 },
            server: vec![],
            bypass: vec![],
            services: Some(rows),
        })
    }

    fn effective() -> Option<Value> {
        // SAFETY: the native function returns NULL or a strdup-owned
        // NUL-terminated JSON string. Parse before freeing it.
        let ptr = unsafe { lite_proxy_effective() };
        if ptr.is_null() {
            return None;
        }
        let parsed = unsafe {
            serde_json::from_slice::<Value>(std::ffi::CStr::from_ptr(ptr).to_bytes()).ok()
        };
        // SAFETY: ptr was allocated by lite_proxy_effective and is no longer borrowed.
        unsafe { lite_proxy_free(ptr) };
        parsed
    }

    pub(crate) fn listens((pid, port): (u32, u16)) -> bool {
        // SAFETY: scalar arguments only. The native helper owns and frees its FD list.
        unsafe { lite_proxy_listens(pid as i32, port) == 1 }
    }

    pub(in crate::network) fn system(listener: Option<(u32, u16)>) -> Option<SystemProxy> {
        let value = effective()?;
        Some(summarize(
            &value,
            listener.map(|(_, port)| port),
            listener.is_some_and(listens),
        ))
    }

    pub(in crate::network) fn write(old: &Settings, new: &Settings) -> Result<()> {
        let data =
            serde_json::to_vec(&(&old.services, &new.services)).map_err(|_| super::super::IO)?;
        // SAFETY: the synchronous call only reads the given slice during the call.
        match unsafe { lite_proxy_apply(data.as_ptr(), data.len()) } {
            0 => Ok(()),
            2 => Err(super::super::CHANGED),
            _ => Err(crate::i18n::t().proxy_settings.macos_apply),
        }
    }
}
#[cfg(all(test, target_os = "macos"))]
pub(crate) use native::listens;
#[cfg(target_os = "macos")]
pub(super) use native::{read, system, write};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_services_preserve_external_changes() {
        let before = Services::from([
            (
                "wifi".into(),
                json!({"active":true,"HTTPEnable":0,"HTTPProxy":"old","HTTPPort":9000}),
            ),
            ("wired".into(), json!({"active":true,"HTTPSProxy":"other"})),
            ("inactive".into(), json!({"active":false,"HTTPEnable":1})),
        ]);
        let mut current = enable(&before, 7891).unwrap();
        assert_eq!(current["inactive"], before["inactive"]);
        assert_eq!(current["wired"]["HTTPSPort"], 7891);
        assert_eq!(restore(&before, &current, 7891), (before.clone(), false));
        current.get_mut("wifi").unwrap()["HTTPPort"] = json!(9001);
        current.get_mut("wired").unwrap()["ProxyAutoConfigEnable"] = json!(1);
        let (restored, changed) = restore(&before, &current, 7891);
        assert!(changed);
        assert_eq!(restored["wifi"]["HTTPPort"], 9001);
        assert!(restored["wifi"]["HTTPSPort"].is_null());
        assert_eq!(restored["wired"]["HTTPSProxy"], "other");
        assert_eq!(restored["wired"]["ProxyAutoConfigEnable"], 1);
    }
    #[test]
    fn refuses_existing_proxy_and_pac() {
        for key in [
            "HTTPEnable",
            "HTTPSEnable",
            "SOCKSEnable",
            "ProxyAutoConfigEnable",
            "ProxyAutoDiscoveryEnable",
        ] {
            let before = Services::from([("wifi".into(), json!({"active":true,(key):1}))]);
            assert!(enable(&before, 7891).is_err());
        }
    }

    #[test]
    fn native_boolean_and_legacy_numeric_flags_are_equivalent() {
        for flag in [json!(true), json!(1)] {
            let before = Services::from([(
                "wifi".into(),
                json!({"active":flag,"HTTPEnable":0,"HTTPSEnable":0}),
            )]);
            let after = enable(&before, 7891).unwrap();
            assert_eq!(after["wifi"]["HTTPEnable"], 1);
            assert_eq!(after["wifi"]["HTTPPort"], 7891);
            assert_eq!(after["wifi"]["HTTPSPort"], 7891);
        }
        for flag in [json!(false), json!(0)] {
            let before = Services::from([("wifi".into(), json!({"active":flag}))]);
            assert!(enable(&before, 7891).is_err());
        }
    }

    #[test]
    fn effective_proxy_separates_external_owner_from_own_listener() {
        let external = json!({
            "HTTPEnable": 1, "HTTPProxy": "127.0.0.1", "HTTPPort": 7893,
            "HTTPSEnable": 1, "HTTPSProxy": "127.0.0.1", "HTTPSPort": 7893,
            "SOCKSEnable": 1, "SOCKSProxy": "127.0.0.1", "SOCKSPort": 7893
        });
        let status = summarize(&external, Some(7894), true);
        assert!(status.active);
        assert!(!status.managed_by_us);
        assert_eq!(status.endpoints, ["127.0.0.1:7893"]);

        let ours = json!({
            "HTTPEnable": true, "HTTPProxy": "127.0.0.1", "HTTPPort": 7894,
            "HTTPSEnable": 1, "HTTPSProxy": "127.0.0.1", "HTTPSPort": 7894
        });
        assert!(summarize(&ours, Some(7894), true).managed_by_us);
        for key in ["HTTPEnable", "HTTPSEnable"] {
            let mut partial = ours.clone();
            partial[key] = json!(0);
            assert!(!summarize(&partial, Some(7894), true).managed_by_us);
        }
        assert!(!summarize(&external, Some(7893), true).managed_by_us);
        assert!(!summarize(&ours, Some(7894), false).managed_by_us);
        assert!(!summarize(&ours, None, true).managed_by_us);
        assert_eq!(
            summarize(&ours, Some(7893), true).endpoints,
            ["127.0.0.1:7894"]
        );
        assert!(!summarize(&ours, Some(7893), true).managed_by_us);
    }

    #[test]
    fn effective_proxy_reports_pac_incomplete_and_socks() {
        let pac = json!({"ProxyAutoConfigEnable": 1});
        let status = summarize(&pac, Some(7894), true);
        assert!(status.active && status.automatic && !status.managed_by_us);

        let incomplete = json!({"HTTPEnable": 1, "HTTPProxy": "127.0.0.1"});
        let status = summarize(&incomplete, Some(7894), true);
        assert!(status.active && status.incomplete && !status.managed_by_us);

        let socks = json!({
            "SOCKSEnable": 1, "SOCKSProxy": "127.0.0.1", "SOCKSPort": 7894
        });
        let status = summarize(&socks, Some(7894), true);
        assert!(!status.managed_by_us);
        assert_eq!(status.endpoints, ["127.0.0.1:7894"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn listener_must_belong_to_the_expected_process() {
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = socket.local_addr().unwrap().port();
        let pid = std::process::id();
        assert!(native::listens((pid, port)));
        assert!(!native::listens((0, port)));
        drop(socket);
        assert!(!native::listens((pid, port)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_snapshot_serializes_boolean_flags() {
        let rows = read().unwrap().services.unwrap();
        assert!(
            rows.values().all(|row| row["active"].is_boolean()),
            "the native bridge must emit JSON booleans, not 0/1 numbers"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_effective_snapshot_is_readable() {
        let status = system(None).expect("effective macOS proxy snapshot");
        assert!(!status.managed_by_us);
    }
}
