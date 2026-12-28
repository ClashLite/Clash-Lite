#[path = "build/flags.rs"]
mod flags;
#[path = "build/i18n.rs"]
mod i18n;
#[path = "build/macos.rs"]
mod macos;

fn main() {
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    i18n::generate(std::path::Path::new("locales"), &out_dir.join("strings.rs"));
    flags::generate(std::path::Path::new("assets/flags"), &out_dir);
    println!("cargo:rerun-if-env-changed=CLASHLITE_OFFICIAL_RELEASE");
    let is_release = std::env::var("CLASHLITE_OFFICIAL_RELEASE").ok().as_deref() == Some("1");
    let build_time = local_build_time();
    let pkg_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let display_version = if is_release {
        pkg_version
    } else {
        format!("{build_time} dev")
    };
    println!(
        "cargo:rustc-env=CLASHLITE_IS_RELEASE={}",
        if is_release { "1" } else { "0" }
    );
    println!("cargo:rustc-env=CLASHLITE_BUILD_TIME={build_time}");
    println!("cargo:rustc-env=CLASHLITE_DISPLAY_VERSION={display_version}");

    println!("cargo:rerun-if-changed=scripts/concord.lock");
    println!("cargo:rerun-if-changed=scripts/concord-android.lock");
    let target = std::env::var("TARGET").unwrap();
    if target.ends_with("apple-darwin") {
        macos::build(
            &target,
            &std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()),
        );
    }
    let lock_text = if target.ends_with("android") {
        include_str!("scripts/concord-android.lock")
    } else {
        include_str!("scripts/concord.lock")
    };
    let mut entries = lock_text.lines();
    let version = entries.next().unwrap();
    let suffix = if target.ends_with("windows-msvc") {
        ".exe"
    } else {
        ""
    };
    let ver_dot = version.replace('+', ".");
    let exact_asset = format!("concord-{ver_dot}-{target}{suffix}");
    let fallback_asset = match target.as_str() {
        "aarch64-linux-android" => Some(format!("concord-{ver_dot}-aarch64-unknown-linux-musl")),
        "x86_64-linux-android" => Some(format!("concord-{ver_dot}-x86_64-unknown-linux-musl")),
        _ => None,
    };
    let locked_entries: Vec<(&str, &str)> =
        entries.filter_map(|line| line.split_once(' ')).collect();
    let lock_sha = locked_entries
        .iter()
        .find(|(name, _)| *name == exact_asset)
        .or_else(|| {
            fallback_asset
                .as_deref()
                .and_then(|fb| locked_entries.iter().find(|(name, _)| *name == fb))
        })
        .map(|(_, sha)| *sha);
    println!("cargo:rerun-if-env-changed=CLASHLITE_CONCORD_SHA256");
    // macOS packaging may ad-hoc sign an unsigned upstream core before building;
    // embed that signed binary's digest so runtime verification matches the app bundle.
    // Custom/local Android builds may also supply CLASHLITE_CONCORD_SHA256 directly.
    let sha = match std::env::var("CLASHLITE_CONCORD_SHA256") {
        Ok(raw) if !raw.trim().is_empty() => {
            let normalized = raw.trim().to_ascii_lowercase();
            assert!(
                normalized.len() == 64 && normalized.bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid CLASHLITE_CONCORD_SHA256"
            );
            normalized
        }
        _ => lock_sha.expect("No bundled Concord for target").to_owned(),
    };
    println!("cargo:rustc-env=CONCORD_VERSION={version}");
    println!("cargo:rustc-env=CONCORD_SHA256={sha}");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        winresource::WindowsResource::new()
            .set_icon("icons/icon.ico")
            .compile()
            .unwrap();
    }
}

/// Formats the current build time in the build host's local timezone (`YYYY-MM-DD HH:MM`),
/// falling back to UTC (`YYYY-MM-DD HH:MM UTC`) if the platform clock tool is unavailable.
fn local_build_time() -> String {
    let out = if cfg!(windows) {
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "Get-Date -Format 'yyyy-MM-dd HH:mm'",
            ])
            .output()
            .ok()
    } else {
        std::process::Command::new("date")
            .arg("+%Y-%m-%d %H:%M")
            .output()
            .ok()
    };
    if let Some(output) = out
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !text.is_empty() {
            return text;
        }
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        tod / 3_600,
        (tod % 3_600) / 60
    )
}
