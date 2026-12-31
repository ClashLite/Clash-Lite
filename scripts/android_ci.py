"""Select, check and package independent Compose builds. No release credentials."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

import android
import android_compose as compose
from verify_release import cargo_version

ROOT = android.ROOT
BUILD = ROOT / "android/app/build"
VARIANTS = {"debug": "debug", "dev": "measure"}


def targets(abi: str) -> list[dict[str, str]]:
    if abi != "all" and abi not in android.ABI_TARGETS:
        raise ValueError(f"Unsupported Android ABI: {abi!r}")
    return [{"abi": name, "rust": rust} for name, (rust, _) in android.ABI_TARGETS.items()
            if abi in (name, "all")]


def concord_commit() -> str:
    # A moving release tag must not select a different source during a retry.
    lines = (ROOT / "scripts/concord-android.lock").read_text(encoding="utf-8").splitlines()
    if len(lines) != 2 or not re.fullmatch(r"commit [0-9a-f]{40}", lines[1]):
        raise ValueError("Pin an exact Concord commit in scripts/concord-android.lock")
    desktop = (ROOT / "scripts/concord.lock").read_text(encoding="utf-8").splitlines()
    if not desktop or not lines[0].startswith("v") or lines[0] != desktop[0]:
        raise ValueError("Android and desktop Concord pins must agree")
    return lines[1].split()[1]


def check(abi: str, *, install: bool = False) -> None:
    selected = targets(abi)
    if install:
        subprocess.run(["rustup", "target", "add", *(item["rust"] for item in selected)], check=True)
    _, ndk = android.resolve_sdk_and_ndk()
    tool = android.find_readelf(ndk)
    if not tool:
        raise SystemExit("Android NDK required")
    for item in selected:
        env = compose.engine_environment(dict(os.environ), None)
        env.pop("CLASHLITE_CONCORD_SHA256", None)
        env.update(compose.engine_toolchain(tool.parent, android.MIN_API, None, item["abi"]))
        command = ["cargo", "check", "--locked", "--target", item["rust"]]
        for args in (["-p", "clashlite", "--no-default-features", "--lib"],
                     ["-p", "clashlite-android-ffi"]):
            subprocess.run(command + args, cwd=ROOT, env=env, check=True)


def gradle(abi: str, core: Path, *args: str, offline: bool = False) -> None:
    wrapper = "gradlew.bat" if os.name == "nt" else "gradlew"
    command = [ROOT / "android" / wrapper, "-p", "android", "--no-daemon",
               f"-PclashLiteAbi={abi}", f"-PclashLiteSharedCore={core.resolve(strict=True)}"]
    if offline:
        command.append("--offline")
    subprocess.run([*command, *args], cwd=ROOT, check=True)


def audit(apk: Path, report: Path) -> None:
    sdk, _ = android.resolve_sdk_and_ndk()
    subprocess.run([android.find_build_tool(sdk, "apksigner"), "verify", "--verbose", apk], check=True)
    subprocess.run([android.find_build_tool(sdk, "zipalign"), "-c", "-P", "16", "4", apk], check=True)
    with report.open("wb") as output:
        subprocess.run([sys.executable, ROOT / "scripts/android_audit.py", "--compose",
                        "--declared-range", apk], stdout=output, check=True)


def report_package(apk: Path, digest: str, abi: str, variant: str) -> None:
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary:
        return
    size = apk.stat().st_size
    with open(summary, "a", encoding="utf-8") as log:
        print(f"### Android {variant} · {abi}\n\n{apk.name} · {size} bytes · {size / 1_000_000:.2f} MB\n\n"
              f"SHA-256 \x60{digest}\x60", file=log)
        if abi == compose.ABI and variant == "dev" and size > 30_000_000:
            print("\n> [!WARNING]\n> ARM64 Dev 超过 30 MB 研发目标。各项体积明细见随包审计报告。", file=log)


def build_dev(abi: str, variant: str, core: Path, out: Path, *, offline: bool = False) -> Path:
    if abi not in android.ABI_TARGETS or variant not in VARIANTS:
        raise ValueError("One explicit ABI and Dev variant required")
    out.mkdir(parents=True, exist_ok=False)
    kind = VARIANTS[variant]
    args = ["-PclashLiteMeasureDev=true", ":app:assembleMeasure"] if kind == "measure" else [":app:assembleDebug"]
    gradle(abi, core, *args, offline=offline)
    root = BUILD if abi == compose.ABI else BUILD / "abi" / abi
    apk = out / f"ClashLite-{cargo_version()}-{variant}-android-{abi}-api{android.MIN_API}.apk"
    shutil.copyfile(root / f"outputs/apk/{kind}/app-{kind}.apk", apk)
    # Gradle verifies JNI, Geo, profiles and manifest. Re-read the staged file
    # before advertising the checksum or uploading anything.
    compose.verify_packaged(root / "generated/engine", apk, abi, version=cargo_version(),
                            minified=kind == "measure")
    audit(apk, out / f"audit-api{android.MIN_API}.json")
    digest = android.sha256_file(apk)
    (out / "SHA256SUMS.txt").write_text(f"{digest}  {apk.name}\n", encoding="utf-8")
    report_package(apk, digest, abi, variant)
    print(f"Verified {apk.name} · SHA-256 {digest}")
    return apk


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    plan = commands.add_parser("plan")
    plan.add_argument("--abi", default=compose.ABI, choices=[*android.ABI_TARGETS, "all"])
    plan.add_argument("--variant", default="dev", choices=VARIANTS)
    plan.add_argument("--mode", default="check", choices=["check", "build"])
    cross = commands.add_parser("check")
    cross.add_argument("--abi", default=compose.ABI, choices=[*android.ABI_TARGETS, "all"])
    cross.add_argument("--install-targets", action="store_true")
    build = commands.add_parser("build")
    build.add_argument("--abi", default=compose.ABI, choices=android.ABI_TARGETS)
    build.add_argument("--variant", default="dev", choices=VARIANTS)
    build.add_argument("--core", type=Path, required=True)
    build.add_argument("--out", type=Path, required=True)
    build.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    if args.command == "check":
        check(args.abi, install=args.install_targets)
    elif args.command == "build":
        build_dev(args.abi, args.variant, args.core, args.out, offline=args.offline)
    else:
        print(f"version={cargo_version()}")
        print(f"matrix={json.dumps({'include': targets(args.abi)}, separators=(',', ':'))}")


if __name__ == "__main__":
    main()
