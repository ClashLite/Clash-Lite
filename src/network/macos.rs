//! Per-service HTTP/HTTPS ownership. The native layer holds the preferences
//! lock while comparing the snapshot and committing all edits together.
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) type Services = BTreeMap<String, Value>;
const PROTOCOLS: [&str; 2] = ["HTTP", "HTTPS"];

fn active(row: &Value) -> bool {
    row["active"] == true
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
        .any(|key| r[*key] == 1 || r[*key] == true)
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
        return Err("没有可用的 Wi-Fi 或以太网服务。");
    }
    if occupied(before) {
        return Err("已有系统代理、SOCKS 或 PAC，请先关闭原代理。");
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

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::network::{Result, Settings};
    unsafe extern "C" {
        fn lite_proxy_read() -> *mut std::ffi::c_char;
        fn lite_proxy_free(data: *mut std::ffi::c_char);
        fn lite_proxy_apply(bytes: *const u8, length: usize) -> i32;
    }

    pub(in crate::network) fn read() -> Result<Settings> {
        // SAFETY: read returns NULL or a strdup-owned NUL-terminated JSON
        // string. Parsing produces owned data before the matching free.
        let ptr = unsafe { lite_proxy_read() };
        if ptr.is_null() {
            return Err("无法读取 macOS 网络服务。");
        }
        let parsed =
            unsafe { serde_json::from_slice::<Services>(std::ffi::CStr::from_ptr(ptr).to_bytes()) };
        // SAFETY: ptr was allocated by lite_proxy_read and is no longer borrowed.
        unsafe { lite_proxy_free(ptr) };
        let rows = parsed.map_err(|_| "无法解析 macOS 网络服务。")?;
        Ok(Settings {
            flags: if occupied(&rows) { 3 } else { 1 },
            server: vec![],
            bypass: vec![],
            services: Some(rows),
        })
    }

    pub(in crate::network) fn write(old: &Settings, new: &Settings) -> Result<()> {
        let data =
            serde_json::to_vec(&(&old.services, &new.services)).map_err(|_| super::super::IO)?;
        // SAFETY: the synchronous call only reads the given slice during the call.
        match unsafe { lite_proxy_apply(data.as_ptr(), data.len()) } {
            0 => Ok(()),
            2 => Err(super::super::CHANGED),
            _ => Err("macOS 未能应用系统代理，请检查网络设置权限并允许系统授权。"),
        }
    }
}
#[cfg(target_os = "macos")]
pub(super) use native::{read, write};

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
}
