//! `--preview --ui cpui`: renders one synthetic frame offscreen and writes
//! a PNG, mirroring the NSH preview's synthetic Status fixture.

use crate::ui_cpui::{CpuiApp, theme};
use clashlite::preferences::Page;
use clashlite::service::Phase;
use cpui::{Context, Offscreen};
use std::path::PathBuf;

struct PreviewOptions {
    page: Page,
    width: f32,
    dark: bool,
    out: PathBuf,
}

fn parse() -> PreviewOptions {
    let mut page = Page::Home;
    let mut width = 1100.0f32;
    let mut dark = false;
    let mut out = PathBuf::from("cpui-preview.png");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dark" => dark = true,
            "--page" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    page = page_from_name(v).unwrap_or(page);
                }
            }
            "--width" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    if let Ok(w) = v.parse::<f32>() {
                        width = w;
                    }
                }
            }
            "--out" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    out = PathBuf::from(v);
                }
            }
            other => {
                if let Some(v) = other.strip_prefix("--page=") {
                    page = page_from_name(v).unwrap_or(page);
                } else if let Some(v) = other.strip_prefix("--width=") {
                    if let Ok(w) = v.parse::<f32>() {
                        width = w;
                    }
                } else if let Some(v) = other.strip_prefix("--out=") {
                    out = PathBuf::from(v);
                }
            }
        }
        i += 1;
    }
    PreviewOptions {
        page,
        width,
        dark,
        out,
    }
}

fn page_from_name(name: &str) -> Option<Page> {
    crate::ui_shared::ids::page_from_id(&format!("page-{name}")).or_else(|| match name {
        "home" => Some(Page::Home),
        "proxy" | "groups" => Some(Page::Proxy),
        "files" | "library" => Some(Page::Files),
        "links" => Some(Page::Links),
        "rules" => Some(Page::Rules),
        "logs" => Some(Page::Logs),
        "test" | "probes" => Some(Page::Test),
        "settings" => Some(Page::Settings),
        _ => None,
    })
}

pub fn run() -> Result<(), String> {
    let options = parse();
    let mut status = clashlite::service::Status::default();
    status.prefs.dark = Some(options.dark);
    status.prefs.page = options.page;
    status.phase = Phase::Running;
    status.yaml = "demo.yaml".into();
    status.available = true;
    let mut app = CpuiApp::for_test_with_status(std::sync::Arc::new(status));
    app.page = options.page;

    let (light, dark_theme) = theme::build_themes(None);
    let active = if options.dark { dark_theme } else { light };
    let mut target =
        Offscreen::new(options.width, 720.0, 2.0).map_err(|e| format!("offscreen: {e}"))?;
    let mut ctx = Context::new(active);
    ctx.frame(&mut target, &mut app);
    let snapshot = target.snapshot();
    let (w, h) = (snapshot.width as u32, snapshot.height as u32);
    let mut rgba = image::RgbaImage::new(w, h);
    for (i, pixel) in snapshot.pixels.iter().enumerate() {
        let x = (i as u32) % w;
        let y = (i as u32) / w;
        // Snapshot packs 0xAARRGGBB.
        rgba.put_pixel(
            x,
            y,
            image::Rgba([
                ((pixel >> 16) & 0xff) as u8,
                ((pixel >> 8) & 0xff) as u8,
                (pixel & 0xff) as u8,
                ((pixel >> 24) & 0xff) as u8,
            ]),
        );
    }
    rgba.save(&options.out)
        .map_err(|e| format!("save {}: {e}", options.out.display()))?;
    Ok(())
}
