use std::{
    ffi::c_int,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
};

// POSIX `kill(2)`. `pid_t` is `c_int` on every Unix target this app supports.
unsafe extern "C" {
    fn kill(pid: c_int, sig: c_int) -> c_int;
}

const SIGKILL: c_int = 9;

/// Send `sig` to the private process group led by `pgid`.
///
/// Returns `false` for an invalid id or a group that no longer exists.
fn signal_group(pgid: c_int, sig: c_int) -> bool {
    if pgid <= 0 {
        return false;
    }
    // SAFETY: `kill` takes only scalar arguments and reports errors as -1 with
    // errno, so the call cannot cause undefined behaviour. `pgid` is the
    // positive pid of the child spawned with `process_group(0)`; negating it
    // addresses only that child's dedicated group. The supervisor's own group
    // (host and panel) is a different one and is never signalled.
    unsafe { kill(-pgid, sig) == 0 }
}

/// Holds the kernel's private process group and terminates all of it on drop.
///
/// The shared `Drop for Process` in `platform/mod.rs` stops and reaps the direct
/// child first; this guard runs next and stops any descendants that outlived
/// the group leader.
struct ProcessGroup {
    pgid: c_int,
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        let _ = signal_group(self.pgid, SIGKILL);
    }
}

/// Linux drops the parent-death signal when it executes a file with capabilities.
/// This plain shell keeps one and stops the core's group if this process dies.
#[cfg(target_os = "linux")]
struct Watchdog {
    shell: Child,
    pgid: c_int,
}

#[cfg(target_os = "linux")]
impl Drop for Watchdog {
    fn drop(&mut self) {
        // SIGKILL skips the shell's trap, so stopping it never signals the core.
        let _ = signal_group(self.pgid, SIGKILL);
        let _ = self.shell.wait();
    }
}

pub struct Process {
    pub child: Child,
    #[cfg(target_os = "macos")]
    pub(super) session: Option<std::sync::Mutex<super::macos_tun::EmbeddedSession>>,
    #[cfg(target_os = "macos")]
    pub(super) privileged: bool,
    _group: ProcessGroup,
    #[cfg(target_os = "linux")]
    _watchdog: Option<Watchdog>,
}
pub fn executable(path: &Path) -> Result<(), &'static str> {
    if path.is_absolute()
        && path.is_file()
        && path
            .metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    {
        Ok(())
    } else {
        Err(crate::i18n::t().platform.unix_exe)
    }
}
impl Process {
    #[cfg(target_os = "macos")]
    pub(crate) fn privileged(&self) -> bool {
        self.privileged
    }

    pub fn spawn(cmd: &mut Command) -> Result<Self, &'static str> {
        Self::spawn_with_input(cmd, Stdio::null())
    }
    pub(super) fn spawn_with_input(cmd: &mut Command, input: Stdio) -> Result<Self, &'static str> {
        let fail = crate::i18n::t().platform.unix_start;
        #[cfg(target_os = "linux")]
        {
            let parent = std::process::id();
            // SAFETY: only async-signal-safe, allocation-free syscalls in the child.
            // Verify the parent after arming the death signal to close the fork race.
            unsafe {
                cmd.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::getppid() as u32 != parent {
                        return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                    }
                    Ok(())
                });
            }
        }
        let child = cmd
            .process_group(0)
            .stdin(input)
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| fail)?;
        // `process_group(0)` makes the child pid its group id; std itself
        // represents pgid as i32, so this conversion cannot truncate.
        let pgid = c_int::try_from(child.id()).map_err(|_| fail)?;
        Ok(Self {
            child,
            _group: ProcessGroup { pgid },
            #[cfg(target_os = "macos")]
            session: None,
            #[cfg(target_os = "linux")]
            _watchdog: None,
            #[cfg(target_os = "macos")]
            privileged: false,
        })
    }

    /// Starts a core that carries file capabilities, together with its watchdog.
    #[cfg(target_os = "linux")]
    pub fn spawn_capable(cmd: &mut Command) -> Result<Self, &'static str> {
        let fail = crate::i18n::t().platform.unix_start;
        let mut process = Self::spawn(cmd)?;
        let parent = std::process::id();
        let mut watch = Command::new("/bin/sh");
        watch
            .args([
                "-c",
                "trap 'kill -s KILL -- -\"$1\" 2>/dev/null; exit 0' TERM; echo; exec >&-; while :; do sleep 3600 & wait $!; done",
                "watchdog",
            ])
            .arg(process._group.pgid.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0);
        // SAFETY: only async-signal-safe, allocation-free syscalls in the child.
        unsafe {
            watch.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        let mut shell = watch.spawn().map_err(|_| fail)?;
        let pgid = c_int::try_from(shell.id()).map_err(|_| fail)?;
        let ready = shell.stdout.take();
        process._watchdog = Some(Watchdog { shell, pgid });
        // A SIGTERM that arrives before the trap is installed would kill only the shell.
        let mut byte = [0];
        match ready.map(|mut out| std::io::Read::read(&mut out, &mut byte)) {
            Some(Ok(1)) => Ok(process),
            _ => Err(fail),
        }
    }
}

pub fn primary(
    dir: &Path,
    silent: bool,
    wake: impl Fn() + Send + 'static,
) -> std::io::Result<bool> {
    use std::{
        fs::{File, TryLockError},
        os::unix::net::UnixDatagram,
        time::Duration,
    };
    let lock = File::create(dir.join("instance.lock"))?;
    let path = dir.join("activate.sock");
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            if !silent {
                let socket = UnixDatagram::unbound()?;
                for _ in 0..20 {
                    if socket.send_to(&[1], &path).is_ok() {
                        return Ok(false);
                    }
                    std::thread::sleep(Duration::from_millis(25))
                }
                socket.send_to(&[1], path)?;
            }
            return Ok(false);
        }
        Err(TryLockError::Error(e)) => return Err(e),
    }
    if path.exists() {
        std::fs::remove_file(&path)?
    }
    let socket = UnixDatagram::bind(path)?;
    std::thread::spawn(move || {
        let _lock = lock;
        while socket.recv(&mut [0]).is_ok() {
            wake()
        }
    });
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const DEADLINE: Duration = Duration::from_secs(2);
    const TICK: Duration = Duration::from_millis(10);

    /// Poll a probe until it yields a value or the deadline expires.
    fn poll<T>(mut probe: impl FnMut() -> Option<T>) -> Option<T> {
        let start = Instant::now();
        loop {
            if let Some(value) = probe() {
                return Some(value);
            }
            if start.elapsed() >= DEADLINE {
                return None;
            }
            std::thread::sleep(TICK);
        }
    }

    fn alive(pid: c_int) -> bool {
        if pid <= 0 {
            return false;
        }
        // SAFETY: `kill` takes only scalar arguments and reports failure as
        // -1/errno, so a zero-signal cannot cause undefined behaviour.
        unsafe { kill(pid, 0) == 0 }
    }

    /// Members of a process group that have not exited yet.
    #[cfg(target_os = "linux")]
    fn running_in_group(pgid: c_int) -> usize {
        std::fs::read_dir("/proc")
            .unwrap()
            .filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("stat")).ok())
            .filter(|stat| {
                // Fields after the parenthesised command name: state, ppid, pgrp.
                let mut rest = stat
                    .rsplit_once(')')
                    .map_or("", |(_, r)| r)
                    .split_whitespace();
                let state = rest.next();
                let group = rest.nth(1).and_then(|g| g.parse::<c_int>().ok());
                group == Some(pgid) && state != Some("Z")
            })
            .count()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn watchdog_stops_core_group_when_spawning_thread_dies() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // The grandchild has no death signal of its own, like a core with file
            // capabilities; only the watchdog can stop it.
            let process =
                Process::spawn_capable(Command::new("/bin/sh").args(["-c", "sleep 30; :"]))
                    .unwrap();
            tx.send(process._group.pgid).unwrap();
            std::mem::forget(process);
        })
        .join()
        .unwrap();
        let pgid = rx.recv().unwrap();
        assert!(poll(|| (running_in_group(pgid) == 0).then_some(())).is_some());
    }

    #[test]
    fn drop_reaps_entire_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("descendant.pid");
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30 & echo $! > \"$1\"; wait", "sh"])
            .arg(&marker)
            .stdout(Stdio::null());
        let process = Process::spawn(&mut cmd).unwrap();
        let pgid = c_int::try_from(process.child.id()).unwrap();
        // `process_group(0)` makes the child pid the group id, so this can only
        // observe the child's private group, never the supervisor's own one.
        assert!(signal_group(pgid, 0), "child must lead a private group");

        // Do not drop until a real descendant is known to be alive.
        let descendant: c_int = poll(|| {
            let pid = std::fs::read_to_string(&marker)
                .ok()?
                .trim()
                .parse::<c_int>()
                .ok()?;
            alive(pid).then_some(pid)
        })
        .expect("descendant must start before Process::drop");

        drop(process);

        assert!(
            poll(|| (!signal_group(pgid, 0) && !alive(descendant)).then_some(())).is_some(),
            "descendant {descendant} outlived Process::drop; group {pgid} still exists"
        );
    }
}
