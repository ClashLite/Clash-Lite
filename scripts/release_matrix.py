"""Every release target and the packages it produces.

The release workflow, the artifact checker and the GitHub release notes all
read this list, so a new architecture cannot ship in one place and be missed
in another.
"""

FORMATS = {
    "windows": ("exe", "zip"),
    "macos": ("dmg",),
    "linux": ("deb", "rpm", "AppImage", "tar.gz", "zip"),
}

# Concord publishes one binary per target. The Rust triple selects both the
# client build and the pinned core.
TARGETS = (
    {
        "name": "windows-x64",
        "platform": "windows",
        "arch": "x64",
        "runner": "windows-latest",
        "rust": "x86_64-pc-windows-msvc",
        "title": "Windows 10 / 11 · Intel 或 AMD 64 位",
    },
    {
        "name": "windows-arm64",
        "platform": "windows",
        "arch": "arm64",
        "runner": "windows-11-arm",
        "rust": "aarch64-pc-windows-msvc",
        "title": "Windows 11 · ARM64",
    },
    {
        "name": "macos-arm64",
        "platform": "macos",
        "arch": "arm64",
        "runner": "macos-15",
        "rust": "aarch64-apple-darwin",
        "title": "macOS 13+ · Apple 芯片",
    },
    {
        "name": "macos-x64",
        "platform": "macos",
        "arch": "x64",
        "runner": "macos-15-intel",
        "rust": "x86_64-apple-darwin",
        "title": "macOS 13+ · Intel",
    },
    {
        "name": "linux-x64",
        "platform": "linux",
        "arch": "x64",
        "runner": "ubuntu-24.04",
        "rust": "x86_64-unknown-linux-gnu",
        "title": "Linux · x64",
    },
    {
        "name": "linux-arm64",
        "platform": "linux",
        "arch": "arm64",
        "runner": "ubuntu-24.04-arm",
        "rust": "aarch64-unknown-linux-gnu",
        "title": "Linux · ARM64",
    },
)

INSTALLERS = {
    "exe": "下载安装程序 EXE",
    "dmg": "下载磁盘映像 DMG",
    "pkg": "下载安装器 PKG",
    "deb": "下载 DEB",
    "rpm": "下载 RPM",
}
PORTABLE = {
    "AppImage": "下载 AppImage",
    "zip": "下载 ZIP",
    "tar.gz": "下载 TAR.GZ",
}


def suffix(target, fmt):
    base = f"{target['platform']}-{target['arch']}"
    if fmt == "exe":
        return f"{base}-setup.exe"
    return f"{base}.{fmt}"


# Official packages only. The independent Dev/Debug workflow supports additional test targets.
ANDROID_ABIS = ("arm64-v8a",)


def desktop_suffixes():
    return [suffix(target, fmt) for target in TARGETS for fmt in FORMATS[target["platform"]]]


def expected_suffixes():
    return desktop_suffixes() + [f"android-{abi}.apk" for abi in ANDROID_ABIS]


def filenames(version, *, desktop_only=False):
    items = desktop_suffixes() if desktop_only else expected_suffixes()
    return [f"ClashLite-{version}-{item}" for item in items]


def for_platform(platform):
    if platform in ("", "all"):
        return list(TARGETS)
    return [target for target in TARGETS if target["platform"] == platform]


def selected_formats(platform, fmt):
    formats = FORMATS.get(platform)
    if not formats:
        raise ValueError(f"Unknown desktop platform {platform!r}")
    if fmt == "all":
        return list(formats)
    if fmt not in formats:
        raise ValueError(f"Unsupported {platform} format: {fmt!r}")
    return [fmt]


def matrix(platform="all", arch="all", fmt="all"):
    if platform == "all" and fmt != "all":
        raise ValueError("Select a single platform before choosing a format")
    if platform not in (*FORMATS, "all") or arch not in ("x64", "arm64", "all", "default"):
        raise ValueError(f"Unknown desktop target {platform!r}/{arch!r}")
    jobs = []
    for target in for_platform(platform):
        # The first target for each platform is its normal CI runner.
        if arch == "default" and target != for_platform(target["platform"])[0]:
            continue
        if arch not in (target["arch"], "all", "default"):
            continue
        jobs.append({
            **{key: target[key] for key in ("platform", "name", "runner", "rust", "arch")},
            "fetch_depth": 0 if target["platform"] == "linux" else 1,
            "format": fmt,
            "formats": selected_formats(target["platform"], fmt),
        })
    if not jobs:
        raise ValueError(f"No targets for {platform}/{arch}")
    return {"include": jobs}


def _links(base, target, labels):
    parts = []
    for fmt in FORMATS[target["platform"]]:
        label = labels.get(fmt)
        if label:
            parts.append(f"[{label}]({base}-{suffix(target, fmt)})")
    return " · ".join(parts) or "—"


def download_table(base):
    rows = [
        "| 平台 | 安装包 | 便携版 |",
        "| --- | --- | --- |",
    ]
    for target in TARGETS:
        rows.append(
            "| {title} | {install} | {portable} |".format(
                title=target["title"],
                install=_links(base, target, INSTALLERS),
                portable=_links(base, target, PORTABLE),
            )
        )
    for abi in ANDROID_ABIS:
        rows.append(f"| Android 9+ · {abi} | [APK]({base}-android-{abi}.apk) | — |")
    return "\n".join(rows)
