use super::{Result, Settings};
use serde::{Deserialize, Serialize};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, GlobalFree, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Networking::WinInet::*,
    System::{
        Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_QUERY_VALUE, KEY_SET_VALUE,
            REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, REG_SZ, RegCloseKey,
            RegDeleteValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW,
            RegSetValueExW,
        },
        Threading::{CreateEventW, WaitForSingleObject},
    },
    UI::Shell::IsUserAnAdmin,
};

pub fn elevated() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

// NULL connection selects the current user's LAN profile. Do not touch the
// PAC URL, WinHTTP machine settings or individual dial-up/VPN connections.
fn options() -> [INTERNET_PER_CONN_OPTIONW; 3] {
    [
        INTERNET_PER_CONN_FLAGS_UI,
        INTERNET_PER_CONN_PROXY_SERVER,
        INTERNET_PER_CONN_PROXY_BYPASS,
    ]
    .map(|option| INTERNET_PER_CONN_OPTIONW {
        dwOption: option,
        ..Default::default()
    })
}
fn list(opts: &mut [INTERNET_PER_CONN_OPTIONW]) -> INTERNET_PER_CONN_OPTION_LISTW {
    INTERNET_PER_CONN_OPTION_LISTW {
        dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
        dwOptionCount: opts.len() as u32,
        pOptions: opts.as_mut_ptr(),
        ..Default::default()
    }
}
pub fn read() -> Result<Settings> {
    let mut opts = options();
    let mut data = list(&mut opts);
    let mut len = data.dwSize;
    // SAFETY: data refers to the fixed array for the duration of the call.
    // WinINet allocates the returned wide strings with GlobalAlloc.
    unsafe {
        if InternetQueryOptionW(
            null(),
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            (&raw mut data).cast(),
            &mut len,
        ) == 0
        {
            return Err(crate::i18n::t().proxy_settings.windows_read);
        }
        let take = |p: *mut u16| {
            if p.is_null() {
                return Vec::new();
            }
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1
            }
            let value = std::slice::from_raw_parts(p, n).to_vec();
            GlobalFree(p.cast());
            value
        };
        Ok(Settings {
            flags: opts[0].Value.dwValue,
            server: take(opts[1].Value.pszValue),
            bypass: take(opts[2].Value.pszValue),
        })
    }
}
pub fn write(s: &Settings) -> Result<()> {
    let mut opts = options();
    opts[0].dwOption = INTERNET_PER_CONN_FLAGS;
    opts[0].Value.dwValue = s.flags;
    let mut server = s.server.clone();
    server.push(0);
    let mut bypass = s.bypass.clone();
    bypass.push(0);
    opts[1].Value.pszValue = server.as_mut_ptr();
    opts[2].Value.pszValue = bypass.as_mut_ptr();
    let mut data = list(&mut opts);
    // SAFETY: opts and both NUL terminated buffers stay live through SetOption.
    unsafe {
        if InternetSetOptionW(
            null(),
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            (&raw mut data).cast(),
            data.dwSize,
        ) == 0
        {
            return Err(crate::i18n::t().proxy_settings.windows_denied);
        }
        for flag in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
            InternetSetOptionW(null(), flag, null_mut(), 0);
        }
    }
    Ok(())
}

// Snapshot of the user-level proxy environment variables in HKCU\Environment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EnvProxy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_proxy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub https_proxy: Option<String>,
}

impl EnvProxy {
    pub(crate) fn local(port: u16) -> Self {
        let value = format!("http://127.0.0.1:{port}");
        Self {
            http_proxy: Some(value.clone()),
            https_proxy: Some(value),
        }
    }
}

/// Extracts a loopback port if a proxy URL points to `127.0.0.1`, `localhost`, or `[::1]`.
pub(crate) fn env_proxy_local_port(value: &str) -> Option<u16> {
    let raw = value.trim().trim_end_matches('/');
    let rest = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("HTTP://"))
        .or_else(|| raw.strip_prefix("https://"))
        .or_else(|| raw.strip_prefix("HTTPS://"))
        .unwrap_or(raw);
    let host_port = if let Some(after_at) = rest.rsplit_once('@') {
        after_at.1
    } else {
        rest
    };
    let port_str = host_port
        .strip_prefix("127.0.0.1:")
        .or_else(|| host_port.strip_prefix("[::1]:"))
        .or_else(|| {
            let (host, port) = host_port.split_once(':')?;
            host.eq_ignore_ascii_case("localhost").then_some(port)
        })?;
    let port: u16 = port_str.parse().ok()?;
    (port != 0).then_some(port)
}

fn read_reg_string(key: HKEY, name: &str) -> Result<Option<String>> {
    let wide_name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut kind = 0u32;
    let mut len = 0u32;
    // SAFETY: wide_name is NUL-terminated and out pointers are valid.
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide_name.as_ptr(),
            null(),
            &mut kind,
            null_mut(),
            &mut len,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != 0 {
        return Err(crate::i18n::t().proxy_settings.windows_read);
    }
    let mut buf = vec![0u16; (len as usize).div_ceil(2)];
    let mut actual = (buf.len() * 2) as u32;
    // SAFETY: buf holds at least `actual` bytes and wide_name is NUL-terminated.
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide_name.as_ptr(),
            null(),
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut actual,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != 0 {
        return Err(crate::i18n::t().proxy_settings.windows_read);
    }
    let units = (actual as usize / 2).min(buf.len());
    let slice = &buf[..units];
    let trimmed = slice
        .iter()
        .position(|&c| c == 0)
        .map_or(slice, |i| &slice[..i]);
    Ok(Some(String::from_utf16_lossy(trimmed)))
}

fn write_reg_string(key: HKEY, name: &str, value: Option<&str>) -> Result<()> {
    let wide_name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    match value {
        None => {
            // SAFETY: wide_name is NUL-terminated and key is valid.
            let status = unsafe { RegDeleteValueW(key, wide_name.as_ptr()) };
            if status != 0 && status != ERROR_FILE_NOT_FOUND {
                return Err(crate::i18n::t().proxy_settings.windows_denied);
            }
        }
        Some(text) => {
            let wide_val: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            let bytes = (wide_val.len() * 2) as u32;
            // SAFETY: wide_name and wide_val are NUL-terminated UTF-16 buffers live through the call.
            let status = unsafe {
                RegSetValueExW(
                    key,
                    wide_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide_val.as_ptr().cast(),
                    bytes,
                )
            };
            if status != 0 {
                return Err(crate::i18n::t().proxy_settings.windows_denied);
            }
        }
    }
    Ok(())
}

fn read_env_proxy_at(subkey: &str) -> Result<EnvProxy> {
    let name: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let mut key = null_mut();
    // SAFETY: name is NUL-terminated and out pointer is valid.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            name.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(EnvProxy::default());
    }
    if status != 0 {
        return Err(crate::i18n::t().proxy_settings.windows_read);
    }
    let key = RegistryKey(key);
    Ok(EnvProxy {
        http_proxy: read_reg_string(key.0, "HTTP_PROXY")?,
        https_proxy: read_reg_string(key.0, "HTTPS_PROXY")?,
    })
}

fn write_env_proxy_at(subkey: &str, env: &EnvProxy) -> Result<()> {
    let name: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let mut key = null_mut();
    // SAFETY: name is NUL-terminated and out pointer is valid.
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    if status != 0 {
        return Err(crate::i18n::t().proxy_settings.windows_denied);
    }
    let key = RegistryKey(key);
    write_reg_string(key.0, "HTTP_PROXY", env.http_proxy.as_deref())?;
    write_reg_string(key.0, "HTTPS_PROXY", env.https_proxy.as_deref())?;
    Ok(())
}

fn broadcast_env_change() {
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
        },
    };
    let param: Vec<u16> = "Environment".encode_utf16().chain(Some(0)).collect();
    // SAFETY: param is a NUL-terminated UTF-16 string live for the synchronous broadcast.
    unsafe {
        let mut _result = 0usize;
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(param.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            Some(&mut _result),
        );
    }
}

pub(crate) fn read_env_proxy() -> Result<EnvProxy> {
    read_env_proxy_at("Environment")
}

pub(crate) fn write_env_proxy(env: &EnvProxy) -> Result<()> {
    write_env_proxy_at("Environment", env)?;
    broadcast_env_change();
    Ok(())
}

#[test]
fn can_query_lan_options_without_mutation() {
    read().expect("read current LAN options");
}

struct RegistryKey(HKEY);
impl Drop for RegistryKey {
    fn drop(&mut self) {
        // SAFETY: the key is owned by this wrapper and closed exactly once.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

// The long-lived service thread owns the subscription. Close the key before the event.
struct Listener {
    key: RegistryKey,
    event: OwnedHandle,
}

impl Listener {
    fn open(path: &str) -> Option<Self> {
        let name: Vec<_> = path.encode_utf16().chain(Some(0)).collect();
        let mut key = null_mut();
        // SAFETY: name is NUL-terminated and the output pointer is valid.
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_NOTIFY, &mut key) } != 0
        {
            return None;
        }
        let key = RegistryKey(key);
        // SAFETY: anonymous, initially unsignalled auto-reset event with default security.
        let event = unsafe { CreateEventW(null(), 0, 0, null()) };
        if event.is_null() {
            return None;
        }
        // SAFETY: CreateEventW returned a fresh non-null handle.
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        let listener = Self { key, event };
        listener.arm().then_some(listener)
    }

    fn arm(&self) -> bool {
        // SAFETY: both handles remain live until the key is closed. Watch Connections too.
        unsafe {
            RegNotifyChangeKeyValue(
                self.key.0,
                1,
                REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME,
                self.event.as_raw_handle(),
                1,
            ) == 0
        }
    }

    fn changed(&self) -> Option<bool> {
        // SAFETY: zero timeout only observes the event; it never stalls the service.
        match unsafe { WaitForSingleObject(self.event.as_raw_handle(), 0) } {
            WAIT_TIMEOUT => Some(false),
            // Notifications are one-shot. Rearm before reading the current proxy.
            WAIT_OBJECT_0 if self.arm() => Some(true),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct ProxyWatch {
    listener: Option<Listener>,
    last: Option<Instant>,
}

impl ProxyWatch {
    pub(crate) fn due(&mut self, active: bool) -> bool {
        self.poll(
            active,
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
        )
    }

    fn poll(&mut self, active: bool, path: &str) -> bool {
        if !active {
            *self = Self::default();
            return false;
        }
        if let Some(listener) = &self.listener {
            match listener.changed() {
                Some(false)
                    if self
                        .last
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(60)) =>
                {
                    return false;
                }
                Some(_) => {}
                None => self.listener = None,
            }
        } else {
            if self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
            {
                return false;
            }
            self.listener = Listener::open(path);
        }
        self.last = Some(Instant::now());
        true
    }
}

// Only the interactive VPN clients signal a login attempt. The VPN's
// always-on services alone must not disable automatic startup.
pub(super) fn vpn_client_open(processes: &[(u32, u32, String)]) -> bool {
    processes.iter().any(|(_, _, name)| {
        name.eq_ignore_ascii_case("SangforCSClient.exe")
            || name.eq_ignore_ascii_case("EasyConnect.exe")
    })
}

#[test]
fn vpn_startup_guard_ignores_background_services() {
    let mut processes = vec![
        (1, 0, "SangforServiceClient.exe".to_owned()),
        (2, 0, "SangforUDProtectEx.exe".to_owned()),
    ];
    assert!(!vpn_client_open(&processes));
    for name in ["sangforcsclient.EXE", "EasyConnect.exe"] {
        processes.push((3, 1, name.to_owned()));
        assert!(vpn_client_open(&processes));
        processes.pop();
    }
}

// All editions use the same WinINet settings. The operating system releases
// the lock even on a forced exit. Never truncate or remove the lock file.
pub(super) fn proxy_lock(root: &std::path::Path) -> Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("app.clashlite.proxy.lock"))
        .map_err(|_| super::io())?;
    for _ in 0..120 {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => return Err(super::io()),
        }
    }
    Err(super::retry())
}

// An older build may not participate in the lock. Its single-instance event
// remains alive for the lifetime of the host. Access denied means "unknown".
#[cfg(not(test))]
pub(super) fn peer_absent(dev: bool) -> bool {
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, GetLastError},
        System::Threading::OpenEventW,
    };
    let name: Vec<u16> = if dev {
        r"Local\app.clashlite.nsh.dev"
    } else {
        r"Local\app.clashlite.desktop"
    }
    .encode_utf16()
    .chain([0])
    .collect();
    // SAFETY: the event name is NUL-terminated. A successful open returns
    // one owned handle, released here without signalling the other instance.
    unsafe {
        let handle = OpenEventW(0x00100000, 0, name.as_ptr());
        if handle.is_null() {
            return GetLastError() == ERROR_FILE_NOT_FOUND;
        }
        drop(OwnedHandle::from_raw_handle(handle));
    }
    false
}

#[cfg(test)]
mod watch_tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{
        KEY_SET_VALUE, REG_CREATED_NEW_KEY, REG_DWORD, REG_OPTION_VOLATILE, RegCreateKeyExW,
        RegDeleteKeyW, RegSetValueExW,
    };

    struct TemporaryKey(Vec<u16>);
    impl Drop for TemporaryKey {
        fn drop(&mut self) {
            // SAFETY: this test created the unique volatile key with this terminated name.
            unsafe {
                RegDeleteKeyW(HKEY_CURRENT_USER, self.0.as_ptr());
            }
        }
    }

    fn create(path: &str) -> (TemporaryKey, RegistryKey) {
        let name: Vec<_> = path.encode_utf16().chain(Some(0)).collect();
        let mut key = null_mut();
        let mut disposition = 0;
        // SAFETY: both out pointers are valid and the name is UTF-16 with trailing NUL.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                name.as_ptr(),
                0,
                null(),
                REG_OPTION_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut key,
                &mut disposition,
            )
        };
        // A refusal here points at the environment rather than at this code: the key is
        // unique, under the user's own hive and needs no elevation. The message names
        // the reason, so a restricted token, a sandbox or a policy is recognised as such.
        assert_eq!(
            status,
            0,
            "RegCreateKeyExW(HKEY_CURRENT_USER\\{path}): {}",
            std::io::Error::from_raw_os_error(status as i32)
        );
        let key = RegistryKey(key);
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        (TemporaryKey(name), key)
    }

    #[test]
    fn rearm_after_each_notification_and_release_on_stop() {
        let id = tempfile::tempdir().unwrap();
        let path = format!(
            r"Software\ClashLiteTest-{}",
            id.path().file_name().unwrap().to_string_lossy()
        );
        let mut watch = ProxyWatch::default();
        assert!(!watch.poll(false, &path));
        assert!(watch.poll(true, &path));
        assert!(watch.listener.is_none());
        assert!(!watch.poll(true, &path));
        let (_parent, _key) = create(&path);
        let (_child, connection) = create(&format!(r"{path}\Connections"));
        watch.last = Some(Instant::now() - Duration::from_secs(6));
        assert!(watch.poll(true, &path));
        assert!(watch.listener.is_some());
        for n in 1u32..=3 {
            assert!(!watch.poll(true, &path));
            // SAFETY: only the disposable Connections subkey receives this synthetic DWORD.
            let result = unsafe {
                RegSetValueExW(
                    connection.0,
                    null(),
                    0,
                    REG_DWORD,
                    n.to_le_bytes().as_ptr(),
                    4,
                )
            };
            assert_eq!(result, 0);
            let start = Instant::now();
            while !watch.poll(true, &path) {
                assert!(start.elapsed() < Duration::from_secs(2));
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(watch.listener.is_some());
        }
        watch.last = Some(Instant::now() - Duration::from_secs(61));
        assert!(watch.poll(true, &path));
        assert!(!watch.poll(true, &path));
        assert!(!watch.poll(false, &path));
        assert!(watch.listener.is_none());
        assert!(watch.poll(true, &path));
        assert!(watch.listener.is_some());
        drop(watch);
    }

    #[test]
    fn env_proxy_local_port_parses_loopback_urls() {
        assert_eq!(env_proxy_local_port("http://127.0.0.1:7897"), Some(7897));
        assert_eq!(env_proxy_local_port("HTTP://localhost:7890/"), Some(7890));
        assert_eq!(env_proxy_local_port("https://[::1]:1080"), Some(1080));
        assert_eq!(env_proxy_local_port("127.0.0.1:7897"), Some(7897));
        assert_eq!(
            env_proxy_local_port("http://user:pass@127.0.0.1:7897"),
            Some(7897)
        );
        assert_eq!(env_proxy_local_port("http://127.0.0.1:0"), None);
        assert_eq!(env_proxy_local_port("http://example.com:8080"), None);
        assert_eq!(env_proxy_local_port(""), None);
    }

    #[test]
    fn env_proxy_roundtrip_on_volatile_key() {
        let id = tempfile::tempdir().unwrap();
        let path = format!(
            r"Software\ClashLiteEnvTest-{}",
            id.path().file_name().unwrap().to_string_lossy()
        );
        let (_temp, _key) = create(&path);
        assert_eq!(read_env_proxy_at(&path).unwrap(), EnvProxy::default());
        let ours = EnvProxy::local(7890);
        write_env_proxy_at(&path, &ours).unwrap();
        assert_eq!(read_env_proxy_at(&path).unwrap(), ours);
        let cleared = EnvProxy::default();
        write_env_proxy_at(&path, &cleared).unwrap();
        assert_eq!(read_env_proxy_at(&path).unwrap(), cleared);
    }
}
