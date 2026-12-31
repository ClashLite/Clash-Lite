"""Prepare the pinned native core or assemble a portable release (Python 3.9+)."""
import argparse
import hashlib
import http.client
import os
import platform
import plistlib
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
_HOST_SYSTEM = platform.system().lower()
_HOST_ARCH = {"amd64": "amd64-v1", "x86_64": "amd64-v1", "aarch64": "arm64",
              "arm64": "arm64"}[platform.machine().lower()]
_HOST_TRIPLE = {"windows": "pc-windows-msvc", "darwin": "apple-darwin",
                "linux": "unknown-linux-gnu"}[_HOST_SYSTEM]
_HOST_CPU = {"amd64-v1": "x86_64", "arm64": "aarch64"}[_HOST_ARCH]
HOST_TARGET = f"{_HOST_CPU}-{_HOST_TRIPLE}"
# CLASHLITE_TARGET names a Rust triple from scripts/release_matrix.py. The
# Intel macOS fallback still uses CLASHLITE_MAC_ARM64.
REQUESTED = os.environ.get("CLASHLITE_TARGET", "")
if (not REQUESTED and _HOST_SYSTEM == "darwin" and _HOST_ARCH == "amd64-v1"
        and os.environ.get("CLASHLITE_MAC_ARM64") == "1"):
    REQUESTED = "aarch64-apple-darwin"
RUST_TARGET = REQUESTED or HOST_TARGET
CPU, TRIPLE = RUST_TARGET.split("-", 1)
ARCH = "arm64" if CPU == "aarch64" else "amd64-v1"
SYSTEM = {"apple": "darwin", "pc": "windows", "unknown": "linux"}[TRIPLE.split("-", 1)[0]]
EXE = ".exe" if SYSTEM == "windows" else ""
VERSION, *ASSETS = (ROOT / "scripts/concord.lock").read_text(encoding="utf-8").splitlines()
ASSET = f"concord-{VERSION.replace('+', '.')}-{CPU}-{TRIPLE}{EXE}"
BINARY_SHA = dict(line.split() for line in ASSETS)[ASSET]
UPSTREAM = "https://github.com/ClashLite/concord"
TAG = VERSION.replace("+", "%2B")

GEO_SOURCE = "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/ad186cc553e5e0a9158cc2cb0174d50696516b9d"
GEO = [tuple(line.split()) for line in (ROOT / "scripts/geodata.lock").read_text(encoding="utf-8").splitlines()]

from verify_release import cargo_version

APP_VERSION = cargo_version(ROOT)
OS_NAME = "macos" if SYSTEM == "darwin" else SYSTEM
ARCH_NAME = "x64" if ARCH == "amd64-v1" else ARCH


def is_official_release(env=None):
    """True only when CI explicitly marks an official release build."""
    source = os.environ if env is None else env
    return source.get("CLASHLITE_OFFICIAL_RELEASE") == "1"


def local_build_time(now=None):
    """Local build timestamp formatted like build.rs (`YYYY-MM-DD HH:MM`)."""
    return time.strftime("%Y-%m-%d %H:%M", now) if now is not None else time.strftime("%Y-%m-%d %H:%M")


def artifact_version(env=None, *, official_version=APP_VERSION, now=None):
    """Display version for installers and bundles: semver for releases, `<time> dev` otherwise."""
    if is_official_release(env):
        return official_version
    return f"{local_build_time(now)} dev"


def artifact_stem(os_name=OS_NAME, arch_name=ARCH_NAME, env=None, *, official_version=APP_VERSION, now=None):
    """Filename stem without colons or spaces: `<ver>` for releases, `<YYYY-MM-DD-HHMM>-dev` otherwise."""
    if is_official_release(env):
        return f"ClashLite-{official_version}-{os_name}-{arch_name}"
    stamp = time.strftime("%Y-%m-%d-%H%M", now) if now is not None else time.strftime("%Y-%m-%d-%H%M")
    return f"ClashLite-{stamp}-dev-{os_name}-{arch_name}"

# (source path relative to ROOT, archive filename)
LICENSE_FILES = [
    ("LICENSE", "LICENSE"),
    ("NOTICE", "NOTICE"),
    ("third_party/Concord-LICENSE.txt", "Concord-LICENSE.txt"),
    ("third_party/Concord-THIRD_PARTY_NOTICES.md", "Concord-THIRD_PARTY_NOTICES.md"),
]

# Windows-only runtime assets staged beside clashlite.exe so DirectWrite/GDI
# map the large CJK variable font from disk instead of embedding it in the binary.
MISANS = "assets/fonts/MiSansVF.ttf"
WINDOWS_ASSET_FILES = [(MISANS, MISANS)]


def notice_texts(bundled_core_sha=None):
    if bundled_core_sha and bundled_core_sha != BINARY_SHA:
        concord_notice = (
            f"Concord {VERSION} (ad-hoc signed for macOS bundle) by Concord contributors\n"
            f"GPL-3.0-or-later, see Concord-LICENSE.txt\nSource: {UPSTREAM}/tree/{TAG}\n"
            f"Release: {UPSTREAM}/releases/tag/{TAG}\n"
            f"Upstream SHA-256: {BINARY_SHA}\n"
            f"Bundled SHA-256: {bundled_core_sha}\n"
        )
    else:
        concord_notice = (
            f"Concord {VERSION} (unmodified) by Concord contributors\n"
            f"GPL-3.0-or-later, see Concord-LICENSE.txt\nSource: {UPSTREAM}/tree/{TAG}\n"
            f"Release: {UPSTREAM}/releases/tag/{TAG}\nSHA-256: {BINARY_SHA}\n"
        )
    return {
        "GeoData-NOTICE.txt": (
            f"MetaCubeX/meta-rules-dat\n{GEO_SOURCE}\n"
            "https://github.com/MetaCubeX/meta-rules-dat\n"
        ),
        "Concord-NOTICE.txt": concord_notice,
    }


def notice_records_ad_hoc_core(text, upstream_sha, bundled_sha):
    lines = set(text.splitlines())
    return (
        f"Upstream SHA-256: {upstream_sha}" in lines
        and f"Bundled SHA-256: {bundled_sha}" in lines
    )


def is_codesigned(path):
    result = subprocess.run(
        ["codesign", "--verify", "--strict", str(path)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return result.returncode == 0


def sign_mac_core_if_needed(path):
    """Ad-hoc sign an unsigned macOS Concord binary and return its new SHA-256."""
    path = Path(path)
    if is_codesigned(path):
        return None
    subprocess.run(["codesign", "--force", "--sign", "-", str(path)], check=True)
    return sha256_file(path)


def sha256_file(path):
    sha = hashlib.sha256()
    with Path(path).open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 256), b""):
            sha.update(chunk)
    return sha.hexdigest()


def matches(path, digest):
    path = Path(path)
    if not path.is_file():
        return False
    return sha256_file(path) == digest


RETRYABLE_HTTP_STATUS = frozenset({408, 429, 500, 502, 503, 504})
DOWNLOAD_ATTEMPTS = 4


def download_file(url, dest, *, timeout, attempts=DOWNLOAD_ATTEMPTS, backoff=2.0):
    """Download url to dest, retrying transient HTTP and network failures."""
    for attempt in range(1, attempts + 1):
        try:
            with urllib.request.urlopen(url, timeout=timeout) as response, Path(dest).open("wb") as out:
                shutil.copyfileobj(response, out)
            return
        except urllib.error.HTTPError as exc:
            if exc.code not in RETRYABLE_HTTP_STATUS or attempt == attempts:
                raise
        except (urllib.error.URLError, TimeoutError, OSError, http.client.HTTPException):
            if attempt == attempts:
                raise
        time.sleep(backoff * attempt)


MISANS_SHA = "0ddef90648998900175cfdca9a6f087a2544c182f130b0ad4f7e94a03a115e79"


def prepare_misans():
    """Keep the original Xiaomi font out of source distribution and ship a GB2312 L1 subset."""
    from misans_subset import charset_sha256, collect_charset, subset_misans

    dest = ROOT / MISANS
    full_cache = TARGET / "MiSansVF-full.ttf"
    stamp_file = TARGET / "MiSansVF.subset.stamp"
    expected_charset = charset_sha256(collect_charset(ROOT))

    # Fast cache hit when the existing subset matches the current charset and file hash.
    if dest.is_file() and stamp_file.is_file():
        parts = stamp_file.read_text(encoding="utf-8").strip().split()
        if len(parts) == 2 and parts[0] == expected_charset and matches(dest, parts[1]):
            return

    TARGET.mkdir(parents=True, exist_ok=True)
    if not matches(full_cache, MISANS_SHA):
        if matches(dest, MISANS_SHA):
            shutil.copyfile(dest, full_cache)
        else:
            with tempfile.TemporaryDirectory(dir=TARGET) as tmp:
                archive = Path(tmp) / "MiSans.zip"
                download_file("https://hyperos.mi.com/font-download/MiSans.zip", archive, timeout=180)
                staged = Path(tmp) / full_cache.name
                with zipfile.ZipFile(archive) as z:
                    entry, = [f for f in z.infolist() if f.filename.endswith("/MiSansVF.ttf")]
                    if entry.file_size != 20093424:
                        raise ValueError("Unexpected MiSans VF size")
                    with z.open(entry) as src, staged.open("wb") as out:
                        shutil.copyfileobj(src, out)
                if not matches(staged, MISANS_SHA):
                    raise ValueError("MiSans VF SHA-256 mismatch")
                staged.replace(full_cache)

    _, glyphs, digest = subset_misans(full_cache, dest, root=ROOT)
    stamp_file.write_text(f"{digest} {sha256_file(dest)}\n", encoding="utf-8")
    print(f"Prepared MiSans subset: {dest.stat().st_size} bytes ({glyphs} glyphs)")


def prepare_geo(folder):
    for name, sha in GEO:
        dest = folder / name
        if matches(dest, sha):
            continue
        cache = TARGET / name
        with tempfile.TemporaryDirectory(dir=folder) as tmp:
            staged = Path(tmp) / name
            if matches(cache, sha):
                shutil.copyfile(cache, staged)
            else:
                download_file(f"{GEO_SOURCE}/{name.lower()}", staged, timeout=90)
                if not matches(staged, sha):
                    raise ValueError(f"{name} SHA-256 mismatch")
                shutil.copyfile(staged, cache)
            staged.replace(dest)


def prepare(folder):
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    TARGET.mkdir(parents=True, exist_ok=True)
    prepare_geo(folder)
    binary = folder / ("concord" + EXE)
    if matches(binary, BINARY_SHA):
        return binary
    cache = TARGET / ASSET
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        staged = Path(tmp) / binary.name
        if matches(cache, BINARY_SHA):
            shutil.copyfile(cache, staged)
        else:
            url = f"{UPSTREAM}/releases/download/{TAG}/{ASSET}"
            download_file(url, staged, timeout=120)
        if not matches(staged, BINARY_SHA):
            raise ValueError("Concord executable SHA-256 mismatch")
        if not matches(cache, BINARY_SHA):
            shutil.copyfile(staged, cache)
        staged.chmod(0o755)
        staged.replace(binary)
    return binary


def build_mac_icns(src_png, dest_icns):
    """Use the heavier small-size cat for Finder and the full artwork for the Dock."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        iconset = tmp_path / "AppIcon.iconset"
        iconset.mkdir()
        sizes = [
            ("icon_16x16.png", 16),
            ("icon_16x16@2x.png", 32),
            ("icon_32x32.png", 32),
            ("icon_32x32@2x.png", 64),
            ("icon_128x128.png", 128),
            ("icon_128x128@2x.png", 256),
            ("icon_256x256.png", 256),
            ("icon_256x256@2x.png", 512),
            ("icon_512x512.png", 512),
            ("icon_512x512@2x.png", 1024),
        ]
        for filename, px in sizes:
            source = src_png.with_name("tray-default.png") if px <= 32 else src_png
            subprocess.run(
                ["sips", "-z", str(px), str(px), str(source), "--out", str(iconset / filename)],
                check=True,
                stdout=subprocess.DEVNULL,
            )
        subprocess.run(
            ["iconutil", "-c", "icns", str(iconset), "-o", str(dest_icns)],
            check=True,
        )


def mac_bundle(folder, core, tmp, *, core_signed_sha=None):
    app = Path(tmp) / "Clash Lite.app"
    contents = app / "Contents"
    binaries = contents / "MacOS"
    binaries.mkdir(parents=True)
    agent_bin = folder / "clashlite-agent"
    bundle_bins = [folder / "clashlite", core]
    if agent_bin.is_file():
        bundle_bins.insert(1, agent_bin)
    for file in bundle_bins:
        dest = binaries / file.name
        shutil.copy2(file, dest)
        dest.chmod(0o755)
    expected_input_sha = core_signed_sha or BINARY_SHA
    if not matches(binaries / "concord", expected_input_sha):
        raise ValueError("Concord executable SHA-256 mismatch")
    # Upstream macOS builds (e.g. x86_64) may ship unsigned; codesign rejects
    # signing an .app bundle containing an unsigned Mach-O helper unless we
    # ad-hoc sign the helper first. Keep signed upstream cores untouched.
    if core_signed_sha is None:
        core_signed_sha = sign_mac_core_if_needed(binaries / "concord")
    # x86_64 Rust helpers (e.g. clashlite-agent) may also be unsigned; sign any
    # unsigned helper in Contents/MacOS/ before signing the outer .app bundle.
    for file in bundle_bins:
        if file.name in ("clashlite", "concord"):
            continue
        helper = binaries / file.name
        if not is_codesigned(helper):
            subprocess.run(["codesign", "--force", "--sign", "-", str(helper)], check=True)
    # The host locates its core and GeoData next to the running executable.
    # macOS uses the native system font stack (`system-ui, PingFang SC`), so MiSans is omitted.
    resources = contents / "Resources"
    resources.mkdir()
    for name, _ in GEO:
        shutil.copy2(folder / name, resources / name)
        (binaries / name).symlink_to("../Resources/" + name)
    # macOS 27 plates icons with transparent corners on a default gray tile, so the bundle ships
    # the mark on its own white squircle; icon.png stays the bare round mark shown in the README.
    build_mac_icns(ROOT / "icons/icon-macos.png", resources / "AppIcon.icns")
    licenses_dir = resources / "Licenses"
    licenses_dir.mkdir()
    for rel, dest_name in LICENSE_FILES:
        shutil.copy2(ROOT / rel, licenses_dir / dest_name)
    for name, text in notice_texts(bundled_core_sha=core_signed_sha).items():
        (licenses_dir / name).write_text(text, encoding="utf-8")
    bundle_version = artifact_version()
    info = dict(
        CFBundleExecutable="clashlite",
        CFBundleIdentifier="app.clashlite.desktop",
        CFBundleName="Clash Lite",
        CFBundleDisplayName="Clash Lite",
        CFBundleIconFile="AppIcon",
        CFBundlePackageType="APPL",
        CFBundleShortVersionString=bundle_version,
        CFBundleVersion=bundle_version,
        LSMinimumSystemVersion="13.0",
        LSApplicationCategoryType="public.app-category.utilities",
        NSHumanReadableCopyright="PolyForm Noncommercial 1.0.0",
        NSHighResolutionCapable=True,
        LSUIElement=True,
        LSEnvironment=dict(MallocMaxMagazines="2"),
    )
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True)
    expected_core_sha = core_signed_sha or BINARY_SHA
    if not matches(binaries / "concord", expected_core_sha):
        raise ValueError("Bundled Concord was modified")
    subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app)], check=True)
    return app, core_signed_sha


def verify_mac_bundle(
    app_path,
    *,
    binary_sha=BINARY_SHA,
    geo=GEO,
    check_hashes=True,
    check_codesign=False,
):
    """Validate structure, licenses, pinned hashes, and signature of a macOS .app bundle."""
    app_path = Path(app_path)
    if not app_path.is_dir():
        raise FileNotFoundError(f"macOS bundle not found: {app_path}")
    required = [
        "Contents/Info.plist",
        "Contents/MacOS/clashlite",
        "Contents/MacOS/concord",
        "Contents/Resources/AppIcon.icns",
        *(f"Contents/Resources/{name}" for name, _ in geo),
        *(f"Contents/Resources/Licenses/{dest}" for _, dest in LICENSE_FILES),
        *(f"Contents/Resources/Licenses/{name}" for name in notice_texts().keys()),
    ]
    missing = [rel for rel in required if not (app_path / rel).is_file()]
    if missing:
        raise ValueError(f"Missing macOS bundle entries: {missing}")

    if check_hashes:
        core_path = app_path / "Contents/MacOS/concord"
        core_digest = sha256_file(core_path)
        if core_digest != binary_sha:
            notice_text = (app_path / "Contents/Resources/Licenses/Concord-NOTICE.txt").read_text(encoding="utf-8")
            if not notice_records_ad_hoc_core(notice_text, binary_sha, core_digest):
                raise ValueError(f"Concord SHA-256 mismatch in bundle: {core_digest} != {binary_sha}")
        for name, expected_sha in geo:
            geo_digest = sha256_file(app_path / "Contents/Resources" / name)
            if geo_digest != expected_sha:
                raise ValueError(f"{name} SHA-256 mismatch in bundle: {geo_digest} != {expected_sha}")
    if check_codesign:
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app_path)], check=True)
    return app_path


def verify_archive(
    archive_path,
    *,
    system=SYSTEM,
    binary_sha=BINARY_SHA,
    geo=GEO,
    windows_assets=WINDOWS_ASSET_FILES,
    check_hashes=True,
):
    """Validate structure, permissions, license notices, and pinned hashes of a portable ZIP."""
    archive_path = Path(archive_path)
    if not archive_path.is_file():
        raise FileNotFoundError(f"Archive not found: {archive_path}")
    with zipfile.ZipFile(archive_path, "r") as z:
        bad = z.testzip()
        if bad is not None:
            raise ValueError(f"Corrupt ZIP entry: {bad}")
        names = set(z.namelist())
        expected_notices = {dest for _, dest in LICENSE_FILES} | set(notice_texts().keys())
        missing_notices = sorted(expected_notices - names)
        if missing_notices:
            raise ValueError(f"Missing license/notice files in archive: {missing_notices}")

        if system == "darwin":
            required = {
                "Clash Lite.app/Contents/Info.plist",
                "Clash Lite.app/Contents/MacOS/clashlite",
                "Clash Lite.app/Contents/MacOS/concord",
                "Clash Lite.app/Contents/Resources/AppIcon.icns",
                *(f"Clash Lite.app/Contents/Resources/{name}" for name, _ in geo),
            }
            missing = sorted(required - names)
            if missing:
                raise ValueError(f"Missing macOS bundle entries: {missing}")
            core_entry = "Clash Lite.app/Contents/MacOS/concord"
            geo_prefix = "Clash Lite.app/Contents/Resources/"
        else:
            exe = ".exe" if system == "windows" else ""
            required = {
                f"clashlite{exe}",
                f"concord{exe}",
                "data/",
                MISANS,
                *(name for name, _ in geo),
            }
            if system == "windows":
                required.update(dest_name for _, dest_name in windows_assets)
            missing = sorted(required - names)
            if missing:
                raise ValueError(f"Missing payload entries: {missing}")
            if system != "windows":
                for bin_name in ("clashlite", "concord"):
                    mode = (z.getinfo(bin_name).external_attr >> 16) & 0o777
                    if mode & 0o111 == 0:
                        raise ValueError(f"Archive entry {bin_name} is not executable (mode {oct(mode)})")
            core_entry = f"concord{exe}"
            geo_prefix = ""

        if check_hashes:
            core_digest = hashlib.sha256(z.read(core_entry)).hexdigest()
            if core_digest != binary_sha:
                documented = False
                if system == "darwin":
                    notice_paths = ["Concord-NOTICE.txt"]
                    bundle_notice = "Clash Lite.app/Contents/Resources/Licenses/Concord-NOTICE.txt"
                    if bundle_notice in names:
                        notice_paths.append(bundle_notice)
                    documented = all(
                        notice_records_ad_hoc_core(z.read(p).decode("utf-8"), binary_sha, core_digest)
                        for p in notice_paths
                    )
                if not documented:
                    raise ValueError(f"Concord SHA-256 mismatch in archive: {core_digest} != {binary_sha}")
            for name, expected_sha in geo:
                geo_digest = hashlib.sha256(z.read(geo_prefix + name)).hexdigest()
                if geo_digest != expected_sha:
                    raise ValueError(f"{name} SHA-256 mismatch in archive: {geo_digest} != {expected_sha}")
    return archive_path


def package(output_dir=None, skip_build=False):
    if SYSTEM != "darwin":
        prepare_misans()
    out_dir = Path(output_dir).resolve() if output_dir else TARGET
    out_dir.mkdir(parents=True, exist_ok=True)
    args = ["cargo", "build", "--locked", "--release"]
    folder = TARGET / "release"
    if REQUESTED:
        args.extend(["--target", RUST_TARGET])
        folder = TARGET / RUST_TARGET / "release"
    core_signed_sha = None
    if SYSTEM == "darwin":
        core = prepare(folder)
        core_signed_sha = sign_mac_core_if_needed(core)
    build_env = os.environ.copy()
    if core_signed_sha:
        build_env["CLASHLITE_CONCORD_SHA256"] = core_signed_sha
    if not skip_build:
        subprocess.run(args, cwd=ROOT, env=build_env, check=True)
    if SYSTEM != "darwin":
        core = prepare(folder)
    if SYSTEM == "darwin":
        output = out_dir / "Clash Lite.app"
        with tempfile.TemporaryDirectory(dir=out_dir) as tmp:
            app, core_signed_sha = mac_bundle(folder, core, tmp, core_signed_sha=core_signed_sha)
            if output.exists():
                shutil.rmtree(output)
            app.replace(output)
        verify_mac_bundle(output, check_codesign=True)
        print(output)
        return output
    output = out_dir / f"{artifact_stem()}.zip"
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for rel, dest_name in LICENSE_FILES:
            z.write(ROOT / rel, dest_name)
        if SYSTEM != "windows":
            z.write(ROOT / MISANS, MISANS)
        for file in [folder / ("clashlite" + EXE), core, *(folder / name for name, _ in GEO)]:
            z.write(file, file.name)
        if SYSTEM == "windows":
            for rel, dest_name in WINDOWS_ASSET_FILES:
                z.write(ROOT / rel, dest_name)
        for name, text in notice_texts(bundled_core_sha=core_signed_sha).items():
            z.writestr(name, text)
        z.writestr("data/", "")
    verify_archive(output)
    print(output)
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Prepare Concord/GeoData or build a portable Clash Lite payload.")
    parser.add_argument("--prepare", type=Path, help="Prepare Concord and GeoData into the given directory.")
    parser.add_argument("--output-dir", type=Path, help="Directory for the output payload (default: CARGO_TARGET_DIR).")
    parser.add_argument("--skip-build", action="store_true", help="Reuse an existing release binary without cargo build.")
    parser.add_argument("--verify", type=Path, help="Verify an existing portable ZIP archive or macOS .app bundle and exit.")
    parser.add_argument("--prepare-font", action="store_true", help="Fetch and verify MiSans VF for local development.")
    args = parser.parse_args()
    if args.prepare_font:
        prepare_misans()
    elif args.prepare:
        prepare(args.prepare)
        if SYSTEM != "darwin" and not (ROOT / MISANS).is_file():
            try:
                prepare_misans()
            except (OSError, RuntimeError, ValueError, zipfile.BadZipFile) as exc:
                print(f"Dev only: MiSans unavailable ({exc}), using fallback fonts.")
    elif args.verify:
        if args.verify.is_dir():
            verify_mac_bundle(args.verify, check_codesign=(SYSTEM == "darwin"))
        else:
            verify_archive(args.verify)
        print(f"Verified: {args.verify}")
    else:
        package(output_dir=args.output_dir, skip_build=args.skip_build)
