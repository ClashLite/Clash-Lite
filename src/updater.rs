//! GitHub Releases for the complete portable application. Never execute a download.
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const API: &str = "https://api.github.com/repos/ershisiqiaomingyue/Clash-Lite/releases/latest";
const DISCARD: u8 = 1;
const EXIT: u8 = 2;
const RANGE: &str = "服务器不支持续传。";
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const DAY: Duration = Duration::from_secs(86400);
const IO: &str = "无法写入更新目录，请检查权限和磁盘空间。";
const NETWORK: &str = "无法访问 GitHub，请检查网络后重试。";
const BAD_FILE: &str = "下载包校验失败，已丢弃临时文件。";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Action {
    Check,
    Download,
    Cancel,
    Open,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Idle,
    Checking,
    Empty,
    Current,
    Missing(String),
    Available(Package),
    Downloading {
        received: u64,
        package: Package,
    },
    Verifying(String),
    Ready(String),
    Failed(String),
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub version: String,
    pub size: u64,
    tag: String,
    sha256: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

fn filename(version: &str) -> Result<String> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return Err("暂不支持此处理器架构。"),
    };
    Ok(format!(
        "ClashLite-{version}-{}-{arch}.zip",
        std::env::consts::OS
    ))
}

fn select(body: &[u8], current: &str) -> Result<State> {
    let release: Release =
        serde_json::from_slice(body).map_err(|_| "GitHub 返回的版本信息无效。")?;
    let tag = release.tag_name;
    let parse = |s: &str| {
        Version::parse(s.strip_prefix('v').unwrap_or(s)).map_err(|_| "版本号格式不正确。")
    };
    let version = parse(&tag)?;
    if release.draft || release.prerelease || !version.pre.is_empty() {
        return Ok(State::Empty);
    }
    if !version.cmp_precedence(&parse(current)?).is_gt() {
        return Ok(State::Current);
    }
    let name = filename(&version.to_string())?;
    let Some(asset) = release.assets.into_iter().find(|a| a.name == name) else {
        return Ok(State::Missing(version.to_string()));
    };
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("发布包缺少有效的 SHA-256，已阻止下载。")?;
    if !(4..=MAX_PACKAGE).contains(&asset.size) {
        return Err("发布包大小异常，已阻止下载。");
    }
    Ok(State::Available(Package {
        version: version.to_string(),
        tag,
        size: asset.size,
        sha256: sha256.to_ascii_lowercase(),
    }))
}

struct Worker {
    repository: String,
    events: mpsc::Sender<State>,
    cancel: Arc<AtomicU8>,
}
impl Worker {
    // Curl writes directly to a private staging file. Only the HTTP status
    // goes into the pipe, so polling cannot deadlock on a full stdout buffer.
    fn fetch(&self, url: &str, path: &Path, package: Option<&Package>) -> Result<u16> {
        let limit = package.map_or(1024 * 1024, |p| p.size);
        let resume = package.is_some() && path.metadata().is_ok_and(|m| m.len() > 0);
        let mut cmd = crate::subscriptions::curl()?;
        cmd.arg("-q");
        if resume {
            cmd.args(["--continue-at", "-"]);
        }
        if package.is_some() {
            cmd.arg("--fail");
        }
        let protocol = if cfg!(test) && url.starts_with("http://127.0.0.1:") {
            cmd.args(["--noproxy", "*"]);
            "=http"
        } else {
            "=https"
        };
        let mut child = cmd
            .args([
                "--silent",
                "--globoff",
                "--location",
                "--max-redirs",
                "5",
                "--proto",
                protocol,
                "--proto-redir",
                "=https",
                "--connect-timeout",
                "10",
                "--max-time",
                if package.is_some() { "600" } else { "25" },
                "--user-agent",
                concat!("Clash-Lite/", env!("CARGO_PKG_VERSION")),
                "--write-out",
                "%{http_code}",
                "--max-filesize",
            ])
            .arg(limit.to_string())
            .arg("--output")
            .arg(path)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动系统 curl。")?;
        let mut received = 0;
        loop {
            let len = fs::metadata(path).map_or(0, |m| m.len());
            if self.cancel.load(Ordering::Relaxed) != 0 || len > limit {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if len > limit {
                    BAD_FILE
                } else {
                    "已取消下载。"
                });
            }
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => (),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(NETWORK);
                }
            }
            if let Some(p) = package
                && len != received
            {
                received = len;
                let _ = self.events.send(State::Downloading {
                    received,
                    package: p.clone(),
                });
            }
            thread::sleep(Duration::from_millis(150));
        }
        let output = child.wait_with_output().map_err(|_| NETWORK)?;
        if resume
            && (output.status.code() == Some(33)
                || output.stdout == b"416"
                || output.stdout == b"200" && output.status.success())
        {
            return Err(RANGE);
        }
        if !output.status.success() {
            return Err(match output.status.code() {
                Some(23) => IO,
                Some(63) => BAD_FILE,
                _ => NETWORK,
            });
        }
        if fs::metadata(path).map_err(|_| IO)?.len() > limit {
            return Err(BAD_FILE);
        }
        std::str::from_utf8(&output.stdout)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(NETWORK)
    }

    fn check(&self, dir: &Path, api: &str) -> Result<State> {
        let tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| IO)?;
        match self.fetch(api, tmp.path(), None)? {
            404 => Ok(State::Empty),
            403 | 429 => Err("GitHub 暂时限制了请求，请稍后重试。"),
            200 => {
                let state = select(
                    &fs::read(tmp.path()).map_err(|_| IO)?,
                    env!("CARGO_PKG_VERSION"),
                )?;
                if let State::Available(p) = &state {
                    if verified(&p.path(dir)?, p) {
                        return Ok(State::Ready(p.version.clone()));
                    }
                    // Only an earlier explicit download creates this exact identity.
                    if p.partial(dir).is_file() {
                        return self.download(dir, p);
                    }
                }
                Ok(state)
            }
            _ => Err(NETWORK),
        }
    }

    fn download(&self, dir: &Path, p: &Package) -> Result<State> {
        let url = format!(
            "{}/releases/download/{}/{}",
            self.repository,
            p.tag,
            filename(&p.version)?
        );
        self.download_from(dir, p, &url)
    }

    fn download_from(&self, dir: &Path, p: &Package, url: &str) -> Result<State> {
        let part = p.partial(dir);
        let result = self.transfer(&part, p, url);
        if self.cancel.load(Ordering::Relaxed) == DISCARD || matches!(result, Err(BAD_FILE)) {
            if part.exists() {
                fs::remove_file(&part).map_err(|_| IO)?;
            }
            if self.cancel.load(Ordering::Relaxed) == DISCARD {
                return Ok(State::Available(p.clone()));
            }
        }
        result?;
        // Only a fully validated file gets a .zip suffix. Keep the partial on exit.
        if self.cancel.load(Ordering::Relaxed) == EXIT {
            return Err("下载已暂停。");
        }
        fs::rename(part, p.path(dir)?).map_err(|_| IO)?;
        Ok(State::Ready(p.version.clone()))
    }

    fn transfer(&self, part: &Path, p: &Package, url: &str) -> Result<()> {
        let mut offset = match fs::symlink_metadata(part) {
            Ok(m) if m.is_file() => m.len(),
            Ok(_) => return Err(IO),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::File::create_new(part).map_err(|_| IO)?;
                0
            }
            Err(_) => return Err(IO),
        };
        // Retry once from zero if Range is ignored, the server rejects the
        // offset, or a previously saved prefix fails the final digest.
        loop {
            if self.cancel.load(Ordering::Relaxed) != 0 {
                return Err("下载已暂停。");
            }
            let _ = self.events.send(State::Downloading {
                received: offset.min(p.size),
                package: p.clone(),
            });
            let complete = if offset < p.size {
                match self.fetch(url, part, Some(p)) {
                    Ok(206) if offset > 0 => true,
                    Ok(200) if offset == 0 => true,
                    Err(RANGE | BAD_FILE) if offset > 0 => false,
                    Err(e) => return Err(e),
                    _ => return Err(NETWORK),
                }
            } else {
                offset == p.size
            };
            if complete {
                let _ = self.events.send(State::Verifying(p.version.clone()));
                if verified(part, p) {
                    return Ok(());
                }
            }
            if offset == 0 {
                return Err(BAD_FILE);
            }
            fs::File::create(part).map_err(|_| IO)?;
            offset = 0;
        }
    }
}

impl Package {
    fn partial(&self, dir: &Path) -> PathBuf {
        dir.join(format!(
            "v{}-{}-{}.part",
            self.version, self.size, self.sha256
        ))
    }
    fn path(&self, dir: &Path) -> Result<PathBuf> {
        Ok(dir.join(filename(&self.version)?))
    }
}

fn verified(path: &Path, p: &Package) -> bool {
    let mut magic = [0; 4];
    fs::metadata(path).is_ok_and(|m| m.len() == p.size)
        && fs::File::open(path)
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_ok()
        && magic == *b"PK\x03\x04"
        && crate::core::digest(path).is_ok_and(|hash| hash == p.sha256)
}

struct Job {
    rx: mpsc::Receiver<State>,
    cancel: Arc<AtomicU8>,
    handle: thread::JoinHandle<()>,
}
pub struct Manager {
    pub state: State,
    dir: PathBuf,
    next: Option<Instant>,
    job: Option<Job>,
}
impl Manager {
    pub fn new(dir: &Path, enabled: bool) -> Self {
        Self {
            state: State::Idle,
            dir: dir.join("updates"),
            next: enabled.then(|| Instant::now() + Duration::from_secs(15)),
            job: None,
        }
    }

    pub fn wait(&self) -> Option<Duration> {
        if self.job.is_some() {
            Some(Duration::from_millis(150))
        } else {
            self.next
                .map(|t| t.saturating_duration_since(Instant::now()))
        }
    }

    pub fn tick(&mut self, enabled: bool) -> bool {
        if !enabled {
            self.next = None;
        } else if self.next.is_none() {
            self.next = Some(Instant::now());
        }
        if let Some(job) = &self.job {
            let mut changed = false;
            loop {
                match job.rx.try_recv() {
                    Ok(state) => {
                        self.state = state;
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if matches!(
                            self.state,
                            State::Checking | State::Downloading { .. } | State::Verifying(_)
                        ) {
                            self.state = State::Failed("更新任务意外结束。".into());
                            changed = true;
                        }
                        self.job = None;
                        break;
                    }
                }
            }
            return changed;
        }
        if self.next.is_some_and(|t| t <= Instant::now()) {
            self.command(Action::Check);
            return true;
        }
        false
    }

    pub fn command(&mut self, action: Action) {
        if let Some(job) = &self.job {
            if matches!(action, Action::Cancel) {
                job.cancel.store(DISCARD, Ordering::Relaxed);
            }
            return;
        }
        let package = match action {
            Action::Check => {
                if self.next.is_some() {
                    self.next = Some(Instant::now() + DAY);
                }
                self.state = State::Checking;
                None
            }
            Action::Download => {
                let State::Available(p) = &self.state else {
                    return;
                };
                let package = p.clone();
                self.state = State::Downloading {
                    received: 0,
                    package: package.clone(),
                };
                Some(package)
            }
            Action::Open if matches!(self.state, State::Ready(_)) => {
                crate::tray::reveal_folder(&self.dir);
                return;
            }
            _ => return,
        };
        let dir = self.dir.clone();
        let (events, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicU8::new(0));
        let worker = Worker {
            repository: env!("CARGO_PKG_REPOSITORY").into(),
            events,
            cancel: cancel.clone(),
        };
        let handle = thread::spawn(move || {
            let result = fs::create_dir_all(&dir)
                .map_err(|_| IO)
                .and_then(|_| match &package {
                    None => worker.check(&dir, API),
                    Some(p) => worker.download(&dir, p),
                });
            let state = result.unwrap_or_else(|e| State::Failed(e.into()));
            let _ = worker.events.send(state);
        });
        self.job = Some(Job { rx, cancel, handle });
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            let _ = job
                .cancel
                .compare_exchange(0, EXIT, Ordering::Relaxed, Ordering::Relaxed);
            let _ = job.handle.join();
        }
    }
}

#[cfg(test)]
mod tests;
