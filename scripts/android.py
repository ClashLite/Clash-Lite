#!/usr/bin/env python3
"""Prepare Java, Concord and Geo inputs for the Compose Gradle build."""

from __future__ import annotations

import argparse
import hashlib
import http.client
import io
import os
import re
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

DEV_PACKAGE = "app.clashlite.android"
UPGRADE_PACKAGE = "app.clashlite"
LAST_RELEASE_CODE = 7  # Android 0.1.4. The signed preflight also requires the latest APK.
ROOT = Path(__file__).resolve().parent.parent
# Use the Gradle baseline for CMake, bindgen, JNI, AARs and the CI toolchain.
_properties = (ROOT / "android/gradle.properties").read_text(encoding="utf-8")
_min_api, = re.findall(r"^clashLiteMinApi=(\d+)$", _properties, re.MULTILINE)
MIN_API = int(_min_api)
ANDROID_JAVA_DIR = ROOT / "android" / "java" / "src"
ANDROID_BUILD_DIR = ROOT / "android" / "build"
ANDROID_LIBS_DIR = ROOT / "android" / "libs"
VPN_JAR = ANDROID_LIBS_DIR / "clashlite-vpn.jar"
CONCORD_AAR = ANDROID_LIBS_DIR / "concord-bundle.aar"
GEODATA_AAR = ANDROID_LIBS_DIR / "geodata-bundle.aar"
DEFAULT_SDK = Path.home() / "dev" / "android-sdk"
GEO_SOURCE = "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/ad186cc553e5e0a9158cc2cb0174d50696516b9d"
CONCORD_CA_URL = "https://curl.se/ca/cacert-2026-09-25.pem"
CONCORD_CA_SHA256 = "a41b5d356aea97a529fe27e0f7316d2f9d946d75927476cf9cf1b90637d00505"
RETRYABLE_HTTP_STATUS = frozenset({408, 429, 500, 502, 503, 504})
DOWNLOAD_ATTEMPTS = 4

FORBIDDEN_ANDROID_NEEDED = (
    "libstdc++.so.6",
    "libgcc_s.so.1",
    "ld-musl-",
    "ld-linux-",
)

SHARED_JNI_SYMBOLS = (
    "clashlite_android_enhance_worker",
    "Java_app_clashlite_android_NativeBridge_nativeExpandGeo",
    "Java_app_clashlite_android_NativeBridge_nativeOnEmbeddedStopped",
    "Java_app_clashlite_android_NativeBridge_nativeOnVpnStarted",
    "Java_app_clashlite_android_NativeBridge_nativeOnVpnStopped",
    "Java_app_clashlite_android_NativeBridge_nativeOnVpnPermissionResult",
    "Java_app_clashlite_android_NativeBridge_nativeToggleVpnFromTile",
    "Java_app_clashlite_android_NativeBridge_nativeConnectVpn",
    "Java_app_clashlite_android_NativeBridge_nativeUiState",
    "Java_app_clashlite_android_NativeBridge_nativeOnFilePickerResult",
)


ABI_TARGETS = {
    "arm64-v8a": ("aarch64-linux-android", "aarch64-linux-android"),
    "armeabi-v7a": ("armv7-linux-androideabi", "armv7a-linux-androideabi"),
    "x86_64": ("x86_64-linux-android", "x86_64-linux-android"),
}

ABI_MACHINES = {
    "arm64-v8a": "AArch64",
    "armeabi-v7a": "ARM",
    "x86_64": "Advanced Micro Devices X86-64",
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def download_file(
    url: str,
    dest: Path,
    timeout: int = 90,
    attempts: int = DOWNLOAD_ATTEMPTS,
    backoff: float = 2.0,
) -> None:
    """Download `url` to `dest`, retrying transient HTTP and network failures."""
    dest.parent.mkdir(parents=True, exist_ok=True)
    for attempt in range(1, attempts + 1):
        try:
            with urllib.request.urlopen(url, timeout=timeout) as response, dest.open("wb") as out:
                shutil.copyfileobj(response, out)
            return
        except urllib.error.HTTPError as exc:
            dest.unlink(missing_ok=True)
            if exc.code not in RETRYABLE_HTTP_STATUS or attempt == attempts:
                raise
        except (urllib.error.URLError, TimeoutError, OSError, http.client.HTTPException):
            dest.unlink(missing_ok=True)
            if attempt == attempts:
                raise
        time.sleep(backoff * attempt)


def _empty_jar_bytes() -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED):
        pass
    return buf.getvalue()


def resolve_sdk_and_ndk() -> tuple[Path, Path]:
    sdk = Path(
        os.environ.get("ANDROID_HOME")
        or os.environ.get("ANDROID_SDK_ROOT")
        or DEFAULT_SDK
    )
    ndk_env = os.environ.get("ANDROID_NDK_HOME")
    if ndk_env:
        ndk = Path(ndk_env)
    else:
        ndk_root = sdk / "ndk"
        candidates = sorted(p for p in ndk_root.iterdir() if p.is_dir()) if ndk_root.is_dir() else []
        ndk = candidates[-1] if candidates else ndk_root / "missing"
    return sdk, ndk


def find_readelf(ndk: Path) -> Path | None:
    base = ndk / "toolchains" / "llvm" / "prebuilt"
    exe = "llvm-readelf.exe" if os.name == "nt" else "llvm-readelf"
    for candidate in base.glob(f"*/bin/{exe}"):
        if candidate.is_file():
            return candidate
    found = shutil.which("llvm-readelf") or shutil.which("readelf")
    return Path(found) if found else None


def find_build_tool(sdk: Path, name: str) -> Path:
    bt_root = sdk / "build-tools"
    if bt_root.is_dir():
        versions = sorted(p for p in bt_root.iterdir() if p.is_dir())
        for v in reversed(versions):
            cand = v / (f"{name}.exe" if os.name == "nt" else name)
            if cand.is_file():
                return cand
    found = shutil.which(name)
    if found:
        return Path(found)
    raise SystemExit(f"Missing Android build tool: {name} (SDK: {sdk})")


def parse_readelf_needed(output: str) -> list[str]:
    return re.findall(r"\(NEEDED\)\s+Shared library:\s+\[([^\]]+)\]", output)


def parse_readelf_machine(output: str) -> str:
    m = re.search(r"Machine:\s+(.+)", output)
    return m.group(1).strip() if m else ""


def validate_android_concord_elf(readelf_output: str, abi: str) -> None:
    machine = parse_readelf_machine(readelf_output)
    expected = ABI_MACHINES.get(abi)
    if not expected or expected != machine:
        raise SystemExit(f"Concord ELF machine mismatch for {abi}: got {machine!r}")
    needed = parse_readelf_needed(readelf_output)
    bad = [
        lib
        for lib in needed
        if any(marker in lib for marker in FORBIDDEN_ANDROID_NEEDED)
    ]
    if bad:
        raise SystemExit(
            f"Concord binary is NOT Android Bionic compatible (forbidden NEEDED libs: {bad}). "
            f"Cross-compile for {abi} using the Android NDK."
        )


def verify_concord_binary(path: Path, abi: str, ndk: Path) -> str:
    if not path.is_file():
        raise SystemExit(f"Concord binary not found: {path}")
    readelf = find_readelf(ndk)
    if readelf is None:
        raise SystemExit("Cannot find llvm-readelf or readelf to validate Concord ELF")
    out = subprocess.check_output([str(readelf), "-h", "-d", str(path)], text=True)
    validate_android_concord_elf(out, abi)
    return sha256_file(path)


def package_runtime(binary: Path, abi: str, ndk: Path, *, out_aar: Path = CONCORD_AAR) -> None:
    """Link the JNI host against the sibling Android build, never the CLI."""
    mobile = binary.with_name("libconcord.so")
    if not mobile.is_file():
        raise SystemExit(f"Missing concord-android library at {mobile}")
    clang = next((ndk / "toolchains/llvm/prebuilt").glob("*/bin/clang.exe" if os.name == "nt" else "*/bin/clang"))
    with tempfile.TemporaryDirectory() as tmp:
        runtime = Path(tmp) / "libconcord_mobile.so"
        bridge = Path(tmp) / "liblite.so"
        shutil.copyfile(mobile, runtime)
        subprocess.check_call([
            str(clang), f"--target={ABI_TARGETS[abi][1]}{MIN_API}", "-shared", "-fPIC", "-Os",
            "-Wl,-z,max-page-size=16384", "-Wl,-z,defs", "-Wl,-soname,liblite.so",
            str(ROOT / "android/native/concord.c"), f"-L{tmp}", "-lconcord_mobile", "-o", str(bridge),
        ])
        package_concord_aar(binary, abi, out_aar, runtime, bridge)


def package_concord_aar(binary: Path, abi: str, out_aar: Path, runtime: Path, bridge: Path) -> None:
    out_aar.parent.mkdir(parents=True, exist_ok=True)
    manifest = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<manifest xmlns:android="http://schemas.android.com/apk/res/android"\n'
        '    package="app.clashlite.concord">\n'
        f'    <uses-sdk android:minSdkVersion="{MIN_API}" />\n'
        "</manifest>\n"
    )
    tmp = out_aar.with_suffix(".aar.tmp")
    with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("AndroidManifest.xml", manifest)
        zf.writestr("classes.jar", _empty_jar_bytes())
        info = zipfile.ZipInfo(f"jni/{abi}/libconcord.so")
        info.external_attr = 0o755 << 16
        info.compress_type = zipfile.ZIP_DEFLATED
        zf.writestr(info, binary.read_bytes())
        zf.write(runtime, f"jni/{abi}/libconcord_mobile.so")
        zf.write(bridge, f"jni/{abi}/liblite.so")
    tmp.replace(out_aar)


def _read_geodata_lock() -> list[tuple[str, str]]:
    entries: list[tuple[str, str]] = []
    for line in (ROOT / "scripts" / "geodata.lock").read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if len(parts) >= 2:
            entries.append((parts[0], parts[1].lower()))
    return entries


def package_geodata_aar(
    geo_dir: Path,
    out_aar: Path,
    entries: list[str] | None = None,
    *, compact: bool = False,
) -> None:
    """Wrap geodata files in an AAR so `nsh-cli` merges them into APK `assets/geo/`."""
    names = entries if entries is not None else [name for name, _ in _read_geodata_lock()]
    if not names:
        raise SystemExit("No geodata entries specified for geodata-bundle.aar")
    out_aar.parent.mkdir(parents=True, exist_ok=True)
    manifest = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<manifest xmlns:android="http://schemas.android.com/apk/res/android"\n'
        '    package="app.clashlite.geodata">\n'
        f'    <uses-sdk android:minSdkVersion="{MIN_API}" />\n'
        "</manifest>\n"
    )
    tmp = out_aar.with_suffix(".aar.tmp")
    try:
        with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            zf.writestr("AndroidManifest.xml", manifest)
            zf.writestr("classes.jar", _empty_jar_bytes())
            for name in names:
                src = geo_dir / name
                if not src.is_file():
                    raise SystemExit(f"Missing geodata file for AAR packaging: {src}")
                if compact:
                    import brotli
                    raw = src.read_bytes()
                    if not 0 < len(raw) <= 64 * 1024 * 1024:
                        raise SystemExit(f"Unsupported Geo asset size: {name}")
                    frame = b"CLB1" + len(raw).to_bytes(4, "big") + brotli.compress(raw, quality=11)
                    if brotli.decompress(frame[8:]) != raw:
                        raise SystemExit(f"Geo compression failed: {name}")
                    zf.writestr(f"assets/geo/{name}", frame, compress_type=zipfile.ZIP_STORED)
                else:
                    zf.write(src, f"assets/geo/{name}")
        tmp.replace(out_aar)
    finally:
        # Windows 要求先关闭压缩包，再清理未完成的文件。
        tmp.unlink(missing_ok=True)


def ensure_concord_ca_bundle(src_dir: Path) -> None:
    """Populate Concord's empty placeholder CA bundle before Android compilation."""
    dest = src_dir / "assets" / "ca-certificates.crt"
    if dest.is_file() and dest.stat().st_size > 0:
        if sha256_file(dest) == CONCORD_CA_SHA256:
            print(f"Concord CA bundle OK: {dest}")
            return
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(".crt.tmp")
    print(f"Downloading Concord CA bundle from {CONCORD_CA_URL}")
    download_file(CONCORD_CA_URL, tmp, timeout=90)
    actual = sha256_file(tmp)
    if actual != CONCORD_CA_SHA256:
        tmp.unlink(missing_ok=True)
        raise SystemExit(f"Concord CA bundle digest mismatch: {actual} != {CONCORD_CA_SHA256}")
    tmp.replace(dest)
    print(f"Installed Concord CA bundle: {dest}")


def build_concord_env(
    sdk: Path,
    ndk: Path,
    abi: str,
    toolchain_file: Path,
    base_env: dict[str, str] | None = None,
) -> tuple[str, dict[str, str]]:
    """Build NDK, CMake, bindgen, and BoringSSL env vars matching upstream Concord CI."""
    if abi not in ABI_TARGETS:
        raise SystemExit(f"Unsupported Android ABI: {abi}")
    target, clang_prefix = ABI_TARGETS[abi]
    under = target.replace("-", "_")
    upper = under.upper()

    prebuilt_root = ndk / "toolchains" / "llvm" / "prebuilt"
    host_dir = prebuilt_root / "linux-x86_64"
    if prebuilt_root.is_dir():
        hosts = sorted(p for p in prebuilt_root.iterdir() if p.is_dir())
        if hosts:
            host_dir = hosts[0]
    bin_dir = host_dir / "bin"
    windows = host_dir.name.startswith("windows-")
    clang = bin_dir / f"{clang_prefix}{MIN_API}-clang"
    suffix = ".cmd" if windows else ""

    toolchain_file.parent.mkdir(parents=True, exist_ok=True)
    cmake_toolchain = ndk / "build" / "cmake" / "android.toolchain.cmake"
    toolchain_file.write_text(
        f'set(ANDROID_ABI "{abi}")\n'
        f'set(ANDROID_PLATFORM "android-{MIN_API}")\n'
        'set(ANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES ON)\n'
        f'include("{cmake_toolchain.as_posix()}")\n',
        encoding="utf-8",
    )

    env = dict(os.environ if base_env is None else base_env)
    env["ANDROID_HOME"] = str(sdk)
    env["ANDROID_NDK_HOME"] = str(ndk)
    env["ANDROID_NDK_ROOT"] = str(ndk)
    env["CMAKE_GENERATOR"] = "Ninja"
    env[f"CC_{under}"] = f"{clang}{suffix}"
    env[f"CXX_{under}"] = f"{clang}++{suffix}"
    env[f"AR_{under}"] = str(bin_dir / ("llvm-ar.exe" if windows else "llvm-ar"))
    env[f"CARGO_TARGET_{upper}_LINKER"] = str(bin_dir / "clang.exe" if windows else clang)
    env[f"CMAKE_TOOLCHAIN_FILE_{under}"] = toolchain_file.as_posix() if windows else str(toolchain_file)
    bindgen = f"--sysroot={(host_dir / 'sysroot').as_posix()} --target={clang_prefix}{MIN_API}"
    if windows:
        includes = sorted((host_dir / "lib/clang").glob("*/include"))
        if includes:
            bindgen += f" -I{includes[-1].as_posix()}"
        env[f"CMAKE_GENERATOR_{under}"] = "Ninja"
    env[f"BINDGEN_EXTRA_CLANG_ARGS_{under}"] = bindgen
    env["BORING_BSSL_RUST_CPPLIB"] = "c++_static"
    # Android NDK splits static C++ runtime into libc++_static.a + libc++abi.a
    # (concord-net/concord bins/android/build.rs links c++abi; bins/desktop does not).
    existing_rustflags = env.get(f"CARGO_TARGET_{upper}_RUSTFLAGS", "").strip()
    cxxabi_flag = "-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-lc++abi"
    if windows:
        cxxabi_flag = f"-C link-arg=--target={clang_prefix}{MIN_API} {cxxabi_flag}"
    env[f"CARGO_TARGET_{upper}_RUSTFLAGS"] = (
        f"{existing_rustflags} {cxxabi_flag}".strip() if existing_rustflags else cxxabi_flag
    )
    env["CFLAGS"] = "-DNDEBUG"
    env["CXXFLAGS"] = "-DNDEBUG"
    return target, env


def compile_vpn_jar(sdk: Path) -> None:
    android_jar = sdk / "platforms" / "android-35" / "android.jar"
    if not android_jar.is_file():
        raise SystemExit(f"Missing Android platform jar: {android_jar}")
    sources = sorted(str(p) for p in ANDROID_JAVA_DIR.rglob("*.java"))
    if not sources:
        raise SystemExit(f"No Java sources under {ANDROID_JAVA_DIR}")
    classes_dir = ANDROID_BUILD_DIR / "classes"
    if classes_dir.exists():
        shutil.rmtree(classes_dir)
    classes_dir.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(
        [
            "javac",
            "--release",
            "11",
            "-encoding",
            "UTF-8",
            # Some SDK stubs refer to private UnsupportedAppUsage annotations.
            # Keep all source warnings fatal without linting the SDK bytecode.
            "-Xlint:all,-classfile",
            "-Werror",
            "-classpath",
            str(android_jar),
            "-d",
            str(classes_dir),
            *sources,
        ]
    )
    ANDROID_LIBS_DIR.mkdir(parents=True, exist_ok=True)
    tmp = VPN_JAR.with_suffix(".jar.tmp")
    subprocess.check_call(["jar", "cf", str(tmp), "-C", str(classes_dir), "."])
    tmp.replace(VPN_JAR)
    print(f"Built {VPN_JAR.relative_to(ROOT)} ({len(sources)} Java sources)")


def stage_geodata(*, compact: bool = False) -> None:
    dest_dir = ROOT / "assets" / "geo"
    dest_dir.mkdir(parents=True, exist_ok=True)
    lock_entries = _read_geodata_lock()
    names: list[str] = []
    for name, expected in lock_entries:
        names.append(name)
        dest = dest_dir / name
        if dest.is_file() and sha256_file(dest) == expected:
            print(f"Geodata OK: {dest.relative_to(ROOT)}")
            continue
        url = f"{GEO_SOURCE}/{name.lower()}"
        tmp = dest.with_suffix(dest.suffix + ".tmp")
        print(f"Downloading {name} from {url}")
        download_file(url, tmp, timeout=90)
        actual = sha256_file(tmp)
        if actual != expected:
            tmp.unlink(missing_ok=True)
            raise SystemExit(f"Geodata digest mismatch for {name}: {actual} != {expected}")
        tmp.replace(dest)
        print(f"Staged {dest.relative_to(ROOT)}")
    package_geodata_aar(dest_dir, GEODATA_AAR, entries=names, compact=compact)
    print(f"Packaged {GEODATA_AAR.relative_to(ROOT)} ({len(names)} files)")


def cmd_prepare(args: argparse.Namespace) -> None:
    sdk, ndk = resolve_sdk_and_ndk()
    compile_vpn_jar(sdk)
    if args.concord:
        binary = Path(args.concord).resolve()
        digest = verify_concord_binary(binary, args.abi, ndk)
        package_runtime(binary, args.abi, ndk)
        print(f"Packaged {CONCORD_AAR.relative_to(ROOT)} (sha256={digest})")
    elif not args.allow_missing_concord and not CONCORD_AAR.is_file():
        raise SystemExit(
            "Missing Bionic Android Concord binary. Pass --concord <path> (built via build-concord) "
            "or --allow-missing-concord for UI/shell packaging checks."
        )
    if not args.skip_geodata:
        stage_geodata(compact=args.compact_geo)


def cmd_build_concord(args: argparse.Namespace) -> None:
    sdk, ndk = resolve_sdk_and_ndk()
    for tool in ("cmake", "ninja"):
        if shutil.which(tool) is None:
            raise SystemExit(f"Missing required build tool for Concord Android cross-compile: {tool}")
    src_dir = Path(args.source).resolve()
    if not (src_dir / "Cargo.toml").is_file():
        raise SystemExit(f"Concord source not found at {src_dir}")
    ensure_concord_ca_bundle(src_dir)
    isolated = args.runtime_dir.resolve() if args.runtime_dir else None
    toolchain_root = isolated if isolated else Path(tempfile.gettempdir())
    toolchain_file = toolchain_root / f"clashlite-android-{args.abi}.toolchain.cmake"
    target, env = build_concord_env(sdk, ndk, args.abi, toolchain_file)
    if isolated:
        env["CARGO_TARGET_DIR"] = str(isolated)
    subprocess.check_call(
        [
            "cargo",
            "build",
            "--locked",
            "--release",
            "--target",
            target,
            "-p",
            "concord-desktop",
            "-p",
            "concord-android",
        ],
        cwd=src_dir,
        env=env,
    )
    out = (src_dir / env.get("CARGO_TARGET_DIR", "target")) / target / "release" / "concord"
    digest = verify_concord_binary(out, args.abi, ndk)
    if isolated:
        mobile = verify_concord_binary(out.with_name("libconcord.so"), args.abi, ndk)
        print(f"Built {args.abi} at {out} (CLI sha256={digest}, library sha256={mobile})")
        return
    package_runtime(out, args.abi, ndk)
    print(f"Built and packaged {CONCORD_AAR.relative_to(ROOT)} (sha256={digest})")


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description="Clash Lite Android helper")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_prep = sub.add_parser("prepare", help="Compile Java glue, verify AARs, stage geodata")
    p_prep.add_argument("--abi", default="arm64-v8a", choices=tuple(ABI_TARGETS))
    p_prep.add_argument("--concord", help="Path to Android concord binary with libconcord.so beside it")
    p_prep.add_argument("--allow-missing-concord", action="store_true")
    p_prep.add_argument("--compact-geo", action="store_true", help="Compress offline assets with Python brotli")
    # Older setup commands explicitly select Compose. It is now the only frontend.
    p_prep.add_argument("--compose", action="store_true", help=argparse.SUPPRESS)
    p_prep.add_argument("--skip-geodata", action="store_true")
    p_prep.set_defaults(func=cmd_prepare)

    p_concord = sub.add_parser("build-concord", help="Cross-compile Bionic Concord from source")
    p_concord.add_argument("--source", required=True, help="Path to concord-net/concord checkout")
    p_concord.add_argument("--abi", default="arm64-v8a", choices=tuple(ABI_TARGETS))
    p_concord.add_argument("--runtime-dir", type=Path,
                           help="Build into this Cargo directory without replacing the prepared runtime AAR")
    p_concord.set_defaults(func=cmd_build_concord)

    args = parser.parse_args(argv)
    args.func(args)


if __name__ == "__main__":
    main()
