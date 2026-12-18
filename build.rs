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
        let obj =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("macos-proxy.o");
        println!("cargo:rerun-if-changed=src/network/macos.m");
        assert!(
            std::process::Command::new("xcrun")
                .args([
                    "clang",
                    "-arch",
                    arch,
                    "-fobjc-arc",
                    "-mmacosx-version-min=13.0",
                    "-c",
                    "src/network/macos.m",
                    "-o"
                ])
                .arg(&obj)
                .status()
                .expect("macOS clang")
                .success()
        );
        println!("cargo:rustc-link-arg={}", obj.display());
        for framework in ["Foundation", "Security", "SystemConfiguration"] {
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
    let (_, sha) = entries
        .filter_map(|line| line.split_once(' '))
        .find(|(name, _)| *name == asset)
        .expect("No bundled Concord for target");
    println!("cargo:rustc-env=CONCORD_VERSION={version}");
    println!("cargo:rustc-env=CONCORD_SHA256={sha}");
    #[cfg(windows)]
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .compile()
        .unwrap();
}
