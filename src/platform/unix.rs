use std::{
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
};
pub struct Process {
    pub child: Child,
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
        Err("请选择有执行权限的 Concord 文件。")
    }
}
impl Process {
    pub fn spawn(cmd: &mut Command) -> Result<Self, &'static str> {
        let child = cmd
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动内核，请检查文件和权限。")?;
        Ok(Self { child })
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
