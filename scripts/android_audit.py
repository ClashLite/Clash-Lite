"""Measure packaged bytes and compare required ELF imports against NDK stubs.

Static checks cannot verify dynamic lookups, Android framework calls or device behavior.
Run with a single-ABI APK from scripts/android.py or a Compose APK with --compose.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile

import android_abi
from android import find_build_tool, find_readelf, resolve_sdk_and_ndk


def size_group(name):
    if name.endswith(".so"):
        return Path(name).name
    if name.lower().endswith((".ttf", ".otf", ".ttc", ".woff", ".woff2")):
        return "fonts"
    if "geoip" in name.lower() or "geosite" in name.lower() or name.endswith(".mmdb"):
        return "geo"
    return "other"


def framework_calls(dumps, versions, minimum=26):
    """List references for manual guard review. No control-flow or reflection analysis."""
    parents, refs, levels = {}, set(), {}
    for cls in versions.iter("class"):
        owner = cls.attrib["name"]
        for item in cls:
            if item.tag == "extends":
                parents[owner] = item.attrib["name"]
            elif item.tag in ("method", "field"):
                levels[owner, item.attrib["name"]] = int(item.get("since", cls.get("since", "1")))
    for dump in dumps:
        caller = None
        for line in (dump.splitlines() if isinstance(dump, str) else dump):
            if "Class descriptor" not in line and "Superclass" not in line and " // " not in line:
                continue
            if m := re.match(r"\s*Class descriptor\s*: 'L([^;]+);'", line):
                caller = m[1]
            elif m := re.match(r"\s*Superclass\s*: 'L([^;]+);'", line):
                parents[caller] = m[1]
            elif m := re.search(r", L([^;]+);\.([^:]+):(\S+) // (method|field)@", line):
                owner, name, desc, kind = m.groups()
                refs.add((caller, owner, name + desc if kind == "method" else name))
    if not refs or not levels:
        raise ValueError("No DEX references or SDK API records")
    result = set()
    for caller, owner, member in refs:
        seen = set()
        while owner and owner not in seen:
            seen.add(owner)
            since = levels.get((owner, member))
            if since is not None:
                if since > minimum:
                    result.add((since, caller, f"{owner}.{member}"))
                break
            if member.startswith("<init>"):
                break
            owner = parents.get(owner)
    return [{"since": level, "caller": caller, "member": member}
            for level, caller, member in sorted(result)]


def dex_lines(tool, path):
    # A full Compose DEX disassembly can exceed hundreds of MiB. Keep only
    # member references and class ancestry in memory while reading stdout.
    with subprocess.Popen([tool, "-d", path], stdout=subprocess.PIPE,
                          encoding="utf-8", errors="replace") as process:
        yield from process.stdout
        if process.wait():
            raise subprocess.CalledProcessError(process.returncode, process.args)


def framework_audit(apk, sdk, platform):
    versions = ET.parse(sdk / f"platforms/android-{platform}/data/api-versions.xml")
    tool = find_build_tool(sdk, "dexdump")
    with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(apk) as archive:
        # Windows dexdump cannot mmap compressed entries directly inside APKs.
        paths = [archive.extract(name, tmp) for name in archive.namelist()
                 if re.fullmatch(r"classes\d*\.dex", name)]
        return framework_calls((dex_lines(tool, path) for path in paths), versions)


def declared_apis(report: dict, apk: Path, sdk: Path) -> None:
    """Keep the complete API matrix, even for a package that excludes older releases."""
    badging = subprocess.check_output([find_build_tool(sdk, "aapt"), "dump", "badging", apk],
                                      text=True, encoding="utf-8", errors="replace")
    declared = re.findall(r"^sdkVersion:'(\d+)'\s*$", badging, re.MULTILINE)
    if len(declared) != 1 or int(declared[0]) not in android_abi.LEVELS:
        raise SystemExit("Missing, ambiguous or untested minSdk in Compose manifest")
    minimum = int(declared[0])
    missing = {str(api): sum(len(lib["api"][str(api)]["missing_required"])
                            for lib in report["libraries"].values()) for api in android_abi.LEVELS}
    libraries = report["libraries"]
    tls = sorted(name for name, lib in libraries.items() if lib.get("elf_tls"))
    report["elf_tls_libraries"] = tls
    report["incompatible_tls_libraries"] = tls if minimum < 29 else []
    report["newer_build_api_libraries"] = sorted(
        name for name, lib in libraries.items() if (lib.get("build_api_note") or 0) > minimum)
    report["unknown_build_api_libraries"] = sorted(
        name for name, lib in libraries.items() if lib.get("build_api_note") is None)
    report["min_sdk"] = minimum
    report["unresolved_by_api"] = missing
    report["unresolved_declared_total"] = sum(n for api, n in missing.items() if int(api) >= minimum)


def check_declared(report: dict) -> None:
    if report["incompatible_tls_libraries"]:
        raise SystemExit(f"ELF TLS below API 29: {report['incompatible_tls_libraries']}")
    if report["newer_build_api_libraries"]:
        raise SystemExit(f"NDK target newer than minSdk: {report['newer_build_api_libraries']}")


def audit(apk, ndk, *, compose=False):
    tool = find_readelf(ndk)
    if not tool:
        raise SystemExit("Missing llvm-readelf")
    root = next((ndk / "toolchains/llvm/prebuilt").glob("*/sysroot/usr/lib"), None)
    report = android_abi.inspect(apk, tool, compose=compose, sysroot=root)
    if compose:
        return report

    # Preserve the original report for existing NSH size comparisons.
    sizes = {}
    with zipfile.ZipFile(apk) as archive:
        for entry in archive.infolist():
            group = size_group(entry.filename)
            sizes[group] = sizes.get(group, 0) + entry.compress_size
    sizes["zip_and_signature"] = report["apk_bytes"] - sum(sizes.values())
    issues = {}
    for api in android_abi.LEVELS:
        issues[api] = {name: missing for name, lib in report["libraries"].items()
                       if (missing := lib["api"][str(api)]["missing_required"])}
    return {"abi": report["abi"], "sha256": report["sha256"], "bytes": report["apk_bytes"],
            "compressed_bytes": sizes, "unresolved_direct_imports": issues}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("--compose", action="store_true", help="Verify Compose JNI, 16 KiB alignment and per-API imports")
    parser.add_argument("--declared-range", action="store_true",
                        help="Check exit status from the APK minSdk to API 29, keeping all older rows in the report")
    parser.add_argument("--framework-sdk", type=int, help="Use installed API metadata to list calls newer than 26")
    args = parser.parse_args()
    if args.declared_range and not args.compose:
        parser.error("--declared-range requires --compose")
    sdk, ndk = resolve_sdk_and_ndk()
    report = audit(args.apk, ndk, compose=args.compose)
    if args.compose:
        declared_apis(report, args.apk, sdk)
    if args.framework_sdk is not None:
        report["framework_guard_review"] = framework_audit(args.apk, sdk, args.framework_sdk)
    print(json.dumps(report, indent=2))
    if args.compose:
        check_declared(report)
        total = report["unresolved_declared_total"] if args.declared_range else report["unresolved_required_total"]
        if total:
            first = report["min_sdk"] if args.declared_range else min(android_abi.LEVELS)
            raise SystemExit(f"Unresolved required imports for API {first}-{max(android_abi.LEVELS)}")
