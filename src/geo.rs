//! GeoSite and GeoIP databases. Updated copies live in `geo/` with their hashes recorded after the
//! core accepted them; anything missing or altered falls back to the hash-pinned bundled files.
use crate::i18n::t;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

// Only protect local activation and staging. Downloads and core validation
// happen before the lock and must never hold up an offline startup.
static STORE: std::sync::Mutex<()> = std::sync::Mutex::new(());

type Result<T> = std::result::Result<T, &'static str>;

pub const SITE: &str = "GeoSite.dat";
pub const MMDB: &str = "Country.mmdb";
pub const DEFAULT_SITE: &str =
    "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat";
pub const DEFAULT_MMDB: &str =
    "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/country.mmdb";
#[cfg(not(target_os = "android"))]
const MAX: &str = "200M";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    /// Seconds since 1970 of the installed update; 0 means the bundled data is used.
    #[serde(default)]
    pub updated: u64,
    #[serde(default)]
    pub reset_at: u64,
    #[serde(default)]
    pub hashes: BTreeMap<String, String>,
    // Legacy metadata uses geo/ directly. The alternate slot is geo/alternate/.
    #[serde(default)]
    alternate: bool,
    /// Custom sources; empty means the defaults.
    #[serde(default)]
    pub site_url: String,
    #[serde(default)]
    pub mmdb_url: String,
}

/// Only a running HTTP proxy can trigger an unattended download.
pub fn due(days: u8, updated: u64, retry_at: u64, now: u64) -> bool {
    matches!(days, 1 | 7 | 30)
        && now >= retry_at
        && (updated == 0 || now.saturating_sub(updated) >= u64::from(days) * 86400)
}

#[test]
fn scheduled_updates_require_opt_in_and_respect_backoff() {
    assert!(!due(0, 0, 0, u64::MAX));
    assert!(!due(2, 0, 0, u64::MAX));
    assert!(due(7, 0, 0, 1));
    for days in [1, 7, 30] {
        let at = 100 + u64::from(days) * 86400;
        assert!(!due(days, 100, 0, at - 1));
        assert!(!due(days, 100, at + 1, at));
        assert!(due(days, 100, 0, at));
    }
}

fn folder(dir: &Path) -> PathBuf {
    dir.join("geo")
}

impl Meta {
    pub fn load(dir: &Path) -> Self {
        fs::read(folder(dir).join("geo.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }
    fn save(&self, dir: &Path) -> Result<()> {
        let io = || t().geo.io;
        let mut tmp = tempfile::NamedTempFile::new_in(folder(dir)).map_err(|_| io())?;
        serde_json::to_writer(&mut tmp, self).map_err(|_| io())?;
        tmp.persist(folder(dir).join("geo.json"))
            .map_err(|_| io())?;
        Ok(())
    }
    fn active_dir(&self, dir: &Path) -> PathBuf {
        if self.alternate {
            folder(dir).join("alternate")
        } else {
            folder(dir)
        }
    }
    /// The updated copy of `name` when it is still exactly what was installed.
    fn verified(&self, dir: &Path, name: &str) -> Option<(PathBuf, String)> {
        let expected = self.hashes.get(name)?;
        let path = self.active_dir(dir).join(name);
        crate::core::digest(&path)
            .is_ok_and(|sha| &sha == expected)
            .then(|| (path, expected.clone()))
    }
}

/// Puts the databases the core will load into its working directory, taking
/// bundled copies from `exe`'s directory (or `dir/geo_bundled` on Android).
pub fn stage(exe: &Path, dir: &Path) -> Result<()> {
    stage_needed(exe, dir, true, true)
}

/// Puts only the requested geo databases into `dir`, taking bundled copies
/// from `exe`'s directory (or `dir/geo_bundled` on Android).
/// Existing verified files in `dir` are left untouched.
pub fn stage_needed(exe: &Path, dir: &Path, need_site: bool, need_mmdb: bool) -> Result<()> {
    if !need_site && !need_mmdb {
        return Ok(());
    }
    #[cfg(target_os = "android")]
    {
        // Standalone ADB tests have no JVM. Use the APK assets staged next to
        // the test core and still verify every digest against geodata.lock.
        #[cfg(test)]
        if crate::platform::android::data_dir().is_none() {
            return stage_needed_from_dir(exe.parent().unwrap_or(dir), dir, need_site, need_mmdb);
        }
        let _ = exe;
        let bundled = crate::platform::android::data_dir()
            .map(crate::platform::android::bundled_geo_dir)
            .unwrap_or_else(|| dir.join("geo_bundled"));
        let _ = crate::platform::android::extract_bundled_geo(&bundled);
        stage_needed_from_dir(&bundled, dir, need_site, need_mmdb)
    }
    #[cfg(not(target_os = "android"))]
    stage_needed_from_dir(exe.parent().unwrap_or(dir), dir, need_site, need_mmdb)
}

/// Puts the databases the core will load into its working directory, taking
/// bundled copies from `bundled_dir` (which differs from `exe`'s directory on
/// platforms like Android where `nativeLibraryDir` only holds shared objects).
pub fn stage_from_dir(bundled_dir: &Path, dir: &Path) -> Result<()> {
    stage_needed_from_dir(bundled_dir, dir, true, true)
}

/// Puts only the requested geo databases into `dir`, taking bundled copies
/// from `bundled_dir`. Existing verified files in `dir` are left untouched.
pub fn stage_needed_from_dir(
    bundled_dir: &Path,
    dir: &Path,
    need_site: bool,
    need_mmdb: bool,
) -> Result<()> {
    if !need_site && !need_mmdb {
        return Ok(());
    }
    let entries: Vec<(&str, &str)> = include_str!("../scripts/geodata.lock")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            let sha = fields.next()?;
            let needed = match name {
                SITE => need_site,
                MMDB => need_mmdb,
                _ => true,
            };
            needed.then_some((name, sha))
        })
        .collect();
    if entries.is_empty() {
        return Ok(());
    }
    stage_entries(bundled_dir, dir, &entries)
}

fn stage_entries(bundled_dir: &Path, dir: &Path, entries: &[(&str, &str)]) -> Result<()> {
    let _guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let meta = Meta::load(dir);
    // The core validated a pair. Never mix a corrupted update with one bundled file.
    let verified: Option<Vec<_>> = entries
        .iter()
        .map(|(name, _)| meta.verified(dir, name))
        .collect();
    let sources = verified.unwrap_or_else(|| {
        entries
            .iter()
            .map(|&(name, bundled)| (bundled_dir.join(name), bundled.to_owned()))
            .collect()
    });
    for (&(name, _), (src, expected)) in entries.iter().zip(sources) {
        let dest = dir.join(name);
        if crate::core::digest(&dest).is_ok_and(|sha| sha == expected) {
            continue;
        }
        let mut file = match fs::File::open(&src) {
            Ok(f) => f,
            Err(_) => {
                #[cfg(target_os = "android")]
                {
                    #[cfg(test)]
                    if crate::platform::android::data_dir().is_none() {
                        return Err(crate::i18n::t().core.geodata_missing);
                    }
                    let _ = crate::platform::android::extract_bundled_geo(bundled_dir);
                    fs::File::open(&src).map_err(|_| crate::i18n::t().core.geodata_missing)?
                }
                #[cfg(not(target_os = "android"))]
                {
                    return Err(crate::i18n::t().core.geodata_missing);
                }
            }
        };
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| t().geo.io)?;
        std::io::copy(&mut file, &mut tmp).map_err(|_| t().geo.io)?;
        if crate::core::digest(tmp.path()).map_err(|_| t().geo.io)? != expected {
            return Err(crate::i18n::t().core.geodata_corrupt);
        }
        tmp.persist(dest).map_err(|_| t().geo.io)?;
    }
    Ok(())
}

/// An empty edit keeps the last successful source on either platform.
pub fn source(typed: &str, saved: &str) -> String {
    let typed = typed.trim();
    if typed.is_empty() { saved } else { typed }.to_owned()
}

/// Mobile entries are public data sources, never credential storage.
pub fn public_source(url: &str) -> bool {
    url.is_empty()
        || (url.len() <= 2048
            && !url.chars().any(char::is_control)
            && url::Url::parse(url).is_ok_and(|u| {
                u.scheme() == "https"
                    && u.has_host()
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.fragment().is_none()
            }))
}

pub fn valid_source(url: &str) -> bool {
    url.is_empty() || url::Url::parse(url).is_ok_and(|u| u.scheme() == "https" && u.has_host())
}

/// Downloads both databases, through the local proxy when one runs, then installs them.
pub fn update(exe: &Path, dir: &Path, site: &str, mmdb: &str, proxy: Option<u16>) -> Result<u64> {
    if !valid_source(site) || !valid_source(mmdb) {
        return Err(t().geo.source);
    }
    fs::create_dir_all(dir).map_err(|_| t().geo.io)?;
    let work = tempfile::tempdir_in(dir).map_err(|_| t().geo.io)?;
    for (name, url, default) in [(SITE, site, DEFAULT_SITE), (MMDB, mmdb, DEFAULT_MMDB)] {
        download(
            if url.is_empty() { default } else { url },
            &work.path().join(name),
            proxy,
        )?;
    }
    install(exe, dir, work.path(), site, mmdb)
}

#[cfg(any(target_os = "android", test))]
fn android_download_status(code: i32) -> Result<()> {
    let geo = &t().geo;
    match code {
        200 => Ok(()),
        -5 | 408 | 504 => Err(geo.timeout),
        -4 | 404 | 410 => Err(geo.bad_source),
        -3 => Err(geo.too_large),
        -2 => Err(geo.tls),
        429 => Err(geo.limited),
        _ => Err(geo.download),
    }
}

#[cfg(target_os = "android")]
fn download(url: &str, dest: &Path, proxy: Option<u16>) -> Result<()> {
    let response = crate::platform::android::request(
        url,
        proxy,
        proxy.is_none(),
        concat!("ClashLite/", env!("CARGO_PKG_VERSION")),
        120,
        200 * 1024 * 1024,
        Some(if dest.file_name().is_some_and(|name| name == SITE) {
            crate::platform::android::progress::Kind::GeoSite
        } else {
            crate::platform::android::progress::Kind::GeoIp
        }),
    )
    .map_err(|_| t().geo.download)?;
    android_download_status(response.status)?;
    if fs::metadata(response.body.path())
        .map_err(|_| t().geo.io)?
        .len()
        == 0
    {
        return Err(t().geo.invalid);
    }
    // The shared installer verifies both databases with Concord before activation.
    response.body.persist(dest).map_err(|_| t().geo.io)?;
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn download(url: &str, dest: &Path, proxy: Option<u16>) -> Result<()> {
    let mut cmd = crate::subscriptions::curl().map_err(|_| t().geo.download)?;
    cmd.args([
        "-q",
        "--globoff",
        "--fail",
        "--silent",
        "--location",
        "--max-redirs",
        "5",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "15",
        "--max-time",
        "600",
        "--max-filesize",
        MAX,
        "--output",
    ])
    .arg(dest);
    if let Some(port) = proxy {
        cmd.args([
            "--noproxy",
            "",
            "--proxy",
            &format!("http://127.0.0.1:{port}"),
        ]);
    }
    cmd.arg("--").arg(url);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let ok = cmd.status().is_ok_and(|s| s.success());
    if !ok || fs::metadata(dest).map_or(0, |m| m.len()) == 0 {
        return Err(t().geo.download);
    }
    Ok(())
}

/// Lets the core load the new pair in `work`, then moves them into place. On failure the
/// previously used files stay untouched.
fn install(exe: &Path, dir: &Path, work: &Path, site: &str, mmdb: &str) -> Result<u64> {
    crate::core::check_geo(exe, work)?;
    activate(dir, work, site, mmdb)
}

fn activate(dir: &Path, work: &Path, site: &str, mmdb: &str) -> Result<u64> {
    let _guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let mut meta = Meta::load(dir);
    let old = meta.active_dir(dir);
    meta.alternate = !meta.alternate;
    let next = meta.active_dir(dir);
    fs::create_dir_all(&next).map_err(|_| t().geo.io)?;
    for name in [SITE, MMDB] {
        let src = work.join(name);
        let sha = crate::core::digest(&src).map_err(|_| t().geo.io)?;
        let tmp = tempfile::NamedTempFile::new_in(&next).map_err(|_| t().geo.io)?;
        fs::copy(&src, tmp.path()).map_err(|_| t().geo.io)?;
        if crate::core::digest(tmp.path()).map_err(|_| t().geo.io)? != sha {
            return Err(t().geo.io);
        }
        tmp.persist(next.join(name)).map_err(|_| t().geo.io)?;
        meta.hashes.insert(name.into(), sha);
    }
    meta.updated = crate::subscriptions::now();
    meta.reset_at = 0;
    meta.site_url = site.into();
    meta.mmdb_url = mmdb.into();
    // The atomic metadata rename is the commit point.
    meta.save(dir)?;
    for name in [SITE, MMDB] {
        let _ = fs::remove_file(old.join(name));
    }
    Ok(meta.updated)
}

/// Returns to the bundled databases, keeping the chosen sources.
pub fn reset(dir: &Path) -> Result<()> {
    let _guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let mut meta = Meta::load(dir);
    meta.hashes.clear();
    meta.alternate = false;
    meta.updated = 0;
    meta.reset_at = crate::subscriptions::now();
    fs::create_dir_all(folder(dir)).map_err(|_| t().geo.io)?;
    meta.save(dir)?;
    for name in [SITE, MMDB] {
        let _ = fs::remove_file(folder(dir).join(name));
        let _ = fs::remove_file(folder(dir).join("alternate").join(name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_pair_install_preserves_both_previous_databases() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let work = tempfile::tempdir().unwrap();
        for name in [SITE, MMDB] {
            fs::write(work.path().join(name), format!("old-{name}")).unwrap();
        }
        activate(dir, work.path(), "old", "").unwrap();
        let before = Meta::load(dir);
        fs::write(work.path().join(SITE), b"replacement").unwrap();
        // Simulate loss of the second input between core validation and activation.
        fs::remove_file(work.path().join(MMDB)).unwrap();
        assert_eq!(activate(dir, work.path(), "new", ""), Err(t().geo.io));
        let after = Meta::load(dir);
        assert_eq!(before, after);
        for name in [SITE, MMDB] {
            let (saved, _) = after
                .verified(dir, name)
                .expect("previous pair must be usable");
            assert_eq!(fs::read_to_string(saved).unwrap(), format!("old-{name}"));
        }
        fs::write(work.path().join(MMDB), b"replacement-country").unwrap();
        activate(dir, work.path(), "new", "").unwrap();
        let after = Meta::load(dir);
        assert_eq!(after.site_url, "new");
        for name in [SITE, MMDB] {
            let (saved, _) = after.verified(dir, name).unwrap();
            assert_eq!(
                fs::read(saved).unwrap(),
                fs::read(work.path().join(name)).unwrap()
            );
        }
    }

    #[test]
    fn corrupt_download_falls_back_as_a_pair_and_reset_clears_both_slots() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let bundled = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        for name in [SITE, MMDB] {
            fs::write(work.path().join(name), format!("update-{name}")).unwrap();
            fs::write(bundled.path().join(name), format!("bundled-{name}")).unwrap();
        }
        let site = crate::core::digest(&bundled.path().join(SITE)).unwrap();
        let mmdb = crate::core::digest(&bundled.path().join(MMDB)).unwrap();
        let stage_pair =
            || stage_entries(bundled.path(), dir, &[(SITE, &site), (MMDB, &mmdb)]).unwrap();
        activate(dir, work.path(), "example", "").unwrap();
        stage_pair();
        for name in [SITE, MMDB] {
            assert_eq!(
                fs::read_to_string(dir.join(name)).unwrap(),
                format!("update-{name}")
            );
        }
        let active = Meta::load(dir).active_dir(dir);
        fs::write(active.join(MMDB), b"truncated").unwrap();
        stage_pair();
        for name in [SITE, MMDB] {
            assert_eq!(
                fs::read_to_string(dir.join(name)).unwrap(),
                format!("bundled-{name}")
            );
        }
        fs::write(folder(dir).join(SITE), b"aborted").unwrap();
        reset(dir).unwrap();
        for name in [SITE, MMDB] {
            assert!(!active.join(name).exists());
            assert!(!folder(dir).join(name).exists());
        }
        assert_eq!(Meta::load(dir).site_url, "example");
    }

    #[test]
    fn android_geo_errors_are_distinct_and_partial_content_is_refused() {
        let geo = &t().geo;
        assert_eq!(android_download_status(200), Ok(()));
        for (code, reason) in [
            (-5, geo.timeout),
            (408, geo.timeout),
            (504, geo.timeout),
            (-4, geo.bad_source),
            (404, geo.bad_source),
            (410, geo.bad_source),
            (-3, geo.too_large),
            (-2, geo.tls),
            (429, geo.limited),
            (-1, geo.download),
            (206, geo.download),
            (500, geo.download),
        ] {
            assert_eq!(android_download_status(code), Err(reason));
        }
    }

    #[test]
    fn sources_must_be_https() {
        assert!(valid_source(""));
        assert!(valid_source(DEFAULT_SITE));
        assert!(!valid_source("http://example.org/geosite.dat"));
        assert!(!valid_source("file:///etc/passwd"));
    }

    #[test]
    fn edits_preserve_blank_sources_and_reject_private_mobile_urls() {
        assert_eq!(source(" \n", DEFAULT_SITE), DEFAULT_SITE);
        assert_eq!(
            source(" https://qa.invalid/data ", DEFAULT_SITE),
            "https://qa.invalid/data"
        );
        assert_eq!(source("", ""), "");
        assert!(public_source("") && public_source(DEFAULT_SITE) && public_source(DEFAULT_MMDB));
        for endpoint in [
            "http://qa.invalid",
            "https://key@qa.invalid/q",
            "https://a:b@qa.invalid/",
            "https://qa.invalid/#private",
            "https://qa.invalid/\nfolder",
            "file:///test",
        ] {
            assert!(!public_source(endpoint));
        }
        assert!(!public_source(&format!(
            "https://qa.invalid/{}",
            "a".repeat(2048)
        )));
    }

    #[test]
    fn altered_updates_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder(dir.path())).unwrap();
        fs::write(folder(dir.path()).join(SITE), b"data").unwrap();
        let mut meta = Meta::default();
        meta.hashes.insert(
            SITE.into(),
            crate::core::digest(&folder(dir.path()).join(SITE)).unwrap(),
        );
        meta.save(dir.path()).unwrap();
        let meta = Meta::load(dir.path());
        assert!(meta.verified(dir.path(), SITE).is_some());
        fs::write(folder(dir.path()).join(SITE), b"changed").unwrap();
        assert!(meta.verified(dir.path(), SITE).is_none());
        reset(dir.path()).unwrap();
        let reset = Meta::load(dir.path());
        assert!(reset.hashes.is_empty());
        assert!(reset.reset_at > 0);
        assert!(!due(1, reset.reset_at, 0, reset.reset_at + 60));
    }

    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord with bundled geodata"]
    fn live_install_accepts_bundled_and_rolls_back_corrupt() {
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        for name in [SITE, MMDB] {
            fs::copy(exe.with_file_name(name), work.path().join(name)).unwrap();
        }
        assert!(install(&exe, dir.path(), work.path(), "", "").is_ok());
        let meta = Meta::load(dir.path());
        assert!(meta.updated > 0 && meta.hashes.len() == 2);
        stage(&exe, dir.path()).unwrap();
        // A truncated database is refused and the installed pair stays in use.
        let bad = tempfile::tempdir().unwrap();
        fs::copy(exe.with_file_name(SITE), bad.path().join(SITE)).unwrap();
        fs::write(bad.path().join(MMDB), b"not a database").unwrap();
        assert!(install(&exe, dir.path(), bad.path(), "", "").is_err());
        assert_eq!(Meta::load(dir.path()), meta);
        // A tampered update falls back to the bundled copy.
        fs::write(meta.active_dir(dir.path()).join(MMDB), b"tampered").unwrap();
        stage(&exe, dir.path()).unwrap();
        assert_eq!(
            crate::core::digest(&dir.path().join(MMDB)).unwrap(),
            crate::core::digest(&exe.with_file_name(MMDB)).unwrap()
        );
    }

    #[test]
    fn stage_entries_uses_separate_bundled_dir_and_rejects_bad_digest() {
        let bundled = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let payload = b"synthetic-geo-data";
        let file = bundled.path().join("Synthetic.dat");
        fs::write(&file, payload).unwrap();
        let sha = crate::core::digest(&file).unwrap();

        assert!(stage_entries(bundled.path(), dir.path(), &[("Synthetic.dat", &sha)]).is_ok());
        assert_eq!(fs::read(dir.path().join("Synthetic.dat")).unwrap(), payload);

        let bad_dir = tempfile::tempdir().unwrap();
        assert_eq!(
            stage_entries(
                bundled.path(),
                bad_dir.path(),
                &[("Synthetic.dat", &"0".repeat(64))]
            ),
            Err(crate::i18n::t().core.geodata_corrupt)
        );
        assert!(!bad_dir.path().join("Synthetic.dat").exists());
    }

    #[test]
    fn stage_needed_from_dir_skips_all_io_when_neither_needed() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        assert_eq!(
            stage_needed_from_dir(&missing, dir.path(), false, false),
            Ok(())
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
