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
    settings_tab: usize,
    language: String,
    state: String,
    dialog: String,
    fixture: String,
}

fn settings_tab_from(v: &str) -> usize {
    match v {
        "network" | "1" => 1,
        "dns" | "security" | "2" => 2,
        "data" | "3" => 3,
        "advanced" | "4" => 4,
        "about" | "5" => 5,
        _ => 0,
    }
}

fn parse() -> PreviewOptions {
    let mut page = Page::Home;
    let mut width = 1100.0f32;
    let mut dark = false;
    let mut out = PathBuf::from("cpui-preview.png");
    let mut settings_tab = 0usize;
    let mut language = "zh-CN".to_owned();
    let mut state = String::new();
    let mut dialog = String::new();
    let mut fixture = "normal".to_owned();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dark" => dark = true,
            "--theme" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    dark = v == "dark";
                }
            }
            "--settings-tab" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    settings_tab = settings_tab_from(v);
                }
            }
            "--state" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    state = v.clone();
                }
            }
            "--dialog" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    dialog = v.clone();
                }
            }
            "--fixture" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    fixture = v.clone();
                }
            }
            "--language" => {
                if let Some(v) = args.get(i + 1) {
                    i += 1;
                    language = v.clone();
                }
            }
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
                } else if let Some(v) = other.strip_prefix("--settings-tab=") {
                    settings_tab = settings_tab_from(v);
                } else if let Some(v) = other.strip_prefix("--dialog=") {
                    dialog = v.to_owned();
                } else if let Some(v) = other.strip_prefix("--fixture=") {
                    fixture = v.to_owned();
                } else if let Some(v) = other.strip_prefix("--theme=") {
                    dark = v == "dark";
                } else if let Some(v) = other.strip_prefix("--language=") {
                    language = v.to_owned();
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
        settings_tab,
        language,
        state,
        dialog,
        fixture,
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

/// `--fixture empty` status, mirroring NSH `src/ui/preview.rs`: a default
/// `Idle` status with only prefs set — no subscriptions imported, no
/// profile, no groups/links/rules/logs — so empty-state screenshots match.
fn empty_fixture(dir: &std::path::Path, options: &PreviewOptions) -> Result<(), String> {
    let mut status = clashlite::service::Status::default();
    status.prefs.dark = Some(options.dark);
    status.prefs.page = options.page;
    status.prefs.language = clashlite::i18n::Language::fixed(&options.language);
    status.available = true;
    status.phase = Phase::Idle;
    clashlite::i18n::apply(status.prefs.language, []);
    clashlite::session::install(dir.to_path_buf(), true, true);
    // A disconnected sender drops commands without queuing or dispatching them.
    clashlite::session::bind_commands(std::sync::mpsc::channel().0);
    clashlite::session::note_status(status);
    // No groups snapshot: `session::groups()` stays `None`, as in NSH.
    Ok(())
}

/// Synthetic Status + groups snapshot mirroring the NSH preview fixture
/// (`src/ui/preview.rs`, "normal") so both frontends render the same data.
fn fixture(dir: &std::path::Path, options: &PreviewOptions) -> Result<(), String> {
    if options.fixture == "empty" {
        return empty_fixture(dir, options);
    }
    use clashlite::{core, network, subscriptions, traffic};
    let cities = ["Hong Kong", "Tokyo", "Singapore", "Los Angeles", "London"];
    let count = cities.len();
    let names: Vec<_> = (0..count)
        .map(|n| format!("{} {:02}", cities[n % cities.len()], n + 1))
        .collect();
    let proxies: Vec<_> = names
        .iter()
        .map(|name| {
            serde_json::json!({
                "name":name,"type":"socks5","server":"127.0.0.1","port":9
            })
        })
        .collect();
    let path = dir.join("demo.yaml");
    let profile = serde_json::json!({
        "proxies":proxies, "proxy-groups":[{"name":"PROXY","type":"select","proxies":names}],
        "rules":["DOMAIN,example.org,DIRECT","MATCH,PROXY"]
    });
    std::fs::write(&path, profile.to_string()).map_err(|e| e.to_string())?;

    let mut status = clashlite::service::Status::default();
    status.prefs.dark = Some(options.dark);
    status.prefs.page = options.page;
    status.prefs.language = clashlite::i18n::Language::fixed(&options.language);
    if options.state == "groups-list" {
        status.prefs.node_list_view = true;
    }
    status.available = true;
    status.phase = Phase::Running;
    status.started_at = subscriptions::now().saturating_sub(180);
    status.yaml = "demo.yaml".into();
    status.network = network::Mode::System;
    status.http_port = Some(17890);
    status.endpoint = "HTTP 127.0.0.1:17890".into();
    status.version = env!("CONCORD_VERSION").into();
    status.library.cards.push(
        serde_json::from_value(serde_json::json!({
            "id":1,"name":"demo.yaml","origin":"demo.yaml","remote":false,
            "active":true,"updated":status.started_at,"nodes":count,"local":path
        }))
        .map_err(|e| e.to_string())?,
    );
    status.samples = std::sync::Arc::new(
        (0..61)
            .map(|n| (200 + n * 377 % 6200, 80 + n * 113 % 2200))
            .collect(),
    );
    status.rate = status
        .samples
        .back()
        .map(|&(down, up)| core::Rate { down, up });
    if options.page == Page::Settings && options.state == "dns-follow" {
        status.dns = clashlite::dns::Settings::default();
    } else if options.page == Page::Settings && options.state == "dns-secure" {
        status.prefs.secure_dns = true;
        status.dns = clashlite::dns::Settings::default();
    } else if options.page == Page::Settings {
        status.bypass = vec![
            "*.corp.example".into(),
            "192.168.*".into(),
            "printer.local".into(),
        ];
        status.dns = clashlite::dns::Settings {
            explicit_mode: true,
            custom: true,
            nameserver: vec![
                "https://1.1.1.1/dns-query".into(),
                "tls://1.0.0.1:853".into(),
            ],
            fallback: vec!["223.5.5.5".into()],
            policy: vec![
                ("+.corp.example".into(), vec!["192.0.2.1".into()]),
                (
                    "geosite:cn".into(),
                    vec!["223.5.5.5".into(), "119.29.29.29".into()],
                ),
            ],
            fake_ip: true,
            fake_ip_filter: Vec::new(),
            advanced: None,
        };
    }
    status.traffic = std::sync::Arc::new(traffic::Summary {
        today: (4_000_000_000, 1_720_000_000),
        month: (12_700_000_000, 4_060_000_000),
        days: vec![],
    });

    clashlite::i18n::apply(status.prefs.language, []);
    clashlite::session::install(dir.to_path_buf(), true, true);
    clashlite::session::bind_commands(std::sync::mpsc::channel().0);
    let mut snapshot = clashlite::proxy::read_profile(&path, false)?;
    for (index, node) in snapshot.nodes.values_mut().enumerate() {
        node.delay = Some(24 + (index as u64 * 37) % 210);
    }
    if let Some(group) = snapshot.groups.first_mut()
        && !group.members.is_empty()
    {
        group.now = group.members[0].clone();
    }
    clashlite::session::note_status(status.clone());
    clashlite::session::note_groups(Ok(snapshot));
    clashlite::session::note_groups(clashlite::proxy::read_profile(&path, true));
    Ok(())
}

pub fn run() -> Result<(), String> {
    let options = parse();
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    fixture(dir.path(), &options)?;
    let status = clashlite::session::status();
    let mut app = CpuiApp::for_test_with_status(status.clone());
    app.preview = true;
    app.page = options.page;
    app.settings_tab = options.settings_tab;
    if !options.dialog.is_empty() {
        let tab = crate::ui_cpui::pages::features::DIALOG_KINDS
            .iter()
            .position(|k| *k == options.dialog)
            .unwrap_or(0);
        crate::ui_cpui::pages::features::open(&mut app, tab);
    }
    crate::ui_cpui::pages::home::seed_preview_ip(&status);

    // Static theme (motion 0.0): every animated value snaps to its final
    // state so offscreen screenshots are deterministic.
    let active = theme::Palette::new(options.dark, None).to_theme_static();
    let mut target =
        Offscreen::new(options.width, 720.0, 2.0).map_err(|e| format!("offscreen: {e}"))?;
    let mut ctx = Context::new(active);
    // Warm-up frame: the settings page seeds its drafts from the status
    // on first render, so state edits below must land after it.
    ctx.frame(&mut target, &mut app);
    // CPUI preview is CPUI: suppress the spurious NSH "switch now" bar
    // (settings seeding above may have reset this from saved prefs).
    app.drafts.ui_engine_index = 1;
    // `--state` fixtures mirroring NSH `PreviewWindow`.
    match options.state.as_str() {
        "dns-modified" => {
            app.drafts.dns_mode = 2;
            app.drafts.dns_nameserver_text =
                "223.5.5.5\n119.29.29.29\nhttps://dns.example/dns-query".into();
        }
        "policy-structured" | "policy-batch" | "policy-error" => {
            // The modal edits its own `settings:policy_modal_text` store;
            // seeding only `dns_policy_text` left it empty (NSH seeds its
            // policy rows here).
            let text = if options.state == "policy-error" {
                "+.corp.example=192.0.2.1\nbad entry here".into()
            } else {
                "+.corp.example=192.0.2.1\ngeosite:cn=223.5.5.5, 119.29.29.29".into()
            };
            app.drafts.dns_policy_text.clone_from(&text);
            app.drafts
                .shortcut_texts
                .insert("settings:policy_modal_text".into(), text);
            app.drafts.shortcut_texts.insert(
                "settings:policy_batch".into(),
                if options.state == "policy-structured" {
                    "0"
                } else {
                    "1"
                }
                .into(),
            );
            if options.state == "policy-error" {
                let err = clashlite::dns::parse_policy("bad entry here")
                    .expect_err("preview fixture entry must be invalid");
                app.drafts
                    .shortcut_texts
                    .insert("settings:policy_error".into(), format!("2 · {err}"));
            }
            app.drafts.open_dialog("dns-policy");
        }
        "filter-modal" => {
            app.drafts.shortcut_texts.insert(
                "settings:filter_draft".into(),
                clashlite::dns::FAKE_IP_FILTER.join("\n"),
            );
            app.drafts.open_dialog("dns-filter");
        }
        "network-edit" => {
            app.drafts.bypass_text = format!("{}\nproxy.example.com", status.bypass.join("\n"));
            app.drafts
                .shortcut_texts
                .insert("settings:port_custom".into(), "1".into());
            app.drafts.port_text = "7891".into();
        }
        _ => {}
    }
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
