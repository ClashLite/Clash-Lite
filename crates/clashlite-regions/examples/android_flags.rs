//! Build-only rasterization of desktop flags and site marks for Android. Keep SVG
//! parsing and source files out of the app, including the VPN process.
use resvg::{tiny_skia, usvg};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

fn render(svg: &[u8], width: u32, height: u32) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default(), &usvg::Resolvers::default())?;
    let mut canvas = tiny_skia::Pixmap::new(width, height).ok_or("invalid image dimensions")?;
    let transform = tiny_skia::Transform::from_scale(
        width as f32 / tree.size().width(),
        height as f32 / tree.size().height(),
    );
    resvg::render(&tree, transform, &mut canvas.as_mut());
    if canvas.pixels().iter().all(|p| p.alpha() == 0) {
        return Err("empty drawable".into());
    }
    Ok(canvas.encode_png()?)
}

// Apple, Microsoft, Google and GitHub already have Android vector resources.
// Render the remaining desktop marks here, including Gemini's clipped gradients.
fn service_marks(output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/marks");
    for id in ["youtube", "x", "chatgpt", "gemini"] {
        let mut svg = fs::read_to_string(root.join(format!("{id}.svg")))?;
        if id == "youtube" {
            // Same fill as the desktop site_icons palette. Other black marks adapt at draw time.
            svg = svg.replacen("<path ", "<path fill=\"#ff0033\" ", 1);
        }
        fs::write(
            output.join(format!("mark_{id}.png")),
            render(svg.as_bytes(), 96, 96)?,
        )?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/flags");
    let dir = std::env::args_os()
        .nth(1)
        .ok_or("missing output directory")?;
    let output = Path::new(&dir);
    let drawable = output.join("res/drawable-nodpi");
    let sources = output.join("java/app/clashlite/ui");
    fs::create_dir_all(&drawable)?;
    fs::create_dir_all(&sources)?;
    service_marks(&drawable)?;
    let mut codes = Vec::new();
    for entry in fs::read_dir(&root)? {
        let path = entry?.path();
        let Some(code) = path.file_stem().and_then(|v| v.to_str()) else {
            continue;
        };
        if path.extension().is_some_and(|s| s == "svg")
            && code.len() == 2
            && code.bytes().all(|c| c.is_ascii_lowercase())
            && code != "xx"
        {
            codes.push(code.to_owned());
        }
    }
    codes.sort();
    if codes.is_empty() {
        return Err("no flag sources".into());
    }
    let mut kotlin = String::from(
        "// Generated from assets/flags by clashlite-regions.\npackage app.clashlite.ui\n\nimport app.clashlite.R\n\ninternal fun flagResource(code: String): Int? = when (code) {\n",
    );
    // Some territories share the same artwork. Compare PNG bytes, preserving
    // separate region codes and translated names without duplicate drawables.
    let mut images = BTreeMap::new();
    for code in &codes {
        let svg = fs::read(root.join(format!("{code}.svg")))?;
        let name = images
            .entry(render(&svg, 96, 72)?)
            .or_insert_with(|| format!("region_flag_{code}"));
        writeln!(
            &mut kotlin,
            "    \"{}\" -> R.drawable.{name}",
            code.to_ascii_uppercase()
        )?;
    }
    kotlin.push_str("    else -> null\n}\n");
    for (png, name) in &images {
        fs::write(drawable.join(format!("{name}.png")), png)?;
    }
    fs::write(sources.join("RegionResources.kt"), kotlin)?;
    println!(
        "Android offline region flags: {} ({} images)",
        codes.len(),
        images.len()
    );
    Ok(())
}
