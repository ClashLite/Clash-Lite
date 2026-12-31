//! Store only a randomly named key in the OS vault. Never pass secrets in arguments.
use super::{Files, Result, Source, locked};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use std::sync::{Arc, Mutex};

type Id = [u8; 16];
#[cfg(any(target_os = "linux", target_os = "macos"))]
const SERVICE: &str = "app.clashlite.desktop.subscriptions";
const PREFIX: &str = "vault:v1:";
fn error() -> &'static str {
    let strings = &crate::i18n::t().subscription;
    if cfg!(any(target_os = "android", all(windows, test))) {
        strings.unlock_failed_android
    } else {
        strings.unlock_failed
    }
}
type Cache = Vec<(Id, Arc<LessSafeKey>)>;
static KEYS: Mutex<Cache> = Mutex::new(Vec::new());

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}
fn decode(s: &str) -> Result<Vec<u8>> {
    if s.len() > 40000 || !s.is_ascii() || !s.len().is_multiple_of(2) {
        return Err(error());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| error()))
        .collect()
}

#[cfg(target_os = "macos")]
fn access(id: &str, store: Option<&str>) -> Result<String> {
    use security_framework::passwords::{get_generic_password, set_generic_password};
    if let Some(key) = store {
        set_generic_password(SERVICE, id, key.as_bytes()).map_err(|_| error())?;
    }
    String::from_utf8(get_generic_password(SERVICE, id).map_err(|_| error())?).map_err(|_| error())
}

#[cfg(target_os = "linux")]
fn access(id: &str, store: Option<&str>) -> Result<String> {
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut command = Command::new("secret-tool");
    if store.is_some() {
        command.args(["store", "--label=Clash Lite"]);
    } else {
        command.arg("lookup");
    }
    let mut child = command
        .args(["application", SERVICE, "key-id", id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| error())?;
    let start = Instant::now();
    let mut run = || -> std::io::Result<String> {
        let mut stdin = child.stdin.take().unwrap();
        if let Some(key) = store {
            stdin.write_all(key.as_bytes())?;
        }
        drop(stdin);
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(std::io::Error::other(error()));
                }
                let mut out = String::new();
                child
                    .stdout
                    .take()
                    .unwrap()
                    .take(128)
                    .read_to_string(&mut out)?;
                return Ok(out.trim_end().to_owned());
            }
            if start.elapsed() > Duration::from_secs(12) {
                return Err(std::io::Error::other(error()));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    };

    let result = run();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error());
    }
    if store.is_some() {
        access(id, None)
    } else {
        result.map_err(|_| error())
    }
}
#[cfg(any(target_os = "android", test))]
static ANDROID_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

#[cfg(any(target_os = "android", test))]
pub fn set_android_dir(dir: &std::path::Path) {
    let _ = ANDROID_DIR.set(dir.join("vault"));
}

#[cfg(any(target_os = "android", test))]
fn file_access(dir: &std::path::Path, id: &str, store: Option<&str>) -> Result<String> {
    use std::io::Write;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error());
    }
    let path = dir.join(format!("{id}.key"));
    if let Some(key) = store {
        std::fs::create_dir_all(dir).map_err(|_| error())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| error())?;
        tmp.write_all(key.as_bytes()).map_err(|_| error())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tmp.as_file()
                .set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(|_| error())?;
        }
        tmp.persist(&path).map_err(|_| error())?;
        return Ok(key.to_owned());
    }
    let raw = std::fs::read_to_string(&path).map_err(|_| error())?;
    let trimmed = raw.trim().to_owned();
    if trimmed.is_empty() {
        return Err(error());
    }
    Ok(trimmed)
}

#[cfg(any(target_os = "android", all(windows, test)))]
fn access(id: &str, store: Option<&str>) -> Result<String> {
    let dir = ANDROID_DIR.get().ok_or_else(error)?;
    file_access(dir, id, store)
}
fn cache(id: Id, bytes: &[u8]) -> Result<Arc<LessSafeKey>> {
    let key = Arc::new(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, bytes).map_err(|_| error())?,
    ));
    let mut keys = KEYS.lock().map_err(|_| error())?;
    keys.retain(|(existing, _)| existing != &id);
    keys.push((id, key.clone()));
    Ok(key)
}
fn cached(id: Id) -> Option<Arc<LessSafeKey>> {
    KEYS.lock()
        .ok()?
        .iter()
        .find(|(k, _)| k == &id)
        .map(|(_, v)| v.clone())
}
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| error())?;
    Ok(bytes)
}
pub fn create(previous: Option<Id>) -> Result<Id> {
    if let Some(id) = previous
        && let Ok(value) = access(&hex(&id), None)
    {
        cache(id, &decode(&value)?)?;
        return Ok(id);
    }
    let id = random::<16>()?;
    let bytes = random::<32>()?;
    let value = hex(&bytes);
    if access(&hex(&id), Some(&value))? != value {
        return Err(error());
    }
    cache(id, &bytes)?;
    Ok(id)
}
pub(crate) fn is_locked(files: &Files) -> bool {
    let catalog = &files.profiles;
    catalog
        .items
        .iter()
        .chain(catalog.removed.iter().map(|r| &r.profile))
        .chain(catalog.superseded.iter().map(|r| &r.profile))
        .any(|p| {
            matches!(&p.source,Source::Remote(url) if locked(url))
                || p.routes.rule_sets.iter().any(|set| locked(&set.url))
        })
}
// Undo and pending cleanup records are serialized alongside active subscriptions.
fn persisted_profiles(catalog: &mut super::Catalog) -> impl Iterator<Item = &mut super::Profile> {
    catalog
        .items
        .iter_mut()
        .chain(catalog.removed.iter_mut().map(|r| &mut r.profile))
        .chain(catalog.superseded.iter_mut().map(|r| &mut r.profile))
}

// Preserve the v1 subscription AAD. A rule set uses a distinct, name-bound
// context so ciphertext cannot be swapped with another set or the subscription.
fn visit_links(
    profile: &mut super::Profile,
    mut visit: impl FnMut(&mut String, &[u8]) -> Result<()>,
) -> Result<()> {
    let id = profile.id.to_le_bytes();
    if let Source::Remote(url) = &mut profile.source {
        visit(url, &id)?;
    }
    #[cfg(any(target_os = "android", test))]
    for set in &mut profile.routes.rule_sets {
        let aad = [id.as_slice(), b"rule-set:", set.name.as_bytes()].concat();
        visit(&mut set.url, &aad)?;
    }
    Ok(())
}

pub(crate) fn sealed(files: &Files, id: Id) -> Result<Files> {
    let mut snapshot = files.clone();
    for p in persisted_profiles(&mut snapshot.profiles) {
        visit_links(p, |url, aad| {
            if locked(url) {
                return Ok(());
            }
            // Ensure anything written can also be decoded within the vault limit.
            if url.len() > 20_000 - 12 - 16 {
                return Err(error());
            }
            let key = cached(id).ok_or(error())?;
            let nonce = random::<12>()?;
            let mut data = url.as_bytes().to_vec();
            key.seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad),
                &mut data,
            )
            .map_err(|_| error())?;
            *url = format!("{PREFIX}{}{}", hex(&nonce), hex(&data));
            Ok(())
        })?;
    }
    Ok(snapshot)
}
pub(crate) fn unlock_on_startup(files: &mut Files) -> Result<()> {
    unlock(files).map_err(|_| {
        let service = &crate::i18n::t().service;
        if cfg!(any(target_os = "android", all(windows, test))) {
            service.links_locked_android
        } else {
            service.links_locked
        }
    })
}

pub(crate) fn unlock(files: &mut Files) -> Result<()> {
    let Some(id) = files.prefs.vault else {
        return if is_locked(files) {
            Err(error())
        } else {
            Ok(())
        };
    };
    let key = match cached(id) {
        Some(key) => key,
        None => cache(id, &decode(&access(&hex(&id), None)?)?)?,
    };
    let mut next = files.profiles.clone();
    for p in persisted_profiles(&mut next) {
        visit_links(p, |url, aad| {
            let Some(payload) = url.strip_prefix(PREFIX) else {
                return Ok(());
            };
            let mut data = decode(payload)?;
            let (nonce, cipher) = data.split_at_mut_checked(12).ok_or(error())?;
            let clear = key
                .open_in_place(
                    Nonce::try_assume_unique_for_key(nonce).map_err(|_| error())?,
                    Aad::from(aad),
                    cipher,
                )
                .map_err(|_| error())?;
            *url = std::str::from_utf8(clear).map_err(|_| error())?.to_owned();
            Ok(())
        })?;
    }
    files.profiles = next;
    Ok(())
}
#[test]
fn link_protection_covers_pending_and_superseded_removals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.yaml");
    std::fs::write(&path, "proxies: []").unwrap();
    let mut files = Files::default();
    files.profiles.migrate(&path);
    let id = [86; 16];
    cache(id, &[73; 32]).unwrap();
    files.prefs.vault = Some(id);
    let original = files.profiles.items[0].clone();
    for index in 1..=3 {
        let mut card = original.clone();
        card.id = index;
        card.source = Source::Remote(format!("https://example.invalid/remote-{index}"));
        card.routes.rule_sets.push(crate::routing::RuleSet {
            name: "synthetic".into(),
            url: format!("https://example.invalid/rules-{index}"),
            behavior: "domain".into(),
            format: "text".into(),
        });
        if index == 1 {
            files.profiles.items[0] = card;
        } else {
            files.profiles.items.push(card);
        }
    }
    for index in [3, 2] {
        files.profiles = files
            .profiles
            .apply(super::Operation::Remove(index), dir.path(), &path)
            .unwrap();
    }
    assert_eq!(files.profiles.superseded.len(), 1);
    let protected = sealed(&files, id).unwrap();
    // Check before serialization too, since Windows protects remote sources separately.
    assert!(
        persisted_profiles(&mut protected.clone().profiles)
            .all(|p| matches!(&p.source, Source::Remote(url) if locked(url))
                && p.routes.rule_sets.iter().all(|set| locked(&set.url)))
    );
    let saved = serde_json::to_string(&protected).unwrap();
    assert!(!saved.contains("example.invalid"));
    let mut reopened: Files = serde_json::from_str(&saved).unwrap();
    let mut removed_only = reopened.clone();
    removed_only.profiles.items.clear();
    assert!(is_locked(&removed_only));
    unlock(&mut reopened).unwrap();
    assert!(!is_locked(&reopened));
    reopened.profiles = reopened.profiles.undo_remove(false).unwrap();
    assert_eq!(
        reopened.profiles.link(2).as_deref(),
        Some("https://example.invalid/remote-2")
    );
    assert_eq!(
        reopened.profiles.items[1].routes.rule_sets[0].url,
        "https://example.invalid/rules-2"
    );
}

#[cfg(test)]
#[test]
fn rejects_tampering_and_preserves_legacy() {
    let mut files = Files::default();
    let path = tempfile::NamedTempFile::new().unwrap();
    files.profiles.migrate(path.path());
    let original = "https://example.invalid/feed?token=synthetic";
    files.profiles.items[0].source = Source::Remote(original.into());
    unlock(&mut files).unwrap();
    let key = [42; 16];
    cache(key, &[99; 32]).unwrap();
    files.prefs.vault = Some(key);
    let rule_url = "https://example.invalid/rules?token=fixture";
    files.profiles.items[0]
        .routes
        .rule_sets
        .push(crate::routing::RuleSet {
            name: "fixture".into(),
            url: rule_url.into(),
            behavior: "domain".into(),
            format: "text".into(),
        });
    let mut stored = sealed(&files, key).unwrap();
    assert!(!serde_json::to_string(&stored).unwrap().contains(rule_url));
    let mut swapped = stored.clone();
    swapped.profiles.items[0].routes.rule_sets[0].name = "other".into();
    assert!(unlock(&mut swapped).is_err());
    assert!(is_locked(&swapped));
    assert!(is_locked(&stored));
    stored.profiles.items[0].interval = Some(1);
    assert_eq!(stored.profiles.claim_due(u64::MAX), None);
    assert_eq!(stored.profiles.refresh_wait(u64::MAX), None);
    let mut altered = stored.clone();
    altered.profiles.items[0].id += 1;
    assert!(unlock(&mut altered).is_err() && is_locked(&altered));
    unlock(&mut stored).unwrap();
    assert_eq!(stored.profiles.link(1).as_deref(), Some(original));
    assert_eq!(stored.profiles.items[0].routes.rule_sets[0].url, rule_url);
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
#[ignore = "requires a disposable Secret Service session or hosted macOS keychain"]
fn isolated_secret_service() {
    assert_eq!(std::env::var("LITE_TEST_BUS").as_deref(), Ok("isolated"));
    #[cfg(target_os = "macos")]
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    let dir = std::path::PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap());
    assert!(
        dir.canonicalize()
            .unwrap()
            .starts_with(std::env::temp_dir().canonicalize().unwrap())
    );
    let snapshot = dir.join("snapshot.json");
    let url = "https://example.invalid/feed?synthetic";
    if snapshot.exists() {
        let mut stored: Files = serde_json::from_slice(&std::fs::read(snapshot).unwrap()).unwrap();
        assert!(is_locked(&stored));
        unlock(&mut stored).unwrap();
        assert_eq!(stored.profiles.link(1).as_deref(), Some(url));
        return;
    }
    let mut files = Files::default();
    let local = tempfile::NamedTempFile::new().unwrap();
    files.profiles.migrate(local.path());
    files.profiles.items[0].source = Source::Remote(url.into());
    let id = create(None).unwrap();
    #[cfg(target_os = "macos")]
    struct Cleanup(Id);
    #[cfg(target_os = "macos")]
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = security_framework::passwords::delete_generic_password(SERVICE, &hex(&self.0));
        }
    }
    #[cfg(target_os = "macos")]
    let _cleanup = Cleanup(id);
    files.prefs.vault = Some(id);
    let data = serde_json::to_string(&sealed(&files, id).unwrap()).unwrap();
    assert!(!data.contains(url));
    std::fs::write(snapshot, data).unwrap();
    assert!(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "subscriptions::vault::isolated_secret_service"
            ])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn android_file_vault_roundtrips_and_rejects_bad_ids() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    let key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let stored = file_access(&vault_dir, "deadbeef00112233", Some(key)).unwrap();
    assert_eq!(stored, key);
    let loaded = file_access(&vault_dir, "deadbeef00112233", None).unwrap();
    assert_eq!(loaded, key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(vault_dir.join("deadbeef00112233.key"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert!(file_access(&vault_dir, "../escape", Some(key)).is_err());
    assert!(file_access(&vault_dir, "", None).is_err());
    assert!(file_access(&vault_dir, "0000", None).is_err());
}
