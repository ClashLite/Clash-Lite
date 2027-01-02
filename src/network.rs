use crate::core::Core;
use serde::{Deserialize, Serialize};
use std::path::Path;
#[cfg(any(target_os = "android", test))]
pub mod android;
#[cfg(target_os = "linux")]
mod kde;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
pub(crate) mod macos;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use macos::listens;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::ProxyWatch;
type Result<T> = std::result::Result<T, &'static str>;

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListenerCheck {
    Listening,
    NotListening,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyOwner {
    #[default]
    None,
    Ours,
    External,
    Unknown,
}

/// Effective system proxy status, kept separate from Clash Lite's takeover mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemProxy {
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub managed_by_us: bool,
    #[serde(default)]
    pub owner: ProxyOwner,
    #[serde(default)]
    pub endpoints: Vec<String>,
    #[serde(default)]
    pub automatic: bool,
    #[serde(default)]
    pub incomplete: bool,
}

impl SystemProxy {
    /// No active system proxy observed.
    pub fn none() -> Self {
        let proxy = Self::default();
        debug_assert!(proxy.is_consistent());
        proxy
    }

    /// Active manual proxy on our own listener endpoints. Our takeover is
    /// never automatic (PAC/auto-discovery is another owner's setting).
    pub fn ours(endpoints: Vec<String>, incomplete: bool) -> Self {
        let proxy = Self {
            active: true,
            managed_by_us: true,
            owner: ProxyOwner::Ours,
            endpoints,
            automatic: false,
            incomplete,
        };
        debug_assert!(proxy.is_consistent());
        proxy
    }

    /// Active proxy owned by another application or setting.
    pub fn external(endpoints: Vec<String>, automatic: bool, incomplete: bool) -> Self {
        let proxy = Self {
            active: true,
            managed_by_us: false,
            owner: ProxyOwner::External,
            endpoints,
            automatic,
            incomplete,
        };
        debug_assert!(proxy.is_consistent());
        proxy
    }

    /// Proxy observed (or not) but ownership could not be verified.
    pub fn unknown(
        active: bool,
        endpoints: Vec<String>,
        automatic: bool,
        incomplete: bool,
    ) -> Self {
        let proxy = Self {
            active,
            managed_by_us: false,
            owner: ProxyOwner::Unknown,
            endpoints,
            automatic,
            incomplete,
        };
        debug_assert!(proxy.is_consistent());
        proxy
    }

    /// Whether `active`, `managed_by_us` and `owner` (plus the fields that
    /// imply activity) can describe one real state. Hand-built or old
    /// deserialized values may violate this; the constructors above cannot
    /// produce such combinations from consistent inputs.
    pub fn is_consistent(&self) -> bool {
        if self.managed_by_us != (self.owner == ProxyOwner::Ours) {
            return false;
        }
        // Automatic mode, an incomplete enabled entry, or a listed endpoint
        // only exist while a proxy is active.
        if !self.active && (self.automatic || self.incomplete || !self.endpoints.is_empty()) {
            return false;
        }
        match self.owner {
            ProxyOwner::None => !self.active,
            ProxyOwner::Ours => self.active && !self.automatic,
            ProxyOwner::External => self.active,
            ProxyOwner::Unknown => true,
        }
    }
}

#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum Mode {
    #[default]
    Local,
    System,
    Tun,
    Both,
}
impl Mode {
    pub fn active(self) -> bool {
        self.system() || self.tun()
    }
    pub fn system(self) -> bool {
        matches!(self, Self::System | Self::Both)
    }
    pub fn tun(self) -> bool {
        matches!(self, Self::Tun | Self::Both)
    }
    pub fn with_system(self, on: bool) -> Self {
        Self::from_flags(on, self.tun())
    }
    pub fn with_tun(self, on: bool) -> Self {
        Self::from_flags(self.system(), on)
    }
    fn from_flags(system: bool, tun: bool) -> Self {
        match (system, tun) {
            (false, false) => Self::Local,
            (true, false) => Self::System,
            (false, true) => Self::Tun,
            (true, true) => Self::Both,
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
struct Settings {
    #[cfg(target_os = "linux")]
    #[serde(default)]
    gnome: Option<[String; 4]>,
    #[cfg(target_os = "linux")]
    #[serde(default)]
    kde: Option<kde::Values>,
    flags: u32,
    server: Vec<u16>,
    bypass: Vec<u16>,
    #[cfg(target_os = "macos")]
    #[serde(default)]
    services: Option<macos::Services>,
}
impl Settings {
    #[cfg(any(windows, target_os = "linux"))]
    fn diagnostic_status(&self, mode: Mode, port: Option<u16>) -> SystemProxy {
        let manual = self.flags & 2 != 0;
        // Auto-detect alone (flag 8) does not establish an active PAC or manual proxy.
        let automatic = self.flags & 4 != 0;
        let ours =
            manual && mode.system() && port.is_some_and(|p| self.server == Self::local(p).server);
        if ours {
            SystemProxy::ours(Vec::new(), false)
        } else if manual || automatic {
            SystemProxy::external(Vec::new(), automatic, false)
        } else {
            SystemProxy::none()
        }
    }

    fn owns_any(&self, backup: &Backup) -> bool {
        #[cfg(target_os = "macos")]
        if let (Some(before), Some(now)) = (&backup.before.services, &self.services) {
            return macos::restore(before, now, backup.port).0 != *now;
        }
        self.matches_with(backup.port, &backup.extra)
    }

    #[cfg(windows)]
    fn local_endpoint(&self) -> Option<u16> {
        let server = String::from_utf16(&self.server).ok()?;
        let port = server.strip_prefix("127.0.0.1:")?.parse().ok()?;
        (port != 0 && *self == Self::local(port)).then_some(port)
    }

    #[cfg(windows)]
    fn without_stale_proxy(mut self) -> Self {
        self.flags = 1;
        self.server.clear();
        self.bypass.clear();
        self
    }

    #[cfg(test)]
    fn matches_local(&self, port: u16) -> bool {
        self.matches_with(port, &[])
    }
    // Some clients append an explicit IPv4 loopback before <local>.
    // It is already covered by 127.*. Accept only this exact redundant entry.
    fn matches_with(&self, port: u16, extra: &[String]) -> bool {
        let expected = Self::local_with(port, extra);
        self.flags == expected.flags
            && self.server == expected.server
            && (self.bypass == expected.bypass
                || extra.is_empty()
                    && self
                        .bypass
                        .iter()
                        .copied()
                        .eq("localhost;127.*;[::1];127.0.0.1;<local>".encode_utf16()))
    }
    #[cfg(any(not(any(target_os = "macos", target_os = "android")), test))]
    fn local(port: u16) -> Self {
        Self::local_with(port, &[])
    }
    /// WinINet carries the extra hosts in the value we own. Linux desktops keep
    /// their own list, which [`Exceptions`] extends separately.
    fn local_with(port: u16, extra: &[String]) -> Self {
        let mut bypass = String::from("localhost;127.*;[::1];");
        if cfg!(windows) {
            for host in extra {
                bypass.push_str(host);
                bypass.push(';');
            }
        }
        bypass.push_str("<local>");
        Self {
            #[cfg(target_os = "macos")]
            services: None,
            #[cfg(target_os = "linux")]
            gnome: None,
            #[cfg(target_os = "linux")]
            kde: None,
            flags: 3, // PROXY_TYPE_DIRECT | PROXY_TYPE_PROXY
            server: format!("127.0.0.1:{port}").encode_utf16().collect(),
            bypass: bypass.encode_utf16().collect(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Backup {
    before: Settings,
    port: u16,
    /// The extra hosts that skip the proxy while we own it. Older backups have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    extra: Vec<String>,
    /// The desktop's own exception list before we appended to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exceptions: Option<Exceptions>,
    /// Windows `HKCU\Environment` proxy snapshot taken before we synced it.
    #[cfg(windows)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    env_proxy: Option<windows::EnvProxy>,
}

/// Pure recovery decision for one settings tuple: the only question restore
/// asks before writing. Kept free of I/O so the whole discrete state space
/// can be enumerated offline (see `recovery_tests`) and later modelled
/// in Kani. Precedence matters when `before` itself equals our tuple:
/// a matching current value is treated as ours and rewritten.
/// - `RestoreBackup`: current still matches what we wrote; writing `before` is safe.
/// - `AlreadyRestored`: current already equals `before`; nothing to write.
/// - `ExternalChanged`: current is neither; another owner has it and
///   `before` must never be written over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecoveryDecision {
    RestoreBackup,
    AlreadyRestored,
    ExternalChanged,
}

fn recovery_decision(current: &Settings, backup: &Backup) -> RecoveryDecision {
    if current.matches_with(backup.port, &backup.extra) {
        RecoveryDecision::RestoreBackup
    } else if current == &backup.before {
        RecoveryDecision::AlreadyRestored
    } else {
        RecoveryDecision::ExternalChanged
    }
}

/// A Linux desktop's own list of hosts that skip the proxy. It is not part of
/// the ownership check, so it is only ever extended and restored as a whole.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Exceptions {
    /// GNOME `ignore-hosts`, as `gsettings` prints the string array.
    Gnome(String),
    /// KDE `NoProxyFor`, comma separated; `None` when the key is missing.
    Kde(Option<String>),
}
impl Exceptions {
    /// The list with `extra` appended, or `None` when it already has them all.
    fn with_extra(&self, extra: &[String]) -> Option<Self> {
        match self {
            Self::Gnome(list) => {
                let items = match list.as_str() {
                    "@as []" | "[]" => "",
                    _ => list.strip_prefix('[')?.strip_suffix(']')?,
                };
                let added: Vec<_> = extra
                    .iter()
                    .filter(|h| !items.contains(&format!("'{h}'")))
                    .map(|h| format!("'{h}'"))
                    .collect();
                (!added.is_empty()).then(|| {
                    let sep = if items.is_empty() { "" } else { ", " };
                    Self::Gnome(format!("[{items}{sep}{}]", added.join(", ")))
                })
            }
            Self::Kde(list) => {
                let items = list.as_deref().unwrap_or("");
                let added: Vec<_> = extra
                    .iter()
                    .filter(|h| !items.split(',').any(|i| i.trim() == h.as_str()))
                    .map(String::as_str)
                    .collect();
                (!added.is_empty()).then(|| {
                    let sep = if items.is_empty() { "" } else { "," };
                    Self::Kde(Some(format!("{items}{sep}{}", added.join(","))))
                })
            }
        }
    }
}

/// Splits a typed list of hosts on commas, semicolons and spaces. Entries are
/// written into system settings, so only host, wildcard and address characters pass.
pub fn parse_bypass(text: &str) -> Result<Vec<String>> {
    let mut list: Vec<String> = Vec::new();
    for host in text
        .split([',', ';', ' ', '\t', '\n', '\r'])
        .filter(|h| !h.is_empty())
    {
        if host.len() > 253
            || !host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-*:/[]_".contains(&c))
        {
            return Err(crate::i18n::t().settings.network.bypass_invalid);
        }
        if !list.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            list.push(host.to_owned());
        }
    }
    if list.len() > 64 {
        return Err(crate::i18n::t().settings.network.bypass_invalid);
    }
    Ok(list)
}
trait Backend {
    // In-memory backends model legacy nested backups. Only WinINet is
    // shared and requires an interprocess lock and a free proxy slot.
    #[cfg(windows)]
    fn proxy_lock(&self) -> Result<Option<std::fs::File>> {
        Ok(None)
    }

    fn read(&self) -> Result<Settings>;
    fn replace(&self, old: &Settings, value: &Settings) -> Result<()>;
    #[cfg(windows)]
    fn read_env_proxy(&self) -> Result<Option<windows::EnvProxy>> {
        Ok(None)
    }
    #[cfg(windows)]
    fn write_env_proxy(&self, _value: &windows::EnvProxy) -> Result<()> {
        Ok(())
    }
    fn tun(&self, enable: bool) -> Result<()>;
    fn elevated(&self) -> bool;
    /// The desktop's own exception list, where it keeps one apart from the proxy.
    fn exceptions(&self) -> Result<Option<Exceptions>> {
        Ok(None)
    }
    fn set_exceptions(&self, _value: &Exceptions) -> Result<()> {
        Err(crate::i18n::t().network.unsupported)
    }
}
// Read on the diagnostic worker only. Linux desktop queries can launch subprocesses.
#[cfg(any(windows, target_os = "linux"))]
pub fn diagnostic_proxy(mode: Mode, port: Option<u16>) -> Option<SystemProxy> {
    None.read()
        .ok()
        .map(|settings| settings.diagnostic_status(mode, port))
}

/// Inspects user-level proxy environment variables (`HKCU\Environment` on Windows)
/// without exposing their raw values or credentials.
pub fn diagnostic_env_proxy(
    port: Option<u16>,
    listening: impl Fn(u16) -> bool,
) -> crate::diagnose::EnvProxyState {
    #[cfg(windows)]
    {
        let Ok(env) = windows::read_env_proxy() else {
            return crate::diagnose::EnvProxyState::None;
        };
        let mut saw_ours = false;
        let mut saw_other_listening = false;
        for value in [env.http_proxy.as_deref(), env.https_proxy.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(env_port) = windows::env_proxy_local_port(value) {
                if port == Some(env_port) {
                    saw_ours = true;
                } else if listening(env_port) {
                    saw_other_listening = true;
                } else {
                    return crate::diagnose::EnvProxyState::OtherDead;
                }
            }
        }
        if saw_other_listening {
            crate::diagnose::EnvProxyState::OtherListening
        } else if saw_ours {
            crate::diagnose::EnvProxyState::Ours
        } else {
            crate::diagnose::EnvProxyState::None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (port, listening);
        crate::diagnose::EnvProxyState::None
    }
}

impl Backend for Option<&Core> {
    #[cfg(windows)]
    fn proxy_lock(&self) -> Result<Option<std::fs::File>> {
        windows::proxy_lock(&dirs::data_local_dir().ok_or_else(io)?).map(Some)
    }
    fn read(&self) -> Result<Settings> {
        #[cfg(windows)]
        return windows::read();
        #[cfg(target_os = "macos")]
        return macos::read();
        #[cfg(target_os = "linux")]
        return if kde::active() {
            kde::read()
        } else {
            linux::read()
        };
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        Err(crate::i18n::t().network.unsupported)
    }
    fn replace(&self, _old: &Settings, value: &Settings) -> Result<()> {
        #[cfg(windows)]
        {
            if windows::read()? != *_old {
                return Err(externally_changed());
            }
            windows::write(value)
        }
        #[cfg(target_os = "macos")]
        return macos::write(_old, value);
        #[cfg(target_os = "linux")]
        return if kde::active() {
            kde::write(_old, value)
        } else {
            linux::write(_old, value)
        };
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = value;
            Err(crate::i18n::t().network.unsupported)
        }
    }
    #[cfg(windows)]
    fn read_env_proxy(&self) -> Result<Option<windows::EnvProxy>> {
        windows::read_env_proxy().map(Some)
    }
    #[cfg(windows)]
    fn write_env_proxy(&self, value: &windows::EnvProxy) -> Result<()> {
        windows::write_env_proxy(value)
    }
    fn tun(&self, enable: bool) -> Result<()> {
        let core = self.ok_or(crate::i18n::t().network.not_running)?;
        #[cfg(target_os = "macos")]
        return core.set_tun(enable);
        #[cfg(target_os = "android")]
        return android::set_tun(core, enable);
        #[cfg(not(any(target_os = "macos", target_os = "android")))]
        core.controller.set_tun(enable)
    }
    fn elevated(&self) -> bool {
        #[cfg(windows)]
        return windows::elevated() || crate::platform::windows_tun::helper_available();
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        return self.is_some_and(Core::privileged_session);
        #[cfg(target_os = "android")]
        return crate::platform::android::vpn_prepared();
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        )))]
        false
    }
    #[cfg(target_os = "linux")]
    fn exceptions(&self) -> Result<Option<Exceptions>> {
        if kde::active() {
            kde::exceptions().map(Some)
        } else {
            linux::exceptions().map(Some)
        }
    }
    #[cfg(target_os = "linux")]
    fn set_exceptions(&self, value: &Exceptions) -> Result<()> {
        match value {
            Exceptions::Kde(list) if kde::active() => kde::set_exceptions(list),
            Exceptions::Gnome(list) if !kde::active() => linux::set_exceptions(list),
            _ => Err(externally_changed()),
        }
    }
}
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    return native_desktop() || experimental();
    #[cfg(not(target_os = "linux"))]
    cfg!(any(windows, target_os = "macos"))
}
#[cfg(target_os = "linux")]
fn native_desktop() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|s| {
        s.split(':')
            .any(|d| d.eq_ignore_ascii_case("gnome") || d.eq_ignore_ascii_case("KDE"))
    })
}
/// Other Linux desktops (Hyprland, Sway, …) that still have the GNOME proxy schema. Writing it only
/// reaches apps that read those settings, such as Firefox and GTK apps, so it is experimental.
pub fn experimental() -> bool {
    #[cfg(target_os = "linux")]
    {
        static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        !native_desktop()
            && *FOUND.get_or_init(|| {
                std::process::Command::new("gsettings")
                    .args(["get", "org.gnome.system.proxy", "mode"])
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .output()
                    .is_ok_and(|o| o.status.success())
            })
    }
    #[cfg(not(target_os = "linux"))]
    false
}
/// TUN does not depend on a desktop proxy API, so it has its own platform gate.
pub fn tun_supported() -> bool {
    cfg!(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))
}
fn io() -> &'static str {
    crate::i18n::t().network.backup_io
}
fn externally_changed() -> &'static str {
    crate::i18n::t().network.changed
}
fn retry() -> &'static str {
    crate::i18n::t().network.retry
}
// A just-stopped core can leave accepted connections in TIME_WAIT. A listening
// reservation may bind over those sockets, but must still fail while another
// process is listening on the port.
fn reserve_local_listener(port: u16) -> std::io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)?;
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.bind(&std::net::SocketAddr::from(([127, 0, 0, 1], port)).into())?;
    socket.listen(1)?;
    Ok(socket)
}
pub struct Session<'a> {
    pub mode: Mode,
    /// Extra hosts that skip the system proxy the next time we take it over.
    pub bypass: Vec<String>,
    dir: &'a Path,
    released: Option<Settings>,
    blocked: Option<socket2::Socket>,
    #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(test)))]
    guard: Option<Guard>,
}
impl<'a> Session<'a> {
    pub fn new(dir: &'a Path) -> Self {
        Self {
            mode: Mode::Local,
            bypass: Vec::new(),
            dir,
            released: None,
            blocked: None,
            #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(test)))]
            guard: None,
        }
    }
    fn path(&self) -> std::path::PathBuf {
        self.dir.join("proxy-restore.json")
    }
    pub fn pending(&self) -> bool {
        !self.mode.system() && self.path().try_exists().unwrap_or(true)
    }
    // WinINet can change independently while the host is in the tray. Relinquish
    // stale ownership without ever writing the old settings over the new ones.
    #[cfg(windows)]
    fn reconcile_windows(&mut self, b: &impl Backend, port: u16) -> Result<bool> {
        if !self.mode.system() {
            return Ok(false);
        }
        let current = b.read()?;
        if current.matches_with(port, &self.bypass) {
            return Ok(false);
        }
        let backup: Backup = serde_json::from_slice(&std::fs::read(self.path()).map_err(|_| io())?)
            .map_err(|_| io())?;
        if backup.port != port {
            return Err(io());
        }
        if b.read()? != current {
            return Ok(false);
        }
        std::fs::remove_file(self.path()).map_err(|_| io())?;
        self.mode = self.mode.with_system(false);
        self.released = None;
        #[cfg(not(test))]
        drop(self.guard.take());
        Ok(true)
    }

    #[cfg(windows)]
    pub fn check_windows_proxy(&mut self, port: u16) -> Result<bool> {
        self.reconcile_windows(&None, port)
    }

    // SCPreferences can change independently while Clash Lite is running.
    // Relinquish stale ownership only when no backed-up active service still
    // points at our port and two consecutive reads agree (avoiding wake races).
    #[cfg(target_os = "macos")]
    fn reconcile_macos(&mut self, b: &impl Backend, port: u16) -> Result<bool> {
        if !self.mode.system() {
            return Ok(false);
        }
        let current = b.read()?;
        if current
            .services
            .as_ref()
            .is_some_and(std::collections::BTreeMap::is_empty)
        {
            return Ok(false);
        }
        let backup: Backup = serde_json::from_slice(&std::fs::read(self.path()).map_err(|_| io())?)
            .map_err(|_| io())?;
        if backup.port != port || current.owns_any(&backup) {
            return Ok(false);
        }
        if b.read()? != current {
            return Ok(false);
        }
        std::fs::remove_file(self.path()).map_err(|_| io())?;
        self.mode = self.mode.with_system(false);
        self.released = None;
        #[cfg(not(test))]
        drop(self.guard.take());
        Ok(true)
    }

    #[cfg(target_os = "macos")]
    pub fn check_macos_proxy(&mut self, port: u16) -> Result<bool> {
        self.reconcile_macos(&None, port)
    }

    /// Read the proxy currently in effect without changing our takeover mode.
    /// The port is only treated as ours when it belongs to the running core.
    pub fn system_proxy(&self, core: Option<&Core>) -> Option<SystemProxy> {
        #[cfg(target_os = "macos")]
        {
            let listener = core
                .filter(|_| self.mode.system())
                .and_then(Core::verify_proxy_listener);
            macos::system(listener)
        }
        #[cfg(windows)]
        {
            let Ok(settings) = windows::read() else {
                return Some(SystemProxy::unknown(false, vec![], false, true));
            };
            let mut proxy = settings.diagnostic_status(self.mode, core.and_then(|c| c.http_port));
            if settings.flags & 2 != 0
                && let Ok(addr) = String::from_utf16(&settings.server)
                && addr.parse::<std::net::SocketAddr>().is_ok()
            {
                proxy.endpoints.push(addr);
            }
            Some(proxy)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = core;
            None
        }
    }
    // Only the single-instance host runs this, before starting any core.
    pub fn recover_startup(&mut self) -> Result<()> {
        #[cfg(all(windows, not(test)))]
        let _lock = None.proxy_lock()?;
        self.recover_own_startup()?;
        #[cfg(all(windows, not(test)))]
        if let Some(root) = dirs::data_local_dir() {
            self.recover_peer(&None, &root, windows::peer_absent)?;
        }
        Ok(())
    }
    fn recover_own_startup(&mut self) -> Result<()> {
        for _ in 0..2 {
            match self.recover_orphan(&None) {
                Ok(()) => return Ok(()),
                Err(e) if e == externally_changed() => return Err(e),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(150)),
            }
        }
        self.recover_orphan(&None)
    }
    #[cfg(windows)]
    fn recover_peer(
        &self,
        b: &impl Backend,
        root: &Path,
        absent: impl FnOnce(bool) -> bool,
    ) -> Result<()> {
        let dev = root.join(crate::DEV_DIR);
        let installed = root.join("app.clashlite.desktop/core");
        let peer = if self.dir == installed {
            &dev
        } else if self.dir == dev {
            &installed
        } else {
            // Custom data directories (including isolated checks) never touch user profiles.
            return Ok(());
        };
        let mut other = Session::new(peer);
        if other.path().try_exists().map_err(|_| io())? && absent(peer == &dev) {
            other.recover_orphan(b)?;
        }
        Ok(())
    }
    fn recover_orphan(&mut self, b: &impl Backend) -> Result<()> {
        use std::{fs, io::ErrorKind, net::Ipv4Addr};
        let path = self.path();
        let data = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(io()),
        };
        let backup: Backup = serde_json::from_slice(&data).map_err(|_| io())?;
        if backup.port == 0
            || backup.before.flags & !15 != 0
            || backup.before.server.contains(&0)
            || backup.before.bypass.contains(&0)
        {
            return Err(io());
        }
        // Keep the endpoint reserved through the final WinINet read and write.
        // Even an identical proxy tuple may now belong to a different client.
        let reservation = if b.read()?.owns_any(&backup) {
            match reserve_local_listener(backup.port) {
                Ok(socket) => Some(socket),
                // Bind can also fail for a reserved port or TIME_WAIT. Only
                // retire the backup if a live listener actually answers.
                Err(e)
                    if matches!(e.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied)
                        && std::net::TcpStream::connect_timeout(
                            &(Ipv4Addr::LOCALHOST, backup.port).into(),
                            std::time::Duration::from_millis(150),
                        )
                        .is_ok() =>
                {
                    // The settings are still ours but something is listening on
                    // the old port. It may be this app's orphaned core. Do not
                    // drop the only snapshot that can restore the system proxy.
                    return Err(crate::i18n::t().network.recovery_port_busy);
                }
                Err(_) => return Err(crate::i18n::t().network.port_unknown),
            }
        } else {
            None
        };
        // The previous guard may have completed while we were checking.
        match fs::read(&path) {
            Ok(current) if current == data => (),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            _ => return Err(io()),
        }
        if reservation.is_none() {
            // Retire the stale snapshot so a later restart cannot revert a new owner.
            return fs::remove_file(path).map_err(|_| io());
        }
        let reserved = reservation.as_ref().map(|_| backup.port);
        let result = self.restore_snapshot(b, backup, reserved);
        self.released = None;
        result
    }
    fn restore(&mut self, b: &impl Backend) -> Result<()> {
        #[cfg(windows)]
        let _lock = b.proxy_lock()?;
        self.restore_locked(b)
    }
    fn restore_locked(&mut self, b: &impl Backend) -> Result<()> {
        let backup: Backup = serde_json::from_slice(&std::fs::read(self.path()).map_err(|_| io())?)
            .map_err(|_| io())?;
        self.restore_snapshot(b, backup, None)
    }
    fn restore_snapshot(
        &mut self,
        b: &impl Backend,
        backup: Backup,
        reserved: Option<u16>,
    ) -> Result<()> {
        let path = self.path();
        let current = b.read()?;
        #[cfg(not(windows))]
        let _ = reserved;
        #[cfg(windows)]
        let (_held, backup) = {
            let mut backup = backup;
            let mut held = None;
            if current.owns_any(&backup)
                && let Some(port) = backup.before.local_endpoint()
            {
                // A caller-held reservation proves the port is still dead.
                // Otherwise probe again, but only while we own the proxy.
                let dead = reserved == Some(port)
                    || match reserve_local_listener(port) {
                        Ok(socket) => {
                            held = Some(socket);
                            true
                        }
                        Err(_) => false,
                    };
                if dead {
                    backup.before = backup.before.without_stale_proxy();
                }
            }
            (held, backup)
        };
        #[cfg(target_os = "macos")]
        let changed =
            if let (Some(before), Some(now)) = (&backup.before.services, &current.services) {
                let (rows, changed) = macos::restore(before, now, backup.port);
                if rows != *now {
                    let mut target = current.clone();
                    target.flags = if macos::occupied(&rows) { 3 } else { 1 };
                    target.services = Some(rows);
                    b.replace(&current, &target).map_err(|_| retry())?;
                    if b.read()?.services != target.services {
                        return Err(retry());
                    }
                }
                changed
            } else {
                Self::restore_single(b, &current, &backup)?
            };
        #[cfg(not(target_os = "macos"))]
        let changed = Self::restore_single(b, &current, &backup)?;
        // Only undo our own append. An edit made since then stays.
        if let Some(before) = &backup.exceptions
            && before
                .with_extra(&backup.extra)
                .is_some_and(|ours| b.exceptions().ok().flatten() == Some(ours))
        {
            let _ = b.set_exceptions(before);
        }
        #[cfg(windows)]
        if let Some(before_env) = &backup.env_proxy
            && b.read_env_proxy().ok().flatten().as_ref()
                == Some(&windows::EnvProxy::local(backup.port))
        {
            let mut target = before_env.clone();
            let mut _held_env = Vec::new();
            let mut clear_if_dead = |slot: &mut Option<String>| {
                if let Some(val) = slot.as_deref()
                    && let Some(env_port) = windows::env_proxy_local_port(val)
                {
                    let dead = reserved == Some(env_port)
                        || match reserve_local_listener(env_port) {
                            Ok(socket) => {
                                _held_env.push(socket);
                                true
                            }
                            Err(_) => false,
                        };
                    if dead {
                        *slot = None;
                    }
                }
            };
            clear_if_dead(&mut target.http_proxy);
            clear_if_dead(&mut target.https_proxy);
            let _ = b.write_env_proxy(&target);
        }
        self.blocked = None;
        self.released = Some(backup.before);
        self.mode = self.mode.with_system(false);
        std::fs::remove_file(path).map_err(|_| io())?;
        #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(test)))]
        drop(self.guard.take());
        if changed {
            return Err(externally_changed());
        }
        Ok(())
    }
    fn restore_single(b: &impl Backend, current: &Settings, backup: &Backup) -> Result<bool> {
        #[cfg(target_os = "linux")]
        if backup.before.kde.is_some() != current.kde.is_some() {
            return Err(retry());
        }
        let decision = recovery_decision(current, backup);
        if decision == RecoveryDecision::RestoreBackup {
            b.replace(current, &backup.before).map_err(|_| retry())?;
            if b.read()? != backup.before {
                return Err(retry());
            }
        }
        Ok(decision == RecoveryDecision::ExternalChanged)
    }
    fn enable_proxy(&mut self, b: &impl Backend, port: u16) -> Result<()> {
        #[cfg(windows)]
        let lock = b.proxy_lock()?;
        let before = b.read()?;
        // WinINet is shared. Even a manual activation must not replace a
        // different application or a PAC between inspection and takeover.
        #[cfg(windows)]
        if lock.is_some() && before.flags & (2 | 4) != 0 {
            return Err(crate::i18n::t().network.existing);
        }
        #[cfg(target_os = "linux")]
        if (before.gnome.is_some() || before.kde.is_some()) && before.flags != 1 {
            return Err(crate::i18n::t().network.existing);
        }
        if let Some(expected) = self.released.take()
            && before != expected
        {
            return Err(externally_changed());
        }
        let ours = Settings::local_with(port, &self.bypass);
        #[cfg(target_os = "macos")]
        let ours = if let Some(rows) = &before.services {
            Settings {
                services: Some(macos::enable(rows, port, &self.bypass)?),
                flags: 3,
                ..before.clone()
            }
        } else {
            ours
        };
        if before.flags & 2 != 0 && before.server == ours.server {
            return Err(crate::i18n::t().network.address_taken);
        }
        let exceptions = if self.bypass.is_empty() {
            None
        } else {
            b.exceptions()?
                .filter(|list| list.with_extra(&self.bypass).is_some())
        };
        #[cfg(windows)]
        let env_proxy = b.read_env_proxy().ok().flatten();
        let backup = Backup {
            before,
            port,
            extra: self.bypass.clone(),
            exceptions,
            #[cfg(windows)]
            env_proxy,
        };
        let mut file = tempfile::NamedTempFile::new_in(self.dir).map_err(|_| io())?;
        serde_json::to_writer(&mut file, &backup).map_err(|_| io())?;
        file.as_file().sync_all().map_err(|_| io())?;
        file.persist_noclobber(self.path()).map_err(|_| io())?;
        #[cfg(all(any(windows, target_os = "linux"), not(test)))]
        let guard = match Guard::start(self.dir) {
            Ok(g) => Some(g),
            Err(_) => {
                let _ = std::fs::remove_file(self.path());
                return Err(crate::i18n::t().network.guard_failed);
            }
        };
        // On macOS, only spawn the crash-recovery guard when the non-interactive
        // privileged proxy helper is installed so a crash never triggers a prompt.
        #[cfg(all(target_os = "macos", not(test)))]
        let guard = if macos::helper_installed() {
            match Guard::start(self.dir) {
                Ok(g) => Some(g),
                Err(_) => {
                    let _ = std::fs::remove_file(self.path());
                    return Err(crate::i18n::t().network.guard_failed);
                }
            }
        } else {
            None
        };
        if b.read()? != backup.before {
            let _ = std::fs::remove_file(self.path());
            return Err(externally_changed());
        }
        #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(test)))]
        {
            self.guard = guard;
        }
        self.mode = self.mode.with_system(true);
        if let Err(error) = b.replace(&backup.before, &ours) {
            // If the failed write left system settings untouched (e.g. cancelled
            // authorization), clean up locally without issuing a rollback write.
            if b.read().as_ref() == Ok(&backup.before) {
                self.mode = self.mode.with_system(false);
                let _ = std::fs::remove_file(self.path());
                #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(test)))]
                drop(self.guard.take());
                return Err(error);
            }
            self.restore_locked(b)?;
            return Err(error);
        }
        if !b
            .read()
            .is_ok_and(|s| s == ours || s.matches_with(port, &self.bypass))
        {
            self.restore_locked(b)?;
            return Err(crate::i18n::t().network.not_applied);
        }
        if let Some(before) = &backup.exceptions
            && let Some(list) = before.with_extra(&self.bypass)
            && b.set_exceptions(&list).is_err()
        {
            self.restore_locked(b)?;
            return Err(crate::i18n::t().network.bypass_failed);
        }
        #[cfg(windows)]
        if backup.env_proxy.is_some() {
            let _ = b.write_env_proxy(&windows::EnvProxy::local(port));
        }
        Ok(())
    }
    /// A new list reaches a proxy we already own by handing it back and taking it again.
    fn change_bypass(
        &mut self,
        b: &impl Backend,
        port: Option<u16>,
        list: Vec<String>,
    ) -> Result<()> {
        let mode = self.mode;
        if list == self.bypass || !mode.system() || port.is_none() {
            self.bypass = list;
            return Ok(());
        }
        self.switch(b, mode.with_system(false), port)?;
        self.bypass = list;
        self.switch(b, mode, port)
    }
    pub fn set_bypass(&mut self, core: Option<&Core>, list: Vec<String>) -> Result<()> {
        self.released = None;
        self.change_bypass(&core, core.and_then(|c| c.http_port), list)
    }
    fn switch(&mut self, b: &impl Backend, next: Mode, port: Option<u16>) -> Result<()> {
        if next == self.mode {
            return Ok(());
        }
        let start_tun = next.tun() && !self.mode.tun();
        let start_proxy = next.system() && !self.mode.system();
        if (start_proxy || start_tun) && self.pending() {
            return Err(crate::i18n::t().network.pending_backup);
        }
        if start_tun && (!tun_supported() || !b.elevated()) {
            if cfg!(any(
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            )) {
                return Err(crate::i18n::t().network.tun_authorize);
            }
            return Err(crate::i18n::t().network.tun_admin);
        }
        if start_proxy && port.is_none() {
            return Err(crate::i18n::t().network.needs_mixed_port);
        }
        // Always attempt both cleanup paths, even if one fails.
        let restore = if self.mode.system() && !next.system() {
            self.restore(b)
        } else {
            Ok(())
        };
        if self.mode.tun() && !next.tun() {
            b.tun(false)?;
            self.mode = self.mode.with_tun(false);
        }
        restore?;
        if start_proxy {
            self.enable_proxy(b, port.unwrap())?;
        }
        if start_tun {
            self.mode = self.mode.with_tun(true);
            if let Err(error) = b.tun(true) {
                let rollback = b.tun(false);
                if rollback.is_ok() {
                    self.mode = self.mode.with_tun(false);
                }
                if start_proxy {
                    self.restore(b)?;
                }
                rollback?;
                return Err(error);
            }
        }
        Ok(())
    }
    fn auto_proxy(&mut self, b: &impl Backend, port: Option<u16>) -> Result<()> {
        let before = b.read()?;
        // WinINet PROXY_TYPE_PROXY and PROXY_TYPE_AUTO_PROXY_URL.
        let claimed = before.flags & (2 | 4) != 0;
        if claimed {
            return Err(crate::i18n::t().network.existing);
        }
        // Recheck ownership in enable_proxy before writing.
        self.released = Some(before);
        self.switch(b, Mode::System, port)
    }
    pub fn startup(&mut self, core: &Core, desired: Mode) -> Result<()> {
        #[cfg(windows)]
        if desired != Mode::Local
            && !self.mode.system()
            && windows::vpn_client_open(&crate::platform::processes())
        {
            return Err(crate::i18n::t().network.vpn_active);
        }
        self.restore_mode(&Some(core), core.http_port, desired)
    }
    fn restore_mode(
        &mut self,
        backend: &impl Backend,
        port: Option<u16>,
        desired: Mode,
    ) -> Result<()> {
        // Claim only a free system proxy. Keep it usable if TUN lacks elevation.
        if desired.system() {
            self.auto_proxy(backend, port)?;
        }
        self.switch(backend, desired, port)
    }
    pub fn set(&mut self, core: Option<&Core>, next: Mode) -> Result<()> {
        self.released = None;
        if core.is_none() && self.mode.system() && next == Mode::Local && self.blocked.is_none() {
            let backup: Backup =
                serde_json::from_slice(&std::fs::read(self.path()).map_err(|_| io())?)
                    .map_err(|_| io())?;
            return self.restore_after_failure(&None, &backup);
        }
        self.resume(core, next)
    }
    pub fn resume(&mut self, core: Option<&Core>, next: Mode) -> Result<()> {
        if next != Mode::Local && core.is_none() {
            return Err(crate::i18n::t().network.start_first);
        }
        self.switch(&core, next, core.and_then(|c| c.http_port))
    }
    // Bind without listening so proxy clients fail immediately and a new
    // program cannot silently receive traffic while our core is down.
    pub fn reserve_failed_port(&mut self) -> Result<()> {
        if self.blocked.is_some() || !self.mode.system() {
            return Ok(());
        }
        let backup: Backup = serde_json::from_slice(&std::fs::read(self.path()).map_err(|_| io())?)
            .map_err(|_| io())?;
        if backup.port == 0 {
            return Err(io());
        }
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
            .map_err(|_| io())?;
        #[cfg(windows)]
        socket.set_exclusive_address(true).map_err(|_| io())?;
        socket
            .bind(&std::net::SocketAddr::from(([127, 0, 0, 1], backup.port)).into())
            .map_err(|_| crate::i18n::t().network.hold_port)?;
        self.blocked = Some(socket);
        Ok(())
    }
    pub fn preparing_restart(&mut self) {
        self.blocked = None;
    }
    pub fn reconcile_protected(&mut self, port: Option<u16>) -> Result<()> {
        let backup: Backup = serde_json::from_slice(&std::fs::read(self.path()).map_err(|_| io())?)
            .map_err(|_| io())?;
        if Some(backup.port) == port && None.read()?.owns_any(&backup) {
            return Ok(());
        }
        // A fallback port can mean another client took the old one during restart.
        // Reserve it through restore, or retire our snapshot without writing.
        self.restore_after_failure(&None, &backup)
    }
    fn restore_after_failure(&mut self, b: &impl Backend, backup: &Backup) -> Result<()> {
        if self.blocked.is_none()
            && b.read()?.owns_any(backup)
            && let Err(err) = self.reserve_failed_port()
        {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], backup.port));
            if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(150))
                .is_err()
            {
                return Err(err);
            }
            std::fs::remove_file(self.path()).map_err(|_| io())?;
            self.stopped();
            return Err(externally_changed());
        }
        self.restore(b)
    }
    pub fn release(&mut self, core: Option<&Core>) -> Result<()> {
        if self.mode == Mode::Local {
            return Ok(());
        }
        self.set(core, Mode::Local)
    }
    // An external owner is a warning, not a reason to prevent shutdown.
    // A failed restore while we still own the proxy must keep the core alive.
    pub fn prepare_shutdown(&mut self, core: Option<&Core>) -> Result<Option<&'static str>> {
        // Release TUN while the controller is still reachable, including TUN-only sessions.
        match self.release(core) {
            Err(e) if self.mode.system() => Err(e),
            result => Ok(result.err()),
        }
    }
    #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(test)))]
    pub fn guard_failed(&mut self) -> bool {
        if !self.mode.system() {
            return false;
        }
        #[cfg(target_os = "macos")]
        {
            // A guard is optional on macOS when the proxy helper is not installed.
            self.guard.as_mut().is_some_and(|g| g.exited())
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.guard.as_mut().is_none_or(|g| g.exited())
        }
    }
    /// Desktop TUNs die with the engine. Android also owns a framework descriptor.
    /// Preserve an owned system proxy when automatic fallback is disabled.
    pub fn core_failed(&mut self, protect: bool, core: Option<&Core>) -> Option<&'static str> {
        #[cfg(target_os = "android")]
        let cleanup = android::release_failed_tun;
        #[cfg(not(target_os = "android"))]
        let cleanup = || Ok(());
        self.core_failed_with(protect, core, cleanup)
    }
    fn core_failed_with(
        &mut self,
        protect: bool,
        core: Option<&Core>,
        release_tun: impl FnOnce() -> Result<()>,
    ) -> Option<&'static str> {
        let tunnel_issue = if self.mode.tun() {
            release_tun().err()
        } else {
            None
        };
        self.mode = self.mode.with_tun(false);
        if protect && self.mode.system() {
            return Some(crate::i18n::t().network.fail_closed);
        }
        let issue = self.release(core).err().or(tunnel_issue);
        self.stopped();
        issue
    }
    pub fn stopped(&mut self) {
        self.blocked = None;
        #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(test)))]
        drop(self.guard.take());
        self.mode = Mode::Local;
    }
}

// The private pipe closes even on TerminateProcess. The helper has no window,
// network listener or polling timer, and only exists during system proxy use.
#[cfg(any(windows, all(not(test), any(target_os = "linux", target_os = "macos"))))]
struct Guard {
    child: std::process::Child,
    #[cfg(windows)]
    closed: std::sync::mpsc::Receiver<()>,
}

// Task Manager can terminate all live descendants of the UI. A short-lived
// launcher hands the two private pipes to the recovery process and exits
// before takeover. The guard runs only until the host closes its pipe.
#[cfg(windows)]
pub fn launch_guard(dir: &Path) {
    use std::os::windows::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--proxy-guard").arg("--data-dir").arg(dir);
    // The launcher exits immediately. The host monitors the guard's pipe.
    let _ = cmd.creation_flags(0x08000000).spawn();
}

#[cfg(any(windows, all(not(test), any(target_os = "linux", target_os = "macos"))))]
impl Guard {
    fn start(dir: &Path) -> std::io::Result<Self> {
        use std::{
            io::Read,
            process::{Command, Stdio},
        };
        #[cfg(not(test))]
        let exe = std::env::current_exe()?;
        #[cfg(test)]
        let exe = std::env::var_os("CLASHLITE_TEST_HOST").expect("Windows test executable");
        let mut cmd = Command::new(exe);
        #[cfg(test)]
        cmd.env_remove("CLASH_LITE_DATA_DIR");
        #[cfg(windows)]
        cmd.arg("--launch-proxy-guard").arg("--data-dir").arg(dir);
        #[cfg(unix)]
        cmd.arg("--proxy-guard");
        #[cfg(unix)]
        if dir.ends_with(crate::DEV_DIR) {
            cmd.arg("--dev-host");
        }
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut out = child.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut ack = [0];
            if out.read_exact(&mut ack).is_ok() && ack == [1] {
                let _ = tx.send(());
                #[cfg(windows)]
                {
                    // Keep the channel connected until the guard exits.
                    let _ = out.read_exact(&mut [0]);
                    drop(tx);
                }
            }
        });
        if rx.recv_timeout(std::time::Duration::from_secs(5)).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::other("guard failed to start"));
        }
        #[cfg(windows)]
        {
            // Child::wait normally closes stdin. Keep the guard's write end alive.
            let input = child.stdin.take();
            child.wait()?;
            child.stdin = input;
        }
        Ok(Self {
            child,
            #[cfg(windows)]
            closed: rx,
        })
    }
    fn exited(&mut self) -> bool {
        #[cfg(windows)]
        return self
            .closed
            .try_recv()
            .is_err_and(|e| e == std::sync::mpsc::TryRecvError::Disconnected);
        #[cfg(unix)]
        return !matches!(self.child.try_wait(), Ok(None));
    }
}
#[cfg(any(windows, all(not(test), any(target_os = "linux", target_os = "macos"))))]
impl Drop for Guard {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        #[cfg(windows)]
        let _ = self.closed.recv_timeout(std::time::Duration::from_secs(4));
        #[cfg(unix)]
        let _ = self.child.wait();
    }
}
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub fn guard_main(dir: &Path) {
    use std::io::{Read, Write};
    let mut s = Session::new(dir);
    let Ok(data) = std::fs::read(s.path()) else {
        return;
    };
    let Ok(backup) = serde_json::from_slice::<Backup>(&data) else {
        return;
    };
    if None.read().as_ref() != Ok(&backup.before) {
        return;
    }
    let mut out = std::io::stdout().lock();
    if out.write_all(&[1]).and_then(|_| out.flush()).is_err() {
        return;
    }
    // Never apply a different session's backup or a subsequently edited file.
    if std::io::stdin().read_exact(&mut [0]).is_err()
        && std::fs::read(s.path()).as_ref().ok() == Some(&data)
    {
        // Fail-closed only applies while the host can manage and restart the core.
        #[cfg(target_os = "macos")]
        if !macos::helper_installed() {
            return;
        }
        s.recover_guard(&None, &data, backup);
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
impl Session<'_> {
    fn recover_guard(&mut self, backend: &impl Backend, data: &[u8], backup: Backup) {
        use std::time::Duration;
        let path = self.path();
        let same_session = || std::fs::read(&path).is_ok_and(|v| v == data);
        // The job may still be shutting down. Never restore over a new listener.
        let mut reservation = None;
        for _ in 0..25 {
            if !same_session() {
                return;
            }
            if let Ok(held) = reserve_local_listener(backup.port) {
                reservation = Some(held);
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], backup.port));
        for delay in [0, 150, 350] {
            if delay != 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            // TIME_WAIT may prevent binding. Recheck for a replacement on every retry.
            if reservation.is_none()
                && !matches!(
                    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(120)),
                    Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused
                )
            {
                return;
            }
            // Wait for core shutdown outside the shared lock. Recheck the
            // snapshot after acquiring it, including on every retry.
            #[cfg(windows)]
            let Ok(_lock) = backend.proxy_lock() else {
                continue;
            };
            if !same_session() {
                return;
            }
            match self.restore_snapshot(
                backend,
                backup.clone(),
                reservation.as_ref().map(|_| backup.port),
            ) {
                Ok(()) => return,
                Err(e) if e == externally_changed() => return,
                Err(_) => continue,
            }
        }
    }
}

#[cfg(test)]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Fake(RefCell<Settings>, RefCell<Vec<bool>>, bool);
    impl Fake {
        fn write(&self, value: &Settings) -> Result<()> {
            self.replace(value, value)
        }
    }
    impl Backend for Fake {
        fn read(&self) -> Result<Settings> {
            Ok(self.0.borrow().clone())
        }
        fn replace(&self, _old: &Settings, value: &Settings) -> Result<()> {
            self.0.replace(value.clone());
            Ok(())
        }
        fn tun(&self, enable: bool) -> Result<()> {
            self.1.borrow_mut().push(enable);
            if enable && self.2 {
                Err("test")
            } else {
                Ok(())
            }
        }
        fn elevated(&self) -> bool {
            true
        }
    }
    /// A desktop that keeps its own exception list next to the proxy.
    struct Listed(Fake, RefCell<Exceptions>, bool);
    impl Backend for Listed {
        fn read(&self) -> Result<Settings> {
            self.0.read()
        }
        fn replace(&self, old: &Settings, value: &Settings) -> Result<()> {
            self.0.replace(old, value)
        }
        fn tun(&self, enable: bool) -> Result<()> {
            self.0.tun(enable)
        }
        fn elevated(&self) -> bool {
            true
        }
        fn exceptions(&self) -> Result<Option<Exceptions>> {
            Ok(Some(self.1.borrow().clone()))
        }
        fn set_exceptions(&self, value: &Exceptions) -> Result<()> {
            if self.2 {
                return Err("test");
            }
            self.1.replace(value.clone());
            Ok(())
        }
    }
    fn direct() -> Settings {
        Settings {
            #[cfg(target_os = "macos")]
            services: None,
            #[cfg(target_os = "linux")]
            gnome: None,
            #[cfg(target_os = "linux")]
            kde: None,
            flags: 1,
            server: vec![],
            bypass: vec![],
        }
    }
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn diagnostic_proxy_requires_a_matching_active_session() {
        let state = Settings::local(12345);
        for (mode, port, owner) in [
            (Mode::System, Some(12345), ProxyOwner::Ours),
            (Mode::System, Some(12346), ProxyOwner::External),
            (Mode::System, None, ProxyOwner::External),
            (Mode::Local, Some(12345), ProxyOwner::External),
        ] {
            let proxy = state.diagnostic_status(mode, port);
            assert_eq!(proxy.owner, owner);
            assert!(proxy.endpoints.is_empty());
        }
        let mut disabled = state;
        disabled.flags = 1;
        assert!(!disabled.diagnostic_status(Mode::System, Some(12345)).active);
        disabled.flags = 9;
        assert!(!disabled.diagnostic_status(Mode::Local, None).active);
        disabled.flags = 5;
        assert_eq!(
            disabled.diagnostic_status(Mode::System, Some(12345)).owner,
            ProxyOwner::External
        );
    }

    #[test]
    fn controlled_constructors_are_consistent_and_keep_new_json_format() {
        let cases = [
            (
                SystemProxy::none(),
                r#"{"active":false,"managed_by_us":false,"owner":"None","endpoints":[],"automatic":false,"incomplete":false}"#,
            ),
            (
                SystemProxy::ours(vec!["127.0.0.1:7890".into()], false),
                r#"{"active":true,"managed_by_us":true,"owner":"Ours","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":false}"#,
            ),
            (
                SystemProxy::ours(vec!["127.0.0.1:7890".into()], true),
                r#"{"active":true,"managed_by_us":true,"owner":"Ours","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":true}"#,
            ),
            (
                SystemProxy::external(vec!["10.0.0.1:8080".into()], true, false),
                r#"{"active":true,"managed_by_us":false,"owner":"External","endpoints":["10.0.0.1:8080"],"automatic":true,"incomplete":false}"#,
            ),
            (
                SystemProxy::unknown(true, vec!["127.0.0.1:7890".into()], false, true),
                r#"{"active":true,"managed_by_us":false,"owner":"Unknown","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":true}"#,
            ),
            (
                SystemProxy::unknown(false, Vec::new(), false, false),
                r#"{"active":false,"managed_by_us":false,"owner":"Unknown","endpoints":[],"automatic":false,"incomplete":false}"#,
            ),
        ];
        for (proxy, json) in cases {
            assert!(proxy.is_consistent(), "{proxy:?}");
            assert_eq!(serde_json::to_string(&proxy).unwrap(), json);
            assert_eq!(serde_json::from_str::<SystemProxy>(json).unwrap(), proxy);
        }
        assert_eq!(SystemProxy::none(), SystemProxy::default());
    }

    #[test]
    fn contradictory_hand_built_states_are_detected() {
        let endpoint = || vec!["127.0.0.1:7890".to_string()];
        let cases = [
            // Ours but neither active nor managed.
            SystemProxy {
                owner: ProxyOwner::Ours,
                ..Default::default()
            },
            // Ours claimed without `managed_by_us` (pre-constructor fixtures).
            SystemProxy {
                active: true,
                owner: ProxyOwner::Ours,
                endpoints: endpoint(),
                ..Default::default()
            },
            // Managed without claiming Ours.
            SystemProxy {
                active: true,
                managed_by_us: true,
                owner: ProxyOwner::External,
                ..Default::default()
            },
            // Active but owner says None.
            SystemProxy {
                active: true,
                ..Default::default()
            },
            // Inactive external proxy.
            SystemProxy {
                owner: ProxyOwner::External,
                ..Default::default()
            },
            // Automatic mode implies active.
            SystemProxy {
                owner: ProxyOwner::External,
                automatic: true,
                ..Default::default()
            },
            // Our takeover is manual, never automatic.
            SystemProxy {
                active: true,
                managed_by_us: true,
                owner: ProxyOwner::Ours,
                automatic: true,
                ..Default::default()
            },
            // Incomplete entry and listed endpoints imply active.
            SystemProxy {
                owner: ProxyOwner::Unknown,
                incomplete: true,
                ..Default::default()
            },
            SystemProxy {
                endpoints: endpoint(),
                ..Default::default()
            },
        ];
        for proxy in cases {
            assert!(!proxy.is_consistent(), "{proxy:?}");
        }
    }

    #[test]
    fn old_json_missing_owner_or_fields_still_deserializes() {
        // Empty object: every field keeps its default.
        assert_eq!(
            serde_json::from_str::<SystemProxy>("{}").unwrap(),
            SystemProxy::none()
        );
        // Pre-owner format: known fields survive; the missing owner defaults
        // to None, which `is_consistent` flags instead of silently trusting.
        let legacy = serde_json::from_str::<SystemProxy>(
            r#"{"active":true,"managed_by_us":true,"endpoints":["127.0.0.1:7890"]}"#,
        )
        .unwrap();
        assert!(legacy.active && legacy.managed_by_us);
        assert_eq!(legacy.owner, ProxyOwner::None);
        assert_eq!(legacy.endpoints, ["127.0.0.1:7890"]);
        assert!(!legacy.automatic && !legacy.incomplete);
        assert!(!legacy.is_consistent());
        // Partial new format upgrades to exactly the new serialized form.
        let partial = serde_json::from_str::<SystemProxy>(
            r#"{"active":true,"owner":"Ours","managed_by_us":true,"endpoints":["127.0.0.1:7890"]}"#,
        )
        .unwrap();
        assert_eq!(
            partial,
            SystemProxy::ours(vec!["127.0.0.1:7890".into()], false)
        );
        assert!(partial.is_consistent());
        assert_eq!(
            serde_json::to_string(&partial).unwrap(),
            r#"{"active":true,"managed_by_us":true,"owner":"Ours","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":false}"#
        );
        let external = serde_json::from_str::<SystemProxy>(
            r#"{"active":true,"owner":"External","automatic":true}"#,
        )
        .unwrap();
        assert_eq!(external, SystemProxy::external(Vec::new(), true, false));
        assert!(external.is_consistent());
        let unknown = serde_json::from_str::<SystemProxy>(r#"{"owner":"Unknown"}"#).unwrap();
        assert_eq!(
            unknown,
            SystemProxy::unknown(false, Vec::new(), false, false)
        );
        assert!(unknown.is_consistent());
    }

    fn hosts(list: &[&str]) -> Vec<String> {
        list.iter().map(|h| h.to_string()).collect()
    }
    #[test]
    fn bypass_input_splits_dedupes_and_rejects_unsafe_text() {
        assert_eq!(parse_bypass(" \n"), Ok(vec![]));
        assert_eq!(
            parse_bypass("*.corp.example, 192.168.*;10.0.0.0/8\t[fd00::1]  *.CORP.example"),
            Ok(hosts(&[
                "*.corp.example",
                "192.168.*",
                "10.0.0.0/8",
                "[fd00::1]"
            ]))
        );
        for bad in ["a'b", "<local>", "a\"b", "host@x", &"a".repeat(254)] {
            assert!(parse_bypass(bad).is_err(), "{bad}");
        }
        let many: Vec<_> = (0..65).map(|i| format!("h{i}")).collect();
        assert!(parse_bypass(&many.join(",")).is_err());
        assert_eq!(parse_bypass(&many[..64].join(",")).map(|l| l.len()), Ok(64));
    }
    #[test]
    fn desktop_exceptions_append_only_missing_hosts() {
        let extra = hosts(&["*.corp", "10.*"]);
        for empty in ["@as []", "[]"] {
            assert_eq!(
                Exceptions::Gnome(empty.into()).with_extra(&extra),
                Some(Exceptions::Gnome("['*.corp', '10.*']".into()))
            );
        }
        assert_eq!(
            Exceptions::Gnome("['localhost', '10.*']".into()).with_extra(&extra),
            Some(Exceptions::Gnome("['localhost', '10.*', '*.corp']".into()))
        );
        assert_eq!(
            Exceptions::Gnome("['*.corp', '10.*']".into()).with_extra(&extra),
            None
        );
        assert_eq!(Exceptions::Gnome("garbage".into()).with_extra(&extra), None);
        assert_eq!(
            Exceptions::Kde(None).with_extra(&extra),
            Some(Exceptions::Kde(Some("*.corp,10.*".into())))
        );
        assert_eq!(
            Exceptions::Kde(Some("localhost, 10.*".into())).with_extra(&extra),
            Some(Exceptions::Kde(Some("localhost, 10.*,*.corp".into())))
        );
    }
    #[test]
    fn older_backups_without_bypass_still_load() {
        let old = serde_json::json!({"before": direct(), "port": 7890});
        let backup: Backup = serde_json::from_value(old).unwrap();
        assert!(backup.extra.is_empty() && backup.exceptions.is_none());
        let text = serde_json::to_string(&backup).unwrap();
        assert!(!text.contains("extra") && !text.contains("exceptions"));
    }
    #[test]
    fn bypass_extends_and_restores_the_desktop_list() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        s.bypass = hosts(&["*.corp"]);
        let original = Exceptions::Kde(Some("localhost".into()));
        let b = Listed(
            Fake(RefCell::new(direct()), Default::default(), false),
            RefCell::new(original.clone()),
            false,
        );
        s.switch(&b, Mode::System, Some(7891)).unwrap();
        assert_eq!(
            *b.1.borrow(),
            Exceptions::Kde(Some("localhost,*.corp".into()))
        );
        assert!(b.read().unwrap().matches_with(7891, &s.bypass));
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(*b.1.borrow(), original);
        assert_eq!(b.read().unwrap(), direct());

        // An edit made while we owned the proxy is the user's and stays.
        s.switch(&b, Mode::System, Some(7891)).unwrap();
        let edited = Exceptions::Kde(Some("localhost,*.corp,*.lan".into()));
        b.1.replace(edited.clone());
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(*b.1.borrow(), edited);
    }
    #[test]
    fn bypass_write_failure_hands_the_proxy_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        s.bypass = hosts(&["*.corp"]);
        let original = Exceptions::Gnome("@as []".into());
        let b = Listed(
            Fake(RefCell::new(direct()), Default::default(), false),
            RefCell::new(original.clone()),
            true,
        );
        assert_eq!(
            s.switch(&b, Mode::System, Some(7891)),
            Err(crate::i18n::t().network.bypass_failed)
        );
        assert_eq!(s.mode, Mode::Local);
        assert_eq!(b.read().unwrap(), direct());
        assert_eq!(*b.1.borrow(), original);
    }
    #[test]
    fn changing_bypass_retakes_an_owned_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let b = Listed(
            Fake(RefCell::new(direct()), Default::default(), false),
            RefCell::new(Exceptions::Kde(None)),
            false,
        );
        s.change_bypass(&b, Some(7891), hosts(&["*.a"])).unwrap();
        assert_eq!(*b.1.borrow(), Exceptions::Kde(None));
        s.switch(&b, Mode::System, Some(7891)).unwrap();
        assert_eq!(*b.1.borrow(), Exceptions::Kde(Some("*.a".into())));
        s.change_bypass(&b, Some(7891), hosts(&["*.b"])).unwrap();
        assert_eq!(s.mode, Mode::System);
        assert_eq!(*b.1.borrow(), Exceptions::Kde(Some("*.b".into())));
        assert!(b.read().unwrap().matches_with(7891, &s.bypass));
        s.change_bypass(&b, Some(7891), vec![]).unwrap();
        assert_eq!(*b.1.borrow(), Exceptions::Kde(None));
        assert_eq!(b.read().unwrap(), Settings::local(7891));
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(b.read().unwrap(), direct());
    }
    #[test]
    fn windows_bypass_lives_in_the_owned_value() {
        let extra = hosts(&["*.corp", "10.*"]);
        let ours = Settings::local_with(7891, &extra);
        assert!(ours.matches_with(7891, &extra));
        if cfg!(windows) {
            assert_eq!(
                String::from_utf16(&ours.bypass).unwrap(),
                "localhost;127.*;[::1];*.corp;10.*;<local>"
            );
            assert!(!ours.matches_local(7891));
            let mut redundant = Settings::local(7891);
            redundant.bypass = "localhost;127.*;[::1];127.0.0.1;<local>"
                .encode_utf16()
                .collect();
            assert!(redundant.matches_local(7891));
            assert!(!redundant.matches_with(7891, &extra));
        } else {
            assert_eq!(ours, Settings::local(7891));
        }
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_service_backup_recovery() {
        // Read the system schema, but direct every write at the fake backend.
        assert!(macos::read().unwrap().services.is_some());
        let dir = tempfile::tempdir().unwrap();
        let before = Settings {
            flags: 1,
            server: vec![],
            bypass: vec![],
            services: Some(macos::Services::from([
                (
                    "wifi".into(),
                    serde_json::json!({"active":true,"HTTPProxy":"previous"}),
                ),
                (
                    "ethernet".into(),
                    serde_json::json!({"active":true,"HTTPSEnable":0}),
                ),
            ])),
        };
        let b = Fake(RefCell::new(before.clone()), Default::default(), false);
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut s = Session::new(dir.path());
        s.switch(&b, Mode::System, Some(port)).unwrap();
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(b.read().unwrap(), before);
        s.switch(&b, Mode::System, Some(port)).unwrap();
        b.0.borrow_mut()
            .services
            .as_mut()
            .unwrap()
            .get_mut("wifi")
            .unwrap()["HTTPProxy"] = serde_json::json!("external");
        let mut cold = Session::new(dir.path());
        assert_eq!(cold.recover_orphan(&b), Err(externally_changed()));
        let after = b.read().unwrap().services.unwrap();
        assert_eq!(after["wifi"]["HTTPProxy"], "external");
        assert_eq!(after["ethernet"], before.services.unwrap()["ethernet"]);
        assert!(!cold.pending());
    }

    #[test]
    fn write_counts_skip_noop_and_denied_authorization_rollbacks() {
        struct CountingBackend {
            state: RefCell<Settings>,
            writes: RefCell<usize>,
            fail_write: RefCell<Option<&'static str>>,
        }
        impl Backend for CountingBackend {
            fn read(&self) -> Result<Settings> {
                Ok(self.state.borrow().clone())
            }
            fn replace(&self, _old: &Settings, value: &Settings) -> Result<()> {
                *self.writes.borrow_mut() += 1;
                if let Some(err) = *self.fail_write.borrow() {
                    return Err(err);
                }
                self.state.replace(value.clone());
                Ok(())
            }
            fn tun(&self, _enable: bool) -> Result<()> {
                Ok(())
            }
            fn elevated(&self) -> bool {
                true
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let before = Settings {
            #[cfg(target_os = "macos")]
            services: Some(macos::Services::from([(
                "wifi".into(),
                serde_json::json!({"active":true,"HTTPEnable":0}),
            )])),
            #[cfg(target_os = "linux")]
            gnome: None,
            #[cfg(target_os = "linux")]
            kde: None,
            flags: 1,
            server: vec![],
            bypass: vec![],
        };
        let b = CountingBackend {
            state: RefCell::new(before.clone()),
            writes: RefCell::new(0),
            fail_write: RefCell::new(Some("denied")),
        };
        let mut s = Session::new(dir.path());

        // Denied write: exactly 1 replace attempt, 0 rollback writes, original kept.
        assert_eq!(s.switch(&b, Mode::System, Some(17891)), Err("denied"));
        assert_eq!(*b.writes.borrow(), 1);
        assert_eq!(s.mode, Mode::Local);
        assert!(!s.pending());
        assert_eq!(b.read().unwrap(), before);

        // Toggle on/off three times: exactly 1 write per transition (6 total).
        *b.fail_write.borrow_mut() = None;
        *b.writes.borrow_mut() = 0;
        for _ in 0..3 {
            s.switch(&b, Mode::System, Some(17891)).unwrap();
            s.switch(&b, Mode::Local, None).unwrap();
        }
        assert_eq!(*b.writes.borrow(), 6);
        assert_eq!(b.read().unwrap(), before);

        // No-op restore when external app already overwrote settings: 0 writes.
        s.switch(&b, Mode::System, Some(17891)).unwrap();
        *b.writes.borrow_mut() = 0;
        #[cfg(target_os = "macos")]
        let mut external = before.clone();
        #[cfg(not(target_os = "macos"))]
        let external;
        #[cfg(target_os = "macos")]
        {
            external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPEnable"] =
                serde_json::json!(1);
            external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPProxy"] =
                serde_json::json!("127.0.0.1");
            external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPPort"] =
                serde_json::json!(9999);
            external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPSEnable"] =
                serde_json::json!(1);
            external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPSProxy"] =
                serde_json::json!("127.0.0.1");
            external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPSPort"] =
                serde_json::json!(9999);
        }
        #[cfg(not(target_os = "macos"))]
        {
            external = Settings::local(9999);
        }
        b.state.replace(external.clone());
        assert_eq!(s.switch(&b, Mode::Local, None), Err(externally_changed()));
        assert_eq!(*b.writes.borrow(), 0);
        assert_eq!(b.read().unwrap(), external);
    }

    #[test]
    fn shutdown_requires_a_readable_backup_before_stopping_the_listener() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        assert_eq!(session.prepare_shutdown(None), Ok(None));
        session.mode = Mode::System;
        std::fs::write(session.path(), b"{").unwrap();
        assert_eq!(session.prepare_shutdown(None), Err(io()));
        assert_eq!(session.mode, Mode::System);
        assert_eq!(std::fs::read(session.path()).unwrap(), b"{");
    }
    #[test]
    fn failed_core_releases_only_a_session_owned_tunnel_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        let mut releases = 0;
        session.mode = Mode::Tun;
        for _ in 0..2 {
            assert_eq!(
                session.core_failed_with(false, None, || {
                    releases += 1;
                    Ok(())
                }),
                None
            );
            assert_eq!(session.mode, Mode::Local);
        }
        assert_eq!(releases, 1);

        // A dead desktop engine needs no controller RPC. Android's service
        // owns its own interface and failures must reach the status snapshot.
        session.mode = Mode::Tun;
        assert_eq!(
            session.core_failed_with(true, None, || Err("release")),
            Some("release")
        );
        assert_eq!(session.mode, Mode::Local);
        #[cfg(not(target_os = "android"))]
        {
            session.mode = Mode::Tun;
            assert_eq!(session.core_failed(false, None), None);
            assert_eq!(session.mode, Mode::Local);
        }
    }
    #[test]
    fn tun_only_shutdown_attempts_release_before_core_teardown() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        session.mode = Mode::Tun;
        // Without a controller the attempt must return a warning, not silently skip TUN.
        assert_eq!(
            session.prepare_shutdown(None),
            Ok(Some(crate::i18n::t().network.not_running))
        );
    }
    #[test]
    fn saved_modes_restore_then_release() {
        for mode in [Mode::Local, Mode::System, Mode::Tun, Mode::Both] {
            if mode.tun() && !tun_supported() {
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let mut session = Session::new(dir.path());
            let before = Settings {
                #[cfg(target_os = "macos")]
                services: None,
                #[cfg(target_os = "linux")]
                gnome: None,
                #[cfg(target_os = "linux")]
                kde: None,
                flags: 1,
                server: vec![],
                bypass: vec![],
            };
            let backend = Fake(RefCell::new(before.clone()), Default::default(), false);
            let prefs = crate::preferences::Preferences {
                startup_proxy: mode.system(),
                startup_tun: mode.tun(),
                ..Default::default()
            };
            let loaded: crate::preferences::Preferences =
                serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
            session
                .restore_mode(
                    &backend,
                    Some(17891),
                    Mode::Local
                        .with_system(loaded.startup_proxy)
                        .with_tun(loaded.startup_tun),
                )
                .unwrap();
            assert_eq!(session.mode, mode);
            session.switch(&backend, Mode::Local, None).unwrap();
            assert_eq!(backend.read().unwrap(), before);
            assert_eq!(
                backend.1.borrow().as_slice(),
                if mode.tun() { &[true, false][..] } else { &[] }
            );
        }
    }
    #[cfg(windows)]
    #[test]
    fn windows_editions_respect_live_peers_and_retire_orphans() {
        let root = tempfile::tempdir().unwrap();
        let installed = root.path().join("app.clashlite.desktop/core");
        let dev = root.path().join(crate::DEV_DIR);
        for (here, peer) in [(&installed, &dev), (&dev, &installed)] {
            std::fs::create_dir_all(peer).unwrap();
            let s = Session::new(here);
            let mut other = Session::new(peer);
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let b = Fake(RefCell::new(direct()), Default::default(), false);
            other.enable_proxy(&b, port).unwrap();
            s.recover_peer(&b, root.path(), |_| false).unwrap();
            assert!(other.path().exists());
            assert_eq!(b.read().unwrap(), Settings::local(port));
            drop(listener);
            Session::new(root.path())
                .recover_peer(&b, root.path(), |_| true)
                .unwrap();
            assert!(other.path().exists());
            s.recover_peer(&b, root.path(), |_| true).unwrap();
            assert_eq!(b.read().unwrap(), direct());
            assert!(!other.path().exists());

            other = Session::new(peer);
            other.enable_proxy(&b, port).unwrap();
            let external = Settings {
                flags: 5,
                ..direct()
            };
            b.write(&external).unwrap();
            s.recover_peer(&b, root.path(), |_| true).unwrap();
            assert_eq!(b.read().unwrap(), external);
            assert!(!other.path().exists());
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_lock_releases_after_owner_exits() {
        let root = tempfile::tempdir().unwrap();
        let owner = windows::proxy_lock(root.path()).unwrap();
        let contender = std::fs::File::open(root.path().join("app.clashlite.proxy.lock")).unwrap();
        assert!(matches!(
            contender.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(owner);
        contender.try_lock().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_shared_slot_blocks_nested_manual_takeover() {
        struct Shared<'a>(&'a Path, Fake);
        impl Backend for Shared<'_> {
            fn proxy_lock(&self) -> Result<Option<std::fs::File>> {
                windows::proxy_lock(self.0).map(Some)
            }
            fn read(&self) -> Result<Settings> {
                self.1.read()
            }
            fn replace(&self, old: &Settings, new: &Settings) -> Result<()> {
                self.1.replace(old, new)
            }
            fn elevated(&self) -> bool {
                false
            }
            fn tun(&self, _: bool) -> Result<()> {
                unreachable!()
            }
        }
        let root = tempfile::tempdir().unwrap();
        let peer = tempfile::tempdir().unwrap();
        let b = Shared(
            root.path(),
            Fake(RefCell::new(direct()), Default::default(), false),
        );
        let mut one = Session::new(root.path());
        let mut two = Session::new(peer.path());
        let first = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let second = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = first.local_addr().unwrap().port();
        let q = second.local_addr().unwrap().port();
        one.switch(&b, Mode::System, Some(p)).unwrap();
        assert!(two.switch(&b, Mode::System, Some(q)).is_err());
        assert!(!two.path().exists());
        assert_eq!(b.read().unwrap(), Settings::local(p));
        one.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(b.read().unwrap(), direct());
        let pac = Settings {
            flags: 5,
            ..direct()
        };
        b.1.write(&pac).unwrap();
        assert!(two.switch(&b, Mode::System, Some(q)).is_err());
        assert_eq!(b.read().unwrap(), pac);
    }

    #[cfg(windows)]
    #[test]
    fn windows_stale_proxy_is_not_reinstalled() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let old = Settings::local(listener.local_addr().unwrap().port());
        let b = Fake(RefCell::new(old.clone()), Default::default(), false);
        let port = if old == Settings::local(17890) {
            17891
        } else {
            17890
        };
        assert!(s.auto_proxy(&b, Some(port)).is_err());
        assert_eq!(b.read().unwrap(), old);
        drop(listener);
        // Without a snapshot, even a dead loopback proxy can belong to another client.
        assert!(s.auto_proxy(&b, Some(port)).is_err());
        assert_eq!(b.read().unwrap(), old);
        let mut pac = old.clone();
        pac.flags |= 4;
        assert!(pac.local_endpoint().is_none());
        let mut external = old.clone();
        external.bypass.clear();
        assert!(external.local_endpoint().is_none());
        // Simulate a legacy snapshot created by a build allowing nested proxies.
        s.enable_proxy(&b, port).unwrap();
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(b.read().unwrap().flags, 1);
        assert!(!s.pending());
    }

    #[test]
    fn automatic_proxy_preserves_existing_owners() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        for flags in [3, 5, 11, 13, 1, 9] {
            let before = Settings {
                #[cfg(target_os = "macos")]
                services: None,
                #[cfg(target_os = "linux")]
                gnome: None,
                #[cfg(target_os = "linux")]
                kde: None,
                flags,
                server: vec![65],
                bypass: vec![],
            };
            let b = Fake(RefCell::new(before.clone()), Default::default(), false);
            let result = session.auto_proxy(&b, Some(17890));
            if flags == 1 || flags == 9 {
                assert!(result.is_ok());
                assert_eq!(b.read().unwrap(), Settings::local(17890));
                session.switch(&b, Mode::Local, None).unwrap();
            } else {
                assert!(result.is_err());
            }
            assert_eq!(b.read().unwrap(), before);
            assert!(!session.path().exists());
        }
    }
    #[test]
    fn protected_failure_keeps_owned_proxy_until_explicit_release() {
        let dir = tempfile::tempdir().unwrap();
        let old = Settings {
            #[cfg(target_os = "macos")]
            services: None,
            #[cfg(target_os = "linux")]
            gnome: None,
            #[cfg(target_os = "linux")]
            kde: None,
            flags: 1,
            server: vec![],
            bypass: vec![],
        };
        let b = Fake(RefCell::new(old.clone()), Default::default(), true);
        let mut s = Session::new(dir.path());
        let addr = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap();
        s.switch(&b, Mode::System, Some(addr.port())).unwrap();
        assert!(s.core_failed(true, None).is_some());
        s.reserve_failed_port().unwrap();
        assert!(std::net::TcpListener::bind(addr).is_err());
        #[cfg(windows)]
        {
            let competing =
                socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
            competing.set_reuse_address(true).unwrap();
            assert!(competing.bind(&addr.into()).is_err());
        }
        assert!(
            std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(200))
                .is_err()
        );
        s.preparing_restart();
        let other = std::net::TcpListener::bind(addr).unwrap();
        assert!(s.reserve_failed_port().is_err());
        drop(other);
        s.reserve_failed_port().unwrap();
        assert_eq!(b.read().unwrap(), Settings::local(addr.port()));
        assert!(s.mode.system() && s.path().exists());
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(b.read().unwrap(), old);
    }
    #[test]
    fn failed_restart_retains_reused_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let other = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        let mut s = Session::new(dir.path());
        let b = Fake(RefCell::new(Settings::local(1)), Default::default(), true);
        s.switch(&b, Mode::System, Some(port)).unwrap();
        let backup = serde_json::from_slice(&std::fs::read(s.path()).unwrap()).unwrap();
        assert_eq!(
            s.restore_after_failure(&b, &backup),
            Err(externally_changed())
        );
        assert_eq!(b.read().unwrap(), Settings::local(port));
        assert_eq!(s.mode, Mode::Local);
        assert!(!s.pending());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn listener_reservation_rebinds_time_wait_without_stealing_live_port() {
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        drop(listener);
        drop(server);
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(client);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let plain =
            socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
        assert!(
            plain.bind(&addr.into()).is_err(),
            "setup must leave TIME_WAIT"
        );
        drop(plain);
        let probe = TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(120));
        assert!(
            matches!(probe, Err(ref e) if e.kind() == std::io::ErrorKind::ConnectionRefused),
            "TIME_WAIT must refuse a connection: {probe:?}"
        );
        let held = reserve_local_listener(addr.port()).expect("our TIME_WAIT port is reusable");
        assert!(
            TcpListener::bind(addr).is_err(),
            "reservation must block a live competing bind"
        );
        drop(held);
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn guard_retries_transient_errors_without_overwriting_a_new_session() {
        struct Transient(Fake, std::cell::Cell<bool>);
        impl Backend for Transient {
            fn read(&self) -> Result<Settings> {
                self.0.read()
            }
            fn replace(&self, old: &Settings, value: &Settings) -> Result<()> {
                if self.1.replace(false) {
                    return Err(io());
                }
                self.0.replace(old, value)
            }
            fn tun(&self, on: bool) -> Result<()> {
                self.0.tun(on)
            }
            fn elevated(&self) -> bool {
                true
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let mut guard = Session::new(dir.path());
        let b = Transient(
            Fake(RefCell::new(direct()), Default::default(), false),
            false.into(),
        );
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        Session::new(dir.path())
            .switch(&b, Mode::System, Some(port))
            .unwrap();
        let data = std::fs::read(guard.path()).unwrap();
        let backup = || serde_json::from_slice(&data).unwrap();
        std::fs::write(guard.path(), b"new snapshot").unwrap();
        guard.recover_guard(&b, &data, backup());
        assert_eq!(b.read().unwrap(), Settings::local(port));
        std::fs::write(guard.path(), &data).unwrap();
        b.1.set(true);
        guard.recover_guard(&b, &data, backup());
        assert_eq!(b.read().unwrap(), direct());
        assert!(!guard.pending());
    }

    #[test]
    fn system_restore_and_external_owner() {
        let dir = tempfile::tempdir().unwrap();
        let old = Settings {
            #[cfg(target_os = "macos")]
            services: None,
            #[cfg(target_os = "linux")]
            gnome: None,
            #[cfg(target_os = "linux")]
            kde: None,
            flags: 13,
            server: vec![65],
            bypass: vec![66],
        };
        let b = Fake(RefCell::new(old.clone()), Default::default(), true);
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut s = Session::new(dir.path());
        s.switch(&b, Mode::System, Some(port)).unwrap();
        assert_eq!(b.read().unwrap(), Settings::local(port));
        let mut cold = Session::new(dir.path());
        assert!(cold.pending());
        cold.recover_orphan(&b).unwrap();
        assert!(!cold.pending());
        cold.recover_orphan(&b).unwrap();
        assert_eq!(b.read().unwrap(), old);
        cold.switch(&b, Mode::System, Some(port)).unwrap();
        b.write(&Settings::local(8888)).unwrap();
        assert_eq!(
            cold.switch(&b, Mode::Local, None),
            Err(externally_changed())
        );
        assert_eq!(b.read().unwrap(), Settings::local(8888));
        assert!(!cold.pending());
    }
    #[test]
    fn startup_retires_foreign_or_reused_endpoint() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let previous_listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let ours = Settings::local(port);
        let old = Settings::local(previous_listener.local_addr().unwrap().port());
        for current in [
            old.clone(),
            Settings::local(9999),
            Settings {
                flags: 11,
                ..ours.clone()
            },
            Settings {
                bypass: vec![],
                ..ours.clone()
            },
        ] {
            let dir = tempfile::tempdir().unwrap();
            let b = Fake(RefCell::new(old.clone()), Default::default(), true);
            Session::new(dir.path()).enable_proxy(&b, port).unwrap();
            b.write(&current).unwrap();
            let mut cold = Session::new(dir.path());
            cold.recover_orphan(&b).unwrap();
            assert_eq!(b.read().unwrap(), current);
            assert!(!cold.pending());
        }
        // The settings are still ours and a listener answers on our old port.
        // That may be the old core; keep the backup instead of forgetting how
        // to restore the system proxy.
        let dir = tempfile::tempdir().unwrap();
        let b = Fake(RefCell::new(old.clone()), Default::default(), true);
        Session::new(dir.path()).enable_proxy(&b, port).unwrap();
        b.write(&ours).unwrap();
        let backup_path = Session::new(dir.path()).path();
        let saved = std::fs::read(&backup_path).unwrap();
        let mut cold = Session::new(dir.path());
        assert_eq!(
            cold.recover_orphan(&b),
            Err(crate::i18n::t().network.recovery_port_busy)
        );
        assert!(cold.pending());
        assert_eq!(std::fs::read(&backup_path).unwrap(), saved);
        drop(listener);
        cold.recover_orphan(&b).unwrap();
        assert_eq!(b.read().unwrap(), old);
        assert!(!cold.pending());
    }
    #[test]
    fn redundant_loopback_entry_does_not_strand_proxy() {
        for cold in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            // Keep the previous proxy live for both normal and orphan recovery.
            let previous = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let old = Settings::local(previous.local_addr().unwrap().port());
            let port = std::net::TcpListener::bind(("127.0.0.1", 0))
                .unwrap()
                .local_addr()
                .unwrap()
                .port();
            let b = Fake(RefCell::new(old.clone()), Default::default(), false);
            let mut s = Session::new(dir.path());
            s.switch(&b, Mode::System, Some(port)).unwrap();
            b.0.borrow_mut().bypass = "localhost;127.*;[::1];127.0.0.1;<local>"
                .encode_utf16()
                .collect();
            if cold {
                Session::new(dir.path()).recover_orphan(&b).unwrap();
            } else {
                s.switch(&b, Mode::Local, None).unwrap();
            }
            assert_eq!(b.read().unwrap(), old);
            assert!(!s.path().exists());
        }
    }
    #[test]
    fn preserve_new_bypass_or_proxy_and_refuse_self_backup() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let mut existing = Settings::local(7891);
        existing.bypass = "localhost;127.*;[::1];127.0.0.1;<local>"
            .encode_utf16()
            .collect();
        let b = Fake(RefCell::new(existing.clone()), Default::default(), false);
        assert!(s.enable_proxy(&b, 7891).is_err());
        assert!(!s.path().exists());
        for new_value in [
            Settings {
                bypass: "localhost;corp.example;<local>".encode_utf16().collect(),
                ..Settings::local(7892)
            },
            Settings {
                flags: 11,
                ..Settings::local(7892)
            },
            Settings::local(9000),
        ] {
            b.write(&existing).unwrap();
            s.enable_proxy(&b, 7892).unwrap();
            b.write(&new_value).unwrap();
            assert_eq!(s.switch(&b, Mode::Local, None), Err(externally_changed()));
            assert_eq!(b.read().unwrap(), new_value);
        }
    }

    #[test]
    fn invalid_snapshot_never_changes_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let mut cold = Session::new(dir.path());
        let current = Settings::local(7891);
        let b = Fake(RefCell::new(current.clone()), Default::default(), true);
        std::fs::write(cold.path(), b"{").unwrap();
        assert_eq!(cold.recover_orphan(&b), Err(io()));
        assert!(cold.pending());
        assert_eq!(b.read().unwrap(), current);
    }
    #[test]
    fn restart_leaves_new_external_proxy_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let b = Fake(
            RefCell::new(Settings::local(8888)),
            Default::default(),
            true,
        );
        s.switch(&b, Mode::System, Some(7891)).unwrap();
        s.switch(&b, Mode::Local, None).unwrap();
        b.write(&Settings::local(9000)).unwrap();
        assert_eq!(
            s.switch(&b, Mode::System, Some(7892)),
            Err(externally_changed())
        );
        assert_eq!(b.read().unwrap(), Settings::local(9000));
    }
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn limited_login_keeps_system_proxy_when_tun_needs_admin() {
        struct Limited(Fake);
        impl Backend for Limited {
            fn read(&self) -> Result<Settings> {
                self.0.read()
            }
            fn replace(&self, old: &Settings, value: &Settings) -> Result<()> {
                self.0.replace(old, value)
            }
            fn tun(&self, _: bool) -> Result<()> {
                panic!("must not start a driver without elevation")
            }
            fn elevated(&self) -> bool {
                false
            }
        }
        let old = Settings {
            #[cfg(target_os = "macos")]
            services: None,
            flags: 1,
            server: vec![],
            bypass: vec![],
        };
        let b = Limited(Fake(RefCell::new(old.clone()), Default::default(), false));
        for desired in [Mode::Tun, Mode::Both] {
            let dir = tempfile::tempdir().unwrap();
            let mut s = Session::new(dir.path());
            let error = s.restore_mode(&b, Some(17891), desired).unwrap_err();
            assert_eq!(
                error,
                if cfg!(any(target_os = "macos", target_os = "linux")) {
                    crate::i18n::t().network.tun_authorize
                } else {
                    crate::i18n::t().network.tun_admin
                }
            );
            assert_eq!(s.mode, desired.with_tun(false));
            if desired.system() {
                assert_eq!(b.read().unwrap(), Settings::local(17891));
            }
            s.switch(&b, Mode::Local, None).unwrap();
            assert_eq!(b.read().unwrap(), old);
            assert!(!s.path().exists());
        }
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "requires the built Windows desktop executable"]
    fn live_guard_launch_and_host_loss() {
        // Use a legacy backup. The temporary endpoint is never set as the Windows proxy.
        let dir = tempfile::tempdir().unwrap();
        let path = Session::new(dir.path()).path();
        let before = windows::read().unwrap();
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        assert!(!before.matches_local(port));
        let data = serde_json::json!({"before": before, "port": port});
        std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        let mut guard = Guard::start(dir.path()).unwrap();
        assert!(!guard.exited());
        drop(held);
        drop(guard); // Pipe EOF, as on host loss.
        assert!(!path.exists());
        assert!(windows::read().unwrap() == before);
    }

    #[cfg(windows)]
    #[test]
    fn external_proxy_changes_release_only_our_session() {
        for external in [
            Settings {
                flags: 1,
                ..Settings::local(7890)
            },
            Settings::local(9000),
            Settings::local_with(7890, &["other.example".into()]),
            Settings {
                flags: 7, // Another client enabled a PAC on the same endpoint.
                ..Settings::local(7890)
            },
            Settings {
                flags: 5,
                ..Settings::local(7890)
            },
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut s = Session::new(dir.path());
            let before = Settings {
                flags: 1,
                server: vec![],
                bypass: vec![],
            };
            let b = Fake(RefCell::new(before), Default::default(), false);
            s.switch(&b, Mode::Both, Some(7890)).unwrap();
            assert_eq!(s.reconcile_windows(&b, 7890), Ok(false));
            assert!(s.path().exists());
            b.0.replace(external.clone());
            assert_eq!(s.reconcile_windows(&b, 7890), Ok(true));
            assert_eq!(s.mode, Mode::Tun);
            assert!(!s.path().exists());
            assert_eq!(b.read().unwrap(), external);
            s.switch(&b, Mode::Local, None).unwrap();
            assert_eq!(b.read().unwrap(), external);
        }
    }
    #[cfg(windows)]
    #[test]
    fn independent_network_controls() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let old = Settings {
            flags: 13,
            server: vec![65],
            bypass: vec![66],
        };
        let b = Fake(RefCell::new(old.clone()), Default::default(), false);
        for mode in [
            Mode::System,
            Mode::Both,
            Mode::Tun,
            Mode::Both,
            Mode::System,
            Mode::Both,
            Mode::Local,
        ] {
            s.switch(&b, mode, Some(7891)).unwrap();
            assert_eq!(s.mode, mode);
            assert_eq!(
                b.read().unwrap(),
                if mode.system() {
                    Settings::local(7891)
                } else {
                    old.clone()
                }
            );
        }
        assert_eq!(*b.1.borrow(), [true, false, true, false]);
        let fail = Fake(RefCell::new(old.clone()), Default::default(), true);
        assert!(s.switch(&fail, Mode::Both, Some(7891)).is_err());
        assert_eq!(s.mode, Mode::Local);
        assert_eq!(fail.read().unwrap(), old);
        s.switch(&fail, Mode::System, Some(7891)).unwrap();
        assert!(s.switch(&fail, Mode::Both, Some(7891)).is_err());
        assert_eq!(s.mode, Mode::System);
        s.switch(&fail, Mode::Local, None).unwrap();
    }
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn tun_failure_disables_driver() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let b = Fake(
            RefCell::new(Settings::local(8888)),
            Default::default(),
            true,
        );
        assert!(s.switch(&b, Mode::Tun, None).is_err());
        assert_eq!(s.mode, Mode::Local);
        assert_eq!(*b.1.borrow(), [true, false]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_reconcile_relinquishes_only_when_all_services_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let before = Settings {
            flags: 1,
            server: vec![],
            bypass: vec![],
            services: Some(std::collections::BTreeMap::from([
                ("wifi".into(), serde_json::json!({"active": true})),
                ("wired".into(), serde_json::json!({"active": true})),
            ])),
        };
        let b = Fake(RefCell::new(before.clone()), Default::default(), false);
        s.switch(&b, Mode::System, Some(7891)).unwrap();
        assert_eq!(s.reconcile_macos(&b, 7891), Ok(false));
        assert!(s.mode.system());

        // Transient empty snapshot (e.g. sleep/wake) must not drop ownership.
        let taken = b.read().unwrap();
        b.write(&Settings {
            flags: 1,
            server: vec![],
            bypass: vec![],
            services: Some(Default::default()),
        })
        .unwrap();
        assert_eq!(s.reconcile_macos(&b, 7891), Ok(false));
        assert!(s.mode.system());

        // Partial change: one service still points at us -> keep ownership.
        let mut partial = taken;
        partial.services.as_mut().unwrap().insert(
            "wifi".into(),
            serde_json::json!({"active": true, "HTTPEnable": 0, "HTTPSEnable": 0}),
        );
        b.write(&partial).unwrap();
        assert_eq!(s.reconcile_macos(&b, 7891), Ok(false));
        assert!(s.mode.system());

        // Both services moved away -> relinquish without overwriting external state.
        let external = Settings {
            flags: 3,
            server: vec![],
            bypass: vec![],
            services: Some(std::collections::BTreeMap::from([
                (
                    "wifi".into(),
                    serde_json::json!({"active": true, "HTTPEnable": 1, "HTTPProxy": "127.0.0.1", "HTTPPort": 9999}),
                ),
                ("wired".into(), serde_json::json!({"active": true})),
            ])),
        };
        b.write(&external).unwrap();
        assert_eq!(s.reconcile_macos(&b, 7891), Ok(true));
        assert!(!s.mode.system());
        assert!(!s.pending());
        assert_eq!(b.read().unwrap(), external);
    }
}
