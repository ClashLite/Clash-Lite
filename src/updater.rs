//! GitHub Releases. Open a verified installer only on explicit user action.
use crate::i18n::t;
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

const API: &str = "https://api.github.com/repos/ClashLite/Clash-Lite/releases/latest";
const DISCARD: u8 = 1;
const EXIT: u8 = 2;
// Failures the transfer logic matches on are fixed codes; describe() words them.
const INTERRUPTED: &str = "interrupted";
const RANGE: &str = "range";
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const DAY: Duration = Duration::from_secs(86400);
const IO: &str = "io";
const NETWORK: &str = "network";
const BAD_FILE: &str = "bad-file";
type Result<T> = std::result::Result<T, &'static str>;

fn describe(e: &'static str) -> String {
    let t = &t().updater;
    match e {
        INTERRUPTED => t.interrupted,
        RANGE => t.no_resume,
        IO => t.io,
        NETWORK => t.network,
        BAD_FILE => t.bad_file,
        message => message,
    }
    .into()
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Action {
    Check,
    Download,
    Cancel,
    Open,
    #[cfg(any(windows, target_os = "macos"))]
    Install,
    Dismiss,
    Details,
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
        speed: Option<u64>,
        #[serde(default)]
        retries: u8,
        port: Option<u16>,
        package: Package,
    },
    Verifying(String),
    Ready(Package),
    Failed(String),
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub version: String,
    pub size: u64,
    pub notes: String,
    #[serde(default)]
    pub installer: bool,
    tag: String,
    sha256: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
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

fn filename(version: &str, installer: bool) -> Result<String> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return Err(t().updater.arch),
    };
    if installer {
        if cfg!(target_os = "macos") {
            return Ok(format!("ClashLite-{version}-macos-{arch}.dmg"));
        }
        if !cfg!(windows) {
            return Err(t().updater.archive_only);
        }
        return Ok(format!("ClashLite-{version}-windows-{arch}-setup.exe"));
    }
    Ok(format!(
        "ClashLite-{version}-{}-{arch}.zip",
        std::env::consts::OS
    ))
}

// Show just the changelog from our release template, never render remote HTML.
fn changelog(body: &str) -> String {
    let heading = |line: &str| {
        matches!(
            line.trim_matches('#').trim().to_ascii_lowercase().as_str(),
            "本版更新" | "更新内容" | "更新日志" | "what's new" | "changelog" | "release notes" // l10n: data
        )
    };
    let start = body.lines().position(|l| heading(l.trim()));
    let mut notes = String::new();
    for line in body.lines().skip(start.map_or(0, |i| i + 1)) {
        let line = line.trim();
        if start.is_some() && (line.starts_with("## ") || line.starts_with("# ")) {
            break;
        }
        if line.is_empty() || line.starts_with('|') || line.starts_with("<!--") {
            continue;
        }
        let line = line.trim_start_matches('#').trim();
        // Older release notes separated a bold heading and its description with spaces.
        let formatted;
        let line = if let Some((prefix, rest)) = line.split_once("**")
            && prefix
                .chars()
                .all(|c| c.is_ascii_digit() || ".、-• ".contains(c))
            && let Some((title, detail)) = rest.split_once("**")
            && !detail.trim().is_empty()
            && (detail.starts_with(char::is_whitespace) || detail.starts_with([':', '：']))
        {
            let title = title.trim_end_matches([':', '：']);
            let detail = detail
                .trim_start()
                .trim_start_matches([':', '：'])
                .trim_start();
            formatted = format!("{prefix}{title}：{detail}");
            &formatted
        } else {
            line
        };
        let text = line.replace("**", "").replace('`', "");
        if !notes.is_empty() {
            notes.push('\n');
        }
        notes.extend(text.chars().filter(|c| !c.is_control()).take(512));
        if notes.len() >= 4096 {
            notes.push('…');
            break;
        }
    }
    if notes.is_empty() {
        t().updater.no_notes.into()
    } else {
        notes
    }
}

fn select(body: &[u8], current: &str) -> Result<State> {
    let release: Release = serde_json::from_slice(body).map_err(|_| t().updater.invalid_release)?;
    let tag = release.tag_name;
    let parse = |s: &str| {
        Version::parse(s.strip_prefix('v').unwrap_or(s)).map_err(|_| t().updater.invalid_version)
    };
    let version = parse(&tag)?;
    if release.draft || release.prerelease || !version.pre.is_empty() {
        return Ok(State::Empty);
    }
    if !version.cmp_precedence(&parse(current)?).is_gt() {
        return Ok(State::Current);
    }
    let version = version.to_string();
    let setup = filename(&version, true).ok();
    let installer = release
        .assets
        .iter()
        .any(|a| Some(&a.name) == setup.as_ref());
    let name = filename(&version, installer)?;
    let Some(asset) = release.assets.into_iter().find(|a| a.name == name) else {
        return Ok(State::Missing(version));
    };
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or(t().updater.missing_sha)?;
    if !(4..=MAX_PACKAGE).contains(&asset.size) {
        return Err(t().updater.bad_size);
    }
    Ok(State::Available(Package {
        version,
        installer,
        tag,
        notes: changelog(release.body.as_deref().unwrap_or_default()),
        size: asset.size,
        sha256: sha256.to_ascii_lowercase(),
    }))
}

struct Meter {
    at: Instant,
    baseline: u64,
    speed: Option<u64>,
}
impl Meter {
    fn sample(&mut self, now: Instant, bytes: u64) -> Option<u64> {
        let elapsed = now.duration_since(self.at);
        if elapsed >= Duration::from_millis(600) {
            self.speed = Some(
                (bytes.saturating_sub(self.baseline) as f64 / elapsed.as_secs_f64()).round() as u64,
            );
            self.at = now;
            self.baseline = bytes;
        }
        self.speed
    }
}

struct Worker {
    port: Option<u16>,
    repository: String,
    events: mpsc::Sender<State>,
    cancel: Arc<AtomicU8>,
}
impl Worker {
    // Curl writes directly to a private staging file. Only the HTTP status
    // goes into the pipe, so polling cannot deadlock on a full stdout buffer.
    fn fetch(
        &self,
        url: &str,
        path: &Path,
        package: Option<&Package>,
        retries: u8,
        range_supported: bool,
    ) -> Result<u16> {
        let limit = package.map_or(1024 * 1024, |p| p.size);
        let offset = if package.is_some() {
            path.metadata().map_or(0, |m| m.len())
        } else {
            0
        };
        let resume = offset > 0;
        let mut cmd = crate::subscriptions::curl()?;
        cmd.arg("-q");
        if let Some(port) = self.port {
            // Apply the same route to the API, release and redirected CDN requests.
            cmd.args([
                "--proxy",
                &format!("http://127.0.0.1:{port}"),
                "--noproxy",
                "localhost",
            ]);
        }
        if resume {
            cmd.args(["--continue-at", "-"]);
        }
        if package.is_some() {
            cmd.arg("--fail");
            // Release assets support byte ranges. Give a slow load-balanced
            // connection another chance without touching the user's selected node.
            // Never abort a slow final attempt or a nearly complete transfer.
            if range_supported
                && self.port.is_some()
                && retries < 2
                && limit.saturating_sub(offset) >= 4 * 1024 * 1024
            {
                cmd.args(["--speed-limit", "262144", "--speed-time", "8"]);
            }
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
            .map_err(|_| t().updater.no_curl)?;
        let mut meter = Meter {
            at: Instant::now(),
            baseline: offset,
            speed: None,
        };
        let mut previous = (offset, None);
        loop {
            let len = fs::metadata(path).map_or(0, |m| m.len());
            if self.cancel.load(Ordering::Relaxed) != 0 || len > limit {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if len > limit {
                    BAD_FILE
                } else {
                    t().updater.cancelled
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
            let speed = meter.sample(Instant::now(), len);
            if let Some(p) = package
                && previous != (len, speed)
            {
                previous = (len, speed);
                let _ = self.events.send(State::Downloading {
                    received: len,
                    speed,
                    retries,
                    port: self.port,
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
                Some(18 | 28 | 52 | 55 | 56 | 92) if package.is_some() => INTERRUPTED,
                Some(5 | 6) => t().updater.dns,
                Some(7) if self.port.is_some() => t().updater.proxy,
                Some(60) => t().updater.certificate,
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
        let mut response = self.fetch(api, tmp.path(), None, 0, false);
        // Retry transient transport and server failures once on the same route.
        if matches!(response, Err(NETWORK) | Ok(500..=599))
            && self.cancel.load(Ordering::Relaxed) == 0
        {
            thread::sleep(Duration::from_millis(350));
            response = self.fetch(api, tmp.path(), None, 0, false);
        }
        match response? {
            404 => Ok(State::Empty),
            403 | 429 => Err(t().updater.rate_limited),
            200 => {
                let state = select(
                    &fs::read(tmp.path()).map_err(|_| IO)?,
                    env!("CARGO_PKG_VERSION"),
                )?;
                if let State::Available(p) = &state {
                    if verified(&p.path(dir)?, p) {
                        return Ok(State::Ready(p.clone()));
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
            filename(&p.version, p.installer)?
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
        // Only a fully validated file gets its final extension. Keep the partial on exit.
        if self.cancel.load(Ordering::Relaxed) == EXIT {
            return Err(t().updater.paused);
        }
        fs::rename(part, p.path(dir)?).map_err(|_| IO)?;
        Ok(State::Ready(p.clone()))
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
        let mut retries = 0;
        let mut restarted = false;
        // Retry once from zero if Range is ignored, the server rejects the
        // offset, or a previously saved prefix fails the final digest.
        loop {
            if self.cancel.load(Ordering::Relaxed) != 0 {
                return Err(t().updater.paused);
            }
            let _ = self.events.send(State::Downloading {
                received: offset.min(p.size),
                retries,
                speed: None,
                port: self.port,
                package: p.clone(),
            });
            let complete = if offset < p.size {
                match self.fetch(url, part, Some(p), retries, !restarted) {
                    Err(INTERRUPTED) if !restarted && retries < 2 => {
                        let meta = fs::symlink_metadata(part).map_err(|_| IO)?;
                        if !meta.is_file() || meta.len() > p.size {
                            return Err(BAD_FILE);
                        }
                        offset = meta.len();
                        retries += 1;
                        continue;
                    }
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
            if offset == 0 || restarted {
                return Err(BAD_FILE);
            }
            restarted = true;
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
        Ok(dir.join(filename(&self.version, self.installer)?))
    }
}

// hdiutil UDZO images end with a 512-byte UDIF trailer.
#[cfg(any(target_os = "macos", test))]
fn dmg_format(path: &Path) -> bool {
    use std::io::{Seek, SeekFrom};
    let mut signature = [0; 4];
    fs::File::open(path)
        .and_then(|mut f| {
            f.seek(SeekFrom::End(-512))?;
            f.read_exact(&mut signature)
        })
        .is_ok()
        && &signature == b"koly"
}

fn verified(path: &Path, p: &Package) -> bool {
    let mut magic = [0; 4];
    fs::metadata(path).is_ok_and(|m| m.len() == p.size)
        && fs::File::open(path)
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_ok()
        && (if p.installer {
            #[cfg(target_os = "macos")]
            {
                dmg_format(path)
            }
            #[cfg(not(target_os = "macos"))]
            {
                magic.starts_with(b"MZ")
            }
        } else {
            magic == *b"PK\x03\x04"
        })
        && crate::core::digest(path).is_ok_and(|hash| hash == p.sha256)
}

#[cfg(target_os = "macos")]
fn launch_setup(dir: &Path, pkg: &Package) -> Result<()> {
    let path = pkg.path(dir)?;
    if !pkg.installer
        || !path.is_absolute()
        || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
        || !verified(&path, pkg)
    {
        return Err(t().updater.dmg_changed);
    }
    if std::process::Command::new("/usr/bin/open")
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
    {
        Ok(())
    } else {
        Err(t().updater.dmg_open)
    }
}

#[cfg(windows)]
fn launch_setup(dir: &Path, pkg: &Package) -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let invalid = t().updater.installer_changed;
    let path = pkg.path(dir)?;
    if !pkg.installer
        || !path.is_absolute()
        || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
    {
        return Err(invalid);
    }
    // Block writes and replacement throughout the final hash check and process creation.
    let _lock = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&path)
        .map_err(|_| invalid)?;
    if !verified(&path, pkg) {
        return Err(invalid);
    }
    std::process::Command::new(&path)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| t().updater.installer_open)?;
    Ok(())
}

struct Job {
    rx: mpsc::Receiver<State>,
    cancel: Arc<AtomicU8>,
    handle: thread::JoinHandle<()>,
}
pub struct Manager {
    pub state: State,
    pub prompt: bool,
    pub confirm: bool,
    pub port: Option<u16>,
    dir: PathBuf,
    next: Option<Instant>,
    job: Option<Job>,
}
impl Manager {
    pub fn new(dir: &Path, enabled: bool) -> Self {
        Self {
            state: State::Idle,
            prompt: false,
            confirm: false,
            port: None,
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
                        if matches!(self.state, State::Checking)
                            && matches!(
                                state,
                                State::Available(_) | State::Ready(_) | State::Downloading { .. }
                            )
                        {
                            self.prompt = true;
                        } else if matches!(state, State::Ready(_))
                            && matches!(self.state, State::Downloading { .. } | State::Verifying(_))
                        {
                            self.confirm = !self.prompt;
                        }
                        self.state = state;
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if matches!(
                            self.state,
                            State::Checking | State::Downloading { .. } | State::Verifying(_)
                        ) {
                            self.state = State::Failed(t().updater.task_ended.into());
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

    // Only a package selected by the backend can be installed. Never accept an IPC path.
    #[cfg(any(windows, target_os = "macos"))]
    pub fn install(&mut self) -> bool {
        let State::Ready(pkg) = &self.state else {
            return false;
        };
        if !pkg.installer {
            return false;
        }
        self.confirm = false;
        match launch_setup(&self.dir, pkg) {
            Ok(()) => true,
            Err(err) => {
                self.state = State::Failed(describe(err));
                self.prompt = true;
                false
            }
        }
    }

    pub fn command(&mut self, action: Action) {
        if matches!(action, Action::Dismiss | Action::Details) {
            self.confirm = false;
            self.prompt = matches!(action, Action::Details)
                && matches!(
                    self.state,
                    State::Available(_)
                        | State::Ready(_)
                        | State::Downloading { .. }
                        | State::Verifying(_)
                );
            return;
        }
        if let Some(job) = &self.job {
            if matches!(action, Action::Cancel) {
                job.cancel.store(DISCARD, Ordering::Relaxed);
            }
            return;
        }
        let package = match action {
            Action::Check => {
                self.confirm = false;
                if self.next.is_some() {
                    self.next = Some(Instant::now() + DAY);
                }
                self.prompt = false;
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
                    retries: 0,
                    speed: None,
                    port: self.port,
                    package: package.clone(),
                };
                Some(package)
            }
            Action::Open if matches!(self.state, State::Ready(_)) => {
                self.confirm = false;
                crate::commands::reveal_folder(&self.dir);
                return;
            }
            _ => return,
        };
        let dir = self.dir.clone();
        let (events, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicU8::new(0));
        let worker = Worker {
            port: self.port,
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
            let state = result.unwrap_or_else(|e| State::Failed(describe(e)));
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
