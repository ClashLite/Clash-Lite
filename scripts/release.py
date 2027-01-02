"""Plan a manual release against all branches' tags, then prepare disposable checkouts."""
import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess

from changelog import VERSION, archive, changes, is_preview, read_log, render_release, validate_notes, version_key
from release_matrix import ANDROID_ABIS, download_table, matrix
from verify_release import (
    check_workspace_versions,
    replace_section_version,
    workspace_package_names,
)


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def next_version(current, bump, channel, suffix=""):
    if suffix not in ("", "fix"):
        raise ValueError(f"Unsupported suffix: {suffix}")
    if channel not in ("rc", "stable"):
        raise ValueError("Only rc and stable releases are supported")
    if suffix == "fix" and channel != "stable":
        raise ValueError("The -fix suffix is only supported for stable releases")
    key = version_key(current)
    core = list(key[:3])
    if bump == "continue":
        # A -fix build continues the stable line itself; plain stable has no preview to continue.
        if key[3] == 4:
            raise ValueError("Already a fix release; bump patch for the next fix")
        if key[3] == 3 and suffix != "fix":
            raise ValueError("Continue requires an existing preview")
    else:
        index = ("major", "minor", "patch").index(bump)
        core[index] += 1
        core[index + 1:] = [0] * (2 - index)
    version = ".".join(map(str, core))
    rank = ("alpha", "beta", "rc", "stable").index(channel)
    if channel != "stable":
        number = key[4] + 1 if bump == "continue" and rank == key[3] else 1
        version += f"-{channel}.{number}"
    elif suffix == "fix":
        version += "-fix"
    if version_key(version) <= key:
        raise ValueError("Cannot move backwards to an earlier release channel")
    return version


def plan(ref, platform, mode, bump, channel, resume="", suffix=""):
    if not ref.startswith("refs/heads/"):
        raise ValueError("Select a branch, not a tag")
    if mode == "android" and (ref != "refs/heads/main" or not resume.startswith("v")
                              or not VERSION.fullmatch(resume[1:])):
        raise ValueError("Android backfill requires main and an existing release tag")
    publishing = mode in ("draft", "publish", "android")
    if publishing and platform != "all":
        raise ValueError("Every release requires all platforms")
    tags = [t[1:] for t in git("tag", "--list", "v*").splitlines() if VERSION.fullmatch(t[1:])]
    local = check_workspace_versions(Path.cwd())
    latest = max([local, *tags], key=version_key)
    base = latest
    sections = read_log()
    source = git("rev-parse", "HEAD")
    if resume:
        resume_version = resume.removeprefix("v")
        resume_tags = tags if is_preview(resume_version) else [t for t in tags if not is_preview(t)]
        resume_latest = max([local, *resume_tags], key=version_key)
        if (not publishing or resume != f"v{resume_latest}" or local != resume_latest or resume_latest not in tags
                or git("log", "-1", "--format=%B", f"refs/tags/{resume}") != f"Release {resume}\n\nRelease-Ref: {ref}"):
            raise ValueError("Resume only the latest release commit on its original branch")
        source = git("rev-parse", f"refs/tags/{resume}^{{commit}}")
        git("merge-base", "--is-ancestor", source, "HEAD")
        base = resume_latest
        version = resume_latest
        items = sections[resume]
        if mode != "android":
            validate_notes(items, sections, version)
    else:
        # Allow main to keep cutting stable patches while a newer rc preview
        # line already exists on another branch. A -fix release likewise
        # continues the latest stable line instead of promoting a newer preview.
        if channel == "stable" and (bump != "continue" or suffix == "fix"):
            stable_tags = [t for t in tags if not is_preview(t)]
            base = max([local, *stable_tags], key=version_key)
        version = next_version(base, bump, channel, suffix)
        items = changes(sections, not is_preview(version), version)
        if publishing and (not items or f"v{version}" in sections or version in tags):
            raise ValueError("Empty or duplicate release")
    if publishing and not is_preview(version) and ref != "refs/heads/main":
        raise ValueError("Stable releases require main")
    return {
        "version": version, "tag": f"v{version}", "previous": base, "source": source,
        "day": datetime.now(timezone.utc).date().isoformat(),
        "matrix": matrix(platform), "entries": len(items),
    }, render_release(items)


def prepare(version):
    version_key(version)
    root = Path.cwd()
    old = check_workspace_versions(root)
    names = workspace_package_names(root)

    cargo_path = root / "Cargo.toml"
    cargo_text = cargo_path.read_text(encoding="utf-8")
    cargo_path.write_text(
        replace_section_version(cargo_text, "workspace.package", old, version),
        encoding="utf-8",
    )

    lock_path = root / "Cargo.lock"
    lock_text = lock_path.read_text(encoding="utf-8")
    for name in names:
        pattern = r'(^name = "' + re.escape(name) + r'"\nversion = ")' + re.escape(old) + r'"'
        lock_text, count = re.subn(pattern, lambda m: m[1] + version + '"', lock_text, flags=re.M)
        if count != 1:
            raise ValueError(f"Expected one {name} {old} in Cargo.lock")
    lock_path.write_text(lock_text, encoding="utf-8")
    check_workspace_versions(root)


def render_description(tag, version, android_code, repo, changes_text):
    base = f"https://github.com/{repo}/releases/download/{tag}/ClashLite-{version}"
    table = download_table(base)
    heading = f"## 下载 Clash Lite {tag}"
    if "-rc." in tag:
        heading += "（RC 候选版）"
    body = changes_text.rstrip("\n")
    return "\n".join([
        heading,
        f"<!-- clashlite-android-version-code: {android_code} -->",
        "",
        table,
        "",
        "所有版本均内置 Concord 和地理规则数据。Windows、macOS 和 Linux（GNOME、KDE）支持系统代理。Windows 和 macOS 支持 TUN，Linux 的 TUN 为实验性功能。",
        "",
        "## 本版更新",
        body,
        "",
        "## 安装与升级",
        "",
        "- **Windows**　先从托盘退出旧版。确认安装后，安装向导会自动卸载旧版并保留独立的数据目录。完成页默认勾选「创建桌面快捷方式」和「安装完成后启动 Clash Lite」，均可取消。便携版完整解压后运行 clashlite.exe。首次启动默认尝试启用系统代理。",
        "- **macOS**　打开 DMG 将左侧的 Clash Lite 拖到右侧的 Applications。应用为临时签名，未经 Apple 公证，首次打开需在「系统设置 → 隐私与安全性」中允许。",
        "- **Linux**　DEB 用于 Debian 系，RPM 用于 Fedora、RHEL 和 openSUSE。AppImage 与 TAR.GZ 不绑定发行版，解压 TAR.GZ 后运行 `./clashlite`（可选运行 `./install-desktop.sh` 添加菜单图标）。需要 GTK 4.14 或更高版本和 glibc 2.38 或更高版本。x64 与 ARM64 的文件名不同，请按本机架构选择。",
        "- **Android**　支持 Android 9 及以上的 ARM64 设备（arm64-v8a）。升级时请直接覆盖安装以保留数据。",
        "- **升级**　Windows 新版更新器优先下载 EXE，校验后点击「安装新版」。旧版若只下载 ZIP，可直接使用上方 EXE。macOS 更新器下载 DMG，打开后将新版拖入 Applications 替换。如果已使用其他代理客户端，请先取消自动启动，避免同时接管系统代理。",
        "",
        f"[使用手册](https://github.com/{repo}/blob/{tag}/docs/GUIDE.md) · [SHA-256 文件校验](https://github.com/{repo}/releases/download/{tag}/SHA256SUMS.txt)",
        "",
    ])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=("plan", "prepare", "archive", "notes"))
    parser.add_argument("--changes", type=Path, default=Path("changes.md"))
    parser.add_argument("--output", type=Path, default=Path("notes.md"))
    args = parser.parse_args()
    env = os.environ
    if args.command == "plan":
        data, notes = plan(env["GITHUB_REF"], env["PLATFORM"], env["MODE"],
                           env["BUMP"], env["CHANNEL"], env["RESUME"],
                           "" if env.get("SUFFIX") == "none" else env.get("SUFFIX", ""))
        with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            for key, value in data.items():
                print(f"{key}={json.dumps(value) if isinstance(value, dict) else value}", file=output)
        with open(env["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(f"### {env['MODE']} · {data['previous']} → {data['tag']}", file=summary)
            if env["MODE"] != "android":
                print(", ".join(t["name"] for t in data["matrix"]["include"]), file=summary)
            else:
                print(f"仅补打原标签提交 {data['source']}，不修改标签和发布页。", file=summary)
            if env["MODE"] in {"draft", "publish", "android"} or (env["MODE"] == "preview" and env["PLATFORM"] == "all"):
                print("\nAndroid · " + ", ".join(ANDROID_ABIS) + " · 正式签名", file=summary)
            elif env["MODE"] == "build" and env.get("INCLUDE_ANDROID") == "true":
                print("\nAndroid · arm64-v8a · Dev", file=summary)
            print(f"\n{data['entries']} 条更新\n\n{notes}", file=summary)
    elif args.command == "notes":
        description = render_description(
            env["TAG"],
            env["VERSION"],
            env["ANDROID_CODE"],
            env["GH_REPO"],
            args.changes.read_text(encoding="utf-8"),
        )
        args.output.write_text(description, encoding="utf-8")
    else:
        prepare(env["VERSION"])
        if args.command == "archive" and not env["RESUME"]:
            archive("v" + env["VERSION"], env["DAY"])
