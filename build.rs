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
    println!("cargo:rerun-if-changed=assets/mark.png");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let mut reader = png::Decoder::new(std::io::Cursor::new(include_bytes!("assets/mark.png")))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(
        (info.width, info.height, info.color_type),
        (64, 64, png::ColorType::Rgba)
    );
    std::fs::write(
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("tray.rgba"),
        pixels,
    )
    .unwrap();
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .compile()
        .unwrap();
}
