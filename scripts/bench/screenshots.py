"""Capture UI screenshots from the synthetic ``--preview`` native window.

All demo data (subscription, rates, traffic, example IP) is produced by
``src/ui/preview.rs``; this script never injects business state into a copy
of the client.  Windows still needs an offscreen snapshot hook patched into
a staged copy of upstream ``nsh-platform-windows`` because its window is kept
hidden and rendered at a chosen scale; that hook only captures pixels.  macOS captures the real preview window by
PID (`screencapture -l<window-id>`, never a fullscreen grab).  Linux can
run the preview but has no automated capture here.
"""
import argparse
import os
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from startup import ROOT, isolate, replace, stage_windows_platform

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

# Only address a layer-zero window owned by the spawned preview process.
WINDOW_SWIFT = r'''
import CoreGraphics
import Foundation
let pid = Int(CommandLine.arguments[1])!
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String:Any]] ?? []
for w in windows where w[kCGWindowOwnerPID as String] as? Int == pid && w[kCGWindowLayer as String] as? Int == 0 {
    if let b = w[kCGWindowBounds as String] as? [String:Any], let width = b["Width"] as? Int, width >= 600 {
        print(w[kCGWindowNumber as String] as! Int); break
    }
}
'''

PAGES = {"Home": "首页", "Proxy": "节点", "Files": "订阅", "Links": "连接",
         "Rules": "规则", "Logs": "日志", "Test": "测试", "Settings": "设置"}
WIDTHS = (640, 860, 1100)
HEIGHT = 720


def preview_args(page, width, theme, language):
    return ["--preview", "--page", page, "--width", str(width),
            "--theme", theme, "--language", language,
            "--duration-ms", "30000"]


def exe_name():
    return "clashlite.exe" if os.name == "nt" else "clashlite"


def build_preview(tree):
    """Build the ui-preview binary in ``tree``; returns the executable path."""
    target = tree / "target"
    subprocess.run(["cargo", "build", "--frozen", "--features", "ui-preview",
                    "--bin", "clashlite"],
                   cwd=tree, env=dict(os.environ, CARGO_TARGET_DIR=str(target)),
                   check=True)
    return target / "debug" / exe_name()


def prepare(tree, nsh_checkout=None):
    """Windows-only: isolated copy with the offscreen snapshot hook.

    No business-data injection: the copied tree keeps the real
    ``--preview`` path, so ``src/ui/preview.rs`` alone supplies the demo
    state.  Only pixel capture (staged upstream window layer) and the
    hidden-window sidebar-animation skip are patched.
    """
    marker = isolate(tree)
    window = stage_windows_platform(tree, nsh_checkout) / "src/app_window.rs"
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
    # A hidden window has no regular vsync. Apply the real layout breakpoint
    # immediately, without waiting for the resize animation to finish.
    replace(tree / "src/ui/shell.rs", "|| narrow, !first);",
            '|| narrow, !first && std::env::var_os("SHOT_DIR").is_none());')
    return marker


def check_png(path, width, height):
    png = path.read_bytes()
    if len(png) < 24 or png[:8] != b"\x89PNG\r\n\x1a\n" \
            or struct.unpack(">II", png[16:24]) != (width, height):
        raise ValueError(f"Unexpected snapshot dimensions in {path.name}")


def capture_windows(exe, tree, pages, language, folder):
    for page in pages:
        output = folder / page
        output.mkdir(parents=True, exist_ok=True)
        for theme in ("light", "dark"):
            for width in WIDTHS:
                dest = tree / f"{page}-{theme}-{width}"
                dest.mkdir(exist_ok=True)
                env = dict(os.environ, SHOT_DIR=str(dest), SHOT_WIDTH=str(width),
                           TMP=str(dest), TEMP=str(dest))
                subprocess.run([exe, *preview_args(page, width, theme, language)],
                               cwd=tree, env=env, check=True, timeout=30)
                for scale in (1, 2):
                    check_png(dest / f"{scale}x.png", width * scale, HEIGHT * scale)
                    path = output / f"{theme}-{width}-{scale}x.png"
                    path.write_bytes((dest / f"{scale}x.png").read_bytes())
                    print(path.relative_to(ROOT), flush=True)


def macos_window_id(proc, swift_path):
    pid = proc.pid
    deadline = time.monotonic() + 15
    while proc.poll() is None and time.monotonic() < deadline:
        result = subprocess.run([str(swift_path), str(pid)],
                                capture_output=True, text=True, timeout=15)
        lines = [line.strip() for line in result.stdout.splitlines() if line.strip()]
        if result.returncode == 0 and lines and lines[-1].isdigit() and int(lines[-1]) > 0:
            return int(lines[-1])
        time.sleep(0.2)
    raise RuntimeError(f"preview window for pid {pid} not found")


def capture_macos(exe, pages, language, folder):
    with tempfile.TemporaryDirectory() as tmp:
        swift_path = Path(tmp) / "window.swift"
        swift_path.write_text(WINDOW_SWIFT, encoding="utf-8")
        lookup = Path(tmp) / "window-id"
        subprocess.run(["swiftc", str(swift_path), "-o", str(lookup)], check=True)
        for page in pages:
            output = folder / page
            output.mkdir(parents=True, exist_ok=True)
            for theme in ("light", "dark"):
                for width in WIDTHS:
                    with tempfile.TemporaryDirectory() as data:
                        env = dict(os.environ, CLASH_LITE_DATA_DIR=data, TMPDIR=data)
                        proc = subprocess.Popen(
                            [exe, *preview_args(page, width, theme, language)],
                            cwd=ROOT, env=env)
                        try:
                            window_id = macos_window_id(proc, lookup)
                            time.sleep(1.2)  # let the first frame lay out
                            if proc.poll() is not None or macos_window_id(proc, lookup) != window_id:
                                raise RuntimeError("preview window changed before capture")
                            raw = Path(tmp) / f"{page}-{theme}-{width}.png"
                            # Capture only this window (-l); never the full screen.
                            subprocess.run(["screencapture", "-x", "-o",
                                            f"-l{window_id}", str(raw)],
                                           check=True, timeout=15)
                        finally:
                            proc.terminate()
                            proc.wait(timeout=10)
                    # Preserve the display's native density. Resizing an image
                    # cannot verify a second layout or a second rasterization.
                    captured_h = struct.unpack(">I", raw.read_bytes()[20:24])[0]
                    scale = captured_h // HEIGHT
                    if scale not in (1, 2):
                        raise ValueError("Unsupported display density")
                    check_png(raw, width * scale, HEIGHT * scale)
                    path = output / f"{theme}-{width}-{scale}x.png"
                    path.write_bytes(raw.read_bytes())
                    print(path.relative_to(ROOT), flush=True)
                    yield page, theme, width, scale


def gallery(folder, pages, captured=None):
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
<p>合成数据 · 高度 720 · 仅展示本次实际绘制倍率，点击查看原图</p><nav>''']
    html.extend(f'<a href="#{page}">{PAGES[page]}</a>' for page in pages)
    html.append('</nav>')
    for page in pages:
        html.append(f'<h2 id="{page}">{PAGES[page]}</h2><section>')
        for theme, label in [('light', '浅色'), ('dark', '深色')]:
            for width in WIDTHS:
                for scale in (1, 2):
                    if captured is not None and (page, theme, width, scale) not in captured:
                        continue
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
    folder = ROOT / ".local" / "screenshots" / args.language
    pages = dict.fromkeys(args.page)
    captured = None
    if sys.platform == "darwin":
        target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        exe = target / "debug" / exe_name()
        subprocess.run(["cargo", "build", "--locked", "--features", "ui-preview",
                        "--bin", "clashlite"], cwd=ROOT, check=True)
        captured = set(capture_macos(exe, pages, args.language, folder))
    elif os.name == "nt":
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp) / "tree"
            tree.mkdir()
            prepare(tree)
            exe = build_preview(tree)
            capture_windows(exe, tree, pages, args.language, folder)
    else:
        parser.error("automated capture needs Windows or macOS; on Linux run "
                     "`cargo run --bin clashlite --features ui-preview -- --preview` manually")
    gallery(folder, pages, captured)


if __name__ == "__main__":
    main()
