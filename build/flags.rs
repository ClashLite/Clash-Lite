use flate2::{Compression, write::ZlibEncoder};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;

/// Compresses every ISO 3166-1 alpha-2 `assets/flags/*.svg` individually with
/// zlib into `$OUT_DIR/flags.bin` and emits a sorted binary-search index in
/// `$OUT_DIR/flags.rs`. Compressing per file keeps the bundle small (~550 KiB)
/// while letting the UI inflate only visible flags without holding all raw
/// SVGs in memory.
pub fn generate(flags_dir: &Path, out_dir: &Path) {
    println!("cargo:rerun-if-changed={}", flags_dir.display());
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in fs::read_dir(flags_dir).expect("read assets/flags") {
        let entry = entry.expect("flag dir entry");
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("svg") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.len() != 2 || !stem.bytes().all(|b| b.is_ascii_lowercase()) {
            continue;
        }
        let raw = fs::read(&path).expect("read flag svg");
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&raw).expect("compress flag svg");
        let compressed = encoder.finish().expect("finish flag svg compression");
        entries.push((stem.to_owned(), compressed));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut blob = Vec::new();
    let mut index = String::new();
    writeln!(
        index,
        "pub(crate) const FLAG_INDEX: &[([u8; 2], u32, u32)] = &["
    )
    .unwrap();
    for (code, bytes) in &entries {
        let offset = u32::try_from(blob.len()).expect("flags blob fits in u32");
        let len = u32::try_from(bytes.len()).expect("flag entry fits in u32");
        blob.extend_from_slice(bytes);
        writeln!(index, "    (*b\"{code}\", {offset}, {len}),").unwrap();
    }
    writeln!(index, "];").unwrap();
    writeln!(
        index,
        "pub(crate) const FLAGS_BLOB: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/flags.bin\"));"
    )
    .unwrap();

    fs::write(out_dir.join("flags.bin"), blob).expect("write flags.bin");
    fs::write(out_dir.join("flags.rs"), index).expect("write flags.rs");
}
