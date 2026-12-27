"""Render the Windows NSH shell into offscreen bitmaps with synthetic state."""
import argparse
import json
import os
import struct
from pathlib import Path
import socket
import subprocess
import tempfile

from startup import ROOT, compile_client, isolate, replace

FIXTURE = r'''
    let tx = {
        use clashlite::{core, i18n, proxy, subscriptions, traffic};
        let mut state = service::Status::default();
        state.phase = service::Phase::Running;
        state.available = true;
        state.started_at = subscriptions::now() - 180;
        state.yaml = "demo.yaml".into();
        state.network = network::Mode::System;
        state.http_port = Some(17890);
        state.endpoint = "HTTP 127.0.0.1:17890".into();
        state.version = env!("CONCORD_VERSION").into();
        state.prefs.dark = Some(std::env::var("SHOT_THEME").unwrap() == "dark");
        state.prefs.page = serde_json::from_str(&std::env::var("SHOT_PAGE").unwrap()).unwrap();
        state.prefs.language = i18n::Language::fixed(&std::env::var("SHOT_LANGUAGE").unwrap());
        state.library.cards.push(serde_json::from_value(serde_json::json!({
            "id":1,"name":"demo.yaml","origin":"demo.yaml","remote":false,
            "active":true,"updated":state.started_at,"nodes":5,"local":dir.join("demo.yaml")
        })).unwrap());
        state.samples = std::sync::Arc::new(serde_json::from_slice(&std::fs::read(dir.join("rates.json")).unwrap()).unwrap());
        let &(down, up) = state.samples.back().unwrap();
        state.rate = Some(core::Rate { down, up });
        state.traffic = std::sync::Arc::new(traffic::Summary {
            today: (4_000_000_000, 1_720_000_000),
            month: (12_700_000_000, 4_060_000_000), days: vec![],
        });
        session::note_status(state);
        session::note_groups(proxy::read_profile(&dir.join("demo.yaml"), false));
        std::sync::mpsc::channel().0
    };'''

CAPTURE = r'''
                    0x7210 => {
                        // Render at the requested density, independently of the monitor's DPI.
                        let base = std::path::PathBuf::from(std::env::var_os("SHOT_DIR").unwrap());
                        surface.drain();
                        for scale in [1, 2] {
                            let pixels = crate::render::snapshot(surface, scale as f32, Some(&window.view)).unwrap();
                            let mut data = pixels.data;
                            for pixel in data.chunks_exact_mut(4) {
                                pixel.swap(0,2);
                                let a = pixel[3] as u32;
                                if a > 0 && a < 255 {
                                    for c in &mut pixel[..3] {
                                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                                    }
                                }
                            }
                            let path = base.join(format!("{scale}x.png"));
                            image::save_buffer(path, &data, pixels.width, pixels.height, image::ColorType::Rgba8).unwrap();
                        }
                        std::process::exit(0);
                    }
                    SHOW_TIMER => first_show(surface, window),'''


def prepare(tree):
    marker = isolate(tree)
    main = tree / "src/main.rs"
    # Match the desktop service only. The macOS agent passes dir.clone().
    replace(main, """    let tx = service::start(
        dir,
        session::note_status,
        session::note_groups,
        session::note_flows,
        session::note_core_logs,
        session::note_quit,
    );""", FIXTURE)
    replace(tree / "src/ui.rs", ".restore_bounds(true)", ".restore_bounds(false)")
    # A hidden window has no regular vsync. Apply the real layout breakpoint
    # immediately, without waiting for the resize animation to finish.
    replace(tree / "src/ui/shell.rs", "|| narrow, !first);",
            '|| narrow, !first && std::env::var_os("SHOT_DIR").is_none());')
    replace(tree / "src/ui/dashboard.rs", "fetch: clashlite::ipinfo::lookup,",
            '''fetch: |_| Ok(clashlite::ipinfo::IpInfo {
                ip: "203.0.113.4".parse().unwrap(), city: "Shanghai".into(), country: "CN".into(),
                hosting: None, mobile: false, risk: None,
            }),''')
    window = tree / "vendor/nsh-platform-windows/src/app_window.rs"
    replace(window, "    crate::window::show(window.hwnd);",
            """    // Never show the test window or transfer focus to it.
    unsafe { SetTimer(Some(window.hwnd), 0x7210, 900, None) };
    let _ = focus;
    let focus = false;""")
    replace(window, "                    SHOW_TIMER => first_show(surface, window),", CAPTURE)
    replace(window, "    let scale = crate::window::dpi(window.hwnd) as f32 / 96.0;\n    window.pixels.set(pixels);", """
    let _ = pixels;
    let width: u32 = std::env::var("SHOT_WIDTH").unwrap().parse().unwrap();
    let scale = 1.0;
    let pixels = (width, 720);
    window.pixels.set(pixels);""")
    return marker


def traffic():
    # Deterministic payload bytes per sample, independent of network speed.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as tx, socket.socket(
        socket.AF_INET, socket.SOCK_DGRAM
    ) as rx:
        rx.bind(("127.0.0.1", 0))
        rx.settimeout(2)
        def transfer(n):
            tx.sendto(bytes(n), rx.getsockname())
            return len(rx.recv(8192))
        return [(transfer(200 + (i * 377) % 6200), transfer(80 + (i * 113) % 2200))
                for i in range(61)]


PAGES = {"Home": "首页", "Proxy": "节点", "Files": "订阅", "Links": "连接",
         "Rules": "规则", "Logs": "日志", "Test": "测试", "Settings": "设置"}
WIDTHS = (640, 860, 1100)


def gallery(folder, pages):
    # Keep the index local and scoped to the current run, excluding stale captures.
    html = ['''<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Clash Lite · 界面核对</title>
<style>
body{margin:auto;max-width:1600px;background:#101319;color:#ecf0fc;font:15px system-ui;padding:2vw}
nav{position:sticky;top:0;background:#101319f5;padding:15px 0;display:flex;flex-wrap:wrap;gap:14px}
nav a{color:#9cbfff;text-decoration:none}h2{scroll-margin-top:90px}p{color:#aab3c8}
section{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(520px,100%),1fr));gap:22px}
figure{margin:0}img{display:block;width:100%;border-radius:10px;margin-top:8px}
</style><h1>Clash Lite · 界面核对</h1>
<p>合成数据 · 高度 720 · 同排对照 1× 和 2×，点击查看原图</p><nav>''']
    html.extend(f'<a href="#{page}">{PAGES[page]}</a>' for page in pages)
    html.append('</nav>')
    for page in pages:
        html.append(f'<h2 id="{page}">{PAGES[page]}</h2><section>')
        for theme, label in [('light', '浅色'), ('dark', '深色')]:
            for width in WIDTHS:
                for scale in (1, 2):
                    src = f'{page}/{theme}-{width}-{scale}x.png'
                    caption = f'{PAGES[page]} · {label} · {width} · {scale}×'
                    html.append(f'<figure>{caption}<a href="{src}"><img loading="lazy" '
                                f'src="{src}" alt="{caption}"></a></figure>')
        html.append('</section>')
    path = folder / 'index.html'
    path.write_text('\n'.join(html) + '</html>', encoding='utf-8')
    print(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--page", nargs="+", choices=PAGES, default=["Home"])
    parser.add_argument("--language", choices=["zh-CN", "en"], default="zh-CN")
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("Requires Windows and a graphics session")
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp)
        marker = prepare(tree)
        exe = compile_client(tree)
        data = tree / marker / "core"
        data.mkdir(parents=True)
        names = ["Hong Kong 01", "Tokyo 02", "Singapore 03", "Los Angeles 04", "London 05"]
        profile = {
            "proxies": [dict(name=name, type="socks5", server="127.0.0.1", port=9) for name in names],
            "proxy-groups": [dict(name="PROXY", type="select", proxies=names)],
            "rules": ["DOMAIN,example.org,DIRECT", "MATCH,PROXY"],
        }
        (data / "demo.yaml").write_text(json.dumps(profile), encoding="utf-8")
        (data / "rates.json").write_text(json.dumps(traffic()), encoding="utf-8")
        folder = ROOT / ".local" / "screenshots" / args.language
        pages = dict.fromkeys(args.page)
        for page in pages:
            output = folder / page
            output.mkdir(parents=True, exist_ok=True)
            for theme in ("light", "dark"):
                for width in WIDTHS:
                    dest = tree / f"{page}-{theme}-{width}"
                    dest.mkdir()
                    env = dict(os.environ, PROBE_ROOT=str(tree), CLASH_LITE_DATA_DIR=str(data),
                               SHOT_DIR=str(dest),
                               SHOT_THEME=theme, SHOT_WIDTH=str(width), SHOT_PAGE=json.dumps(page),
                               SHOT_LANGUAGE=args.language)
                    subprocess.run([exe, "--dev-host", "--local-once"], cwd=tree, env=env,
                                   check=True, timeout=15)
                    for scale in (1, 2):
                        png = (dest / f"{scale}x.png").read_bytes()
                        if struct.unpack(">II", png[16:24]) != (width * scale, 720 * scale):
                            raise ValueError("Unexpected snapshot dimensions")
                        path = output / f"{theme}-{width}-{scale}x.png"
                        path.write_bytes(png)
                        print(path.relative_to(ROOT), flush=True)
        gallery(folder, pages)


if __name__ == "__main__":
    main()
