#[cfg(target_os = "linux")]
pub(crate) mod linux_tun;
#[cfg(target_os = "macos")]
pub(crate) mod macos_tun;
/// The platform's one-time TUN authorization, where TUN needs a separate core.
#[cfg(target_os = "linux")]
pub(crate) use linux_tun::Grant as TunGrant;
#[cfg(target_os = "macos")]
pub(crate) use macos_tun::Grant as TunGrant;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if self.session.take().is_some() {
            // EOF asks the embedded core to release routes and DNS before exit.
            let start = std::time::Instant::now();
            while start.elapsed() < std::time::Duration::from_secs(4) {
                if self.child.try_wait().is_ok_and(|s| s.is_some()) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
