"""Build the ARM64 Compose Dev runtime using the same prepared inputs as NSH."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

import android_compact
from android import (
    ABI_TARGETS, CONCORD_AAR, LAST_RELEASE_CODE, SHARED_JNI_SYMBOLS, ROOT,
    find_readelf, resolve_sdk_and_ndk, verify_concord_binary, package_runtime,
    _read_geodata_lock, package_geodata_aar, sha256_file,
)

ABI = "arm64-v8a"
LIB = "libclashlite_android_ffi.so"
PREBUILT = ("libconcord.so", "libconcord_mobile.so", "liblite.so")
RUNTIME = (*PREBUILT, "libenhance.so", LIB)
JNI_SYMBOLS = (
    *SHARED_JNI_SYMBOLS,
    "Java_app_clashlite_android_RustRuntime_start",
    "Java_app_clashlite_android_RustRuntime_exchange",
    "Java_app_clashlite_android_RustRuntime_scanQr",
)


def check_runtime_symbols(symbols: str) -> None:
    """Reject stale native libraries before a missing entry point can reach the UI."""
    exported = {line.split()[-1] for line in symbols.splitlines() if " GLOBAL " in line and " UND " not in line}
    for name in JNI_SYMBOLS:
        if name not in exported:
            raise SystemExit(f"Missing Android runtime symbol: {name}")


def check_alignment(headers: str, name: str) -> None:
    loads = [line.split() for line in headers.splitlines() if line.split()[:1] == ["LOAD"]]
    if not loads or any(len(row) < 8 or int(row[-1], 0) < 16384 for row in loads):
        raise SystemExit(f"{name} requires 16 KiB aligned ELF LOAD segments")


def verify_packaged(output: Path, apk: Path) -> None:
    """AGP must not rewrite the binaries after Rust has pinned the engine digest."""
    with zipfile.ZipFile(apk) as bundle:
        entries = bundle.namelist()
        for name in RUNTIME:
            member = f"lib/{ABI}/{name}"
            if entries.count(member) != 1:
                raise SystemExit(f"Expected one {member}")
            with bundle.open(member) as f, (output / ABI / name).open("rb") as src:
                if hashlib.file_digest(f, "sha256").digest() != hashlib.file_digest(src, "sha256").digest():
                    raise SystemExit(f"Packaged binary changed after verification: {name}")
        if any(item.endswith("/libnsh.so") for item in entries):
            raise SystemExit("Unexpected NSH in the Compose package")
    print(f"Verified {len(RUNTIME)} Android runtime libraries in {apk.name}")


def engine_environment(source: dict[str, str], upgrade_code: int | None) -> dict[str, str]:
    """The preview cannot inherit a release flag from the parent shell."""
    if upgrade_code is not None and not LAST_RELEASE_CODE < upgrade_code <= 2_100_000_000:
        raise SystemExit("Compose upgrade versionCode must exceed the latest Android release")
    return {**source, "CLASHLITE_OFFICIAL_RELEASE": "1" if upgrade_code is not None else "0"}


def engine_toolchain(tools: Path, min_api: int, upgrade_code: int | None) -> dict[str, str]:
    if min_api != 29 and not (min_api == 26 and upgrade_code is None):
        raise SystemExit("Only the isolated Compose Dev supports the API 26 experiment")
    target, prefix = ABI_TARGETS[ABI]
    key = target.replace("-", "_")
    suffix = ".cmd" if os.name == "nt" else ""
    compiler = tools / f"{prefix}{min_api}-clang{suffix}"
    return {
        f"CC_{key}": str(compiler),
        f"CXX_{key}": str(tools / f"{prefix}{min_api}-clang++{suffix}"),
        f"AR_{key}": str(tools / ("llvm-ar.exe" if suffix else "llvm-ar")),
        f"CARGO_TARGET_{key.upper()}_LINKER": str(compiler),
    }


def compact_geo(output: Path) -> None:
    """Never replace the default Geo AAR or download data for a measurement."""
    directory = ROOT / "assets/geo"
    entries = _read_geodata_lock()
    if not entries:
        raise SystemExit("Missing Geo lock entries")
    for name, expected in entries:
        path = directory / name
        if not path.is_file() or sha256_file(path) != expected:
            raise SystemExit(f"Missing or mismatched locked Geo file: {name}")
    package_geodata_aar(directory, output, [name for name, _ in entries], compact=True)


def engine_archive(stage: Path, ndk: Path, shared: Path | None, upgrade_code: int | None) -> Path:
    if shared is None:
        return CONCORD_AAR
    if upgrade_code is not None:
        raise SystemExit("The shared engine experiment is limited to the isolated Dev")
    # Reuse the NSH CLI launcher, JNI bridge and export checks. All generated
    # paths are private to this invocation. Never overwrite android/libs.
    linked = stage / "linked"
    android_compact.link(shared.resolve(strict=True), linked, ABI, ndk)
    archive = stage / "shared.aar"
    package_runtime(linked / "concord", ABI, ndk, out_aar=archive)
    return archive


def build(output: Path, upgrade_code: int | None = None, min_api: int = 29, shared: Path | None = None) -> None:
    if shared is None and not CONCORD_AAR.is_file():
        raise SystemExit("Prepare Concord, Geo and hev inputs with scripts/android.py prepare first")
    _, ndk = resolve_sdk_and_ndk()
    readelf = find_readelf(ndk)
    if readelf is None:
        raise SystemExit("Android NDK readelf required")
    tools = readelf.parent
    target, prefix = ABI_TARGETS[ABI]
    suffix = ".exe" if os.name == "nt" else ""
    compilers = engine_toolchain(tools, min_api, upgrade_code)
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp)
        archive = engine_archive(stage, ndk, shared, upgrade_code)
        with zipfile.ZipFile(archive) as bundle:
            for lib in PREBUILT:
                with bundle.open(f"jni/{ABI}/{lib}") as src, (stage / lib).open("wb") as dest:
                    shutil.copyfileobj(src, dest)
                checksum = verify_concord_binary(stage / lib, ABI, ndk)
                if lib == "libconcord.so":
                    digest = checksum
        env = engine_environment(dict(os.environ), upgrade_code)
        env.update({
            "CLASHLITE_CONCORD_SHA256": digest,
            **compilers,
        })
        env.setdefault("CARGO_BUILD_JOBS", "2")
        subprocess.run([
            "cargo", "build", "--locked", "--profile", "preview", "--target", target,
            "-p", "clashlite-android-ffi",
        ], cwd=ROOT, env=env, check=True)
        dest = stage / LIB
        target_dir = ROOT / env.get("CARGO_TARGET_DIR", "target")
        shutil.copyfile(target_dir / target / "preview" / LIB, dest)
        subprocess.run([tools / ("llvm-strip" + suffix), "--strip-unneeded", dest], check=True)
        symbols = subprocess.check_output([readelf, "--dyn-syms", "--wide", dest], text=True)
        check_runtime_symbols(symbols)
        subprocess.run([
            tools / ("clang" + suffix), f"--target={prefix}{min_api}", "-fPIE", "-pie", "-Os", "-s",
            "-Wall", "-Wextra", "-Werror", "-Wl,-z,max-page-size=16384", "-Wl,-z,defs",
            "-DCLASHLITE_COMPOSE", ROOT / "android/native/enhance.c", "-ldl", "-o", stage / "libenhance.so",
        ], check=True)
        (output / ABI).mkdir(exist_ok=True)
        for file in stage.glob("*.so"):
            check_alignment(subprocess.check_output([readelf, "-lW", file], text=True), file.name)
        for file in stage.glob("*.so"):
            file.replace(output / ABI / file.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", required=True, type=Path)
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("--verify-apk", type=Path)
    actions.add_argument("--compact-geo", action="store_true", help="Write a separate AAR for Dev measurement")
    actions.add_argument("--shared-core", type=Path, help="Trusted local CLI + JNI library from android_compact.py")
    parser.add_argument("--upgrade-code", type=int, help="Explicit official identity for an unsigned upgrade candidate")
    parser.add_argument("--min-api", type=int, choices=(26, 29), default=29)
    args = parser.parse_args()
    if args.compact_geo:
        if args.upgrade_code is not None:
            raise SystemExit("Geo experiment is limited to the isolated Dev")
        compact_geo(args.output)
    elif args.verify_apk:
        verify_packaged(args.output, args.verify_apk)
    else:
        build(args.output, args.upgrade_code, args.min_api, args.shared_core)
