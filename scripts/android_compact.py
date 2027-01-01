"""Stage a CLI/JNI shared Concord build in an isolated copy of a pinned checkout."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

import android

ROOT = Path(__file__).resolve().parents[1]


def replace_once(text, needle, replacement):
    if text.count(needle) != 1:
        raise ValueError("Concord layout changed; review the shared Android adapter")
    return text.replace(needle, replacement)


def remove_privilege_import(code):
    # Only remove a whole import between declarations. A leftover cfg could
    # silently disable the next item in the generated Android entry point.
    supported = (
        "#[cfg(unix)]\nuse concord_platform::runs_as_root as is_privileged;\n",
        "use concord_platform::is_privileged;\n",
    )
    if code.count("is_privileged;") == 1:
        for declaration in supported:
            before, match, after = code.partition(declaration)
            if match and (not before or re.search(r"^use .+;\n\Z", before, re.MULTILINE)):
                return before + after
    raise ValueError("Concord layout changed; review the desktop privilege import")


def stage(source, dest):
    """Keep the dependency graph locked, adding just the existing Android crate to the CLI."""
    if dest.resolve().is_relative_to(source.resolve()):
        raise ValueError("Use a fresh directory outside the upstream checkout")
    shutil.copytree(source, dest, ignore=shutil.ignore_patterns(".git", "target", "node_modules"))
    desktop = dest / "bins/desktop"
    manifest = desktop / "Cargo.toml"
    body = manifest.read_text(encoding="utf-8")
    body = replace_once(body, "[dependencies]\n", '''[lib]
name = "concord_mobile"
path = "src/shared.rs"
crate-type = ["cdylib"]

[dependencies]
concord-android = { path = "../android" }
''')
    manifest.write_text(body, encoding="utf-8")
    lock = dest / "Cargo.lock"
    body = lock.read_text(encoding="utf-8")
    start = body.index('name = "concord-desktop"\n')
    end = body.index("[[package]]", start)
    section = replace_once(body[start:end], 'dependencies = [\n', 'dependencies = [\n "concord-android",\n')
    lock.write_text(body[:start] + section + body[end:], encoding="utf-8")
    code = (desktop / "src/main.rs").read_text(encoding="utf-8")
    code = replace_once(code, "fn main() -> ExitCode {", "fn cli(mut args: impl Iterator<Item = String>) -> ExitCode {")
    code = replace_once(code, "    let mut args = std::env::args().skip(1);\n", "")
    # Android runs under the app UID and receives TUN via VpnService.
    code = remove_privilege_import(code)
    code = replace_once(code, "privileged: is_privileged(),", "privileged: false,")
    bridge = (ROOT / "android/native/cli.rs").read_text(encoding="utf-8")
    (desktop / "src/shared.rs").write_text(code + "\n" + bridge, encoding="utf-8")


def link(mobile, out, abi, ndk):
    """Preserve the two expected runtime filenames without bundling a second engine."""
    tool = android.find_readelf(ndk)
    if not tool:
        raise RuntimeError("Missing llvm-readelf")
    header = subprocess.check_output([tool, "-h", "-d", "--dyn-syms", "--wide", mobile], text=True)
    android.validate_android_concord_elf(header, abi)
    required = ["clashlite_concord_cli", "concord_start", "concord_set_platform_host",
                "concord_open_callback", "concord_send", "concord_close", "concord_adopt_fd"]
    for symbol in required:
        if not re.search(rf"GLOBAL +DEFAULT +\d+ +{symbol}$", header, re.MULTILINE):
            raise ValueError(f"Missing shared entry point: {symbol}")
    if "(SONAME)" not in header or "[libconcord_mobile.so]" not in header:
        raise ValueError("Wrong runtime soname")
    out.mkdir(exist_ok=False, parents=True)
    clang = next((ndk / "toolchains/llvm/prebuilt").glob("*/bin/clang.exe" if os.name == "nt" else "*/bin/clang"))
    cli = out / "concord"
    subprocess.check_call([
        clang, f"--target={android.ABI_TARGETS[abi][1]}{android.MIN_API}", "-fPIE", "-pie", "-Os", "-s",
        "-Wl,-z,max-page-size=16384", "-Wl,-z,defs", "-Wl,-rpath,$ORIGIN",
        ROOT / "android/native/cli.c", mobile, "-o", cli,
    ])
    hdr = subprocess.check_output([tool, "-d", cli], text=True)
    if "libconcord_mobile.so" not in android.parse_readelf_needed(hdr) or "[$ORIGIN]" not in hdr:
        raise ValueError("CLI cannot find the co-packaged mobile runtime")
    shutil.copyfile(mobile, out / "libconcord.so")
    print(f"CLASHLITE_CONCORD_SHA256={android.verify_concord_binary(cli, abi, ndk)}")


def mobile_build_command(abi):
    """Limit size overrides to the measured Android target and keep Concord's feature set."""
    target = android.ABI_TARGETS[abi][0]
    command = ["cargo", "rustc", "--locked", "--release", "--target", target, "-j", "2",
               "-p", "concord-desktop", "--lib"]
    linker = ["-C", "link-arg=-lc++abi", "-C", "link-arg=-Wl,-soname,libconcord_mobile.so"]
    if abi == "arm64-v8a":
        # Upstream raises these packages from z to 3. Keep its TUN, netstack,
        # QUIC, TLS, crypto, Tokio and parser profiles, and its unwind boundary.
        for package in ("easytier-core", "concord-mesh", "concord-tailscale", "concord-transport",
                        "concord-proxy", "concord-inbound", "concord-download", "concord-group"):
            command.extend(["--config", f'profile.release.package.{package}.opt-level="z"'])
        linker.extend(["-C", "link-arg=-Wl,--icf=safe", "-C", "link-arg=-Wl,-O2"])
    return [*command, "--", *linker]


def run_windows_cargo(command, work, env):
    """Retry in the same target directory if sccache expands a rustc response file past Win32's limit."""
    for attempt in range(2):
        overflow = False
        with subprocess.Popen(command, cwd=work, env=env, stderr=subprocess.PIPE,
                              text=True, encoding="utf-8", errors="replace") as proc:
            for line in proc.stderr:
                sys.stderr.write(line)
                if line.startswith("sccache:") and "os error 206" in line:
                    overflow = True
        if proc.returncode == 0:
            return
        if attempt or not overflow or env.get("RUSTC_WRAPPER") == "":
            raise subprocess.CalledProcessError(proc.returncode, command)
        print("Retrying Concord without sccache after Windows error 206", file=sys.stderr)
        # An empty override also disables a wrapper inherited from Cargo config.
        env = {**env, "RUSTC_WRAPPER": ""}


def build(source, out, abi):
    """Compile the shared CLI and JNI adapter in a fresh, isolated checkout."""
    sdk, ndk = android.resolve_sdk_and_ndk()
    work = out.resolve().with_name(out.name + "-build")
    stage(source.resolve(strict=True), work)
    android.ensure_concord_ca_bundle(work)
    target, env = android.build_concord_env(sdk, ndk, abi, work / "android.cmake")
    env["CARGO_TARGET_DIR"] = str(work / "target")
    command = mobile_build_command(abi)
    if os.name == "nt":
        run_windows_cargo(command, work, env)
    else:
        subprocess.check_call(command, cwd=work, env=env)
    link(work / "target" / target / "release/libconcord_mobile.so", out, abi, ndk)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    inputs = parser.add_mutually_exclusive_group(required=True)
    inputs.add_argument("--source", type=Path, help="Trusted pinned Concord checkout")
    inputs.add_argument("--library", type=Path, help="Resume from the compiled shared library")
    parser.add_argument("--abi", choices=android.ABI_TARGETS, default="arm64-v8a")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.library:
        _, ndk = android.resolve_sdk_and_ndk()
        link(args.library.resolve(strict=True), args.out, args.abi, ndk)
    else:
        build(args.source, args.out, args.abi)
