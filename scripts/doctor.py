"""Read-only development preflight. Never launch Cargo builds or the client."""
import argparse
import errno
import importlib.util
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REQUIRED = ("Cargo.lock", "scripts/concord.lock", "scripts/geodata.lock",
            "locales/zh-CN.json", "locales/en.json", "icons/icon-512.png",
            "vendor/nsh-platform-windows/Cargo.toml")


def probe(*args):
    # Discard diagnostics: paths and local Git configuration are private.
    try:
        result = subprocess.run(args, cwd=ROOT, capture_output=True, text=True,
                                timeout=8, env=dict(os.environ, GIT_OPTIONAL_LOCKS="0"))
        if result.returncode == 0:
            return result.stdout.strip()
    except (OSError, subprocess.TimeoutExpired, UnicodeError):
        pass
    return None


def watcher(path):
    """Check the dev example's exclusive lock. An old file alone proves nothing."""
    try:
        with path.open("rb") as lock:
            if os.name == "nt":
                import msvcrt
                try:
                    msvcrt.locking(lock.fileno(), msvcrt.LK_NBRLCK, 1)
                except PermissionError:
                    return "busy"
            else:
                import fcntl
                fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            return "idle"
    except FileNotFoundError:
        return "absent"
    except OSError as error:
        if error.errno == errno.EAGAIN or getattr(error, "winerror", None) == 33:
            return "busy"
        return "unknown"


def diagnose():
    problems, warnings = [], []
    status = probe("git", "status", "--porcelain", "--untracked-files=normal")
    git_dir = probe("git", "rev-parse", "--absolute-git-dir")
    common = probe("git", "rev-parse", "--path-format=absolute", "--git-common-dir")
    if status is None:
        problems.append("Git status unavailable")
    elif status:
        warnings.append("Preserve existing changes")
    target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
    lock = watcher(target / "debug/clashlite-dev/watch.lock")
    if lock in ("busy", "unknown"):
        warnings.append("Check the watcher before editing. Use an isolated copy")
    try:
        manifest = (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8")
    except (OSError, UnicodeError):
        manifest = ""
    match = re.search(r'^channel\s*=\s*"([\d.]+)"', manifest, re.M)
    channel = match[1] if match else None
    # Query installed tools directly. A rustup proxy may install missing tools.
    tools = {}
    for tool in ("cargo", "rustc", "rustfmt", "clippy-driver"):
        if shutil.which("rustup"):
            found = bool(channel and probe("rustup", "which", "--toolchain", channel, tool))
        else:
            found = bool(shutil.which(tool))
            if tool == "rustc":
                found = (probe("rustc", "--version") or "").startswith(f"rustc {channel} ")
        tools[tool] = found
        if not found:
            problems.append(f"Missing or incompatible {tool}")
    if not channel:
        problems.append("Missing pinned Rust version")
    if not shutil.which("cargo"):
        problems.append("Cargo missing from PATH")
    missing = [item for item in REQUIRED if not (ROOT / item).is_file()]
    if missing:
        problems.append("Required repository files missing")
    skills = {name: (ROOT / ".agents/skills" / name / "SKILL.md").is_file()
              for name in ("nsh", "nsh-design-guides")}
    if not all(skills.values()):
        warnings.append("Local NSH skills incomplete")
    pillow = importlib.util.find_spec("PIL") is not None
    if not pillow:
        warnings.append("Pillow unavailable for icon generation")
    return {
        "result": "BLOCKED" if problems else "WARN" if warnings else "OK",
        "platform": f"{sys.platform}-{platform.machine()}",
        "git": {"clean": status == "" if status is not None else None,
                "linked_worktree": git_dir != common if git_dir and common else None},
        "development": {"watch_lock": lock, "custom_target": bool(os.getenv("CARGO_TARGET_DIR")),
                        "custom_data": bool(os.getenv("CLASH_LITE_DATA_DIR"))},
        "toolchain": {"required": channel, **tools},
        "python": platform.python_version(), "pillow": pillow, "skills": skills,
        "test_runner": "nextest" if shutil.which("cargo-nextest") else "cargo-test",
        "screenshots": ("Windows offscreen / macOS window capture (graphics session)"
                        if sys.platform == "darwin" or os.name == "nt"
                        else "preview only; automated capture unsupported"),
        "system_tests": "require separate isolation review",
        "missing_files": missing, "problems": problems, "warnings": warnings,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    report = diagnose()
    if args.json:
        print(json.dumps(report))
    else:
        for key, value in report.items():
            print(f"{key}: {value}")
    return 2 if report["problems"] else 0


if __name__ == "__main__":
    sys.exit(main())
