"""Build a single-ABI Compose runtime from Gradle's pinned inputs."""
from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

import android_compact
from android import (
    ABI_TARGETS, CONCORD_AAR, DEV_PACKAGE, MIN_API, LAST_RELEASE_CODE, SHARED_JNI_SYMBOLS, ROOT,
    UPGRADE_PACKAGE, find_build_tool,
    find_readelf, resolve_sdk_and_ndk, verify_concord_binary, package_runtime,
    _read_geodata_lock, package_geodata_aar, sha256_file, validate_android_concord_elf,
)

ABI = "arm64-v8a"
LIB = "libclashlite_android_ffi.so"
PREBUILT = ("libconcord.so", "libconcord_mobile.so", "liblite.so")
RUNTIME = (*PREBUILT, "libenhance.so", LIB)
JNI_SYMBOLS = (
    *SHARED_JNI_SYMBOLS,
    "Java_app_clashlite_android_NativeBridge_nativeBackgroundUpdate",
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


def check_worker_pair(launcher: bytes, runtime: bytes) -> None:
    """Both halves must agree on the library beside libenhance.so.

    Valid ELF headers and exported symbols alone cannot catch a launcher
    looking for the NSH library omitted from a Compose APK.
    """
    for name, data in (("libenhance.so", launcher), (LIB, runtime)):
        if b"libnsh.so" in data or LIB.encode("ascii") not in data:
            raise SystemExit(f"{name}: wrong Compose worker runtime")
        for marker in (b"clashlite_android_enhance_worker", b"CLASH_LITE_ENHANCE_WORKER", b"libenhance.so"):
            if marker not in data:
                raise SystemExit(f"{name}: missing enhancement worker entry")


def check_alignment(headers: str, name: str) -> None:
    loads = [line.split() for line in headers.splitlines() if line.split()[:1] == ["LOAD"]]
    if not loads or any(len(row) < 8 or int(row[-1], 0) < 16384 for row in loads):
        raise SystemExit(f"{name} requires 16 KiB aligned ELF LOAD segments")


def api_note(notes: str) -> int | None:
    match = re.search(r"NT_ANDROID_TYPE_IDENT\s+description data:\s*((?:[\da-fA-F]{2}\s+){4})", notes)
    return int.from_bytes(bytes.fromhex(match[1]), "little") if match else None


def has_elf_tls(headers: str) -> bool:
    # AArch64 TLSDESC can have no undefined symbol. API 26-28 lack ELF TLS.
    return any(line.split()[:1] == ["TLS"] for line in headers.splitlines())


def check_elf(headers: str, name: str, abi: str, min_api: int) -> None:
    validate_android_concord_elf(headers, abi)
    check_alignment(headers, name)
    if min_api < 29 and has_elf_tls(headers):
        raise SystemExit(f"{name}: ELF TLS requires API 29 or newer")
    level = api_note(headers)
    if level is not None and level > min_api:
        raise SystemExit(f"{name} built for API {level} exceeds minSdk {min_api}. Rebuild with the matching NDK target.")


def check_payload(bundle: zipfile.ZipFile, min_api: int) -> None:
    """Check the installed payload, including all secondary DEX files and bundled offline rules."""
    entries = bundle.namelist()
    dex = [name for name in entries if re.fullmatch(r"classes\d*\.dex", name)]
    expected = {"classes.dex", *(f"classes{i}.dex" for i in range(2, len(dex) + 1))}
    if len(dex) != len(expected) or set(dex) != expected:
        raise SystemExit("Missing or duplicate DEX files")
    versions = {b"035", b"037", b"038"}
    if min_api >= 28:
        versions.add(b"039")
    for name in dex:
        with bundle.open(name) as src:
            if src.read(8) not in {b"dex\n" + v + b"\0" for v in versions}:
                raise SystemExit(f"Invalid DEX version in {name} for minSdk {min_api}")

    locked = _read_geodata_lock()
    if not locked:
        raise SystemExit("Missing Geo lock entries")
    limit = 64 * 1024 * 1024
    for name, digest in locked:
        path = f"assets/geo/{name}"
        if entries.count(path) != 1 or not 0 < bundle.getinfo(path).file_size <= limit:
            raise SystemExit(f"Missing, duplicate or oversized Geo asset: {name}")
        raw = bundle.read(path)
        if raw.startswith(b"CLB1"):
            length = int.from_bytes(raw[4:8], "big")
            if not 0 < length <= limit:
                raise SystemExit(f"Invalid compact Geo length: {name}")
            import brotli  # Already required to generate the optional compact AAR.
            try:
                raw = brotli.decompress(raw[8:])
            except brotli.error as exc:
                raise SystemExit(f"Invalid compact Geo data: {name}") from exc
            if len(raw) != length:
                raise SystemExit(f"Truncated compact Geo data: {name}")
        if hashlib.sha256(raw).hexdigest() != digest:
            raise SystemExit(f"Geo digest differs from geodata.lock: {name}")


def check_manifest(badging: str, abi: str, minimum: int, version: str,
                   upgrade_code: int | None, *, minified: bool) -> None:
    """Read the packaged manifest, not just the intended Gradle variant."""
    package = DEV_PACKAGE if upgrade_code is None else UPGRADE_PACKAGE
    identity = re.findall(r"^package: name='([^']+)' versionCode='(\d+)' versionName='([^']+)'", badging, re.M)
    if identity != [(package, str(5 if upgrade_code is None else upgrade_code), version)]:
        raise SystemExit("Unexpected Compose package name, versionCode or versionName")
    for field, value in (("sdkVersion", str(minimum)), ("targetSdkVersion", "36"),
                         ("native-code", abi)):
        if re.findall(rf"^{field}:\s*'(.+)'[ \t]*$", badging, re.M) != [value]:
            raise SystemExit(f"Unexpected Compose {field}")
    if re.findall(r"^launchable-activity: name='([^']+)'", badging, re.M) != ["app.clashlite.MainActivity"]:
        raise SystemExit("Missing or ambiguous Compose launcher")
    if (minified or upgrade_code is not None) and "application-debuggable" in badging.splitlines():
        raise SystemExit("Minified Compose APK is debuggable")
    installer = "uses-permission: name='android.permission.REQUEST_INSTALL_PACKAGES'" in badging
    if installer != (upgrade_code is not None):
        raise SystemExit("Unexpected package installation permission")


def check_profiles(bundle: zipfile.ZipFile) -> None:
    for suffix, magic in (("prof", b"pro\0"), ("profm", b"prm\0")):
        name = "assets/dexopt/baseline." + suffix
        if bundle.namelist().count(name) != 1:
            raise SystemExit(f"Expected exactly one {name}")
        info = bundle.getinfo(name)
        with bundle.open(info) as src:
            header = src.read(8)
        if (info.compress_type != zipfile.ZIP_STORED or info.file_size <= 8 or
                not header.startswith(magic) or not header[4:7].isdigit() or header[7:] != b"\0"):
            raise SystemExit(f"Invalid packaged baseline profile: {name}")


def verify_packaged(output: Path, apk: Path, abi: str = ABI, min_api: int = MIN_API, *,
                    version: str | None = None, upgrade_code: int | None = None, minified: bool = False) -> None:
    """AGP must not rewrite the binaries after Rust has pinned the engine digest."""
    if version is not None:
        sdk, _ = resolve_sdk_and_ndk()
        badging = subprocess.check_output([find_build_tool(sdk, "aapt"), "dump", "badging", apk],
                                          text=True, encoding="utf-8", errors="replace")
        check_manifest(badging, abi, min_api, version, upgrade_code, minified=minified)
    with zipfile.ZipFile(apk) as bundle:
        if minified or upgrade_code is not None:
            check_profiles(bundle)
        check_payload(bundle, min_api)
        entries = bundle.namelist()
        native = [e for e in entries if e.startswith("lib/") and e.endswith(".so")]
        if any(not e.startswith(f"lib/{abi}/") for e in native) or len(native) != len(set(native)):
            raise SystemExit(f"Mixed or duplicate native entries, expected only {abi}")
        if (f"lib/{abi}/libhev-socks5-tunnel.so" in native) != (min_api >= 29):
            raise SystemExit(f"Unexpected tunnel relay selection for minSdk {min_api}")
        for name in RUNTIME:
            member = f"lib/{abi}/{name}"
            if entries.count(member) != 1:
                raise SystemExit(f"Expected one {member}")
            with bundle.open(member) as f, (output / abi / name).open("rb") as src:
                if hashlib.file_digest(f, "sha256").digest() != hashlib.file_digest(src, "sha256").digest():
                    raise SystemExit(f"Packaged binary changed after verification: {name}")
        if any(item.endswith("/libnsh.so") for item in entries):
            raise SystemExit("Unexpected NSH in the Compose package")
    print(f"Verified {len(RUNTIME)} {abi} runtime libraries in {apk.name}")


def engine_environment(source: dict[str, str], upgrade_code: int | None) -> dict[str, str]:
    """The preview cannot inherit a release flag from the parent shell."""
    if upgrade_code is not None and not LAST_RELEASE_CODE < upgrade_code <= 2_100_000_000:
        raise SystemExit("Compose upgrade versionCode must exceed the latest Android release")
    env = {**source, "CLASHLITE_OFFICIAL_RELEASE": "1" if upgrade_code is not None else "0"}
    # Use Gradle's exact versionCode in the resident and cold-job Rust updater.
    if upgrade_code is None:
        env.pop("CLASHLITE_ANDROID_VERSION_CODE", None)
    else:
        env["CLASHLITE_ANDROID_VERSION_CODE"] = str(upgrade_code)
    return env


def engine_profile(upgrade_code: int | None, *, minified: bool) -> str:
    """Use the same optimized FFI for measured Dev and signed upgrades, independent of identity."""
    return "release" if minified or upgrade_code is not None else "preview"


def engine_toolchain(tools: Path, min_api: int, upgrade_code: int | None, abi: str = ABI, *,
                     shared_runtime: bool = False) -> dict[str, str]:
    if min_api != MIN_API:
        raise SystemExit(f"Expected minimum API {MIN_API}, got {min_api}")
    if upgrade_code is not None and not shared_runtime:
        raise SystemExit("Official builds require a verified shared Concord runtime")
    target, prefix = ABI_TARGETS[abi]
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


def engine_archive(stage: Path, ndk: Path, shared: Path | None, upgrade_code: int | None,
                   abi: str = ABI, concord: Path | None = None, *, shared_digest: str | None = None) -> Path:
    if shared_digest is not None and (shared is None or upgrade_code is None):
        raise SystemExit("A measured digest requires a shared upgrade build")
    if concord is not None:
        if shared is not None:
            raise SystemExit("Select one Concord source")
        # Never repack the default AAR just to switch the architecture.
        archive = stage / "runtime.aar"
        package_runtime(concord.resolve(strict=True), abi, ndk, out_aar=archive)
        return archive
    if shared is None:
        return CONCORD_AAR
    # Official builds must reuse the exact library tested in the matching Dev APK.
    if upgrade_code is not None and (not re.fullmatch(r"[0-9a-f]{64}", shared_digest or "")
                                     or sha256_file(shared) != shared_digest):
        raise SystemExit("Shared Concord must match the measured Dev library SHA-256")
    # Reuse the Concord CLI launcher, JNI bridge and export checks. All generated
    # paths are private to this invocation. Never overwrite android/libs.
    linked = stage / "linked"
    android_compact.link(shared.resolve(strict=True), linked, abi, ndk)
    if shared_digest is not None and sha256_file(linked / "libconcord.so") != shared_digest:
        raise SystemExit("Shared Concord changed while staging the runtime")
    archive = stage / "shared.aar"
    package_runtime(linked / "concord", abi, ndk, out_aar=archive)
    return archive


def build(output: Path, upgrade_code: int | None = None, min_api: int = MIN_API, shared: Path | None = None,
          abi: str = ABI, concord: Path | None = None, *, shared_digest: str | None = None,
          minified: bool = False) -> None:
    if shared is None and concord is None and not CONCORD_AAR.is_file():
        raise SystemExit("Prepare Concord and Geo inputs with scripts/android.py prepare --compose first")
    _, ndk = resolve_sdk_and_ndk()
    readelf = find_readelf(ndk)
    if readelf is None:
        raise SystemExit("Android NDK readelf required")
    tools = readelf.parent
    target, prefix = ABI_TARGETS[abi]
    suffix = ".exe" if os.name == "nt" else ""
    compilers = engine_toolchain(tools, min_api, upgrade_code, abi, shared_runtime=shared is not None)
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp)
        archive = engine_archive(stage, ndk, shared, upgrade_code, abi, concord, shared_digest=shared_digest)
        with zipfile.ZipFile(archive) as bundle:
            for lib in PREBUILT:
                entry = f"jni/{abi}/{lib}"
                if bundle.namelist().count(entry) != 1:
                    raise SystemExit(f"Missing or duplicate {entry}. Supply --concord for {abi}.")
                with bundle.open(entry) as src, (stage / lib).open("wb") as dest:
                    shutil.copyfileobj(src, dest)
                checksum = verify_concord_binary(stage / lib, abi, ndk)
                if lib == "libconcord.so":
                    digest = checksum
                if lib == "libconcord_mobile.so" and shared_digest is not None and checksum != shared_digest:
                    raise SystemExit("Packaged Concord differs from the measured Dev library")
        env = engine_environment(dict(os.environ), upgrade_code)
        env.update({
            "CLASHLITE_CONCORD_SHA256": digest,
            **compilers,
        })
        env.setdefault("CARGO_BUILD_JOBS", "2")
        profile = engine_profile(upgrade_code, minified=minified)
        subprocess.run([
            "cargo", "build", "--locked", "--profile", profile, "--target", target,
            "-p", "clashlite-android-ffi",
        ], cwd=ROOT, env=env, check=True)
        dest = stage / LIB
        target_dir = ROOT / env.get("CARGO_TARGET_DIR", "target")
        shutil.copyfile(target_dir / target / profile / LIB, dest)
        subprocess.run([tools / ("llvm-strip" + suffix), "--strip-unneeded", dest], check=True)
        symbols = subprocess.check_output([readelf, "--dyn-syms", "--wide", dest], text=True)
        check_runtime_symbols(symbols)
        subprocess.run([
            tools / ("clang" + suffix), f"--target={prefix}{min_api}", "-fPIE", "-pie", "-Os", "-s",
            "-Wall", "-Wextra", "-Werror", "-Wl,-z,max-page-size=16384", "-Wl,-z,defs",
            ROOT / "android/native/enhance.c", "-ldl", "-o", stage / "libenhance.so",
        ], check=True)
        check_worker_pair((stage / "libenhance.so").read_bytes(), dest.read_bytes())
        (output / abi).mkdir(exist_ok=True)
        for file in stage.glob("*.so"):
            headers = subprocess.check_output([readelf, "-h", "-lW", "-d", "-n", file], text=True)
            check_elf(headers, file.name, abi, min_api)
        for file in stage.glob("*.so"):
            file.replace(output / abi / file.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--abi", default=ABI, choices=tuple(ABI_TARGETS))
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("--verify-apk", type=Path)
    actions.add_argument("--compact-geo", action="store_true", help="Write a separate AAR from the locked Geo inputs")
    actions.add_argument("--concord", type=Path, help="Target ABI CLI with sibling libconcord.so")
    actions.add_argument("--shared-core", type=Path, help="Trusted local CLI + JNI library from android_compact.py")
    parser.add_argument("--upgrade-code", type=int, help="Explicit official identity for an unsigned upgrade candidate")
    parser.add_argument("--shared-digest", help="SHA-256 of the measured libconcord_mobile.so for an upgrade")
    parser.add_argument("--min-api", type=int, choices=(MIN_API,), default=MIN_API)
    parser.add_argument("--version", help="Expected version name when verifying the packaged manifest")
    parser.add_argument("--minified", action="store_true", help="Optimize the measured FFI or check packaged Baseline Profiles")
    args = parser.parse_args()
    if args.compact_geo:
        if args.upgrade_code is not None:
            raise SystemExit("Geo experiment is limited to the isolated Dev")
        compact_geo(args.output)
    elif args.verify_apk:
        verify_packaged(args.output, args.verify_apk, args.abi, args.min_api,
                        version=args.version, upgrade_code=args.upgrade_code, minified=args.minified)
    else:
        build(args.output, args.upgrade_code, args.min_api, args.shared_core, args.abi, args.concord,
              shared_digest=args.shared_digest, minified=args.minified)
