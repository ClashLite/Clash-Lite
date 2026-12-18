use crate::core::Core;
use serde::{Deserialize, Serialize};
use std::path::Path;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use macos::listens;
#[cfg(windows)]
mod windows;
type Result<T> = std::result::Result<T, &'static str>;

/// Effective system proxy status, kept separate from Clash Lite's takeover mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemProxy {
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub managed_by_us: bool,
    #[serde(default)]
    pub endpoints: Vec<String>,
    #[serde(default)]
    pub automatic: bool,
    #[serde(default)]
    pub incomplete: bool,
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
    flags: u32,
    server: Vec<u16>,
    bypass: Vec<u16>,
    #[cfg(target_os = "macos")]
    #[serde(default)]
    services: Option<macos::Services>,
}
impl Settings {
    fn owns_any(&self, backup: &Backup) -> bool {
        #[cfg(target_os = "macos")]
        if let (Some(before), Some(now)) = (&backup.before.services, &self.services) {
            return macos::restore(before, now, backup.port).0 != *now;
        }
        self.matches_local(backup.port)
    }

    // Some clients append an explicit IPv4 loopback before <local>.
    // It is already covered by 127.*. Accept only this exact redundant entry.
    fn matches_local(&self, port: u16) -> bool {
        let expected = Self::local(port);
        self.flags == expected.flags
            && self.server == expected.server
            && (self.bypass == expected.bypass
                || self
                    .bypass
                    .iter()
                    .copied()
                    .eq("localhost;127.*;[::1];127.0.0.1;<local>".encode_utf16()))
    }
    fn local(port: u16) -> Self {
        Self {
            #[cfg(target_os = "macos")]
            services: None,
            flags: 3, // PROXY_TYPE_DIRECT | PROXY_TYPE_PROXY
            server: format!("127.0.0.1:{port}").encode_utf16().collect(),
            bypass: "localhost;127.*;[::1];<local>".encode_utf16().collect(),
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Backup {
    before: Settings,
    port: u16,
}
trait Backend {
    fn read(&self) -> Result<Settings>;
    fn replace(&self, old: &Settings, value: &Settings) -> Result<()>;
    fn tun(&self, enable: bool) -> Result<()>;
    fn elevated(&self) -> bool;
}
impl Backend for Option<&Core> {
    fn read(&self) -> Result<Settings> {
        #[cfg(windows)]
        return windows::read();
        #[cfg(target_os = "macos")]
        return macos::read();
        #[cfg(target_os = "linux")]
        return linux::read();
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        Err("系统代理暂不支持当前平台。")
    }
    fn replace(&self, _old: &Settings, value: &Settings) -> Result<()> {
        #[cfg(windows)]
        return windows::write(value);
        #[cfg(target_os = "macos")]
        return macos::write(_old, value);
        #[cfg(target_os = "linux")]
        return linux::write(value);
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = value;
            Err("系统代理暂不支持当前平台。")
        }
    }
    fn tun(&self, enable: bool) -> Result<()> {
        self.ok_or("代理服务未运行。")?.controller.set_tun(enable)
    }
    fn elevated(&self) -> bool {
        #[cfg(windows)]
        return windows::elevated();
        #[cfg(not(windows))]
        false
    }
}
const IO: &str = "无法读写系统代理备份，请检查数据目录。";
const CHANGED: &str = "系统代理已被其他程序修改，已保留外部设置。";
const RETRY: &str = "系统代理恢复失败，请重试或检查系统代理设置。";
pub struct Session<'a> {
    pub mode: Mode,
    dir: &'a Path,
    released: Option<Settings>,
    #[cfg(all(windows, not(test)))]
    guard: Option<Guard>,
}
impl<'a> Session<'a> {
    pub fn new(dir: &'a Path) -> Self {
        Self {
            mode: Mode::Local,
            dir,
            released: None,
            #[cfg(all(windows, not(test)))]
            guard: None,
        }
    }
    fn path(&self) -> std::path::PathBuf {
        self.dir.join("proxy-restore.json")
    }
    pub fn pending(&self) -> bool {
        !self.mode.system() && self.path().try_exists().unwrap_or(true)
    }
    /// Read the proxy currently in effect without changing our takeover mode.
    /// The port is only treated as ours when it belongs to the running core.
    pub fn system_proxy(&self, core: Option<&Core>) -> Option<SystemProxy> {
        #[cfg(target_os = "macos")]
        {
            let listener = core
                .filter(|_| self.mode.system())
                .and_then(Core::proxy_listener);
            macos::system(listener)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = core;
            None
        }
    }
    // Only the single-instance host runs this, before starting any core.
    pub fn recover_startup(&mut self) -> Result<()> {
        for _ in 0..2 {
            match self.recover_orphan(&None) {
                Ok(()) => return Ok(()),
                Err(CHANGED) => return Err(CHANGED),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(150)),
            }
        }
        self.recover_orphan(&None)
    }
    fn recover_orphan(&mut self, b: &impl Backend) -> Result<()> {
        use std::{
            fs,
            io::ErrorKind,
            net::{Ipv4Addr, TcpListener},
        };
        let path = self.path();
        let data = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(IO),
        };
        let backup: Backup = serde_json::from_slice(&data).map_err(|_| IO)?;
        if backup.port == 0
            || backup.before.flags & !15 != 0
            || backup.before.server.contains(&0)
            || backup.before.bypass.contains(&0)
        {
            return Err(IO);
        }
        // Keep the endpoint reserved through the final WinINet read and write.
        // Even an identical proxy tuple may now belong to a different client.
        let reservation = if b.read()?.owns_any(&backup) {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, backup.port)) {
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
                    None
                }
                Err(_) => return Err("无法确认原代理端口状态，已保留当前设置。"),
            }
        } else {
            None
        };
        // The previous guard may have completed while we were checking.
        match fs::read(&path) {
            Ok(current) if current == data => (),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            _ => return Err(IO),
        }
        if reservation.is_none() {
            // Retire the stale snapshot so a later restart cannot revert a new owner.
            return fs::remove_file(path).map_err(|_| IO);
        }
        let result = self.restore_snapshot(b, backup);
        self.released = None;
        result
    }
    fn restore(&mut self, b: &impl Backend) -> Result<()> {
        let backup: Backup =
            serde_json::from_slice(&std::fs::read(self.path()).map_err(|_| IO)?).map_err(|_| IO)?;
        self.restore_snapshot(b, backup)
    }
    fn restore_snapshot(&mut self, b: &impl Backend, backup: Backup) -> Result<()> {
        let path = self.path();
        let current = b.read()?;
        #[cfg(target_os = "macos")]
        let changed =
            if let (Some(before), Some(now)) = (&backup.before.services, &current.services) {
                let (rows, changed) = macos::restore(before, now, backup.port);
                if rows != *now {
                    let mut target = current.clone();
                    target.flags = if macos::occupied(&rows) { 3 } else { 1 };
                    target.services = Some(rows);
                    b.replace(&current, &target).map_err(|_| RETRY)?;
                    if b.read()?.services != target.services {
                        return Err(RETRY);
                    }
                }
                changed
            } else {
                Self::restore_single(b, &current, &backup)?
            };
        #[cfg(not(target_os = "macos"))]
        let changed = Self::restore_single(b, &current, &backup)?;
        self.released = Some(backup.before);
        self.mode = self.mode.with_system(false);
        std::fs::remove_file(path).map_err(|_| IO)?;
        #[cfg(all(windows, not(test)))]
        drop(self.guard.take());
        if changed {
            return Err(CHANGED);
        }
        Ok(())
    }
    fn restore_single(b: &impl Backend, current: &Settings, backup: &Backup) -> Result<bool> {
        let ours = current.matches_local(backup.port);
        let changed = !ours && current != &backup.before;
        if ours {
            b.replace(current, &backup.before).map_err(|_| RETRY)?;
            if b.read()? != backup.before {
                return Err(RETRY);
            }
        }
        Ok(changed)
    }
    fn enable_proxy(&mut self, b: &impl Backend, port: u16) -> Result<()> {
        let before = b.read()?;
        if let Some(expected) = self.released.take()
            && before != expected
        {
            return Err(CHANGED);
        }
        let ours = Settings::local(port);
        #[cfg(target_os = "macos")]
        let ours = if let Some(rows) = &before.services {
            Settings {
                services: Some(macos::enable(rows, port)?),
                flags: 3,
                ..before.clone()
            }
        } else {
            ours
        };
        if before.flags & 2 != 0 && before.server == ours.server {
            return Err("该代理地址已被设置，请先检查系统代理。");
        }
        let backup = Backup { before, port };
        let mut file = tempfile::NamedTempFile::new_in(self.dir).map_err(|_| IO)?;
        serde_json::to_writer(&mut file, &backup).map_err(|_| IO)?;
        file.as_file().sync_all().map_err(|_| IO)?;
        file.persist_noclobber(self.path()).map_err(|_| IO)?;
        #[cfg(all(windows, not(test)))]
        let guard = match Guard::start(self.dir) {
            Ok(g) => g,
            Err(_) => {
                let _ = std::fs::remove_file(self.path());
                return Err("无法启动系统代理恢复进程，未接管网络。");
            }
        };
        if b.read()? != backup.before {
            let _ = std::fs::remove_file(self.path());
            return Err(CHANGED);
        }
        #[cfg(all(windows, not(test)))]
        {
            self.guard = Some(guard);
        }
        self.mode = self.mode.with_system(true);
        if let Err(error) = b.replace(&backup.before, &ours) {
            self.restore(b)?;
            return Err(error);
        }
        if !b.read().is_ok_and(|s| s == ours || s.matches_local(port)) {
            self.restore(b)?;
            return Err("系统代理设置未生效。");
        }
        Ok(())
    }
    fn switch(&mut self, b: &impl Backend, next: Mode, port: Option<u16>) -> Result<()> {
        if next == self.mode {
            return Ok(());
        }
        let start_tun = next.tun() && !self.mode.tun();
        let start_proxy = next.system() && !self.mode.system();
        if (start_proxy || start_tun) && self.pending() {
            return Err("系统代理备份尚未处理，已暂停网络接管。");
        }
        if start_tun && (!cfg!(windows) || !b.elevated()) {
            return Err("TUN 需要以管理员身份运行 Windows 版 Clash Lite。");
        }
        if start_proxy && port.is_none() {
            return Err("请先在设置中指定混合端口。");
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
        if before.flags & (2 | 4) != 0 {
            return Err("已有系统代理或 PAC，已保留原设置。");
        }
        // Recheck ownership in enable_proxy before writing.
        self.released = Some(before);
        self.switch(b, Mode::System, port)
    }
    pub fn startup(&mut self, core: &Core, desired: Mode) -> Result<()> {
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
        self.resume(core, next)
    }
    pub fn resume(&mut self, core: Option<&Core>, next: Mode) -> Result<()> {
        if next != Mode::Local && core.is_none() {
            return Err("请先启动代理服务。");
        }
        self.switch(&core, next, core.and_then(|c| c.http_port))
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
        if !self.mode.system() {
            return Ok(None);
        }
        match self.release(core) {
            Err(e) if self.mode.system() => Err(e),
            result => Ok(result.err()),
        }
    }
    #[cfg(all(windows, not(test)))]
    pub fn guard_failed(&mut self) -> bool {
        self.mode.system()
            && self
                .guard
                .as_mut()
                .is_none_or(|g| !matches!(g.0.try_wait(), Ok(None)))
    }
    pub fn stopped(&mut self) {
        #[cfg(all(windows, not(test)))]
        drop(self.guard.take());
        self.mode = Mode::Local;
    }
}

// The private pipe closes even on TerminateProcess. The helper has no window,
// network listener or polling timer, and only exists during system proxy use.
#[cfg(all(windows, not(test)))]
struct Guard(std::process::Child);

#[cfg(all(windows, not(test)))]
impl Guard {
    fn start(dir: &Path) -> std::io::Result<Self> {
        use std::{
            io::Read,
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg("--proxy-guard");
        if dir.ends_with(crate::DEV_DIR) {
            cmd.arg("--dev-host");
        }
        let mut guard = Self(
            cmd.creation_flags(0x08000000)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let mut out = guard.0.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut ack = [0];
            if out.read_exact(&mut ack).is_ok() && ack == [1] {
                let _ = tx.send(());
            }
        });
        if rx.recv_timeout(std::time::Duration::from_secs(5)).is_err() {
            let _ = guard.0.kill();
            return Err(std::io::Error::other("guard failed to start"));
        }
        Ok(guard)
    }
}
#[cfg(all(windows, not(test)))]
impl Drop for Guard {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}
#[cfg(windows)]
pub fn guard_main(dir: &Path) {
    use std::io::{Read, Write};
    let mut s = Session::new(dir);
    let Ok(data) = std::fs::read(s.path()) else {
        return;
    };
    let Ok(backup) = serde_json::from_slice::<Backup>(&data) else {
        return;
    };
    if windows::read().as_ref() != Ok(&backup.before) {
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
        let _ = s.restore_snapshot(&None, backup);
    }
}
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
        assert_eq!(cold.recover_orphan(&b), Err(CHANGED));
        let after = b.read().unwrap().services.unwrap();
        assert_eq!(after["wifi"]["HTTPProxy"], "external");
        assert_eq!(after["ethernet"], before.services.unwrap()["ethernet"]);
        assert!(!cold.pending());
    }

    #[test]
    fn shutdown_requires_a_readable_backup_before_stopping_the_listener() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        assert_eq!(session.prepare_shutdown(None), Ok(None));
        session.mode = Mode::System;
        std::fs::write(session.path(), b"{").unwrap();
        assert_eq!(session.prepare_shutdown(None), Err(IO));
        assert_eq!(session.mode, Mode::System);
        assert_eq!(std::fs::read(session.path()).unwrap(), b"{");
    }
    #[test]
    fn saved_modes_restore_then_release() {
        for mode in [Mode::Local, Mode::System, Mode::Tun, Mode::Both] {
            if mode.tun() && !cfg!(windows) {
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let mut session = Session::new(dir.path());
            let before = Settings {
                #[cfg(target_os = "macos")]
                services: None,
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
    #[test]
    fn automatic_proxy_preserves_existing_owners() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        for flags in [3, 5, 11, 13, 1, 9] {
            let before = Settings {
                #[cfg(target_os = "macos")]
                services: None,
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
    fn system_restore_and_external_owner() {
        let dir = tempfile::tempdir().unwrap();
        let old = Settings {
            #[cfg(target_os = "macos")]
            services: None,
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
        assert_eq!(cold.switch(&b, Mode::Local, None), Err(CHANGED));
        assert_eq!(b.read().unwrap(), Settings::local(8888));
        assert!(!cold.pending());
    }
    #[test]
    fn startup_retires_foreign_or_reused_endpoint() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let ours = Settings::local(port);
        let old = Settings::local(8888);
        for current in [
            ours.clone(),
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
    }
    #[test]
    fn redundant_loopback_entry_does_not_strand_proxy() {
        for cold in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let old = Settings::local(7890);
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
            assert_eq!(s.switch(&b, Mode::Local, None), Err(CHANGED));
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
        assert_eq!(cold.recover_orphan(&b), Err(IO));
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
        assert_eq!(s.switch(&b, Mode::System, Some(7892)), Err(CHANGED));
        assert_eq!(b.read().unwrap(), Settings::local(9000));
    }
    #[cfg(windows)]
    #[test]
    fn independent_network_controls() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let old = Settings::local(8888);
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
    #[cfg(windows)]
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
}
