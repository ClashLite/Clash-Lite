//! Per-service HTTP/HTTPS ownership. The native layer holds the preferences
//! lock while comparing the snapshot and committing all edits together.
use super::{ListenerCheck, ProxyOwner, SystemProxy};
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

pub(super) fn enable(before: &Services, port: u16, extra: &[String]) -> super::Result<Services> {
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
        if !extra.is_empty() {
            let mut list: Vec<Value> = row
                .get("ExceptionsList")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if row
                .get("ExceptionsList")
                .is_some_and(|v| v.is_array() && !list.iter().all(exception_valid))
                || list.len() > 128
            {
                return Err(crate::i18n::t().proxy_settings.macos_exceptions);
            }
            for host in extra {
                if !list
                    .iter()
                    .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(host)))
                {
                    list.push(Value::String(host.clone()));
                    if list.len() > 128 {
                        return Err(crate::i18n::t().proxy_settings.macos_exceptions);
                    }
                }
            }
            row["ExceptionsList"] = Value::Array(list);
        }
    }
    Ok(result)
}

fn exception_valid(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        !text.is_empty()
            && text.len() <= 253
            && !text.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    })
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
        let mut owned_any = false;
        for protocol in PROTOCOLS {
            let fields = keys(protocol);
            if fields.iter().zip(local(port)).all(|(k, v)| row[k] == v) {
                owned_any = true;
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
        if owned_any {
            if let Some(v) = original.get("ExceptionsList") {
                row["ExceptionsList"] = v.clone();
            } else if let Some(map) = row.as_object_mut() {
                map.remove("ExceptionsList");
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
// ownership (confirmed, mismatched, or unverifiable) can be tested offline.
fn summarize(value: &Value, own_port: Option<u16>, listener: ListenerCheck) -> SystemProxy {
    let mut active = false;
    let mut automatic = false;
    let mut incomplete = false;
    let mut endpoints: Vec<(String, u16)> = Vec::new();
    for (flag, host, port) in [
        ("HTTPEnable", "HTTPProxy", "HTTPPort"),
        ("HTTPSEnable", "HTTPSProxy", "HTTPSPort"),
        ("SOCKSEnable", "SOCKSProxy", "SOCKSPort"),
    ] {
        if !enabled(&value[flag]) {
            continue;
        }
        active = true;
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
            _ => incomplete = true,
        }
    }
    for flag in ["ProxyAutoConfigEnable", "ProxyAutoDiscoveryEnable"] {
        if enabled(&value[flag]) {
            active = true;
            automatic = true;
        }
    }
    let matching = own_port.is_some()
        && enabled(&value["HTTPEnable"])
        && enabled(&value["HTTPSEnable"])
        && !enabled(&value["SOCKSEnable"])
        && !automatic
        && !incomplete
        && !endpoints.is_empty()
        && endpoints
            .iter()
            .all(|(host, port)| host == "127.0.0.1" && Some(*port) == own_port);
    let owner = if !active {
        ProxyOwner::None
    } else if !matching {
        ProxyOwner::External
    } else {
        match listener {
            ListenerCheck::Listening => ProxyOwner::Ours,
            ListenerCheck::NotListening => ProxyOwner::External,
            ListenerCheck::Unknown => ProxyOwner::Unknown,
        }
    };
    let endpoints: Vec<String> = endpoints
        .into_iter()
        .map(|(host, port)| effective_endpoint(&host, port))
        .collect();
    match owner {
        ProxyOwner::None => SystemProxy::none(),
        ProxyOwner::Ours => SystemProxy::ours(endpoints, incomplete),
        ProxyOwner::External => SystemProxy::external(endpoints, automatic, incomplete),
        ProxyOwner::Unknown => SystemProxy::unknown(active, endpoints, automatic, incomplete),
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::network::{Result, Settings};
    use std::{
        io::Write,
        os::unix::fs::{MetadataExt, PermissionsExt},
        path::PathBuf,
        process::{Command, Stdio},
        thread::sleep,
        time::{Duration, Instant},
    };

    const HELPER: &str = "/Library/PrivilegedHelperTools/app.clashlite.desktop.proxy";
    const HELPER_BYTES: &[u8] = include_bytes!(env!("MACOS_PROXY_HELPER_BIN"));
    const HELPER_SHA256: &str = env!("MACOS_PROXY_HELPER_SHA256");
    fn proxy_auth() -> &'static str {
        crate::i18n::t().proxy_settings.macos_auth
    }
    // The prompt text is filled in from the active language and must not contain quotes.
    fn authorize() -> String {
        AUTHORIZE.replace("PROMPT_TEXT", crate::i18n::t().proxy_settings.macos_prompt)
    }
    const AUTHORIZE: &str = r#"on run argv
    set cmd to "/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -c " & quoted form of (item 1 of argv) & " clashlite-proxy"
    repeat with i from 2 to count argv
        set cmd to cmd & " " & quoted form of (item i of argv)
    end repeat
    do shell script cmd with administrator privileges with prompt "PROMPT_TEXT"
end run"#;
    const INSTALL: &str = r#"
set -eu
umask 077
parent=/Library/PrivilegedHelperTools
[ ! -L "$parent" ]
if [ ! -e "$parent" ]; then /bin/mkdir -m 755 "$parent"; fi
[ "$(/usr/bin/stat -f '%u:%Lp' "$parent")" = 0:755 ]
dest="$parent/app.clashlite.desktop.proxy"
[ ! -L "$dest" ] && [ ! -d "$dest" ] || exit 1
dir=$(/usr/bin/mktemp -d "$parent/.clashlite-proxy.XXXXXXXX")
trap '/bin/rm -f "$dir/proxy"; /bin/rmdir "$dir"' EXIT
trap 'exit 1' HUP INT TERM
/usr/bin/head -c 2097152 < "$1" > "$dir/proxy"
digest=$(/usr/bin/shasum -a 256 "$dir/proxy")
[ "${digest%% *}" = "$2" ]
/usr/sbin/chown root:admin "$dir/proxy"
/bin/chmod 4750 "$dir/proxy"
/bin/mv -f "$dir/proxy" "$dest"
"#;

    unsafe extern "C" {
        fn lite_proxy_listens(pid: i32, port: u16) -> i32;
        #[cfg(test)]
        fn lite_proxy_validate_json(bytes: *const u8, length: usize) -> i32;
        fn lite_proxy_read() -> *mut std::ffi::c_char;
        fn lite_proxy_effective() -> *mut std::ffi::c_char;
        fn lite_proxy_free(data: *mut std::ffi::c_char);
        fn lite_proxy_apply(bytes: *const u8, length: usize) -> i32;
    }

    pub(crate) fn administrator() -> bool {
        Command::new("/usr/bin/id")
            .arg("-G")
            .output()
            .is_ok_and(|groups| {
                groups.status.success()
                    && String::from_utf8_lossy(&groups.stdout)
                        .split_whitespace()
                        .any(|g| g == "80")
            })
    }

    struct ProxyGrant {
        exe: PathBuf,
    }

    impl ProxyGrant {
        fn installed() -> Option<Self> {
            let exe = PathBuf::from(HELPER);
            let parent = exe.parent()?.symlink_metadata().ok()?;
            let meta = exe.symlink_metadata().ok()?;
            if !parent.is_dir()
                || parent.uid() != 0
                || parent.mode() & 0o022 != 0
                || !meta.is_file()
                || meta.uid() != 0
                || meta.gid() != 80
                || meta.nlink() != 1
                || meta.mode() & 0o7777 != 0o4750
                || !administrator()
                || crate::core::digest(&exe).ok().as_deref() != Some(HELPER_SHA256)
            {
                return None;
            }
            Some(Self { exe })
        }

        fn request() -> Result<Self> {
            if let Some(grant) = Self::installed() {
                return Ok(grant);
            }
            if !administrator() {
                return Err(crate::i18n::t().proxy_settings.macos_admin);
            }
            let mut staged = tempfile::Builder::new()
                .prefix(".clashlite-proxy-")
                .tempfile()
                .map_err(|_| proxy_auth())?;
            staged
                .as_file()
                .set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(|_| proxy_auth())?;
            staged
                .write_all(HELPER_BYTES)
                .and_then(|_| staged.as_file().sync_all())
                .map_err(|_| proxy_auth())?;
            if crate::core::digest(staged.path()).ok().as_deref() != Some(HELPER_SHA256) {
                return Err(crate::i18n::t().proxy_settings.macos_helper_invalid);
            }
            let mut child = Command::new("/usr/bin/osascript")
                .args(["-e", &authorize(), "--", INSTALL])
                .arg(staged.path())
                .arg(HELPER_SHA256)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| proxy_auth())?;
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(120) {
                if let Some(status) = child.try_wait().map_err(|_| proxy_auth())? {
                    if !status.success() {
                        return Err(proxy_auth());
                    }
                    return Self::installed()
                        .ok_or(crate::i18n::t().proxy_settings.macos_helper_verify);
                }
                sleep(Duration::from_millis(150));
            }
            let _ = child.kill();
            let _ = child.wait();
            Err(proxy_auth())
        }

        fn apply(&self, data: &[u8]) -> Result<()> {
            let mut child = Command::new(&self.exe)
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| crate::i18n::t().proxy_settings.macos_helper_start)?;
            if let Some(mut stdin) = child.stdin.take()
                && stdin.write_all(data).is_err()
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err(crate::i18n::t().proxy_settings.macos_helper_send);
            }
            let start = Instant::now();
            let status = loop {
                if let Some(status) = child
                    .try_wait()
                    .map_err(|_| crate::i18n::t().proxy_settings.macos_helper_wait)?
                {
                    break status;
                }
                if start.elapsed() >= Duration::from_secs(10) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(crate::i18n::t().proxy_settings.macos_helper_timeout);
                }
                sleep(Duration::from_millis(25));
            };
            match status.code() {
                Some(0) => Ok(()),
                Some(2) => Err(super::super::externally_changed()),
                Some(3) => Err(crate::i18n::t().proxy_settings.macos_helper_denied),
                Some(4) => Err(crate::i18n::t().proxy_settings.macos_policy),
                _ => Err(crate::i18n::t().proxy_settings.macos_helper_apply),
            }
        }
    }

    pub(crate) fn can_install_helper() -> bool {
        administrator()
    }

    pub(crate) fn helper_installed() -> bool {
        ProxyGrant::installed().is_some()
    }

    pub(crate) fn request_helper() -> Result<()> {
        ProxyGrant::request().map(|_| ())
    }

    pub(crate) fn preflight_enable(port: u16, extra: &[String]) -> Result<()> {
        let current = read()?;
        let rows = current
            .services
            .as_ref()
            .ok_or(crate::i18n::t().proxy_settings.macos_read)?;
        enable(rows, port, extra).map(|_| ())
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

    pub(crate) fn probe_listener((pid, port): (u32, u16)) -> ListenerCheck {
        // SAFETY: scalar arguments only. The native helper owns and frees its FD list.
        match unsafe { lite_proxy_listens(pid as i32, port) } {
            1 => ListenerCheck::Listening,
            0 => ListenerCheck::NotListening,
            _ => ListenerCheck::Unknown,
        }
    }

    #[cfg(test)]
    pub(crate) fn listens(listener: (u32, u16)) -> bool {
        probe_listener(listener) == ListenerCheck::Listening
    }

    #[cfg(test)]
    pub(super) fn validate_transition_json(before: &Services, desired: &Services) -> bool {
        let data = serde_json::to_vec(&(before, desired)).unwrap();
        // SAFETY: synchronous read-only call on the valid slice.
        unsafe { lite_proxy_validate_json(data.as_ptr(), data.len()) == 1 }
    }

    pub(in crate::network) fn system(
        listener: Option<(u16, ListenerCheck)>,
    ) -> Option<SystemProxy> {
        let value = effective()?;
        let (own_port, check) = match listener {
            Some((port, check)) => (Some(port), check),
            None => (None, ListenerCheck::NotListening),
        };
        Some(summarize(&value, own_port, check))
    }

    pub(in crate::network) fn write(old: &Settings, new: &Settings) -> Result<()> {
        if old.services == new.services {
            return Ok(());
        }
        let data =
            serde_json::to_vec(&(&old.services, &new.services)).map_err(|_| super::super::io())?;
        if let Some(grant) = ProxyGrant::installed() {
            return grant.apply(&data);
        }
        // SAFETY: the synchronous call only reads the given slice during the call.
        match unsafe { lite_proxy_apply(data.as_ptr(), data.len()) } {
            0 => Ok(()),
            2 => Err(super::super::externally_changed()),
            3 => Err(proxy_auth()),
            4 => Err(crate::i18n::t().proxy_settings.macos_policy),
            _ => Err(crate::i18n::t().proxy_settings.macos_apply),
        }
    }
}
#[cfg(all(test, target_os = "macos"))]
pub(crate) use native::listens;
#[cfg(target_os = "macos")]
pub(crate) use native::{
    can_install_helper, helper_installed, preflight_enable, probe_listener, request_helper,
};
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
        let mut current = enable(&before, 7891, &[]).unwrap();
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
            assert!(enable(&before, 7891, &[]).is_err());
        }
    }

    #[test]
    fn native_boolean_and_legacy_numeric_flags_are_equivalent() {
        for flag in [json!(true), json!(1)] {
            let before = Services::from([(
                "wifi".into(),
                json!({"active":flag,"HTTPEnable":0,"HTTPSEnable":0}),
            )]);
            let after = enable(&before, 7891, &[]).unwrap();
            assert_eq!(after["wifi"]["HTTPEnable"], 1);
            assert_eq!(after["wifi"]["HTTPPort"], 7891);
            assert_eq!(after["wifi"]["HTTPSPort"], 7891);
        }
        for flag in [json!(false), json!(0)] {
            let before = Services::from([("wifi".into(), json!({"active":flag}))]);
            assert!(enable(&before, 7891, &[]).is_err());
        }
    }

    #[test]
    fn effective_proxy_separates_external_owner_unknown_and_own_listener() {
        let external = json!({
            "HTTPEnable": 1, "HTTPProxy": "127.0.0.1", "HTTPPort": 7893,
            "HTTPSEnable": 1, "HTTPSProxy": "127.0.0.1", "HTTPSPort": 7893,
            "SOCKSEnable": 1, "SOCKSProxy": "127.0.0.1", "SOCKSPort": 7893
        });
        let status = summarize(&external, Some(7894), ListenerCheck::Listening);
        assert!(status.active);
        assert!(!status.managed_by_us);
        assert_eq!(status.owner, ProxyOwner::External);
        assert_eq!(status.endpoints, ["127.0.0.1:7893"]);

        let ours = json!({
            "HTTPEnable": true, "HTTPProxy": "127.0.0.1", "HTTPPort": 7894,
            "HTTPSEnable": 1, "HTTPSProxy": "127.0.0.1", "HTTPSPort": 7894
        });
        let confirmed = summarize(&ours, Some(7894), ListenerCheck::Listening);
        assert!(confirmed.managed_by_us);
        assert_eq!(confirmed.owner, ProxyOwner::Ours);

        // EPERM / unverifiable listener must report Unknown, not Ours or External.
        let unknown = summarize(&ours, Some(7894), ListenerCheck::Unknown);
        assert!(unknown.active);
        assert!(!unknown.managed_by_us);
        assert_eq!(unknown.owner, ProxyOwner::Unknown);

        // Confirmed not listening (e.g. port reused by another process) is External.
        let reused = summarize(&ours, Some(7894), ListenerCheck::NotListening);
        assert!(!reused.managed_by_us);
        assert_eq!(reused.owner, ProxyOwner::External);

        // Even with Unknown listener, mismatched port or SOCKS stays External.
        assert_eq!(
            summarize(&external, Some(7893), ListenerCheck::Unknown).owner,
            ProxyOwner::External
        );
        assert_eq!(
            summarize(&ours, Some(7893), ListenerCheck::Unknown).owner,
            ProxyOwner::External
        );

        for key in ["HTTPEnable", "HTTPSEnable"] {
            let mut partial = ours.clone();
            partial[key] = json!(0);
            let st = summarize(&partial, Some(7894), ListenerCheck::Listening);
            assert!(!st.managed_by_us);
            assert_eq!(st.owner, ProxyOwner::External);
        }
        assert_eq!(
            summarize(&ours, None, ListenerCheck::Listening).owner,
            ProxyOwner::External
        );
        assert_eq!(
            summarize(&json!({}), Some(7894), ListenerCheck::Listening).owner,
            ProxyOwner::None
        );
    }

    #[test]
    fn effective_proxy_reports_pac_incomplete_and_socks() {
        let pac = json!({"ProxyAutoConfigEnable": 1});
        let status = summarize(&pac, Some(7894), ListenerCheck::Listening);
        assert!(status.active && status.automatic && !status.managed_by_us);
        assert_eq!(status.owner, ProxyOwner::External);

        let incomplete = json!({"HTTPEnable": 1, "HTTPProxy": "127.0.0.1"});
        let status = summarize(&incomplete, Some(7894), ListenerCheck::Listening);
        assert!(status.active && status.incomplete && !status.managed_by_us);
        assert_eq!(status.owner, ProxyOwner::External);

        let socks = json!({
            "SOCKSEnable": 1, "SOCKSProxy": "127.0.0.1", "SOCKSPort": 7894
        });
        let status = summarize(&socks, Some(7894), ListenerCheck::Listening);
        assert!(!status.managed_by_us);
        assert_eq!(status.owner, ProxyOwner::External);
        assert_eq!(status.endpoints, ["127.0.0.1:7894"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn helper_transition_rules_allow_loopback_and_reject_abuse() {
        let before = Services::from([
            (
                "wifi".into(),
                json!({"active":true,"HTTPEnable":0,"HTTPProxy":"old.local","HTTPPort":8080}),
            ),
            ("inactive".into(), json!({"active":false})),
        ]);
        let enabled = enable(&before, 7891, &[]).unwrap();
        assert!(native::validate_transition_json(&before, &enabled));
        // No-op transition is allowed.
        assert!(native::validate_transition_json(&before, &before));
        // Restoring back to before is allowed.
        let (restored, changed) = restore(&before, &enabled, 7891);
        assert!(!changed);
        assert!(native::validate_transition_json(&enabled, &restored));
        // Restoring an endpoint even after service became inactive is allowed.
        let mut enabled_inactive = enabled.clone();
        enabled_inactive.get_mut("wifi").unwrap()["active"] = json!(false);
        let mut restored_inactive = restored.clone();
        restored_inactive.get_mut("wifi").unwrap()["active"] = json!(false);
        assert!(native::validate_transition_json(
            &enabled_inactive,
            &restored_inactive
        ));

        // Reject non-loopback host on enable.
        let mut evil_host = enabled.clone();
        evil_host.get_mut("wifi").unwrap()["HTTPProxy"] = json!("evil.example");
        assert!(!native::validate_transition_json(&before, &evil_host));

        // Reject mixed ports across HTTP and HTTPS.
        let mut mixed_ports = enabled.clone();
        mixed_ports.get_mut("wifi").unwrap()["HTTPSPort"] = json!(7892);
        assert!(!native::validate_transition_json(&before, &mixed_ports));

        // Reject modifying non-editable keys like SOCKSEnable or PAC.
        let mut socks_edit = enabled.clone();
        socks_edit.get_mut("wifi").unwrap()["SOCKSEnable"] = json!(1);
        assert!(!native::validate_transition_json(&before, &socks_edit));

        // Reject enabling an inactive service.
        let mut inactive_enable = before.clone();
        inactive_enable.get_mut("inactive").unwrap()["HTTPEnable"] = json!(1);
        inactive_enable.get_mut("inactive").unwrap()["HTTPProxy"] = json!("127.0.0.1");
        inactive_enable.get_mut("inactive").unwrap()["HTTPPort"] = json!(7891);
        assert!(!native::validate_transition_json(&before, &inactive_enable));

        // Reject disabling an external non-loopback proxy.
        let external = Services::from([(
            "wifi".into(),
            json!({"active":true,"HTTPEnable":1,"HTTPProxy":"corp.proxy","HTTPPort":8080}),
        )]);
        let mut wiped = external.clone();
        wiped.get_mut("wifi").unwrap()["HTTPEnable"] = json!(0);
        assert!(!native::validate_transition_json(&external, &wiped));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn bypass_exceptions_append_restore_and_validate() {
        let before = Services::from([(
            "wifi".into(),
            json!({
                "active": true,
                "HTTPEnable": 0,
                "HTTPSEnable": 0,
                "ExceptionsList": ["*.local", "169.254/16"]
            }),
        )]);
        let extra = vec![
            "*.local".into(),
            "*.corp.example".into(),
            "10.0.0.0/8".into(),
        ];
        let enabled = enable(&before, 7891, &extra).unwrap();
        assert_eq!(
            enabled["wifi"]["ExceptionsList"],
            json!(["*.local", "169.254/16", "*.corp.example", "10.0.0.0/8"])
        );
        assert!(native::validate_transition_json(&before, &enabled));

        let (restored, changed) = restore(&before, &enabled, 7891);
        assert!(!changed);
        assert_eq!(
            restored["wifi"]["ExceptionsList"],
            json!(["*.local", "169.254/16"])
        );
        assert!(native::validate_transition_json(&enabled, &restored));

        // Reject mutating ExceptionsList on an external non-loopback proxy.
        let external = Services::from([(
            "wifi".into(),
            json!({"active":true,"HTTPEnable":1,"HTTPProxy":"corp.proxy","HTTPPort":8080}),
        )]);
        let mut tampered = external.clone();
        tampered.get_mut("wifi").unwrap()["ExceptionsList"] = json!(["*.corp"]);
        assert!(!native::validate_transition_json(&external, &tampered));

        let mut full = before.clone();
        full.get_mut("wifi").unwrap()["ExceptionsList"] = json!(vec!["*.local"; 128]);
        assert!(enable(&full, 7891, &["*.extra.example".into()]).is_err());

        let mut long = before.clone();
        long.get_mut("wifi").unwrap()["ExceptionsList"] = json!(["a".repeat(254)]);
        assert!(enable(&long, 7891, &["*.extra.example".into()]).is_err());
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

        let lan_socket = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let lan_port = lan_socket.local_addr().unwrap().port();
        assert!(native::listens((pid, lan_port)));
        drop(lan_socket);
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
