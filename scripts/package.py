"""Prepare the pinned native core or assemble a portable release (Python 3.9+)."""
import argparse
import hashlib
import os
import platform
import plistlib
import re
from pathlib import Path
import shutil
import subprocess
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
SYSTEM = platform.system().lower()
ARCH = {"amd64": "amd64-v1", "x86_64": "amd64-v1", "aarch64": "arm64",
        "arm64": "arm64"}[platform.machine().lower()]
CROSS_ARM = SYSTEM == "darwin" and ARCH == "amd64-v1" and os.environ.get("CLASHLITE_MAC_ARM64") == "1"
if CROSS_ARM:
    ARCH = "arm64"
EXE = ".exe" if SYSTEM == "windows" else ""
TRIPLE = {"windows":"pc-windows-msvc", "darwin":"apple-darwin", "linux":"unknown-linux-gnu"}[SYSTEM]
CPU = {"amd64-v1":"x86_64", "arm64":"aarch64"}[ARCH]
VERSION, *ASSETS = (ROOT / "scripts/concord.lock").read_text().splitlines()
ASSET = f"concord-{VERSION.replace('+', '.')}-{CPU}-{TRIPLE}{EXE}"
BINARY_SHA = dict(line.split() for line in ASSETS)[ASSET]
UPSTREAM = "https://github.com/concord-net/concord"
TAG = VERSION.replace("+", "%2B")


def matches(path, digest):
    if not path.is_file():
        return False
    sha = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 256), b""):
            sha.update(chunk)
    return sha.hexdigest() == digest


GEO_SOURCE = "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/ad186cc553e5e0a9158cc2cb0174d50696516b9d"
GEO = [line.split() for line in (ROOT / "scripts/geodata.lock").read_text().splitlines()]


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
                with urllib.request.urlopen(f"{GEO_SOURCE}/{name.lower()}", timeout=90) as response:
                    with staged.open("wb") as out:
                        shutil.copyfileobj(response, out)
                if not matches(staged, sha):
                    raise ValueError(f"{name} SHA-256 mismatch")
                shutil.copyfile(staged, cache)
            staged.replace(dest)


def prepare(folder):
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
            with urllib.request.urlopen(url, timeout=120) as response, staged.open("wb") as out:
                shutil.copyfileobj(response, out)
        if not matches(staged, BINARY_SHA):
            raise ValueError("Concord executable SHA-256 mismatch")
        if not matches(cache, BINARY_SHA):
            shutil.copyfile(staged, cache)
        staged.chmod(0o755)
        staged.replace(binary)
    return binary


APP_VERSION = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
OS_NAME = "macos" if SYSTEM == "darwin" else SYSTEM
ARCH_NAME = "x64" if ARCH == "amd64-v1" else ARCH


def mac_bundle(folder, core, tmp):
    app = Path(tmp) / "Clash Lite.app"
    contents = app / "Contents"
    binaries = contents / "MacOS"
    binaries.mkdir(parents=True)
    for file in [folder / "clashlite", core]:
        shutil.copy2(file, binaries / file.name)
    # The host locates its core and GeoData next to the running executable.
    resources = contents / "Resources"
    resources.mkdir()
    for name, _ in GEO:
        shutil.copy2(folder / name, resources / name)
        (binaries / name).symlink_to("../Resources/" + name)
    info = dict(CFBundleExecutable="clashlite", CFBundleIdentifier="app.clashlite.desktop",
                CFBundleName="Clash Lite", CFBundlePackageType="APPL",
                CFBundleShortVersionString=APP_VERSION, CFBundleVersion=APP_VERSION,
                NSHighResolutionCapable=True, LSUIElement=True)
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True)
    if not matches(binaries / "concord", BINARY_SHA):
        raise ValueError("Bundled Concord was modified")
    subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app)], check=True)
    return app


def package():
    args = ["cargo", "build", "--locked", "--release"]
    folder = TARGET / "release"
    if CROSS_ARM:
        args.extend(["--target", "aarch64-apple-darwin"])
        folder = TARGET / "aarch64-apple-darwin" / "release"
    subprocess.run(args, cwd=ROOT, check=True)
    core = prepare(folder)
    output = TARGET / f"ClashLite-{APP_VERSION}-{OS_NAME}-{ARCH_NAME}.zip"
    if SYSTEM == "darwin":
        with tempfile.TemporaryDirectory() as tmp:
            app = mac_bundle(folder, core, tmp)
            output.unlink(missing_ok=True)
            subprocess.run(["ditto", "-c", "-k", "--norsrc", "--keepParent", str(app), str(output)], check=True)
    mode = "a" if SYSTEM == "darwin" else "w"
    with zipfile.ZipFile(output, mode, zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for file in [ROOT / "LICENSE", ROOT / "NOTICE",
                     ROOT / "scripts/Concord-LICENSE.txt",
                     ROOT / "scripts/Concord-THIRD_PARTY_NOTICES.md"]:
            z.write(file, file.name)
        z.write(ROOT / "assets/sites/LICENSE-devicon.txt", "LICENSE-devicon.txt")
        z.write(ROOT / "src/panel/marks/LICENSE-LobeHub.txt", "LICENSE-LobeHub.txt")
        z.write(ROOT / "src/panel/marks/README.md", "Additional-marks.md")
        z.write(ROOT / "assets/sites/README.md", "Website-marks.md")
        if SYSTEM != "darwin":
            for file in [folder / ("clashlite" + EXE), core, *(folder / name for name, _ in GEO)]:
                z.write(file, file.name)
        z.writestr("GeoData-NOTICE.txt", f"MetaCubeX/meta-rules-dat\n{GEO_SOURCE}\n"
                   "https://github.com/MetaCubeX/meta-rules-dat\n")
        z.writestr("Concord-NOTICE.txt", f"Concord {VERSION} (unmodified) by Concord contributors\n"
                   f"GPL-3.0-or-later, see Concord-LICENSE.txt\nSource: {UPSTREAM}/tree/{TAG}\n"
                   f"Release: {UPSTREAM}/releases/tag/{TAG}\nSHA-256: {BINARY_SHA}\n")
    print(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--prepare", type=Path)
    args = parser.parse_args()
    if args.prepare:
        prepare(args.prepare)
    else:
        package()
