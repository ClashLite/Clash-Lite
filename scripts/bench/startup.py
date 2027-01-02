"""Measure Windows startup on an isolated copy. Requires cached Cargo dependencies."""
import argparse
import atexit
import ctypes
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
NSH_GIT = "https://github.com/longbridge/nsh.git"


def find_nsh_checkout(root=ROOT):
    """Locate Cargo's cached checkout for the pinned upstream NSH commit."""
    sources = re.findall(
        r'git\+https://github\.com/longbridge/nsh\.git\?rev=[0-9a-f]+#([0-9a-f]{40})',
        (root / "Cargo.lock").read_text(encoding="utf-8"),
    )
    if len(set(sources)) != 1:
        raise RuntimeError("Expected one pinned NSH commit in Cargo.lock")
    rev = sources[0]
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for repo in sorted((home / "git/checkouts").glob(f"nsh-*/{rev[:7]}*")):
        if (repo / "crates/nsh-platform-windows/Cargo.toml").is_file():
            return repo
    raise RuntimeError("NSH checkout missing. Run `cargo fetch --locked` first")


def stage_windows_platform(tree, nsh_checkout=None):
    """Copy the pinned upstream NSH checkout beside ``tree`` and patch Cargo.

    Placing the staged NSH workspace outside ``tree`` ensures Cargo resolves
    ``workspace = true`` against NSH's own root manifest rather than
    Clash Lite's outer workspace.
    """
    source = Path(nsh_checkout) if nsh_checkout is not None else find_nsh_checkout(tree)
    staged = tree.resolve().parent / f"{tree.resolve().name}-nsh"
    if staged.exists():
        shutil.rmtree(staged)
    shutil.copytree(source, staged, ignore=shutil.ignore_patterns(".git", "target"))
    atexit.register(shutil.rmtree, staged, True)
    crates_dir = staged / "crates"
    lock_path = tree / "Cargo.lock"
    lock_text = lock_path.read_text(encoding="utf-8")
    # Patch every NSH crate referenced in Cargo.lock to the staged checkout so
    # workspace path deps (e.g. nsh-core) never collide with the git source.
    nsh_names = sorted(set(re.findall(
        r'name = "(nsh-[^"]+)"\nversion = "[^"]+"\nsource = "git\+https://github\.com/longbridge/nsh\.git\?[^"]+"',
        lock_text,
    )))
    patch_lines = [f'\n[patch."{NSH_GIT}"]']
    for name in nsh_names:
        crate_dir = crates_dir / name
        if (crate_dir / "Cargo.toml").is_file():
            patch_lines.append(f'{name} = {{ path = "{crate_dir.as_posix()}" }}')
    manifest = tree / "Cargo.toml"
    manifest.write_text(
        manifest.read_text(encoding="utf-8").rstrip() + "\n" + "\n".join(patch_lines) + "\n",
        encoding="utf-8",
    )
    updated_lock = re.sub(
        r'\nsource = "git\+https://github\.com/longbridge/nsh\.git\?[^"]+"',
        "",
        lock_text,
    )
    lock_path.write_text(updated_lock, encoding="utf-8")
    return crates_dir / "nsh-platform-windows"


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


def build(tree, nsh_checkout=None):
    marker = isolate(tree)
    main = tree / "src/main.rs"
    platform = stage_windows_platform(tree, nsh_checkout) / "src"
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
        tree = Path(tmp) / "tree"
        tree.mkdir()
        exe, marker = build(tree)
        rows = []
        print("run,main_ms,present_ms,show_ms", flush=True)
        for i in range(args.runs):
            rows.append(sample(exe, marker, tree / str(i)))
            print(i + 1, *rows[-1], sep=",", flush=True)
        print("median", *map(statistics.median, zip(*rows)), sep=",")


if __name__ == "__main__":
    main()
