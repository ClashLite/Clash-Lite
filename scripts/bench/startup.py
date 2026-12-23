"""Measure Windows startup on an isolated copy. Requires cached Cargo dependencies."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]


def replace(path, before, after):
    text = path.read_text(encoding="utf-8")
    if text.count(before) != 1:
        raise RuntimeError(f"Check benchmark hook in {path.name} before measuring")
    path.write_text(text.replace(before, after), encoding="utf-8")


def isolate(tree):
    # Never change a watched source tree. Copy local tracked edits, excluding build outputs.
    files = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT)
    for item in files.decode().split("\0"):
        if item and (ROOT / item).is_file():
            (tree / item).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / item, tree / item)
    main = tree / "src/main.rs"
    marker = "app.clashlite.probe." + uuid.uuid4().hex
    for path in [main, tree / "src/platform/windows.rs"]:
        for name in ["app.clashlite.nsh.dev", "app.clashlite.desktop"]:
            text = path.read_text(encoding="utf-8")
            if name not in text:
                raise RuntimeError("Cannot isolate instance identifiers")
            path.write_text(text.replace(name, marker), encoding="utf-8")
    replace(main, 'dirs::data_local_dir().expect("local data")',
            'std::path::PathBuf::from(std::env::var_os("PROBE_ROOT").unwrap())')
    return marker


def build(tree):
    marker = isolate(tree)
    main = tree / "src/main.rs"
    platform = tree / "vendor/nsh-platform-windows/src"
    replace(main, "fn main() {", "fn main() { nsh_platform::probe_start();")
    # Record the first successful swap-chain presentation, even if the window
    # would have been revealed by the platform's fallback timer.
    with (platform / "lib.rs").open("a", encoding="utf-8") as lib:
        lib.write("""
static PROBE_MAIN: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
static PROBE_PRESENT: std::sync::OnceLock<(usize, i64)> = std::sync::OnceLock::new();
fn probe_time() -> i64 {
    #[link(name="kernel32")]
    unsafe extern "system" {fn QueryPerformanceCounter(t: *mut i64) -> i32;}
    let mut t = 0;
    assert_ne!(unsafe { QueryPerformanceCounter(&mut t) }, 0);
    t
}
/// Record entry into the measured process.
pub fn probe_start() { PROBE_MAIN.get_or_init(probe_time); }
""")
    anchor = "drop(swap);\n            crate::surface::items_placed(hwnd, placed, drawn.items, redraw.as_deref());"
    replace(platform / "render.rs", anchor,
            "crate::PROBE_PRESENT.get_or_init(|| (hwnd.0 as usize, crate::probe_time()));\n            " + anchor)
    replace(platform / "app_window.rs", "crate::window::show(window.hwnd);",
            """crate::window::show(window.hwnd);
    let shown = crate::probe_time();
    if let Some(&(id, frame)) = crate::PROBE_PRESENT.get()
        && id == window.hwnd.0 as usize {
        let main = crate::PROBE_MAIN.get().unwrap();
        std::fs::write(std::env::var_os("PROBE_RESULT").unwrap(),
                       format!("{main} {frame} {shown}")).unwrap();
    }""")
    return compile_client(tree), marker


def compile_client(tree):
    target = tree / "target"
    subprocess.run(["cargo", "build", "--frozen", "--bin", "clashlite"],
                   cwd=tree, env=dict(os.environ, CARGO_TARGET_DIR=str(target)), check=True)
    return target / "debug/clashlite.exe"


def sample(exe, marker, root):
    data = root / marker / "core"
    data.mkdir(parents=True)
    prefs = dict(auto_update_check=False, startup_running=False, startup_tun=False,
                 startup_proxy=False, dashboard={"ip": False})
    (data / "files.json").write_text(json.dumps(dict(yaml="", prefs=prefs)), encoding="utf-8")
    result = root / "result"
    env = dict(os.environ, PROBE_ROOT=str(root), PROBE_RESULT=str(result))
    freq, start = ctypes.c_longlong(), ctypes.c_longlong()
    if not ctypes.windll.kernel32.QueryPerformanceFrequency(ctypes.byref(freq)):
        raise RuntimeError("No performance counter")
    ctypes.windll.kernel32.QueryPerformanceCounter(ctypes.byref(start))
    with subprocess.Popen([exe, "--dev-host", "--local-once", "--watch-pipe"], cwd=root,
                          env=env, stdin=subprocess.PIPE) as proc:
        try:
            limit = time.monotonic() + 15
            while not result.exists() or not result.stat().st_size:
                if proc.poll() is not None or time.monotonic() >= limit:
                    raise RuntimeError("No matching window and successful first frame")
                time.sleep(.01)
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise
        if proc.returncode:
            raise RuntimeError(f"Client exited with {proc.returncode}")
    main, present, shown = map(int, result.read_text().split())
    if not start.value <= main <= present <= shown:
        raise RuntimeError("Invalid startup event order")
    return [round((t - start.value) * 1000 / freq.value, 2) for t in (main, present, shown)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=5)
    args = parser.parse_args()
    if os.name != "nt" or args.runs < 1:
        parser.error("Requires Windows and a positive run count")
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp)
        exe, marker = build(tree)
        rows = []
        print("run,main_ms,present_ms,show_ms", flush=True)
        for i in range(args.runs):
            rows.append(sample(exe, marker, tree / str(i)))
            print(i + 1, *rows[-1], sep=",", flush=True)
        print("median", *map(statistics.median, zip(*rows)), sep=",")


if __name__ == "__main__":
    main()
