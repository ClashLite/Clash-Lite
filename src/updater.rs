//! GitHub Releases. Open a verified installer only on explicit user action.
use crate::i18n::t;
use semver::Version;
use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "android"))]
use std::process::Stdio;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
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
const CHECK_EVERY: Duration = Duration::from_secs(3 * 3600);
const RETRY_AFTER: Duration = Duration::from_secs(600);
const RELEASES_API: &str = "https://api.github.com/repos/ClashLite/Clash-Lite/releases?per_page=8";
const RELEASES_PER_PAGE: usize = 8;
const MAX_RELEASE_PAGES: usize = 4;
#[cfg(not(target_os = "android"))]
const LATEST_PAGE: &str = "https://github.com/ClashLite/Clash-Lite/releases/latest";
// Published with the website. GitHub stays the fallback whenever it is missing or has no match.
const MANIFEST: &str = "https://clashlite.github.io/ClashLite-web/update.json";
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
    /// Android entered the foreground, possibly with an already running service.
    Foreground,
    Download,
    Cancel,
    Open,
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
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
    #[serde(default)]
    format: Format,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Format {
    #[default]
    Zip,
    Exe,
    Dmg,
    Deb,
    Rpm,
    AppImage,
    Apk,
}
impl Format {
    fn of(name: &str) -> Self {
        if name.ends_with(".apk") {
            Self::Apk
        } else if name.ends_with(".exe") {
            Self::Exe
        } else if name.ends_with(".dmg") {
            Self::Dmg
        } else if name.ends_with(".deb") {
            Self::Deb
        } else if name.ends_with(".rpm") {
            Self::Rpm
        } else if name.ends_with(".AppImage") {
            Self::AppImage
        } else {
            Self::Zip
        }
    }
    fn launches(self) -> bool {
        self != Self::Zip
    }
}

#[derive(Clone, Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Copy)]
struct AndroidBuild<'a> {
    abi: &'a str,
    code: u32,
}

impl AndroidBuild<'_> {
    /// An APK may return from a preview to a lower stable version name, but
    /// Android still requires a higher versionCode. Never infer it from a tag.
    fn can_install(self, current: &Version, next: &Version, beta: bool, code: Option<u32>) -> bool {
        let from_preview = is_preview_version(current);
        let to_preview = is_preview_version(next);
        if self.code == 0 || (!beta && to_preview) {
            return false;
        }
        match code {
            Some(value) if value <= self.code || value > 2_100_000_000 => return false,
            // Old release feeds have no code. Only allow ordinary same-track updates.
            None if from_preview != to_preview => return false,
            _ => {}
        }
        (!beta && from_preview && !to_preview) || cmp_version(next, current).is_gt()
    }
}

impl Release {
    // The release job emits this marker before the changelog. No APK download
    // is needed for the background check when Pages is unavailable.
    fn android_code(&self) -> Option<u32> {
        let mut markers = self
            .body
            .as_deref()?
            .lines()
            .map(str::trim)
            .filter_map(|line| line.strip_prefix("<!-- clashlite-android-version-code:"));
        let code = markers
            .next()?
            .strip_suffix("-->")
            .and_then(|n| n.trim().parse().ok());
        Some(if markers.next().is_some() {
            0
        } else {
            code.unwrap_or(0)
        })
    }
}

fn android_abi(arch: &str) -> Option<&'static str> {
    match arch {
        "aarch64" => Some("arm64-v8a"),
        "arm" => Some("armeabi-v7a"),
        "x86_64" => Some("x86_64"),
        _ => None,
    }
}

fn android_filename(version: &str, abi: &str) -> String {
    format!("ClashLite-{version}-android-{abi}.apk")
}

fn filename(version: &str, installer: bool) -> Result<String> {
    if cfg!(target_os = "android") {
        let abi = android_abi(std::env::consts::ARCH).ok_or(t().updater.arch)?;
        return if installer {
            Ok(android_filename(version, abi))
        } else {
            Err(t().updater.arch)
        };
    }
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return Err(t().updater.arch),
    };
    if installer {
        if cfg!(target_os = "macos") {
            return Ok(format!("ClashLite-{version}-macos-{arch}.dmg"));
        }
        if cfg!(target_os = "linux") {
            // Match the package the machine can install. AppImage is the fallback.
            let ext = if std::path::Path::new("/usr/bin/dpkg").is_file() {
                "deb"
            } else if std::path::Path::new("/usr/bin/rpm").is_file() {
                "rpm"
            } else {
                "AppImage"
            };
            return Ok(format!("ClashLite-{version}-linux-{arch}.{ext}"));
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

// Older releases separated the bold heading from the description with spaces.
fn note_text(line: &str) -> String {
    let line = line.replace('`', "");
    if let Some((prefix, rest)) = line.split_once("**")
        && prefix
            .chars()
            .all(|c| c.is_ascii_digit() || ".、-• ".contains(c))
        && let Some((title, detail)) = rest.split_once("**")
        && (detail.starts_with(char::is_whitespace) || detail.starts_with([':', '：']))
    {
        let title = title.trim_end_matches([':', '：']);
        let detail =
            detail.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：'));
        if !detail.is_empty() {
            return format!("{prefix}{title}：{detail}").replace("**", "");
        }
    }
    line.replace("**", "")
}

// These tokens identify sections of the release feed independently of the UI locale.
fn note_scope_matches(scope: &str, platform: &str) -> Option<bool> {
    match scope {
        "全平台" => Some(true), // l10n: data
        "桌面端" => Some(matches!(platform, "windows" | "macos" | "linux")), // l10n: data
        _ => {
            let mut visible = false;
            for name in scope.split(['、', '，', ',', '+']) {
                let os = name.trim().to_ascii_lowercase();
                if !matches!(os.as_str(), "android" | "macos" | "linux" | "windows") {
                    return None;
                }
                visible |= os == platform;
            }
            Some(visible)
        }
    }
}

fn note_section<'a>(line: &'a str, platform: &str) -> Option<(bool, &'a str)> {
    let heading = line.strip_prefix("### ");
    let content = heading.unwrap_or(line).trim_start();
    if let Some((name, tail)) = content.strip_prefix('[').and_then(|s| s.split_once(']')) {
        let text = tail.trim_start().strip_prefix([':', '：'])?.trim();
        return Some((
            note_scope_matches(name.trim(), platform).unwrap_or(false),
            text,
        ));
    }
    Some((note_scope_matches(heading?.trim(), platform)?, ""))
}

// A list may share a line. A period followed by another digit belongs to a version number.
fn starts_note_number(line: &str) -> bool {
    let digits = line.bytes().take(4).take_while(u8::is_ascii_digit).count();
    (1..=3).contains(&digits)
        && !line.starts_with('0')
        && line[digits..]
            .strip_prefix('.')
            .is_some_and(|tail| !tail.is_empty() && !tail.as_bytes()[0].is_ascii_digit())
}

fn compact_notes(mut line: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if line.is_empty() {
            return None;
        }
        if starts_note_number(line) {
            for (pos, _) in line.match_indices([' ', '\t']) {
                if starts_note_number(&line[pos + 1..]) {
                    let item = line[..pos].trim_end();
                    line = &line[pos + 1..];
                    return Some(item);
                }
            }
        }
        Some(std::mem::take(&mut line))
    })
}

// Show just the changelog from our release template, never render remote HTML.
fn platform_changelog(body: &str, platform: &str) -> String {
    let heading = |line: &str| {
        matches!(
            line.trim_matches('#').trim().to_ascii_lowercase().as_str(),
            "本版更新" | "更新内容" | "更新日志" | "what's new" | "changelog" | "release notes" // l10n: data
        )
    };
    let start = body.lines().position(|l| heading(l.trim()));
    let mut notes = String::new();
    let mut visible = true;
    let mut grouped = false;
    let mut number = 0usize;
    'lines: for line in body.lines().skip(start.map_or(0, |i| i + 1)) {
        let line = line.trim();
        if start.is_some() && (line.starts_with("## ") || line.starts_with("# ")) {
            break;
        }
        let line = if let Some((show, tail)) = note_section(line, platform) {
            visible = show;
            grouped = true;
            tail
        } else {
            line
        };
        if !visible || line.is_empty() || line.starts_with('|') || line.starts_with("<!--") {
            continue;
        }
        let line = line.trim_start_matches('#').trim();
        for item in compact_notes(line) {
            let mut text = note_text(item);
            // Mirror platform_notes in scripts/changelog.py after hiding section headings.
            if starts_note_number(item) {
                number += 1;
                if grouped && let Some(dot) = text.find('.') {
                    text.replace_range(..dot, &number.to_string());
                }
            }
            if !notes.is_empty() {
                notes.push('\n');
            }
            notes.extend(text.chars().filter(|c| !c.is_control()).take(512));
            if notes.len() >= 16384 {
                notes.push('…');
                break 'lines;
            }
        }
    }
    if notes.is_empty() {
        t().updater.no_notes.into()
    } else {
        notes
    }
}

fn is_preview_version(version: &Version) -> bool {
    preview_suffix(version.pre.as_str())
}

fn preview_suffix(pre: &str) -> bool {
    !matches!(pre, "" | "fix")
}

/// The selected channel is a preference, not the identity of the installed APK.
pub fn is_preview_build() -> bool {
    preview_suffix(env!("CARGO_PKG_VERSION_PRE"))
}

fn release_rank(version: &Version) -> Option<(u8, u64)> {
    match version.pre.as_str() {
        "" => Some((3, 0)),
        "fix" => Some((4, 0)),
        pre => {
            let mut parts = pre.split('.');
            let channel = parts.next().unwrap_or_default();
            let number = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            let rank = match channel {
                "alpha" => 0,
                "beta" => 1,
                "rc" => 2,
                _ => return None,
            };
            Some((rank, number))
        }
    }
}

/// A `-fix` build follows the stable release with the same core version, which
/// semver precedence alone would order before it.
fn cmp_version(a: &Version, b: &Version) -> std::cmp::Ordering {
    if let (Some((ra, na)), Some((rb, nb))) = (release_rank(a), release_rank(b)) {
        (a.major, a.minor, a.patch, ra, na).cmp(&(b.major, b.minor, b.patch, rb, nb))
    } else {
        a.cmp_precedence(b)
    }
}

fn select(body: &[u8], current: &str) -> Result<State> {
    let release: Release = serde_json::from_slice(body).map_err(|_| t().updater.invalid_release)?;
    let tag = release.tag_name.clone();
    let parse = |s: &str| {
        Version::parse(s.strip_prefix('v').unwrap_or(s)).map_err(|_| t().updater.invalid_version)
    };
    let version = parse(&tag)?;
    if release.draft || release.prerelease || is_preview_version(&version) {
        return Ok(State::Empty);
    }
    if cmp_version(&version, &parse(current)?) != std::cmp::Ordering::Greater {
        return Ok(State::Current);
    }
    package_from(release, version.to_string(), None)
}

fn package_from(release: Release, version: String, android: Option<&str>) -> Result<State> {
    let name = if let Some(abi) = android {
        android_filename(&version, abi)
    } else {
        let native = filename(&version, true).ok();
        match native.filter(|n| release.assets.iter().any(|a| &a.name == n)) {
            Some(name) => name,
            None => filename(&version, false)?,
        }
    };
    let Some(asset) = release.assets.into_iter().find(|a| a.name == name) else {
        return Ok(State::Missing(version));
    };
    let tag = release.tag_name;
    let platform = if android.is_some() {
        "android"
    } else {
        std::env::consts::OS
    };
    let notes = platform_changelog(release.body.as_deref().unwrap_or_default(), platform);
    let format = Format::of(&asset.name);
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
        installer: format.launches(),
        tag,
        notes,
        size: asset.size,
        sha256: sha256.to_ascii_lowercase(),
        format,
    }))
}

#[derive(Deserialize)]
struct ManifestEntry {
    platform: String,
    #[serde(default)]
    abis: Vec<String>,
    version: String,
    #[serde(default)]
    version_code: Option<u32>,
    url: String,
    sha256: String,
    size: u64,
    #[serde(default)]
    version_channel: Vec<String>,
    #[serde(default)]
    notes: Option<String>,
}

/// Reads the website manifest. `None` means it says nothing about this machine, so ask GitHub.
/// An entry counts only if its URL is the exact release file this build would download.
fn select_manifest(
    body: &[u8],
    current: &str,
    beta: bool,
    repository: &str,
    android: Option<AndroidBuild<'_>>,
) -> Option<State> {
    let platform = if android.is_some() {
        "android"
    } else {
        std::env::consts::OS
    };
    let entries: Vec<ManifestEntry> = serde_json::from_slice(body).ok()?;
    let current = Version::parse(current).ok()?;
    let channel = if beta { "beta" } else { "stable" };
    let mut known = false;
    let mut best: Option<(Version, bool, ManifestEntry)> = None;
    for entry in entries {
        if entry.platform != platform
            || android.is_some_and(|app| !entry.abis.iter().any(|a| a == app.abi))
            || !entry.version_channel.iter().any(|c| c == channel)
        {
            continue;
        }
        let Ok(version) = Version::parse(entry.version.trim_start_matches('v')) else {
            continue;
        };
        if !beta && is_preview_version(&version) {
            continue;
        }
        let normalized = version.to_string();
        let url = |installer: bool| {
            let name = if let Some(app) = android {
                installer.then(|| android_filename(&normalized, app.abi))
            } else {
                filename(&normalized, installer).ok()
            };
            name.map(|name| {
                format!(
                    "{}/releases/download/v{normalized}/{name}",
                    repository.trim_end_matches('/')
                )
            })
        };
        let native = url(true).is_some_and(|u| u == entry.url);
        if !native && url(false).is_none_or(|u| u != entry.url) {
            continue;
        }
        if entry.sha256.len() != 64
            || !entry.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            || !(4..=MAX_PACKAGE).contains(&entry.size)
        {
            continue;
        }
        known = true;
        let eligible = match android {
            Some(app) => app.can_install(&current, &version, beta, entry.version_code),
            None => cmp_version(&version, &current).is_gt(),
        };
        if !eligible {
            continue;
        }
        let better = best.as_ref().is_none_or(|(v, n, _)| {
            let order = cmp_version(&version, v);
            order == std::cmp::Ordering::Greater
                || (order == std::cmp::Ordering::Equal && native && !*n)
        });
        if better {
            best = Some((version, native, entry));
        }
    }
    let Some((version, _, entry)) = best else {
        return known.then_some(State::Current);
    };
    let name = entry.url.rsplit('/').next().unwrap_or_default();
    let format = Format::of(name);
    Some(State::Available(Package {
        tag: format!("v{version}"),
        version: version.to_string(),
        notes: platform_changelog(entry.notes.as_deref().unwrap_or_default(), platform),
        installer: format.launches(),
        size: entry.size,
        sha256: entry.sha256.to_ascii_lowercase(),
        format,
    }))
}

fn list_candidate<'a>(
    releases: &'a [Release],
    current: &Version,
    beta: bool,
    android: Option<AndroidBuild<'_>>,
) -> Option<(&'a Release, Version)> {
    releases
        .iter()
        .filter_map(|r| {
            if r.draft || (!beta && r.prerelease) {
                return None;
            }
            let tag = if android.is_none() && cfg!(target_os = "macos") && beta && r.prerelease {
                r.tag_name
                    .strip_prefix("mac-")
                    .filter(|tag| tag.starts_with('v'))
                    .unwrap_or(&r.tag_name)
            } else {
                &r.tag_name
            };
            let v = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
            if !beta && is_preview_version(&v) {
                return None;
            }
            // A newer desktop-only release or a different ABI must not mask an APK.
            if let Some(app) = android {
                let name = android_filename(&v.to_string(), app.abi);
                if r.tag_name != format!("v{v}") || !r.assets.iter().any(|a| a.name == name) {
                    return None;
                }
            } else if cmp_version(&v, current) != std::cmp::Ordering::Greater {
                return None;
            }
            Some((r, v))
        })
        .max_by(|(ra, va), (rb, vb)| {
            if let Some(app) = android {
                // A higher preview name can refer to an older, un-installable APK.
                return app
                    .can_install(current, va, beta, ra.android_code())
                    .cmp(&app.can_install(current, vb, beta, rb.android_code()))
                    .then_with(|| cmp_version(va, vb));
            }
            // Desktop-only releases can precede an experimental Mac build in the same feed.
            let compatible = |r: &Release, v: &Version| {
                !cfg!(target_os = "macos")
                    || [true, false].into_iter().any(|native| {
                        filename(&v.to_string(), native)
                            .is_ok_and(|name| r.assets.iter().any(|a| a.name == name))
                    })
            };
            (compatible(ra, va), ra.prerelease)
                .cmp(&(compatible(rb, vb), rb.prerelease))
                .then_with(|| cmp_version(va, vb))
        })
}

/// A full page with no matching Android build needs another request. Once a
/// matching build is found, even the installed version ends the search.
fn select_page(
    body: &[u8],
    current: &str,
    beta: bool,
    android: Option<AndroidBuild<'_>>,
) -> Result<Option<State>> {
    let releases: Vec<Release> =
        serde_json::from_slice(body).map_err(|_| t().updater.invalid_release)?;
    let current = Version::parse(current).map_err(|_| t().updater.invalid_version)?;
    let state = match list_candidate(&releases, &current, beta, android) {
        Some((release, version))
            if android.is_some_and(|app| {
                !app.can_install(&current, &version, beta, release.android_code())
            }) =>
        {
            State::Current
        }
        Some((release, version)) => package_from(
            release.clone(),
            version.to_string(),
            android.map(|app| app.abi),
        )?,
        None if android.is_some() && releases.len() == RELEASES_PER_PAGE => return Ok(None),
        None if android.is_none() && releases.iter().any(|r| !r.draft) => State::Current,
        None => State::Empty,
    };
    Ok(Some(state))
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

/// Cold Android job. No service, user profile, proxy or download is started.
#[cfg(target_os = "android")]
pub fn background_version(cache: &Path, beta: bool) -> Option<String> {
    if !crate::IS_RELEASE {
        return None;
    }
    let worker = Worker::official(
        None,
        beta,
        Default::default(),
        mpsc::channel().0,
        Arc::new(AtomicU8::new(0)),
    );
    worker.android?;
    match worker.query(cache, worker.github_api()).ok()? {
        State::Available(package) => Some(package.version),
        _ => None,
    }
}

struct Worker {
    port: Option<u16>,
    beta: bool,
    android: Option<AndroidBuild<'static>>,
    mirror: crate::preferences::UpdateMirror,
    manifest: String,
    repository: String,
    events: mpsc::Sender<State>,
    cancel: Arc<AtomicU8>,
}
impl Worker {
    fn official(
        port: Option<u16>,
        beta: bool,
        mirror: crate::preferences::UpdateMirror,
        events: mpsc::Sender<State>,
        cancel: Arc<AtomicU8>,
    ) -> Self {
        Self {
            port,
            beta,
            mirror,
            manifest: MANIFEST.into(),
            repository: env!("CARGO_PKG_REPOSITORY").into(),
            android: if cfg!(target_os = "android") {
                android_abi(std::env::consts::ARCH).map(|abi| AndroidBuild {
                    abi,
                    code: option_env!("CLASHLITE_ANDROID_VERSION_CODE")
                        .and_then(|raw| raw.parse().ok())
                        .unwrap_or_default(),
                })
            } else {
                None
            },
            events,
            cancel,
        }
    }

    fn uses_release_list(&self) -> bool {
        self.beta || self.android.is_some()
    }

    fn github_api(&self) -> &'static str {
        if self.uses_release_list() {
            RELEASES_API
        } else {
            API
        }
    }

    #[cfg(target_os = "android")]
    fn fetch(
        &self,
        url: &str,
        path: &Path,
        package: Option<&Package>,
        retries: u8,
        _range_supported: bool,
    ) -> Result<u16> {
        self.fetch_mobile(url, path, package, retries)
    }

    #[cfg(any(target_os = "android", test))]
    fn fetch_mobile(
        &self,
        url: &str,
        path: &Path,
        package: Option<&Package>,
        retries: u8,
    ) -> Result<u16> {
        use std::io::Write;
        let limit = package.map_or(1024 * 1024, |p| p.size);
        let offset = if package.is_some() {
            path.metadata().map_or(0, |m| m.len())
        } else {
            0
        };
        if self.cancel.load(Ordering::Relaxed) != 0 {
            return Err(t().updater.cancelled);
        }
        let local = cfg!(test) && url.starts_with("http://127.0.0.1:");
        let proxy = self
            .port
            .map(|port| ureq::Proxy::new(&format!("http://127.0.0.1:{port}")))
            .transpose()
            .map_err(|_| NETWORK)?;
        let agent = ureq::Agent::config_builder()
            .proxy(proxy)
            .https_only(!local)
            .http_status_as_error(false)
            .max_redirects(5)
            .timeout_global(Some(Duration::from_secs(if package.is_some() {
                600
            } else {
                25
            })))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_body(Some(Duration::from_secs(15)))
            .build()
            .new_agent();
        let mut req = agent
            .get(url)
            .header(
                "User-Agent",
                concat!("Clash-Lite/", env!("CARGO_PKG_VERSION")),
            )
            .header("Accept-Encoding", "identity");
        if offset > 0 {
            req = req.header("Range", format!("bytes={offset}-"));
        }
        let mut response = req.call().map_err(|_| NETWORK)?;
        let status = response.status().as_u16();
        if offset > 0 {
            if matches!(status, 200 | 416) {
                return Err(RANGE);
            }
            if status != 206 {
                return Ok(status);
            }
            let expected = format!("bytes {offset}-{}/{}", limit - 1, limit);
            if response
                .headers()
                .get("Content-Range")
                .and_then(|h| h.to_str().ok())
                != Some(&expected)
            {
                return Err(RANGE);
            }
        } else if status != 200 {
            return Ok(status);
        }
        if response
            .headers()
            .get("Content-Length")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|size| size > limit.saturating_sub(offset))
        {
            return Err(BAD_FILE);
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .append(offset > 0)
            .truncate(offset == 0)
            .open(path)
            .map_err(|_| IO)?;
        let mut meter = Meter {
            at: Instant::now(),
            baseline: offset,
            speed: None,
        };
        let mut last = Instant::now();
        let mut bytes = offset;
        let mut block = [0; 32768];
        let mut reader = response.body_mut().as_reader();
        loop {
            if self.cancel.load(Ordering::Relaxed) != 0 {
                return Err(t().updater.cancelled);
            }
            let n = reader.read(&mut block).map_err(|_| {
                if package.is_some() {
                    INTERRUPTED
                } else {
                    NETWORK
                }
            })?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > limit {
                return Err(BAD_FILE);
            }
            file.write_all(&block[..n]).map_err(|_| IO)?;
            if let Some(p) = package
                && (last.elapsed() >= Duration::from_millis(150) || bytes == limit)
            {
                last = Instant::now();
                let _ = self.events.send(State::Downloading {
                    received: bytes,
                    speed: meter.sample(last, bytes),
                    retries,
                    port: self.port,
                    package: p.clone(),
                });
            }
        }
        if package.is_some() && bytes != limit {
            return Err(INTERRUPTED);
        }
        Ok(status)
    }

    #[cfg(not(target_os = "android"))]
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

    #[cfg(not(target_os = "android"))]
    fn curl(&self) -> Result<std::process::Command> {
        let mut cmd = crate::subscriptions::curl()?;
        cmd.arg("-q");
        if let Some(port) = self.port {
            cmd.args([
                "--proxy",
                &format!("http://127.0.0.1:{port}"),
                "--noproxy",
                "localhost",
            ]);
        }
        cmd.args([
            "--silent",
            "--globoff",
            "--location",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "10",
            "--max-time",
            "25",
            "--user-agent",
            concat!("Clash-Lite/", env!("CARGO_PKG_VERSION")),
        ]);
        Ok(cmd)
    }

    #[cfg(not(target_os = "android"))]
    fn effective_url(&self, url: &str) -> Result<String> {
        let output = self
            .curl()?
            .args([
                "--output",
                "/dev/null",
                "--write-out",
                "%{url_effective}",
                url,
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|_| NETWORK)?;
        let text = String::from_utf8(output.stdout).map_err(|_| NETWORK)?;
        if output.status.success() && text.contains("/tag/") {
            Ok(text)
        } else {
            Err(NETWORK)
        }
    }

    #[cfg(not(target_os = "android"))]
    fn content_length(&self, url: &str) -> Result<u64> {
        let output = self
            .curl()?
            .args(["--head", url])
            .stdin(Stdio::null())
            .output()
            .map_err(|_| NETWORK)?;
        if !output.status.success() {
            return Err(NETWORK);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines()
            .rev()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())
                    .flatten()
            })
            .filter(|n| (4..=MAX_PACKAGE).contains(n))
            .ok_or(NETWORK)
    }

    /// GitHub's API sometimes omits digests or answers 403. SHA256SUMS.txt is the same list the release publishes.
    fn checksums(
        &self,
        dir: &Path,
        tag: &str,
    ) -> Option<std::collections::BTreeMap<String, String>> {
        let url = format!(
            "{}/releases/download/{tag}/SHA256SUMS.txt",
            self.repository.trim_end_matches('/')
        );
        let tmp = tempfile::NamedTempFile::new_in(dir).ok()?;
        if self.fetch(&url, tmp.path(), None, 0, false).ok()? != 200 {
            return None;
        }
        let text = fs::read_to_string(tmp.path()).ok()?;
        let map = text
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let hash = parts.next()?.trim_start_matches('\\');
                let name = parts.next()?.trim_start_matches('*');
                let name = name.rsplit(['/', '\\']).next()?;
                (hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
                    .then(|| (name.to_owned(), hash.to_ascii_lowercase()))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        (!map.is_empty()).then_some(map)
    }

    fn with_checksums(&self, dir: &Path, body: &[u8]) -> Vec<u8> {
        let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(body) else {
            return body.to_vec();
        };
        // Fetch hashes for the chosen tag only, even if it isn't first in the list.
        let tag = if value.is_array() {
            let Ok(releases) = serde_json::from_slice::<Vec<Release>>(body) else {
                return body.to_vec();
            };
            let Ok(current) = Version::parse(env!("CARGO_PKG_VERSION")) else {
                return body.to_vec();
            };
            let Some((release, _)) = list_candidate(&releases, &current, self.beta, self.android)
            else {
                return body.to_vec();
            };
            release.tag_name.clone()
        } else {
            value
                .get("tag_name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let Some(sums) = self.checksums(dir, &tag) else {
            return body.to_vec();
        };
        let fill = |assets: &mut Vec<serde_json::Value>| {
            for asset in assets {
                let missing = asset
                    .get("digest")
                    .and_then(|d| d.as_str())
                    .is_none_or(|d| !d.starts_with("sha256:"));
                if !missing {
                    continue;
                }
                let Some(name) = asset.get("name").and_then(|n| n.as_str()) else {
                    continue;
                };
                if let Some(hash) = sums.get(name) {
                    asset["digest"] = serde_json::Value::String(format!("sha256:{hash}"));
                }
            }
        };
        if let Some(assets) = value.get_mut("assets").and_then(|a| a.as_array_mut()) {
            fill(assets);
        } else if let Some(list) = value.as_array_mut() {
            for release in list.iter_mut().filter(|r| r["tag_name"] == tag) {
                if let Some(assets) = release.get_mut("assets").and_then(|a| a.as_array_mut()) {
                    fill(assets);
                }
            }
        }
        serde_json::to_vec(&value).unwrap_or_else(|_| body.to_vec())
    }

    #[cfg(not(target_os = "android"))]
    fn fallback(&self, dir: &Path) -> Result<Option<State>> {
        let page = match self.effective_url(LATEST_PAGE) {
            Ok(page) => page,
            Err(_) => return Ok(None),
        };
        let Some(tag) = page
            .split("/tag/")
            .nth(1)
            .map(|s| s.trim_end_matches('/').to_owned())
        else {
            return Ok(None);
        };
        let Some(sums) = self.checksums(dir, &tag) else {
            return Ok(None);
        };
        let version = tag.trim_start_matches('v');
        let name = filename(version, true)
            .ok()
            .filter(|name| sums.contains_key(name))
            .or_else(|| filename(version, false).ok())
            .filter(|name| sums.contains_key(name));
        let Some(name) = name else {
            return Ok(None);
        };
        let url = format!(
            "{}/releases/download/{tag}/{name}",
            self.repository.trim_end_matches('/')
        );
        let Ok(size) = self.content_length(&url) else {
            return Ok(None);
        };
        let json = serde_json::json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "assets": [{
                "name": name,
                "size": size,
                "digest": format!("sha256:{}", sums[&name])
            }]
        });
        let bytes = serde_json::to_vec(&json).map_err(|_| IO)?;
        Ok(Some(select(&bytes, env!("CARGO_PKG_VERSION"))?))
    }

    /// Any failure here, including a 404 before Pages is enabled, falls through to GitHub.
    fn read_manifest(&self, dir: &Path) -> Option<State> {
        if self.manifest.is_empty() {
            return None;
        }
        let tmp = tempfile::NamedTempFile::new_in(dir).ok()?;
        if self.fetch(&self.manifest, tmp.path(), None, 0, false) != Ok(200) {
            return None;
        }
        let body = fs::read(tmp.path()).ok()?;
        select_manifest(
            &body,
            env!("CARGO_PKG_VERSION"),
            self.beta,
            &self.repository,
            self.android,
        )
    }

    fn check(&self, dir: &Path, api: &str) -> Result<State> {
        self.resume(dir, self.query(dir, api)?)
    }

    // Scheduled metadata checks must never touch a partial or verified installer.
    fn query(&self, dir: &Path, api: &str) -> Result<State> {
        let manifest = self.read_manifest(dir);
        if let Some(state) = &manifest
            && !matches!(state, State::Current)
        {
            return Ok(state.clone());
        }
        // When the website manifest reports no newer version, verify against
        // GitHub so a stale manifest never hides a newly published release.
        match self.check_github(dir, api) {
            // The newest desktop releases can all lack APKs for this ABI.
            Ok(State::Empty)
                if self.android.is_some() && matches!(manifest, Some(State::Current)) =>
            {
                Ok(State::Current)
            }
            Ok(state) => Ok(state),
            Err(err) if err == t().updater.cancelled => Err(err),
            Err(_) if matches!(manifest, Some(State::Current)) => Ok(State::Current),
            Err(err) => Err(err),
        }
    }

    fn check_github(&self, dir: &Path, api: &str) -> Result<State> {
        let mut url = api.to_owned();
        for page in 1..=MAX_RELEASE_PAGES {
            if let Some(state) = self.github_page(dir, &url)? {
                return Ok(state);
            }
            url = format!("{api}&page={}", page + 1);
        }
        Ok(State::Empty)
    }

    fn github_page(&self, dir: &Path, api: &str) -> Result<Option<State>> {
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
            404 => Ok(Some(State::Empty)),
            #[cfg(not(target_os = "android"))]
            403 | 429 if api == API => self
                .fallback(dir)?
                .map(Some)
                .ok_or(t().updater.rate_limited),
            403 | 429 => Err(t().updater.rate_limited),
            200 => {
                let raw = fs::read(tmp.path()).map_err(|_| IO)?;
                let interpret = |body: &[u8]| {
                    if self.uses_release_list() {
                        select_page(body, env!("CARGO_PKG_VERSION"), self.beta, self.android)
                    } else {
                        select(body, env!("CARGO_PKG_VERSION")).map(Some)
                    }
                };
                match interpret(&raw) {
                    Err(e) if e == t().updater.missing_sha => {
                        interpret(&self.with_checksums(dir, &raw))
                    }
                    other => other,
                }
            }
            _ => Err(NETWORK),
        }
    }

    fn resume(&self, dir: &Path, state: State) -> Result<State> {
        if let State::Available(p) = &state {
            if verified(&p.path(dir)?, p) {
                #[cfg(target_os = "android")]
                p.verify_android(false)?;
                return Ok(State::Ready(p.clone()));
            }
            // Only an earlier explicit download creates this exact identity.
            if p.partial(dir).is_file() {
                return self.download(dir, p);
            }
        }
        Ok(state)
    }

    fn download(&self, dir: &Path, p: &Package) -> Result<State> {
        let base = self.repository.trim_end_matches('/');
        let direct = format!(
            "{}/releases/download/{}/{}",
            base,
            p.tag,
            filename(&p.version, p.installer)?
        );
        // Only the large binary package goes through the acceleration mirror;
        // manifests and digests stay on official endpoints so SHA-256 verification
        // remains tamper-evident.
        let url = self.mirror.rewrite(&direct);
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
        #[cfg(target_os = "android")]
        if let Err(e) = p.verify_android(false) {
            let _ = fs::remove_file(p.path(dir)?);
            return Err(e);
        }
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
    /// The badge follows the offered version, even when a preview user gets a stable fix.
    pub fn is_preview(&self) -> bool {
        Version::parse(&self.version).is_ok_and(|version| is_preview_version(&version))
    }

    /// The foreground Activity owns the installer launch. Derive the file solely
    /// from the verified backend package and check the digest again at hand-off.
    #[cfg(target_os = "android")]
    pub fn verified_android_file(&self, data: &Path) -> Result<String> {
        let path = self.path(&data.join("updates"))?;
        if !crate::IS_RELEASE
            || !self.installer
            || self.format != Format::Apk
            || path.is_symlink()
            || !verified(&path, self)
        {
            return Err(t().update.android_invalid);
        }
        filename(&self.version, true)
    }

    #[cfg(target_os = "android")]
    fn verify_android(&self, open: bool) -> Result<()> {
        if self.format == Format::Apk
            && crate::platform::android::verify_update(
                &filename(&self.version, true)?,
                &self.version,
                open,
            )
        {
            Ok(())
        } else {
            Err(t().update.android_invalid)
        }
    }

    pub fn appimage(&self) -> bool {
        self.format == Format::AppImage
    }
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
        && match p.format {
            Format::Zip | Format::Apk => magic == *b"PK\x03\x04",
            Format::Exe => magic.starts_with(b"MZ"),
            Format::Dmg => dmg_format(path),
            Format::Deb => magic.starts_with(b"!<ar"),
            Format::Rpm => magic == [0xed, 0xab, 0xee, 0xdb],
            Format::AppImage => magic.starts_with(b"\x7fELF"),
        }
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
    // A browser download keeps the quarantine flag. Clearing it lets the user open the image.
    let _ = std::process::Command::new("/usr/bin/xattr")
        .args(["-c"])
        .arg(&path)
        .status();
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

#[cfg(target_os = "linux")]
fn launch_setup(dir: &Path, pkg: &Package) -> Result<()> {
    let path = pkg.path(dir)?;
    if !pkg.installer
        || !path.is_absolute()
        || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
        || !verified(&path, pkg)
    {
        return Err(t().updater.installer_changed);
    }
    use std::os::unix::process::CommandExt;
    match pkg.format {
        Format::Deb | Format::Rpm => {
            if !std::path::Path::new("/usr/bin/pkexec").is_file() {
                return Err(t().updater.no_pkexec);
            }
            let tool = if pkg.format == Format::Deb {
                "dpkg"
            } else {
                "rpm"
            };
            let flag = if pkg.format == Format::Deb {
                "-i"
            } else {
                "-U"
            };
            // A new process group keeps the installer alive after this process exits.
            std::process::Command::new("/usr/bin/pkexec")
                .args([tool, flag])
                .arg(&path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|_| t().updater.installer_open)?;
        }
        Format::AppImage => {
            let mut perm = fs::metadata(&path).map_err(|_| IO)?.permissions();
            use std::os::unix::fs::PermissionsExt;
            perm.set_mode(perm.mode() | 0o755);
            fs::set_permissions(&path, perm).map_err(|_| IO)?;
            std::process::Command::new(&path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|_| t().updater.installer_open)?;
        }
        _ => return Err(t().updater.archive_only),
    }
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
    pub beta: bool,
    pub mirror: crate::preferences::UpdateMirror,
    release: bool,
    pending_check: bool,
    automatic_check: bool,
    dismissed_version: Option<String>,
    dir: PathBuf,
    next: Option<Instant>,
    job: Option<Job>,
    #[cfg(test)]
    fixture_server: Option<String>,
}
impl Manager {
    pub fn new(dir: &Path, prefs: &crate::preferences::Preferences) -> Self {
        Self::from_settings(dir, prefs, crate::IS_RELEASE)
    }

    fn from_settings(dir: &Path, prefs: &crate::preferences::Preferences, release: bool) -> Self {
        let mut manager = Self::with_release(dir, prefs.auto_update_check, release);
        // Restoring a saved channel is not a user-initiated channel switch.
        manager.beta = prefs.update_channel == crate::preferences::UpdateChannel::Beta;
        manager.mirror = prefs.update_mirror;
        manager
    }

    fn with_release(dir: &Path, enabled: bool, release: bool) -> Self {
        let active = release && enabled;
        Self {
            state: if release { State::Idle } else { State::Current },
            prompt: false,
            confirm: false,
            port: None,
            beta: false,
            mirror: crate::preferences::UpdateMirror::default(),
            release,
            pending_check: false,
            automatic_check: false,
            dismissed_version: None,
            dir: dir.join("updates"),
            next: active.then(|| Instant::now() + Duration::from_secs(15)),
            job: None,
            #[cfg(test)]
            fixture_server: None,
        }
    }

    pub fn wait(&self) -> Option<Duration> {
        if !self.release {
            return None;
        }
        if self.job.is_some() {
            Some(Duration::from_millis(150))
        } else {
            self.next
                .map(|t| t.saturating_duration_since(Instant::now()))
        }
    }

    pub fn tick(&mut self, enabled: bool) -> bool {
        if !self.release {
            self.next = None;
            self.pending_check = false;
            return false;
        }
        if !enabled {
            self.next = None;
        } else if self.next.is_none() {
            self.next = Some(Instant::now());
        }
        let mut changed = false;
        if self.job.is_some() {
            loop {
                let message = {
                    let Some(job) = &self.job else { break };
                    job.rx.try_recv()
                };
                match message {
                    Ok(state) => {
                        // A channel switch already asked for a new check. Drop this job's result.
                        if self.pending_check {
                            continue;
                        }
                        if matches!(self.state, State::Checking)
                            && matches!(
                                state,
                                State::Available(_) | State::Ready(_) | State::Downloading { .. }
                            )
                        {
                            let dismissed = matches!(&state, State::Available(p)
                                if self.dismissed_version.as_ref() == Some(&p.version));
                            self.prompt = !self.automatic_check || (enabled && !dismissed);
                        } else if matches!(state, State::Ready(_))
                            && matches!(self.state, State::Downloading { .. } | State::Verifying(_))
                        {
                            self.confirm = !self.prompt;
                        }
                        #[cfg(target_os = "android")]
                        if matches!(state, State::Failed(_))
                            && matches!(self.state, State::Ready(_))
                        {
                            self.prompt = true;
                        }
                        if matches!(state, State::Failed(_)) && self.next.is_some() {
                            self.next = Some(Instant::now() + RETRY_AFTER);
                        }
                        self.state = state;
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if !self.pending_check
                            && matches!(
                                self.state,
                                State::Checking | State::Downloading { .. } | State::Verifying(_)
                            )
                        {
                            self.state = State::Failed(t().updater.task_ended.into());
                            changed = true;
                        }
                        self.job = None;
                        break;
                    }
                }
            }
        }
        if self.job.is_none() && self.pending_check {
            self.pending_check = false;
            self.command(Action::Check);
            return true;
        }
        if self.job.is_none() && self.next.is_some_and(|t| t <= Instant::now()) {
            self.command(Action::Check);
            self.automatic_check = true;
            return true;
        }
        changed
    }

    /// Switching channels drops the in-flight check or download and looks up the new channel.
    pub fn set_beta(&mut self, beta: bool) -> bool {
        if !self.release || self.beta == beta {
            return false;
        }
        self.beta = beta;
        self.dismissed_version = None;
        if self.job.is_some() {
            self.command(Action::Cancel);
            self.pending_check = true;
            return true;
        }
        self.command(Action::Check);
        true
    }

    // Only a package selected by the backend can be installed. Never accept an IPC path.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub fn install(&mut self) -> bool {
        if !self.release {
            return false;
        }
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
        if !self.release {
            self.prompt = false;
            self.confirm = false;
            self.pending_check = false;
            self.next = None;
            return;
        }
        if matches!(action, Action::Foreground) {
            // next is absent when the user disabled automatic checks. Preserve
            // pending downloads, verified installers and unacknowledged prompts.
            if self.next.is_some()
                && self.job.is_none()
                && !self.prompt
                && !self.confirm
                && matches!(
                    self.state,
                    State::Idle
                        | State::Empty
                        | State::Current
                        | State::Missing(_)
                        | State::Failed(_)
                        | State::Available(_)
                )
            {
                self.command(Action::Check);
                self.automatic_check = true;
            }
            return;
        }
        if matches!(action, Action::Dismiss | Action::Details) {
            if matches!(action, Action::Dismiss)
                && let State::Available(pkg) = &self.state
            {
                self.dismissed_version = Some(pkg.version.clone());
            }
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
                self.automatic_check = false;
                self.confirm = false;
                if self.next.is_some() {
                    self.next = Some(Instant::now() + CHECK_EVERY);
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
            #[cfg(target_os = "android")]
            Action::Install => {
                let State::Ready(pkg) = &self.state else {
                    return;
                };
                let pkg = pkg.clone();
                self.prompt = false;
                self.confirm = false;
                // Keep Ready while handing off so a successful launch does not prompt twice.
                let dir = self.dir.clone();
                let (events, rx) = mpsc::channel();
                let cancel = Arc::new(AtomicU8::new(0));
                let stopped = cancel.clone();
                let handle = thread::spawn(move || {
                    let result = pkg.path(&dir).and_then(|path| {
                        if !verified(&path, &pkg) {
                            return Err(BAD_FILE);
                        }
                        if stopped.load(Ordering::Relaxed) != 0 {
                            return Err(INTERRUPTED);
                        }
                        pkg.verify_android(true)
                    });
                    let _ = events.send(match result {
                        Ok(()) => State::Ready(pkg),
                        Err(e) => State::Failed(describe(e)),
                    });
                });
                self.job = Some(Job { rx, cancel, handle });
                return;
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
        let worker = Worker::official(self.port, self.beta, self.mirror, events, cancel.clone());
        let api = worker.github_api();
        #[cfg(test)]
        let (worker, api) = match self.fixture_server.clone() {
            Some(repository) => (
                Worker {
                    manifest: format!("{repository}/update.json"),
                    repository,
                    ..worker
                },
                "unused",
            ),
            None => (worker, api),
        };
        let handle = thread::spawn(move || {
            let result = fs::create_dir_all(&dir)
                .map_err(|_| IO)
                .and_then(|_| match &package {
                    None => worker.check(&dir, api),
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
