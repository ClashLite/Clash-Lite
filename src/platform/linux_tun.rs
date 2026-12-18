//! Linux TUN needs CAP_NET_ADMIN. One root-owned copy of the pinned core carries
//! that file capability; the bundled executable stays unprivileged for validation
//! and local-only use. Execution is limited to the installing user's group.
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;

const HELPER: &str = "/usr/local/lib/clashlite/concord";
// Runs as root through pkexec. The copy is hashed after it is read, so a source
// swapped after the caller's check is rejected, and it is staged in the target
// directory so a failed update leaves the previous copy intact.
const INSTALL: &str = r#"
set -eu
umask 077
src="$1"; sum="$2"; gid="$3"
dir=/usr/local/lib/clashlite
for d in /usr /usr/local /usr/local/lib "$dir"; do [ ! -L "$d" ]; done
mkdir -p "$dir"
chown 0:0 "$dir"
chmod 755 "$dir"
tmp=$(mktemp "$dir/.concord.XXXXXX")
trap 'rm -f "$tmp"' EXIT
cat < "$src" > "$tmp"
[ "$(sha256sum "$tmp" | cut -d ' ' -f 1)" = "$sum" ] || exit 3
command -v setcap > /dev/null || exit 4
chown 0:"$gid" "$tmp"
chmod 750 "$tmp"
setcap cap_net_admin=ep "$tmp"
mv -f "$tmp" "$dir/concord"
trap - EXIT
"#;

#[derive(Clone, Debug)]
pub(crate) struct Grant {
    pub(crate) exe: PathBuf,
}

impl Grant {
    #[cfg(test)]
    pub(crate) fn unprivileged(exe: PathBuf) -> Self {
        Self { exe }
    }

    fn capable(path: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: both strings are NUL-terminated and a null buffer only asks for the size.
        let size = unsafe {
            libc::getxattr(
                path.as_ptr(),
                c"security.capability".as_ptr(),
                std::ptr::null_mut(),
                0,
            )
        };
        size > 0
    }

    pub(crate) fn installed() -> Option<Self> {
        let exe = PathBuf::from(HELPER);
        let parent = exe.parent()?.symlink_metadata().ok()?;
        let meta = exe.symlink_metadata().ok()?;
        // SAFETY: getgid has no preconditions and cannot fail.
        let gid = unsafe { libc::getgid() };
        if !parent.is_dir()
            || parent.uid() != 0
            || parent.mode() & 0o022 != 0
            || !meta.is_file()
            || meta.uid() != 0
            || meta.gid() != gid
            || meta.nlink() != 1
            || meta.mode() & 0o7777 != 0o750
            || !Self::capable(&exe)
            || crate::service::verify_core(&exe).is_err()
        {
            return None;
        }
        Some(Self { exe })
    }

    pub(crate) fn request(source: &Path) -> Result<Self> {
        let t = &crate::i18n::t().linux_tun;
        crate::service::verify_core(source)?;
        if let Some(grant) = Self::installed() {
            return Ok(grant);
        }
        let pkexec = ["/usr/bin/pkexec", "/bin/pkexec"]
            .into_iter()
            .find(|p| Path::new(p).is_file())
            .ok_or(t.no_pkexec)?;
        // SAFETY: getgid has no preconditions and cannot fail.
        let gid = unsafe { libc::getgid() };
        let mut child = Command::new(pkexec)
            .args(["/bin/sh", "-c", INSTALL, "clashlite"])
            .arg(source)
            .arg(env!("CONCORD_SHA256"))
            .arg(gid.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| t.auth)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            if let Some(status) = child.try_wait().map_err(|_| t.auth)? {
                return match status.code() {
                    Some(0) => Self::installed().ok_or(t.verify),
                    Some(3) => Err(t.verify),
                    Some(4) => Err(t.no_setcap),
                    _ => Err(t.auth),
                };
            }
            sleep(Duration::from_millis(150));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(t.auth)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_files_are_not_grants() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("concord");
        std::fs::write(&file, b"x").unwrap();
        assert!(!Grant::capable(&file));
        assert!(!Grant::capable(&dir.path().join("missing")));
    }

    #[test]
    fn install_script_is_valid_shell() {
        let status = Command::new("/bin/sh")
            .args(["-n", "-c", INSTALL])
            .status()
            .unwrap();
        assert!(status.success());
    }
}
