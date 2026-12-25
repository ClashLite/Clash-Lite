#[path = "build/i18n.rs"]
mod i18n;
#[path = "build/macos.rs"]
mod macos;

fn main() {
    i18n::generate(
        std::path::Path::new("locales"),
        &std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("strings.rs"),
    );
    println!("cargo:rerun-if-changed=scripts/concord.lock");
    let target = std::env::var("TARGET").unwrap();
    if target.ends_with("apple-darwin") {
        macos::build(
            &target,
            &std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()),
        );
    }
    let mut entries = include_str!("scripts/concord.lock").lines();
    let version = entries.next().unwrap();
    let suffix = if target.ends_with("windows-msvc") {
        ".exe"
    } else {
        ""
    };
    let asset = format!("concord-{}-{target}{suffix}", version.replace('+', "."));
    println!("cargo:rerun-if-env-changed=CLASHLITE_CONCORD_SHA256");
    let (_, lock_sha) = entries
        .filter_map(|line| line.split_once(' '))
        .find(|(name, _)| *name == asset)
        .expect("No bundled Concord for target");
    // macOS packaging may ad-hoc sign an unsigned upstream core before building;
    // embed that signed binary's digest so runtime verification matches the app bundle.
    let sha = match std::env::var("CLASHLITE_CONCORD_SHA256") {
        Ok(raw) if !raw.trim().is_empty() => {
            let normalized = raw.trim().to_ascii_lowercase();
            assert!(
                normalized.len() == 64 && normalized.bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid CLASHLITE_CONCORD_SHA256"
            );
            normalized
        }
        _ => lock_sha.to_owned(),
    };
    println!("cargo:rustc-env=CONCORD_VERSION={version}");
    println!("cargo:rustc-env=CONCORD_SHA256={sha}");
    #[cfg(windows)]
    println!("cargo:rerun-if-changed=icons/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("icons/icon.ico")
        .compile()
        .unwrap();
}
