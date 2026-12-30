use std::{
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
};
use windows_sys::Win32::System::JobObjects::*;

use ::windows::Win32::{Foundation::CloseHandle, System::Diagnostics::ToolHelp::*};
fn decode(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())])
}
pub fn processes() -> Vec<(u32, u32, String)> {
    let mut processes = Vec::new();
    // SAFETY: The snapshot is owned here, the entry has the required size, and the handle is closed after iteration.
    unsafe {
        if let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut result = Process32FirstW(snapshot, &mut entry);
            while result.is_ok() {
                let name = decode(&entry.szExeFile);
                if name.to_lowercase().ends_with(".exe") {
                    processes.push((entry.th32ProcessID, entry.th32ParentProcessID, name))
                }
                result = Process32NextW(snapshot, &mut entry);
            }
            let _ = CloseHandle(snapshot);
        }
    }
    processes
}
pub fn executable(path: &Path) -> Result<(), &'static str> {
    if path.is_absolute()
        && path.is_file()
        && path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
    {
        Ok(())
    } else {
        Err(crate::i18n::t().platform.windows_exe)
    }
}
pub struct Process {
    pub child: Child,
    _job: OwnedHandle,
}
impl Process {
    /// Only for the long-lived forwarding process. Leave the panel, tray,
    /// validation process, affinity, priority and system power plan alone.
    pub fn prefer_throughput(&self) {
        use windows_sys::Win32::System::Threading::*;

        let handle = self.child.as_raw_handle();
        let Some(mut policy) = self.power_policy() else {
            return;
        };
        // Respect an explicit execution-speed policy inherited from the OS.
        if policy.ControlMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0 {
            return;
        }
        policy.ControlMask |= PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
        policy.StateMask &= !PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
        // Best effort. An unsupported or denied QoS request must never
        // interrupt startup or cause a retry of the proxy process.
        unsafe {
            SetProcessInformation(
                handle,
                ProcessPowerThrottling,
                std::ptr::from_ref(&policy).cast(),
                size_of_val(&policy) as u32,
            );
        }
    }

    fn power_policy(
        &self,
    ) -> Option<windows_sys::Win32::System::Threading::PROCESS_POWER_THROTTLING_STATE> {
        use windows_sys::Win32::System::Threading::*;
        let mut policy = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: 0,
            StateMask: 0,
        };
        let ok = unsafe {
            GetProcessInformation(
                self.child.as_raw_handle(),
                ProcessPowerThrottling,
                std::ptr::from_mut(&mut policy).cast(),
                size_of_val(&policy) as u32,
            )
        };
        (ok != 0).then_some(policy)
    }

    #[cfg(test)]
    pub fn assert_throughput_policy(&self) {
        use windows_sys::Win32::System::Threading::PROCESS_POWER_THROTTLING_EXECUTION_SPEED as SPEED;
        let policy = self.power_policy().unwrap();
        assert_ne!(policy.ControlMask & SPEED, 0);
        assert_eq!(policy.StateMask & SPEED, 0);
    }

    pub fn spawn(cmd: &mut Command) -> Result<Self, &'static str> {
        let fail = crate::i18n::t().platform.windows_start;
        // The job handle is private to this supervisor. Closing it also covers forced app exit.
        let job = unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return Err(fail);
            }
            let job = OwnedHandle::from_raw_handle(h);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                size_of_val(&info) as u32,
            ) == 0
            {
                return Err(fail);
            }
            job
        };
        let child = cmd
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| super::spawn_error(err, fail))?;
        let p = Self { child, _job: job };
        if unsafe { AssignProcessToJobObject(p._job.as_raw_handle(), p.child.as_raw_handle()) } == 0
        {
            return Err(fail);
        }
        Ok(p)
    }
}

/// A per-session auto-reset event doubles as the single-instance marker.
pub fn primary(
    dir: &Path,
    silent: bool,
    wake: impl Fn() + Send + 'static,
) -> std::io::Result<bool> {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
    };
    let name: Vec<_> = if dir.ends_with(crate::DEV_DIR) {
        "Local\\app.clashlite.nsh.dev\0"
    } else {
        "Local\\app.clashlite.desktop\0"
    }
    .encode_utf16()
    .collect();
    // CreateEventW returns a new handle both for creation and for opening an existing event.
    let (event, exists) = unsafe {
        let h = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
        if h.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        (OwnedHandle::from_raw_handle(h), exists)
    };
    if exists {
        if !silent && unsafe { SetEvent(event.as_raw_handle()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        return Ok(false);
    }
    std::thread::spawn(move || {
        while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
            wake()
        }
    });
    Ok(true)
}

/// Waits briefly for a previous Clash Lite instance (`pid`) to exit before
/// taking the single-instance lock after a storage-switch relaunch.
pub fn wait_pid(pid: u32, timeout: std::time::Duration) {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
    // SAFETY: `OpenProcess` returns NULL on failure (e.g. process already exited);
    // otherwise the returned handle is wrapped in `OwnedHandle` and closed on drop.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return;
    }
    // SAFETY: `handle` is a valid non-null Win32 process handle returned by `OpenProcess`.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle) };
    // SAFETY: `owned` remains alive for the duration of the synchronous wait.
    let _ = unsafe { WaitForSingleObject(owned.as_raw_handle(), ms) };
}

/// What the elevated loopback exemption ended with.
pub enum Loopback {
    Exempted,
    NoApps,
    Cancelled,
    Partial,
}

/// Exempts every UWP app of this user from the loopback block, so they can
/// reach the local proxy. The app containers are listed without elevation:
/// an administrator who approves the prompt with other credentials has a
/// different `HKCU`. The list goes through a file because hundreds of
/// package SIDs outgrow a command line.
pub fn exempt_loopback() -> Result<Loopback, &'static str> {
    let fail = crate::i18n::t().settings.advanced.uwp_failed;
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or(fail)?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let out = Command::new(exe)
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", LOOPBACK_SCRIPT])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| fail)?;
    let count = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<usize>()
        .ok();
    match (out.status.code(), count) {
        (Some(0), Some(_)) => Ok(Loopback::Exempted),
        (Some(LOOPBACK_NONE), _) => Ok(Loopback::NoApps),
        (Some(LOOPBACK_CANCELLED), _) => Ok(Loopback::Cancelled),
        (Some(code), Some(_)) if code > 0 && code < LOOPBACK_NONE => Ok(Loopback::Partial),
        _ => Err(fail),
    }
}
const LOOPBACK_NONE: i32 = 10_000;
const LOOPBACK_CANCELLED: i32 = 1223; // ERROR_CANCELLED
// Prints the number of apps and exits with the number of failures, or one of the codes above.
const LOOPBACK_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$map = 'Registry::HKEY_CURRENT_USER\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Mappings'
$sids = @(Get-ChildItem -LiteralPath $map -ErrorAction SilentlyContinue | ForEach-Object { $_.PSChildName })
if ($sids.Count -eq 0) { exit 10000 }
$list = [IO.Path]::GetTempFileName()
try {
    Set-Content -LiteralPath $list -Value $sids -Encoding ASCII
    $quoted = $list.Replace("'", "''")
    $inner = "`$f = 0; Get-Content -LiteralPath '$quoted' | ForEach-Object { & `"`$env:SystemRoot\System32\CheckNetIsolation.exe`" LoopbackExempt -a `"-p=`$_`" | Out-Null; if (`$LASTEXITCODE -ne 0) { `$f++ } }; exit `$f"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($inner))
    try {
        $p = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile', '-NonInteractive', '-EncodedCommand', $encoded
    } catch {
        exit 1223
    }
    $failed = [Math]::Min([int]$p.ExitCode, 9999)
    $sids.Count
    exit $failed
} finally {
    Remove-Item -LiteralPath $list -ErrorAction SilentlyContinue
}
"#;
