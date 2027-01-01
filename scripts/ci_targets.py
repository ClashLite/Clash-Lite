"""Select read-only CI checks or explicit manual builds without triggering a release."""
from __future__ import annotations

import os
from pathlib import PurePosixPath
import re
import subprocess

from release_matrix import FORMATS, for_platform

DESKTOP = frozenset(FORMATS)
ALL = DESKTOP | {"android"}


def platforms(path: str) -> frozenset[str]:
    """Classify a single tracked path. Unknown files err on the side of coverage."""
    if path.startswith(("android/", "crates/clashlite-android-ffi/", "src/platform/android/",
                        "scripts/android", "scripts/test_android", ".github/actions/android-")) or path in {
        "src/platform/android.rs", "src/network/android.rs", "scripts/check-android-upgrade.ps1",
        "scripts/concord-android.lock", ".github/workflows/android.yml",
    }:
        return frozenset({"android"})
    if path.startswith(("vendor/nsh-platform-windows/", "scripts/windows.", "scripts/test_windows")) or path in {
        "src/platform/windows.rs", "src/network/windows.rs", "src/ui/windows_icons.rs",
        ".github/workflows/windows.yml",
    }:
        return frozenset({"windows"})
    if path.startswith(("scripts/test_linux", "scripts/linux_")) or path in {
        "src/platform/linux_tun.rs", "src/network/kde.rs", "src/network/linux.rs",
        ".github/workflows/linux.yml",
    }:
        return frozenset({"linux"})
    if path.startswith(("scripts/test_macos", "scripts/macos_")) or path in {
        "src/platform/macos_tun.rs", "src/network/macos.rs", "src/network/macos.m",
        "src/network/macos_proxy_helper.m", "src/network/macos_proxy_rules.h",
        "src/ui/macos.m", "src/ui/macos_icon.rs", ".github/workflows/macos.yml",
    }:
        return frozenset({"macos"})
    if path.startswith(("src/ui/", ".github/actions/desktop-")) or path in {
        "src/ui.rs", ".github/workflows/desktop.yml", ".github/workflows/integration-acceptance.yml",
        "scripts/desktop_ci.py", "scripts/package.py", "scripts/installer.py",
    }:
        return DESKTOP
    if path in {"scripts/check_website_sync.py", "scripts/test_website_sync.py"}:
        return frozenset()
    if path.startswith(("docs/", ".github/ISSUE_TEMPLATE/")) or (
        len(PurePosixPath(path).parts) == 1 and path.lower().endswith(".md")
    ):
        return frozenset()
    return ALL


def changed_paths(base: str, head: str) -> list[str]:
    """Include both names of a rename and deleted paths. Missing history means all."""
    if not all(re.fullmatch(r"[0-9a-f]{40}", rev) and int(rev, 16) for rev in (base, head)):
        return []
    try:
        raw = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", base, head, "--"],
            stderr=subprocess.PIPE)
        return [name.decode("utf-8") for name in raw.split(b"\0") if name]
    except (subprocess.CalledProcessError, UnicodeDecodeError):
        return []


def route(event, mode, scope, coverage, custom, paths):
    if event == "push":
        mode, scope, coverage = "check", "auto", "default"
    elif event != "workflow_dispatch":
        raise ValueError("Unsupported CI event")
    if mode not in ("check", "build", "full") or coverage not in ("default", "all"):
        raise ValueError("Unknown CI mode or coverage")
    if mode == "full":
        if scope != "all":
            raise ValueError("Full acceptance requires scope=all")
        coverage = "all"
    if scope == "auto":
        selected = frozenset().union(*(platforms(path) for path in paths)) if paths else ALL
    elif scope == "all":
        selected = ALL
    elif scope == "website" and mode == "check":
        selected = frozenset()
    elif scope == "desktop":
        selected = DESKTOP
    elif scope == "custom":
        selected = frozenset(custom)
        if not selected or not selected <= ALL:
            raise ValueError("Choose one or more known platforms for custom CI")
    elif scope in ALL:
        selected = frozenset({scope})
    else:
        raise ValueError("Unknown CI scope")
    result = {p: str(p in selected).lower() for p in sorted(ALL)}
    result["mode"] = mode
    result["android_mode"] = "build" if mode == "full" else mode
    result["abi"] = "all" if coverage == "all" else "arm64-v8a"
    for p in sorted(DESKTOP):
        result[p + "_arch"] = "all" if coverage == "all" else for_platform(p)[0]["arch"]
        result[p + "_format"] = "all" if coverage == "all" else FORMATS[p][0]
    return result


def main(env):
    event = env["GITHUB_EVENT_NAME"]
    scope = env.get("SCOPE") or "auto"
    paths = []
    if event == "push" or scope == "auto":
        base = env.get("BASE", "")
        if event == "workflow_dispatch":
            try:
                base = subprocess.check_output(
                    ["git", "rev-parse", "HEAD^"], stderr=subprocess.PIPE, text=True).strip()
            except subprocess.CalledProcessError:
                base = ""
        paths = changed_paths(base, env["GITHUB_SHA"])
    custom = {p for p in ALL if env.get("RUN_" + p.upper()) == "true"}
    outputs = route(event, env.get("MODE", "check"), scope, env.get("COVERAGE", "default"), custom, paths)
    for name, value in outputs.items():
        print(f"{name}={value}")
    selected = [p for p in sorted(ALL) if outputs[p] == "true"]
    with open(env["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as log:
        print(f"### {outputs['mode']} · {', '.join(selected) or 'Documentation and scripts only'}", file=log)
        print(f"Commit {env['GITHUB_SHA']}", file=log)


if __name__ == "__main__":
    main(os.environ)
