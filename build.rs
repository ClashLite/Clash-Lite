fn main() {
    println!("cargo:rerun-if-changed=scripts/concord.lock");
    let target = std::env::var("TARGET").unwrap();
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
