"""Wrap the tested portable payload using the platform's native tools."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile
import zipfile

from package import APP_VERSION, ARCH_NAME, OS_NAME, ROOT, SYSTEM, TARGET


def run(*args):
    subprocess.run(args, check=True)


def windows(stage, stem):
    compiler = shutil.which("iscc") or str(
        Path(os.environ["ProgramFiles(x86)"]) / "Inno Setup 6/ISCC.exe"
    )
    run(compiler, "/Qp", f"/DAppVersion={APP_VERSION}", f"/DPayload={stage}",
        f"/O{TARGET}", f"/F{stem}-setup", ROOT / "scripts/windows.iss")
    return TARGET / f"{stem}-setup.exe"


def macos(stage, stem):
    output = TARGET / f"{stem}.dmg"
    run("codesign", "--verify", "--deep", "--strict", stage / "Clash Lite.app")
    (stage / "Applications").symlink_to("/Applications")
    run("hdiutil", "create", "-ov", "-format", "UDZO", "-volname", "Clash Lite",
        "-srcfolder", stage, output)
    run("hdiutil", "verify", output)
    return output


def linux(stage, stem):
    arch = {"x64": "amd64", "arm64": "arm64"}[ARCH_NAME]
    root = stage.parent / "deb"
    payload = root / "opt/clashlite"
    payload.parent.mkdir(parents=True)
    stage.rename(payload)
    for name in ["clashlite", "concord"]:
        (payload / name).chmod(0o755)
    shutil.copyfile(ROOT / "assets/icon.png", payload / "icon.png")
    desktop = root / "usr/share/applications/clashlite.desktop"
    desktop.parent.mkdir(parents=True)
    desktop.write_text("""[Desktop Entry]
Type=Application
Name=Clash Lite
Exec=/opt/clashlite/clashlite
Icon=/opt/clashlite/icon.png
Categories=Network;
Terminal=false
""")
    control = root / "DEBIAN/control"
    control.parent.mkdir()
    control.write_text(f"""Package: clashlite
Version: {APP_VERSION}
Architecture: {arch}
Section: net
Priority: optional
Maintainer: Clash Lite contributors
Depends: libgtk-3-0t64, libayatana-appindicator3-1, libvulkan1, libxdo3, libxkbcommon-x11-0
Description: Lightweight desktop proxy client with bundled Concord
""")
    output = TARGET / f"{stem}.deb"
    run("dpkg-deb", "--build", "--root-owner-group", root, output)
    run("dpkg-deb", "--info", output)
    run("dpkg-deb", "--contents", output)
    return output


if __name__ == "__main__":
    stem = f"ClashLite-{APP_VERSION}-{OS_NAME}-{ARCH_NAME}"
    archive = TARGET / f"{stem}.zip"
    with tempfile.TemporaryDirectory(dir=TARGET) as tmp:
        stage = Path(tmp) / "payload"
        stage.mkdir()
        if SYSTEM == "darwin":
            run("ditto", "-x", "-k", archive, stage)
        else:
            with zipfile.ZipFile(archive) as z:
                z.extractall(stage)
        result = {"windows": windows, "darwin": macos, "linux": linux}[SYSTEM](stage, stem)
        if result.stat().st_size < 1024 * 1024:
            raise ValueError("Incomplete installer")
        print(result)
