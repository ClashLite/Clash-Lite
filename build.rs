#[path = "build/i18n.rs"]
mod i18n;

fn main() {
    i18n::generate(
        std::path::Path::new("locales"),
        &std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("strings.rs"),
    );
    println!("cargo:rerun-if-changed=scripts/concord.lock");
    let target = std::env::var("TARGET").unwrap();
    if target.ends_with("apple-darwin") {
        let arch = if target.starts_with("aarch64") {
            "arm64"
        } else {
            "x86_64"
        };
        let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let obj = out_dir.join("macos-proxy.o");
        let ui_obj = out_dir.join("macos-ui.o");
        let helper = out_dir.join("macos-proxy-helper");
        println!("cargo:rerun-if-changed=src/network/macos.m");
        println!("cargo:rerun-if-changed=src/network/macos_proxy_helper.m");
        println!("cargo:rerun-if-changed=src/network/macos_proxy_rules.h");
        println!("cargo:rerun-if-changed=src/ui/macos.m");
        assert!(
            std::process::Command::new("xcrun")
                .args([
                    "clang",
                    "-arch",
                    arch,
                    "-fobjc-arc",
                    "-mmacosx-version-min=13.0",
                    "-Wall",
                    "-Wextra",
                    "-c",
                    "src/network/macos.m",
                    "-o"
                ])
                .arg(&obj)
                .status()
                .expect("macOS clang")
                .success()
        );
        assert!(
            std::process::Command::new("xcrun")
                .args([
                    "clang",
                    "-arch",
                    arch,
                    "-fobjc-arc",
                    "-mmacosx-version-min=13.0",
                    "-O2",
                    "-Wall",
                    "-Wextra",
                    "src/network/macos_proxy_helper.m",
                    "-framework",
                    "Foundation",
                    "-framework",
                    "Security",
                    "-framework",
                    "SystemConfiguration",
                    "-o",
                ])
                .arg(&helper)
                .status()
                .expect("macOS proxy helper clang")
                .success()
        );
        let digest = std::process::Command::new("/usr/bin/shasum")
            .args(["-a", "256"])
            .arg(&helper)
            .output()
            .expect("shasum helper");
        assert!(digest.status.success());
        let sha = String::from_utf8(digest.stdout)
            .expect("utf8 shasum")
            .split_whitespace()
            .next()
            .expect("helper sha256")
            .to_owned();
        assert_eq!(sha.len(), 64);
        println!("cargo:rustc-env=MACOS_PROXY_HELPER_SHA256={sha}");
        println!(
            "cargo:rustc-env=MACOS_PROXY_HELPER_BIN={}",
            helper.display()
        );
        println!("cargo:rustc-link-arg={}", obj.display());
        assert!(
            std::process::Command::new("xcrun")
                .args([
                    "clang",
                    "-arch",
                    arch,
                    "-fobjc-arc",
                    "-mmacosx-version-min=13.0",
                    "-Wall",
                    "-Wextra",
                    "-c",
                    "src/ui/macos.m",
                    "-o"
                ])
                .arg(&ui_obj)
                .status()
                .expect("macOS ui clang")
                .success()
        );
        println!("cargo:rustc-link-arg={}", ui_obj.display());
        for framework in [
            "AppKit",
            "CoreGraphics",
            "Foundation",
            "Security",
            "SystemConfiguration",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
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
