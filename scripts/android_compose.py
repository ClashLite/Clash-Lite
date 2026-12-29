"""Build the ARM64 Compose Dev runtime using the same prepared inputs as NSH."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

from android import (
    ABI_TARGETS, CONCORD_AAR, SHARED_JNI_SYMBOLS, ROOT,
    find_readelf, resolve_sdk_and_ndk, verify_concord_binary,
)

ABI = "arm64-v8a"
LIB = "libclashlite_android_ffi.so"
PREBUILT = ("libconcord.so", "libconcord_mobile.so", "liblite.so")
RUNTIME = (*PREBUILT, "libenhance.so", LIB)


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


def build(output: Path) -> None:
    if not CONCORD_AAR.is_file():
        raise SystemExit("Prepare Concord, Geo and hev inputs with scripts/android.py prepare first")
    _, ndk = resolve_sdk_and_ndk()
    readelf = find_readelf(ndk)
    if readelf is None:
        raise SystemExit("Android NDK readelf required")
    tools = readelf.parent
    target, prefix = ABI_TARGETS[ABI]
    suffix = ".exe" if os.name == "nt" else ""
    cc = tools / (prefix + "29-clang" + (".cmd" if suffix else ""))
    key = target.replace("-", "_")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp)
        with zipfile.ZipFile(CONCORD_AAR) as bundle:
            for lib in PREBUILT:
                with bundle.open(f"jni/{ABI}/{lib}") as src, (stage / lib).open("wb") as dest:
                    shutil.copyfileobj(src, dest)
                checksum = verify_concord_binary(stage / lib, ABI, ndk)
                if lib == "libconcord.so":
                    digest = checksum
        env = dict(os.environ)
        env.update({
            "CLASHLITE_CONCORD_SHA256": digest,
            f"CC_{key}": str(cc),
            f"AR_{key}": str(tools / ("llvm-ar" + suffix)),
            f"CARGO_TARGET_{key.upper()}_LINKER": str(cc),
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
        exported = {line.split()[-1] for line in symbols.splitlines() if " GLOBAL " in line and " UND " not in line}
        for name in (*SHARED_JNI_SYMBOLS, "Java_app_clashlite_android_RustRuntime_start",
                     "Java_app_clashlite_android_RustRuntime_exchange"):
            if name not in exported:
                raise SystemExit(f"Missing Android runtime symbol: {name}")
        subprocess.run([
            tools / ("clang" + suffix), f"--target={prefix}29", "-fPIE", "-pie", "-Os", "-s",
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
    parser.add_argument("--verify-apk", type=Path)
    args = parser.parse_args()
    if args.verify_apk:
        verify_packaged(args.output, args.verify_apk)
    else:
        build(args.output)
