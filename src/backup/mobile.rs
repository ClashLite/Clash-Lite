//! Bounded Android hand-off for the desktop archive format. Neither profile
//! bodies nor subscription links pass through JSON IPC.
use super::{Bundle, Files, PROFILES, Result, t};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const LIMIT: usize = 32 * 1024 * 1024;
pub const FILE_PREFIX: &str = "export-";

pub struct Staged {
    pub file: tempfile::NamedTempFile,
    pub count: usize,
    pub skipped: usize,
    pub links: usize,
}

fn folder(data: &Path) -> Result<PathBuf> {
    let cache = data.parent().ok_or(t().backup.write_failed)?.join("cache");
    if cache.is_symlink() {
        return Err(t().backup.write_failed);
    }
    let dir = cache.join("backup-export");
    if dir.is_symlink() {
        return Err(t().backup.write_failed);
    }
    Ok(dir)
}

/// Only the dedicated cache folder is eligible. Run once before the first export.
pub fn cleanup(data: &Path) {
    let Ok(dir) = folder(data) else {
        return;
    };
    if let Some(cache) = dir.parent() {
        let incoming = cache.join("picked");
        if !incoming.is_symlink()
            && let Ok(files) = fs::read_dir(incoming)
        {
            for entry in files.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_file())
                    && entry
                        .file_name()
                        .to_str()
                        .and_then(|n| n.strip_suffix("-restore-backup.json"))
                        .is_some_and(|ts| ts.len() == 13 && ts.bytes().all(|b| b.is_ascii_digit()))
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
    let Ok(files) = fs::read_dir(dir) else {
        return;
    };
    for entry in files.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_file())
            && entry
                .file_name()
                .to_str()
                .is_some_and(|s| s.starts_with(FILE_PREFIX) && s.ends_with(".json"))
        {
            let _ = fs::remove_file(path);
        }
    }
}

struct Limited<'a> {
    writer: &'a mut dyn Write,
    left: usize,
    overflow: bool,
}
impl Write for Limited<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.left {
            self.overflow = true;
            return Err(io::Error::other("archive size"));
        }
        let n = self.writer.write(buf)?;
        self.left -= n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

fn encode(writer: &mut dyn Write, bundle: &Bundle, limit: usize) -> Result<()> {
    let mut output = Limited {
        writer,
        left: limit,
        overflow: false,
    };
    if serde_json::to_writer(&mut output, bundle).is_err() {
        return Err(if output.overflow {
            t().backup.too_large
        } else {
            t().backup.write_failed
        });
    }
    output.flush().map_err(|_| t().backup.write_failed)
}

pub fn stage(files: &Files, data: &Path, links: bool) -> Result<Staged> {
    let error = t().backup.write_failed;
    let dir = folder(data)?;
    fs::create_dir_all(&dir).map_err(|_| error)?;
    let (bundle, skipped) = collect(files, links)?;
    let mut file = tempfile::Builder::new()
        .prefix(FILE_PREFIX)
        .suffix(".json")
        .tempfile_in(&dir)
        .map_err(|_| error)?;
    encode(&mut io::BufWriter::new(file.as_file_mut()), &bundle, LIMIT)?;
    Ok(Staged {
        file,
        count: bundle.profiles.len(),
        skipped,
        links: bundle.profiles.iter().filter(|p| p.link.is_some()).count(),
    })
}

fn collect(files: &Files, links: bool) -> Result<(Bundle, usize)> {
    let (profiles, skipped) = files.profiles.export_bounded(links, LIMIT)?;
    if profiles.len() > PROFILES {
        return Err(t().backup.too_many);
    }
    Ok((Bundle::with_profiles(files, profiles), skipped))
}

/// A partial upload must never evict a good remote copy via the retention policy.
pub(crate) fn remote_bytes(files: &Files, links: bool) -> Result<Vec<u8>> {
    let (bundle, skipped) = collect(files, links)?;
    if skipped != 0 {
        return Err(t().backup.read_failed);
    }
    let mut data = Vec::new();
    encode(&mut data, &bundle, LIMIT)?;
    Ok(data)
}

pub fn preview(path: &Path) -> Result<Bundle> {
    let mut data = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT as u64 + 1).read_to_end(&mut data))
        .map_err(|_| t().backup.read_failed)?;
    preview_bytes(&data)
}

pub(crate) fn preview_bytes(data: &[u8]) -> Result<Bundle> {
    if data.len() > LIMIT {
        return Err(t().backup.too_large);
    }
    // A header on its own must not reset a user's settings.
    #[derive(serde::Deserialize)]
    struct Sections {
        prefs: Option<serde::de::IgnoredAny>,
        dns: Option<serde::de::IgnoredAny>,
    }
    let sections: Sections = serde_json::from_slice(data).map_err(|_| t().backup.invalid)?;
    let mut bundle = super::from_slice(data)?;
    if sections.prefs.is_none() && sections.dns.is_none() && bundle.profiles.is_empty() {
        return Err(t().backup.invalid);
    }
    // A desktop backup cannot enable LAN access or change the phone's VPN whitelist.
    bundle.prefs.allow_lan = false;
    bundle.bypass.clear();
    Ok(bundle)
}

pub fn summary(bundle: &Bundle) -> (u64, usize, usize) {
    (
        bundle.created,
        bundle.profiles.len(),
        bundle.profiles.iter().filter(|p| p.link.is_some()).count(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subscriptions::Catalog;
    fn root() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("files");
        fs::create_dir(&data).unwrap();
        (tmp, data)
    }
    #[test]
    fn only_the_mobile_temp_file_is_removed_on_cancel_and_restart() {
        let (_tmp, data) = root();
        let staged = stage(&Files::default(), &data, false).unwrap();
        let file = staged.file.path().to_owned();
        assert!(file.is_file());
        assert_eq!(summary(&preview(&file).unwrap()).1, 0);
        drop(staged);
        assert!(!file.exists());
        let dir = folder(&data).unwrap();
        fs::write(dir.join("other.json"), "keep").unwrap();
        fs::write(dir.join("export-interrupted.json"), "fake").unwrap();
        cleanup(&data);
        assert!(dir.join("other.json").exists());
        assert!(!dir.join("export-interrupted.json").exists());
    }
    #[test]
    fn bounded_preview_rejects_bad_data_and_keeps_settings_local() {
        let (_tmp, data) = root();
        let path = data.join("input.json");
        for raw in [
            "",
            "{",
            r#"{"format":"clash-lite-backup","version":1}"#,
            r#"{"format":"clash-lite-backup","version":99,"prefs":{}}"#,
        ] {
            fs::write(&path, raw).unwrap();
            assert!(preview(&path).is_err());
        }
        let mut bundle = Bundle::new(&Files::default(), false).0;
        bundle.prefs.allow_lan = true;
        bundle.bypass.push("local.test".into());
        bundle.prefs.vault = Some([3; 16]);
        super::super::write(&path, &bundle).unwrap();
        let previewed = preview(&path).unwrap();
        assert!(!previewed.prefs.allow_lan && previewed.bypass.is_empty());
        assert!(previewed.settings(Default::default()).0.vault.is_none());
        let mut out = vec![];
        assert_eq!(encode(&mut out, &bundle, 16), Err(t().backup.too_large));
        assert!(out.len() <= 16);
        let len = serde_json::to_vec(&bundle).unwrap().len();
        out.clear();
        encode(&mut out, &bundle, len).unwrap();
        assert_eq!(out.len(), len);
        fs::File::create(&path)
            .unwrap()
            .set_len(LIMIT as u64 + 1)
            .unwrap();
        assert_eq!(preview(&path).err(), Some(t().backup.too_large));
    }
    #[test]
    fn mobile_staged_profile_keeps_configuration_without_exporting_device_keys() {
        let (_tmp, data) = root();
        let path = data.join("profile.yaml");
        fs::write(
            &path,
            "proxies: [{name: QA, type: socks5, server: 127.0.0.1, port: 9}]\nrules: [MATCH]",
        )
        .unwrap();
        let mut files = Files::default();
        files.profiles.migrate(&path);
        files.prefs.vault = Some([7; 16]);
        let staged = stage(&files, &data, false).unwrap();
        assert_eq!(staged.count, 1);
        assert_eq!(staged.links, 0);
        let restored = preview(staged.file.path()).unwrap();
        assert!(restored.prefs.vault.is_none());
        assert!(restored.profiles[0].config.contains("name: QA"));
        assert!(files.profiles.export_bounded(false, 1).is_err());
    }
    #[test]
    fn restoring_a_batch_deduplicates_links_within_the_same_archive() {
        let (_tmp, data) = root();
        let source = serde_json::json!({"name":"local QA","config":"proxies: []","link":"https://test.invalid/synthetic"});
        let saved = serde_json::from_value(serde_json::json!([source.clone(), source])).unwrap();
        let restored = Catalog::default()
            .restore_with(saved, &data, Path::new(""), false)
            .unwrap();
        assert_eq!(restored.cards().len(), 1);
    }
}
