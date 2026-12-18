use std::{
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
};
use windows_sys::Win32::System::JobObjects::*;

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
            .map_err(|_| fail)?;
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
