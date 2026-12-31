"""Wrap the tested portable payload into native installers for all platforms (Python 3.9+)."""
import argparse
import hashlib
import math
import os
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess
import tarfile
import tempfile
import time
import zipfile
import zlib

from package import (
    ARCH_NAME,
    GEO,
    OS_NAME,
    ROOT,
    SYSTEM,
    TARGET,
    artifact_stem,
    artifact_version,
)

REPO_URL = "https://github.com/ClashLite/Clash-Lite"

PLATFORM_FORMATS = {
    "windows": ("exe",),
    "darwin": ("dmg",),
    "linux": ("deb", "rpm", "AppImage", "tar.gz"),
}

MACOS_DMG_WIDTH = 600
MACOS_DMG_HEIGHT = 360
MACOS_DMG_TITLEBAR = 28
MACOS_DMG_ICON_SIZE = 128
# Symmetric placement around center (300, 180): Clash Lite.app on left, Applications on right.
MACOS_DMG_APP_POS = (160, 180)
MACOS_DMG_APPS_POS = (440, 180)

INSTALLER_MAGIC = {
    ".exe": b"MZ",
    ".deb": b"!<arch>\n",
    ".rpm": b"\xed\xab\xee\xdb",
    ".gz": b"\x1f\x8b",
    ".appimage": b"\x7fELF",
    ".pkg": b"xar!",
}

DESKTOP_ENTRY_TEMPLATE = """[Desktop Entry]
Type=Application
Name=Clash Lite
GenericName=Proxy Client
Comment=Lightweight desktop proxy client with bundled Concord
Comment[zh_CN]=轻量桌面代理客户端（内置 Concord）
Exec={exec_path}
Icon={icon}
Categories=Network;
Keywords=proxy;clash;network;concord;
StartupWMClass=clashlite
StartupNotify=false
Terminal=false
"""

APPSTREAM_XML = """<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>io.github.clashlite.clashlite.desktop</id>
  <name>Clash Lite</name>
  <summary>Lightweight desktop proxy client with bundled Concord</summary>
  <summary xml:lang="zh_CN">轻量桌面代理客户端（内置 Concord）</summary>
  <description>
    <p>Clash Lite is a lightweight desktop proxy client with bundled Concord. Closing the window hides the interface; the tray and Concord keep forwarding until you quit.</p>
    <p xml:lang="zh_CN">Clash Lite 是轻量桌面代理客户端，内置 Concord。关闭窗口只隐藏界面，托盘与 Concord 继续转发，退出后才停止。</p>
  </description>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>LicenseRef-PolyForm-Noncommercial-1.0.0</project_license>
  <developer id="io.github.clashlite">
    <name>Clash Lite contributors</name>
  </developer>
  <url type="homepage">https://github.com/ClashLite/Clash-Lite</url>
  <launchable type="desktop-id">clashlite.desktop</launchable>
  <provides>
    <binary>clashlite</binary>
  </provides>
  <icon type="stock">clashlite</icon>
  <categories>
    <category>Network</category>
  </categories>
  <keywords>
    <keyword>proxy</keyword>
    <keyword>clash</keyword>
    <keyword>network</keyword>
    <keyword>concord</keyword>
  </keywords>
  <content_rating type="oars-1.1">
    <content_attribute id="violence">none</content_attribute>
    <content_attribute id="sex-nudity">none</content_attribute>
    <content_attribute id="language-profanity">none</content_attribute>
  </content_rating>
</component>
"""


def write_appstream_metainfo(base):
    """Write AppStream metadata under usr/share/metainfo (FHS root or AppDir root)."""
    metainfo = Path(base) / "usr/share/metainfo/io.github.clashlite.clashlite.appdata.xml"
    metainfo.parent.mkdir(parents=True, exist_ok=True)
    metainfo.write_text(APPSTREAM_XML, encoding="utf-8")
    metainfo.chmod(0o644)
    return metainfo


LINUX_WRAPPER = """#!/bin/sh
exec /opt/clashlite/clashlite "$@"
"""

LINUX_CACHE_HOOK = """#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
"""

TARBALL_INSTALL_DESKTOP = """#!/bin/sh
set -eu
DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
APP_DIR="$DATA_HOME/applications"
ICON_DIR="$DATA_HOME/icons/hicolor/512x512/apps"

mkdir -p "$APP_DIR" "$ICON_DIR"
cp "$DIR/icon.png" "$ICON_DIR/clashlite.png"
cat > "$APP_DIR/clashlite.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Clash Lite
GenericName=Proxy Client
Comment=Lightweight desktop proxy client with bundled Concord
Comment[zh_CN]=轻量桌面代理客户端（内置 Concord）
Exec="$DIR/clashlite"
Icon=clashlite
Categories=Network;
Keywords=proxy;clash;network;concord;
StartupWMClass=clashlite
StartupNotify=false
Terminal=false
EOF
chmod 644 "$ICON_DIR/clashlite.png" "$APP_DIR/clashlite.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$APP_DIR" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$DATA_HOME/icons/hicolor" || true
fi
echo "Installed Clash Lite desktop entry to $APP_DIR/clashlite.desktop"
"""

TARBALL_UNINSTALL_DESKTOP = """#!/bin/sh
set -eu
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
rm -f "$DATA_HOME/applications/clashlite.desktop"
rm -f "$DATA_HOME/icons/hicolor/512x512/apps/clashlite.png"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$DATA_HOME/applications" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$DATA_HOME/icons/hicolor" || true
fi
echo "Removed Clash Lite desktop entry from $DATA_HOME"
"""


def run(*args, capture=False):
    if capture:
        return subprocess.run(args, check=True, text=True, capture_output=True)
    return subprocess.run(args, check=True)


def verify_artifact(path, *, min_size=1024 * 1024):
    path = Path(path)
    if not path.is_file():
        raise FileNotFoundError(f"Installer not created: {path}")
    size = path.stat().st_size
    if size < min_size:
        raise ValueError(f"Incomplete installer ({size} bytes < {min_size}): {path}")
    magic = INSTALLER_MAGIC.get(path.suffix.lower())
    if magic is not None:
        with path.open("rb") as f:
            head = f.read(len(magic))
        if head != magic:
            raise ValueError(f"Invalid magic header for {path.name}: {head!r} != {magic!r}")
    return path


def package_version(version):
    """Debian and RPM version: a pre-release suffix after `~` sorts before the release.

    RPM rejects `-` in Version, and `0.5.0-alpha.1` would sort after `0.5.0` in dpkg.
    """
    return version.replace("-", "~", 1)


def file_version(version):
    """Windows file version: four numbers, without the pre-release suffix.

    Non-official dev labels (such as `2026-12-26 13:42 dev`) carry no leading
    semver version numbers and map to `0.0.0.0` so VS_FIXEDFILEINFO stays valid.
    """
    if not re.fullmatch(r"\d+\.\d+(?:\.\d+)?(?:\.\d+)?(?:[-+][0-9A-Za-z.+-]+)?", version):
        return "0.0.0.0"
    numbers = version.split("-", 1)[0].split("+", 1)[0].split(".")
    return ".".join((numbers + ["0"] * 4)[:4])


def windows_exe(stage, stem, out_dir, *, version=None, arch_name=ARCH_NAME):
    version = artifact_version() if version is None else version
    compiler = shutil.which("iscc") or str(
        Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
        / "Inno Setup 6/ISCC.exe"
    )
    app_arch = {"x64": "x64compatible", "arm64": "arm64"}[arch_name]
    with tempfile.TemporaryDirectory(dir=Path(stage).parent) as tmp:
        install_payload = Path(tmp) / "payload"
        shutil.copytree(stage, install_payload, ignore=shutil.ignore_patterns("data"))
        run(
            compiler,
            "/Qp",
            f"/DAppVersion={version}",
            f"/DFileVersion={file_version(version)}",
            f"/DAppArch={app_arch}",
            f"/DPayload={install_payload}",
            f"/O{out_dir}",
            f"/F{stem}-setup",
            ROOT / "scripts/windows.iss",
        )
    return verify_artifact(out_dir / f"{stem}-setup.exe")


def _point_segment_distance(px, py, ax, ay, bx, by):
    dx = bx - ax
    dy = by - ay
    denom = dx * dx + dy * dy
    t = 0.0 if denom == 0.0 else max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / denom))
    cx = ax + t * dx
    cy = ay + t * dy
    return math.hypot(px - cx, py - cy)


def _png_chunk(tag, data):
    return (
        struct.pack(">I", len(data))
        + tag
        + data
        + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    )


def _draw_macos_dmg_background_png(dest, *, scale=1):
    """Render a clean rectangular DMG background with a centered left-to-right arrow (no external deps)."""
    w = MACOS_DMG_WIDTH * scale
    h = MACOS_DMG_HEIGHT * scale

    # Arrow geometry in logical points, centered at (300, 180), pointing right.
    cx = MACOS_DMG_WIDTH / 2.0
    cy = MACOS_DMG_HEIGHT / 2.0
    half_len = 36.0
    head_len = 18.0
    head_half_h = 18.0
    tail_x = cx - half_len
    tip_x = cx + half_len
    radius = 2.75
    segments = (
        (tail_x, cy, tip_x - 1.2, cy),
        (tip_x, cy, tip_x - head_len, cy - head_half_h),
        (tip_x, cy, tip_x - head_len, cy + head_half_h),
    )
    # Bounding box in pixel coordinates to skip SDF math outside the arrow region.
    pad = radius + 2.0
    min_x = max(0, int((tail_x - pad) * scale))
    max_x = min(w - 1, int((tip_x + pad) * scale))
    min_y = max(0, int((cy - head_half_h - pad) * scale))
    max_y = min(h - 1, int((cy + head_half_h + pad) * scale))

    top_rgb = (248.0, 250.0, 252.0)
    bot_rgb = (236.0, 240.0, 245.0)
    arrow_rgb = (122.0, 138.0, 158.0)
    inv_scale = 1.0 / scale
    aa = 0.75 * inv_scale

    rows = bytearray()
    for y in range(h):
        ratio = y / max(h - 1, 1)
        br = top_rgb[0] + (bot_rgb[0] - top_rgb[0]) * ratio
        bg = top_rgb[1] + (bot_rgb[1] - top_rgb[1]) * ratio
        bb = top_rgb[2] + (bot_rgb[2] - top_rgb[2]) * ratio
        row = bytearray([0]) + bytes((int(br), int(bg), int(bb))) * w
        if min_y <= y <= max_y:
            py = (y + 0.5) * inv_scale
            for x in range(min_x, max_x + 1):
                px = (x + 0.5) * inv_scale
                dist = min(
                    _point_segment_distance(px, py, ax, ay, bx, by)
                    for ax, ay, bx, by in segments
                )
                if dist < radius + aa:
                    alpha = max(0.0, min(1.0, (radius + aa - dist) / (2.0 * aa)))
                    idx = 1 + x * 3
                    row[idx] = int(br + (arrow_rgb[0] - br) * alpha)
                    row[idx + 1] = int(bg + (arrow_rgb[1] - bg) * alpha)
                    row[idx + 2] = int(bb + (arrow_rgb[2] - bb) * alpha)
        rows.extend(row)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"IDAT", zlib.compress(bytes(rows), 9))
        + _png_chunk(b"IEND", b"")
    )
    Path(dest).write_bytes(png)
    return Path(dest)


def create_macos_dmg_background(bg_dir):
    """Create a HiDPI TIFF background on macOS (or 1x PNG fallback off macOS)."""
    bg_dir = Path(bg_dir)
    bg_dir.mkdir(parents=True, exist_ok=True)
    bg_1x = bg_dir / "background.png"
    _draw_macos_dmg_background_png(bg_1x, scale=1)
    if shutil.which("tiffutil"):
        bg_2x = bg_dir / "background@2x.png"
        bg_tiff = bg_dir / "background.tiff"
        _draw_macos_dmg_background_png(bg_2x, scale=2)
        run("tiffutil", "-cathidpicheck", bg_1x, bg_2x, "-out", bg_tiff)
        bg_1x.unlink(missing_ok=True)
        bg_2x.unlink(missing_ok=True)
        return bg_tiff
    return bg_1x


def render_macos_dmg_applescript(volume_name, background_name):
    """AppleScript configuring a symmetric rectangular Finder window for the DMG."""
    left, top = 120, 120
    right = left + MACOS_DMG_WIDTH
    bottom = top + MACOS_DMG_HEIGHT + MACOS_DMG_TITLEBAR
    apps_x, apps_y = MACOS_DMG_APPS_POS
    app_x, app_y = MACOS_DMG_APP_POS
    escaped_vol = volume_name.replace("\\", "\\\\").replace('"', '\\"')
    escaped_bg = background_name.replace("\\", "\\\\").replace('"', '\\"')
    return f'''tell application "Finder"
    tell disk "{escaped_vol}"
        open
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set the bounds of container window to {{{left}, {top}, {right}, {bottom}}}
        set viewOptions to the icon view options of container window
        set arrangement of viewOptions to not arranged
        set icon size of viewOptions to {MACOS_DMG_ICON_SIZE}
        set text size of viewOptions to 13
        set background picture of viewOptions to file ".background:{escaped_bg}"
        set position of item "Clash Lite.app" of container window to {{{app_x}, {app_y}}}
        set position of item "Applications" of container window to {{{apps_x}, {apps_y}}}
        update without registering applications
        delay 1
        close
    end tell
end tell
'''


def stage_macos_dmg_root(stage, dmg_root):
    """Arrange a symmetric DMG layout: Applications on left, Clash Lite.app on right, hidden background."""
    stage = Path(stage)
    dmg_root = Path(dmg_root)
    dmg_root.mkdir(parents=True, exist_ok=True)
    app_src = stage / "Clash Lite.app"
    if not app_src.is_dir():
        raise FileNotFoundError(f"Missing Clash Lite.app in {stage}")
    shutil.copytree(app_src, dmg_root / "Clash Lite.app", symlinks=True)
    (dmg_root / "Applications").symlink_to("/Applications")
    create_macos_dmg_background(dmg_root / ".background")
    return dmg_root


def detach_dmg_volume(device, *, sleep=time.sleep, run_cmd=subprocess.run):
    """Detach a mounted DMG whole disk reliably when Finder or Spotlight lags."""
    target = re.sub(r"^(/dev/disk\d+)s\d+$", r"\1", device)
    for delay in (1, 2, 2, 3, 4):
        result = run_cmd(["hdiutil", "detach", target], capture_output=True)
        if result.returncode == 0:
            return
        sleep(delay)
    last = None
    for delay in (2, 3, 4, 5, 0):
        last = run_cmd(["hdiutil", "detach", "-force", target], capture_output=True)
        if last.returncode == 0:
            return
        if delay:
            sleep(delay)
    raise subprocess.CalledProcessError(
        last.returncode,
        ["hdiutil", "detach", "-force", target],
        output=getattr(last, "stdout", None),
        stderr=getattr(last, "stderr", None),
    )


def macos_dmg(stage, stem, out_dir, **_kwargs):
    output = out_dir / f"{stem}.dmg"
    run("codesign", "--verify", "--deep", "--strict", stage / "Clash Lite.app")
    with tempfile.TemporaryDirectory(dir=stage.parent) as tmp:
        tmp_path = Path(tmp)
        dmg_root = stage_macos_dmg_root(stage, tmp_path / "dmg")
        bg_files = list((dmg_root / ".background").iterdir())
        bg_name = bg_files[0].name
        rw_dmg = tmp_path / "rw.dmg"
        run(
            "hdiutil",
            "create",
            "-ov",
            "-fs",
            "HFS+",
            "-format",
            "UDRW",
            "-volname",
            "Clash Lite",
            "-srcfolder",
            dmg_root,
            rw_dmg,
        )
        attach = subprocess.run(
            ["hdiutil", "attach", "-readwrite", "-noverify", "-noautoopen", "-plist", str(rw_dmg)],
            check=True,
            capture_output=True,
        )
        plist = plistlib.loads(attach.stdout)
        device = None
        mount_point = None
        for entity in plist.get("system-entities", []):
            if entity.get("mount-point"):
                mount_point = Path(entity["mount-point"])
                device = entity.get("dev-entry") or device
                break
            if not device and entity.get("dev-entry"):
                device = entity["dev-entry"]
        if not mount_point or not device:
            raise RuntimeError("Failed to determine mounted DMG volume")
        try:
            script = render_macos_dmg_applescript(mount_point.name, bg_name)
            subprocess.run(["osascript", "-e", script], check=True)
            run("sync")
            time.sleep(1.0)
        finally:
            detach_dmg_volume(device)
        output.unlink(missing_ok=True)
        run(
            "hdiutil",
            "convert",
            rw_dmg,
            "-format",
            "UDZO",
            "-imagekey",
            "zlib-level=9",
            "-o",
            output,
        )
    run("hdiutil", "verify", output)
    return verify_artifact(output)


def render_macos_distribution_xml(version, arch_name, component_pkg):
    host_arch = {"arm64": "arm64", "x64": "x86_64"}[arch_name]
    return f"""<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
    <title>Clash Lite {version}</title>
    <options customize="never" require-scripts="false" hostArchitectures="{host_arch}"/>
    <domains enable_localSystem="true" enable_currentUserHome="false"/>
    <license file="LICENSE" mime-type="text/plain"/>
    <choices-outline>
        <line choice="default">
            <line choice="app.clashlite.desktop"/>
        </line>
    </choices-outline>
    <choice id="default"/>
    <choice id="app.clashlite.desktop" visible="false">
        <pkg-ref id="app.clashlite.desktop"/>
    </choice>
    <pkg-ref id="app.clashlite.desktop" version="{version}" onConclusion="none">{component_pkg}</pkg-ref>
</installer-gui-script>
"""


def macos_pkg(stage, stem, out_dir, *, version=None, arch_name=ARCH_NAME):
    version = artifact_version() if version is None else version
    output = out_dir / f"{stem}.pkg"
    app_src = stage / "Clash Lite.app"
    run("codesign", "--verify", "--deep", "--strict", app_src)
    with tempfile.TemporaryDirectory(dir=stage.parent) as tmp:
        tmp_path = Path(tmp)
        pkg_root = tmp_path / "root"
        pkg_root.mkdir()
        shutil.copytree(app_src, pkg_root / "Clash Lite.app", symlinks=True)
        component_name = "clashlite-component.pkg"
        component_pkg = tmp_path / component_name
        run(
            "pkgbuild",
            "--root",
            pkg_root,
            "--install-location",
            "/Applications",
            "--identifier",
            "app.clashlite.desktop",
            "--version",
            version,
            component_pkg,
        )
        resources = tmp_path / "resources"
        resources.mkdir()
        shutil.copyfile(ROOT / "LICENSE", resources / "LICENSE")
        dist = tmp_path / "Distribution.xml"
        dist.write_text(
            render_macos_distribution_xml(version, arch_name, component_name),
            encoding="utf-8",
        )
        run(
            "productbuild",
            "--distribution",
            dist,
            "--resources",
            resources,
            "--package-path",
            tmp_path,
            output,
        )
    listing = run("xar", "-tf", output, capture=True).stdout
    if component_name not in listing:
        raise ValueError(f"Component payload missing from {output}")
    return verify_artifact(output)


def prepare_linux_tree(stage, root):
    """Build a standard Linux FHS staging tree for DEB and RPM packages."""
    stage = Path(stage)
    root = Path(root)
    payload = root / "opt/clashlite"
    payload.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(stage, payload, ignore=shutil.ignore_patterns("data"))

    for entry in payload.rglob("*"):
        if entry.is_dir():
            entry.chmod(0o755)
        elif entry.name in ("clashlite", "concord"):
            entry.chmod(0o755)
        else:
            entry.chmod(0o644)

    icon_src = ROOT / "icons/icon-512.png"
    shutil.copyfile(icon_src, payload / "icon.png")
    (payload / "icon.png").chmod(0o644)

    linux_icon_sizes = [16, 32, 48, 128, 256, 512]
    try:
        from PIL import Image

        with Image.open(icon_src) as im, Image.open(icon_src.with_name("tray-default.png")) as small:
            for sz in linux_icon_sizes:
                rgba = small if sz <= 32 else im
                dest = root / f"usr/share/icons/hicolor/{sz}x{sz}/apps/clashlite.png"
                dest.parent.mkdir(parents=True, exist_ok=True)
                if sz == 512 and rgba.size == (512, 512):
                    shutil.copyfile(icon_src, dest)
                else:
                    rgba.resize((sz, sz), Image.Resampling.LANCZOS).save(dest, format="PNG")
                dest.chmod(0o644)
    except ImportError:
        hicolor = root / "usr/share/icons/hicolor/512x512/apps/clashlite.png"
        hicolor.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(icon_src, hicolor)
        hicolor.chmod(0o644)

    wrapper = root / "usr/bin/clashlite"
    wrapper.parent.mkdir(parents=True, exist_ok=True)
    wrapper.write_text(LINUX_WRAPPER, encoding="utf-8")
    wrapper.chmod(0o755)

    desktop = root / "usr/share/applications/clashlite.desktop"
    desktop.parent.mkdir(parents=True, exist_ok=True)
    desktop.write_text(
        DESKTOP_ENTRY_TEMPLATE.format(exec_path="/usr/bin/clashlite", icon="clashlite"),
        encoding="utf-8",
    )
    desktop.chmod(0o644)
    write_appstream_metainfo(root)

    doc_dir = root / "usr/share/doc/clashlite"
    doc_dir.mkdir(parents=True, exist_ok=True)
    for name in (
        "LICENSE",
        "NOTICE",
        "Concord-LICENSE.txt",
        "Concord-THIRD_PARTY_NOTICES.md",
        "Concord-NOTICE.txt",
        "GeoData-NOTICE.txt",
    ):
        src = payload / name
        if src.is_file():
            shutil.copyfile(src, doc_dir / name)
            (doc_dir / name).chmod(0o644)
    copyright_file = doc_dir / "copyright"
    copyright_file.write_text(
        f"Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n"
        f"Upstream-Name: Clash Lite\n"
        f"Source: {REPO_URL}\n\n"
        f"Files: *\n"
        f"License: PolyForm-Noncommercial-1.0.0\n"
        f" See /usr/share/doc/clashlite/LICENSE and /usr/share/doc/clashlite/NOTICE.\n\n"
        f"Files: /opt/clashlite/concord\n"
        f"License: GPL-3.0-or-later\n"
        f" See /usr/share/doc/clashlite/Concord-LICENSE.txt and Concord-NOTICE.txt.\n",
        encoding="utf-8",
    )
    copyright_file.chmod(0o644)
    return root


def directory_size_kib(root):
    total = sum(p.stat().st_size for p in Path(root).rglob("*") if p.is_file())
    return max(1, (total + 1023) // 1024)


def render_deb_control(version, deb_arch, installed_kib):
    return (
        f"Package: clashlite\n"
        f"Version: {package_version(version)}\n"
        f"Architecture: {deb_arch}\n"
        f"Section: net\n"
        f"Priority: optional\n"
        f"Installed-Size: {installed_kib}\n"
        f"Maintainer: Clash Lite contributors <noreply@users.noreply.github.com>\n"
        f"Homepage: {REPO_URL}\n"
        f"Depends: libgtk-4-1 (>= 4.14), libc6 (>= 2.38)\nRecommends: libsecret-tools\n"
        f"Description: Lightweight desktop proxy client with bundled Concord\n"
        f" Clash Lite draws its window and tray with NSH. Closing the window hides\n"
        f" the interface. The tray and Concord keep forwarding until you quit.\n"
    )


def linux_deb(stage, stem, out_dir, *, version=None, arch_name=ARCH_NAME):
    version = artifact_version() if version is None else version
    deb_arch = {"x64": "amd64", "arm64": "arm64"}[arch_name]
    with tempfile.TemporaryDirectory(dir=stage.parent) as tmp:
        root = prepare_linux_tree(stage, Path(tmp) / "deb")
        installed_kib = directory_size_kib(root)
        debian = root / "DEBIAN"
        debian.mkdir(mode=0o755)
        control = debian / "control"
        control.write_text(render_deb_control(version, deb_arch, installed_kib), encoding="utf-8")
        control.chmod(0o644)
        for hook in ("postinst", "postrm"):
            script = debian / hook
            script.write_text(LINUX_CACHE_HOOK, encoding="utf-8")
            script.chmod(0o755)

        output = out_dir / f"{stem}.deb"
        run("dpkg-deb", "--build", "--root-owner-group", root, output)
    run("dpkg-deb", "--info", output)
    contents = run("dpkg-deb", "--contents", output, capture=True).stdout
    print(contents)
    for required in (
        "./usr/bin/clashlite",
        "./opt/clashlite/clashlite",
        "./opt/clashlite/concord",
        "./usr/share/applications/clashlite.desktop",
        "./usr/share/metainfo/io.github.clashlite.clashlite.appdata.xml",
        "./usr/share/icons/hicolor/512x512/apps/clashlite.png",
    ):
        if required not in contents:
            raise ValueError(f"Expected entry {required} missing from {output}")
    return verify_artifact(output)


def render_rpm_spec(version, rpm_arch, stage_root):
    return f"""%global debug_package %{{nil}}
%global _build_id_links none
%global __os_install_post %{{nil}}
%global __strip /bin/true
%global _binary_filedigest_algorithm 8

Name:           clashlite
Version:        {package_version(version)}
Release:        1
Summary:        Lightweight desktop proxy client with bundled Concord
License:        PolyForm-Noncommercial-1.0.0
URL:            {REPO_URL}
BuildArch:      {rpm_arch}
AutoReqProv:    no
Requires:       gtk4 >= 4.14
Recommends:     libsecret

%description
Clash Lite is a lightweight desktop proxy client with bundled Concord.
Closing the window hides the interface. The tray and Concord keep forwarding until you quit.

%install
rm -rf %{{buildroot}}
mkdir -p %{{buildroot}}
cp -a "{stage_root}/." %{{buildroot}}/

%files
%defattr(-,root,root,-)
/opt/clashlite
%attr(0755,root,root) /usr/bin/clashlite
/usr/share/applications/clashlite.desktop
/usr/share/metainfo/io.github.clashlite.clashlite.appdata.xml
/usr/share/icons/hicolor/*/apps/clashlite.png
/usr/share/doc/clashlite

%post
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi

%postun
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
"""


def _sha256_file(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 256), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_rpm_concord_digest(output, stage):
    """Ensure rpmbuild did not strip or alter the bundled Concord binary."""
    expected = _sha256_file(Path(stage) / "concord")
    digests_out = run(
        "rpm",
        "-qp",
        "--qf",
        "[%{FILENAMES}\t%{FILEDIGESTS}\n]",
        output,
        capture=True,
    ).stdout
    digests = dict(
        line.split("\t", 1) for line in digests_out.splitlines() if "\t" in line
    )
    actual = digests.get("/opt/clashlite/concord", "").strip().lower()
    if actual != expected:
        raise ValueError(
            f"RPM modified /opt/clashlite/concord: {actual!r} != {expected!r}"
        )


def linux_rpm(stage, stem, out_dir, *, version=None, arch_name=ARCH_NAME):
    version = artifact_version() if version is None else version
    rpm_arch = {"x64": "x86_64", "arm64": "aarch64"}[arch_name]
    with tempfile.TemporaryDirectory(dir=stage.parent) as tmp:
        tmp_path = Path(tmp)
        tree = prepare_linux_tree(stage, tmp_path / "tree")
        topdir = tmp_path / "rpmbuild"
        for sub in ("BUILD", "RPMS", "SOURCES", "SPECS", "SRPMS"):
            (topdir / sub).mkdir(parents=True)
        spec = topdir / "SPECS/clashlite.spec"
        spec.write_text(render_rpm_spec(version, rpm_arch, tree), encoding="utf-8")
        run(
            "rpmbuild",
            "--define",
            f"_topdir {topdir}",
            "--target",
            rpm_arch,
            "-bb",
            spec,
        )
        rpms = list((topdir / "RPMS").rglob("*.rpm"))
        if len(rpms) != 1:
            raise ValueError(f"Expected 1 RPM output, found {rpms}")
        output = out_dir / f"{stem}.rpm"
        shutil.copyfile(rpms[0], output)
    run("rpm", "-qpi", output)
    contents = run("rpm", "-qpl", output, capture=True).stdout
    print(contents)
    for required in (
        "/usr/bin/clashlite",
        "/opt/clashlite/clashlite",
        "/opt/clashlite/concord",
        "/usr/share/applications/clashlite.desktop",
        "/usr/share/metainfo/io.github.clashlite.clashlite.appdata.xml",
        "/usr/share/icons/hicolor/512x512/apps/clashlite.png",
    ):
        if required not in contents:
            raise ValueError(f"Expected entry {required} missing from {output}")
    verify_rpm_concord_digest(output, stage)
    return verify_artifact(output)


def linux_tarball(stage, stem, out_dir, *, min_size=1024 * 1024, **_kwargs):
    """Build a portable .tar.gz with preserved executable bits and user-level desktop helpers."""
    output = out_dir / f"{stem}.tar.gz"
    with tempfile.TemporaryDirectory(dir=stage.parent) as tmp:
        bundle = Path(tmp) / stem
        shutil.copytree(stage, bundle)
        (bundle / "data").mkdir(exist_ok=True)
        shutil.copyfile(ROOT / "icons/icon-512.png", bundle / "icon.png")
        (bundle / "install-desktop.sh").write_text(TARBALL_INSTALL_DESKTOP, encoding="utf-8")
        (bundle / "uninstall-desktop.sh").write_text(TARBALL_UNINSTALL_DESKTOP, encoding="utf-8")

        exec_names = {"clashlite", "concord", "install-desktop.sh", "uninstall-desktop.sh"}
        for entry in bundle.rglob("*"):
            if entry.is_dir():
                entry.chmod(0o755)
            elif entry.name in exec_names:
                entry.chmod(0o755)
            else:
                entry.chmod(0o644)

        def normalize(info):
            info.uid = 0
            info.gid = 0
            info.uname = "root"
            info.gname = "root"
            if info.isdir():
                info.mode = 0o755
            elif Path(info.name).name in exec_names:
                info.mode = 0o755
            else:
                info.mode = 0o644
            return info

        with tarfile.open(output, "w:gz", compresslevel=9) as tar:
            for entry in sorted(bundle.rglob("*")):
                arcname = f"{stem}/{entry.relative_to(bundle).as_posix()}"
                tar.add(entry, arcname=arcname, recursive=False, filter=normalize)

    verify_tarball(output, stem, min_size=min_size)
    return output


def verify_tarball(path, stem, *, min_size=1024 * 1024):
    verify_artifact(path, min_size=min_size)
    with tarfile.open(path, "r:gz") as tar:
        members = {m.name: m for m in tar.getmembers()}
    required_exec = (
        f"{stem}/clashlite",
        f"{stem}/concord",
        f"{stem}/install-desktop.sh",
        f"{stem}/uninstall-desktop.sh",
    )
    for name in required_exec:
        member = members.get(name)
        if member is None:
            raise ValueError(f"Missing entry in tarball: {name}")
        if member.mode & 0o111 == 0:
            raise ValueError(f"Tarball entry is not executable: {name} ({oct(member.mode)})")
    for geo_name, _ in GEO:
        if f"{stem}/{geo_name}" not in members:
            raise ValueError(f"Missing GeoData in tarball: {geo_name}")
    for extra in (f"{stem}/icon.png", f"{stem}/LICENSE", f"{stem}/NOTICE"):
        if extra not in members:
            raise ValueError(f"Missing file in tarball: {extra}")
    return path


APPIMAGE_DESKTOP = """[Desktop Entry]
Type=Application
Name=Clash Lite
GenericName=Proxy Client
Comment=Lightweight desktop proxy client with bundled Concord
Exec=clashlite
Icon=clashlite
Categories=Network;
Terminal=false
"""

APPIMAGE_RUN = """#!/bin/sh
set -eu
HERE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "$HERE/usr/bin/clashlite" "$@"
"""


def stage_linux_appdir(stage, appdir):
    """Lay out a distro-neutral AppDir. The core stays next to the executable."""
    stage = Path(stage)
    appdir = Path(appdir)
    bindir = appdir / "usr/bin"
    bindir.mkdir(parents=True)
    for entry in stage.iterdir():
        if entry.name == "data":
            continue
        dest = bindir / entry.name
        if entry.is_dir():
            shutil.copytree(entry, dest)
        else:
            shutil.copy2(entry, dest)
        if dest.is_file() and dest.name in ("clashlite", "concord"):
            dest.chmod(0o755)
    shutil.copyfile(ROOT / "icons/icon-512.png", appdir / "clashlite.png")
    (appdir / "clashlite.desktop").write_text(APPIMAGE_DESKTOP, encoding="utf-8")
    # validate-tree looks for the launchable desktop file under
    # usr/share/applications, unlike the AppDir-root desktop above.
    applications = appdir / "usr/share/applications"
    applications.mkdir(parents=True, exist_ok=True)
    (applications / "clashlite.desktop").write_text(APPIMAGE_DESKTOP, encoding="utf-8")
    write_appstream_metainfo(appdir)
    (appdir / "AppRun").write_text(APPIMAGE_RUN, encoding="utf-8")
    (appdir / "AppRun").chmod(0o755)
    return appdir


def linux_appimage(stage, stem, out_dir, *, arch_name=ARCH_NAME, **_kwargs):
    tool = shutil.which("appimagetool")
    if tool is None:
        raise FileNotFoundError("appimagetool is required to build the Linux AppImage")
    output = out_dir / f"{stem}.AppImage"
    arch = {"x64": "x86_64", "arm64": "aarch64"}[arch_name]
    with tempfile.TemporaryDirectory(dir=stage.parent) as tmp:
        appdir = stage_linux_appdir(stage, Path(tmp) / "ClashLite.AppDir")
        env = os.environ.copy()
        env["ARCH"] = arch
        env["APPIMAGE_EXTRACT_AND_RUN"] = "1"
        # --no-appstream: appimagetool's validate-tree gate treats mere
        # warnings as fatal; the shipped metainfo is pinned by unit tests
        # instead of failing the whole AppImage build on catalog warnings.
        subprocess.run([tool, "--no-appstream", str(appdir), str(output)], check=True, env=env)
    output.chmod(0o755)
    return verify_artifact(output)


BUILDERS = {
    ("windows", "exe"): windows_exe,
    ("darwin", "dmg"): macos_dmg,
    ("darwin", "pkg"): macos_pkg,
    ("linux", "deb"): linux_deb,
    ("linux", "rpm"): linux_rpm,
    ("linux", "AppImage"): linux_appimage,
    ("linux", "tar.gz"): linux_tarball,
}


def resolve_formats(system, requested):
    supported = PLATFORM_FORMATS[system]
    if not requested or requested == "all":
        return list(supported)
    canonical = {item.casefold(): item for item in supported}
    tokens = [item.strip().casefold() for item in requested.split(",")]
    unknown = [item for item in tokens if item not in canonical]
    if unknown:
        raise ValueError(f"Unsupported format(s) for {system}: {unknown} (supported: {supported})")
    chosen = [canonical[item] for item in tokens]
    if len(set(chosen)) != len(chosen):
        raise ValueError(f"Duplicate formats for {system}: {requested}")
    return chosen


def build_installers(
    archive,
    out_dir,
    *,
    system=SYSTEM,
    formats="all",
    version=None,
    arch_name=ARCH_NAME,
    stem=None,
):
    archive = Path(archive).resolve()
    out_dir = Path(out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    chosen = resolve_formats(system, formats)
    explicit_version = version is not None
    version = artifact_version() if version is None else version
    outputs = []
    if system == "darwin" and archive.is_dir():
        if archive.name == "Clash Lite.app":
            stage = archive.parent
        elif (archive / "Clash Lite.app").is_dir():
            stage = archive
        else:
            raise FileNotFoundError(
                f"macOS bundle not found in {archive}. Run `python scripts/package.py` first."
            )
        default_stem = (
            f"ClashLite-{version}-macos-{arch_name}"
            if explicit_version
            else artifact_stem(os_name="macos", arch_name=arch_name)
        )
        installer_stem = stem or default_stem
        for fmt in chosen:
            builder = BUILDERS[(system, fmt)]
            result = builder(stage, installer_stem, out_dir, version=version, arch_name=arch_name)
            outputs.append(result)
            print(result)
        return outputs
    if not archive.is_file():
        raise FileNotFoundError(
            f"Portable payload not found: {archive}. Run `python scripts/package.py` first."
        )
    installer_stem = stem or archive.stem
    with tempfile.TemporaryDirectory(dir=out_dir) as tmp:
        stage = Path(tmp) / "payload"
        stage.mkdir()
        if system == "darwin":
            run("ditto", "-x", "-k", archive, stage)
        else:
            with zipfile.ZipFile(archive) as z:
                z.extractall(stage)
        for fmt in chosen:
            builder = BUILDERS[(system, fmt)]
            result = builder(stage, installer_stem, out_dir, version=version, arch_name=arch_name)
            outputs.append(result)
            print(result)
    return outputs


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Build native platform installers from a portable Clash Lite payload.")
    parser.add_argument(
        "--archive",
        type=Path,
        help="Path to portable ClashLite-*.zip or macOS Clash Lite.app (default: target/Clash Lite.app on macOS, target/ClashLite-*.zip elsewhere).",
    )
    parser.add_argument("--output-dir", type=Path, help="Directory for generated installers (default: CARGO_TARGET_DIR).")
    parser.add_argument(
        "--formats",
        default="all",
        help="Comma-separated formats to build, or 'all' (windows: exe; macos: dmg; linux: deb,rpm,AppImage,tar.gz).",
    )
    args = parser.parse_args()
    default_stem = artifact_stem(OS_NAME, ARCH_NAME)
    default_payload = (TARGET / "Clash Lite.app") if SYSTEM == "darwin" else (TARGET / f"{default_stem}.zip")
    archive_path = args.archive or default_payload
    output_dir = args.output_dir or TARGET
    build_installers(archive_path, output_dir, formats=args.formats)
