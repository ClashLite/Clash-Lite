//! Only the current OS list is bundled. Profiles share immutable downloads but
//! choose their own active revision and bind the proxy target at render time.

use super::{Active, LIMIT, Preset, Result, Value, cached, digest, store, t, valid_hash};
use std::{collections::HashSet, env::consts::OS, path::Path};

#[cfg(windows)]
const BUILTIN: &str = include_str!("../../assets/smart/windows.yaml");
#[cfg(target_os = "macos")]
const BUILTIN: &str = include_str!("../../assets/smart/macos.yaml");
#[cfg(target_os = "android")]
const BUILTIN: &str = include_str!("../../assets/smart/android.yaml");
#[cfg(target_os = "linux")]
const BUILTIN: &str = include_str!("../../assets/smart/linux.yaml");

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Names {
    china: Vec<String>,
    international: Vec<String>,
}

fn parse(raw: &str, platform: &str) -> Result<Names> {
    let invalid = t().smart.invalid;
    let names: Names = serde_yaml::from_str(raw).map_err(|_| invalid)?;
    let mut seen = HashSet::new();
    for group in [&names.china, &names.international] {
        if group.is_empty() || group.len() > 2048 {
            return Err(invalid);
        }
        for name in group {
            let key = name.to_ascii_lowercase();
            let stem = key.strip_suffix(".exe").unwrap_or(&key);
            // Mirror the generator's checks at the download boundary. A shared
            // runtime name would reroute unrelated apps using the same executable.
            if (platform == "android"
                && (!name.contains('.')
                    || name.split('.').any(|part| {
                        !part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                            || !part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    })))
                || key.ends_with(".exe") != (platform == "windows")
                || !name.starts_with(|c: char| c.is_alphanumeric())
                || name.chars().count() > 127
                || !name.chars().all(|c| {
                    c.is_ascii_alphanumeric()
                        || ('\u{4e00}'..='\u{9fff}').contains(&c)
                        || " ._-".contains(c)
                })
                || crate::routing::validate_process(name).is_err()
                || matches!(
                    stem,
                    "chrome"
                        | "msedge"
                        | "firefox"
                        | "safari"
                        | "chromium"
                        | "brave"
                        | "opera"
                        | "msedgewebview2"
                        | "webview2"
                        | "node"
                        | "java"
                        | "javaw"
                        | "python"
                        | "python3"
                        | "pythonw"
                        | "git"
                        | "curl"
                        | "wget"
                        | "electron"
                        | "svchost"
                        | "system"
                        | "cmd"
                        | "powershell"
                        | "pwsh"
                        | "bash"
                        | "sh"
                        | "zsh"
                        | "clashlite"
                        | "concord"
                )
                || !seen.insert(key)
            {
                return Err(invalid);
            }
        }
    }
    Ok(names)
}

pub(super) fn append(active: &Active, dir: &Path, rules: &mut Vec<Value>) -> Result<()> {
    let names = cached(dir, &active.app_revision)
        .and_then(|raw| parse(&raw, OS).ok())
        .map_or_else(|| parse(BUILTIN, OS), Ok)?;
    append_names(
        names,
        active.settings.preset,
        &active.settings.target,
        rules,
    );
    Ok(())
}

fn append_names(names: Names, preset: Preset, proxy: &str, rules: &mut Vec<Value>) {
    let mainland = preset == Preset::Mainland;
    for (group, direct) in [(names.china, mainland), (names.international, !mainland)] {
        let target = if direct { "DIRECT" } else { proxy };
        rules.extend(
            group
                .into_iter()
                .map(|name| Value::String(format!("PROCESS-NAME,{name},{target}"))),
        );
    }
}

#[test]
fn android_package_lists_swap_targets_with_the_preset() {
    let raw = include_str!("../../assets/smart/android.yaml");
    for (preset, cn, other) in [
        (Preset::Mainland, "DIRECT", "Pick"),
        (Preset::Overseas, "Pick", "DIRECT"),
    ] {
        let names = parse(raw, "android").unwrap();
        let mut rules = Vec::new();
        append_names(names, preset, "Pick", &mut rules);
        assert!(rules.contains(&Value::String(format!("PROCESS-NAME,com.tencent.mm,{cn}"))));
        assert!(rules.contains(&Value::String(format!(
            "PROCESS-NAME,org.telegram.messenger,{other}"
        ))));
    }
    for bad in [
        "wechat",
        "bad..package",
        "com.5app",
        "com.bad-name",
        "org.telegram.messenger",
    ] {
        assert!(parse(&raw.replace("com.tencent.mm", bad), "android").is_err());
    }
}

pub(super) fn refresh(
    dir: &Path,
    entry: &serde_json::Value,
    old: &str,
    download: &impl Fn(&str) -> Result<Vec<u8>>,
) -> Result<String> {
    let invalid = t().smart.invalid;
    let path = format!("applications/{OS}.yaml");
    let hash = entry["sha256"]
        .as_str()
        .filter(|s| valid_hash(s))
        .ok_or(invalid)?;
    if entry["path"] != path {
        return Err(invalid);
    }
    // An empty revision selects the built-in list, including after a remote rollback.
    if digest(BUILTIN.replace("\r\n", "\n").as_bytes()) == hash {
        return Ok(String::new());
    }
    if old != hash || cached(dir, old).is_none() {
        let bytes = download(&path)?;
        if bytes.len() > LIMIT || digest(&bytes) != hash {
            return Err(invalid);
        }
        let names = parse(std::str::from_utf8(&bytes).map_err(|_| invalid)?, OS)?;
        if entry["count"].as_u64() != Some((names.china.len() + names.international.len()) as u64) {
            return Err(invalid);
        }
        store(dir, &bytes, hash)?;
    }
    Ok(hash.to_owned())
}

#[test]
fn all_bundled_platform_lists_are_valid() {
    for (platform, raw) in [
        ("windows", include_str!("../../assets/smart/windows.yaml")),
        ("macos", include_str!("../../assets/smart/macos.yaml")),
        ("android", include_str!("../../assets/smart/android.yaml")),
        ("linux", include_str!("../../assets/smart/linux.yaml")),
    ] {
        parse(raw, platform).unwrap();
    }
}
