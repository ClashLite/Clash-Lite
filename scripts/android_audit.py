"""Measure packaged bytes and compare required ELF imports against NDK stubs.

Static checks cannot verify dynamic lookups, Android framework calls or device behavior.
Run with a single-ABI APK built by scripts/android.py.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile

from android import find_build_tool, find_readelf, resolve_sdk_and_ndk

TRIPLES = {"arm64-v8a": "aarch64-linux-android", "armeabi-v7a": "arm-linux-androideabi",
           "x86_64": "x86_64-linux-android"}


def symbols(tool, file):
    output = subprocess.check_output([tool, "--dyn-syms", "--wide", "-d", file], text=True)
    deps = re.findall(r"\(NEEDED\).*?\[(.*?)\]", output)
    imports, exports = set(), set()
    for line in output.splitlines():
        fields = line.split()
        if len(fields) < 8 or not fields[0].rstrip(":").isdigit():
            continue
        name = fields[7].split("@")[0]
        if fields[6] == "UND":
            if fields[4] == "GLOBAL":
                imports.add(name)
        elif fields[4] in ("GLOBAL", "WEAK") and fields[5] in ("DEFAULT", "PROTECTED"):
            exports.add(name)
    return set(deps), imports, exports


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
        for line in dump.splitlines():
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


def framework_audit(apk, sdk, platform):
    versions = ET.parse(sdk / f"platforms/android-{platform}/data/api-versions.xml")
    tool = find_build_tool(sdk, "dexdump")
    with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(apk) as archive:
        # Windows dexdump cannot mmap compressed entries directly inside APKs.
        paths = [archive.extract(name, tmp) for name in archive.namelist()
                 if re.fullmatch(r"classes\d*\.dex", name)]
        return framework_calls((subprocess.check_output(
            [tool, "-d", path], encoding="utf-8", errors="replace") for path in paths), versions)


def audit(apk, ndk):
    tool = find_readelf(ndk)
    if not tool:
        raise RuntimeError("Install NDK llvm-readelf")
    sizes, libs = {"fonts": 0, "geo": 0}, {}
    with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(apk) as z:
        abis = {n.split("/")[1] for n in z.namelist() if n.startswith("lib/") and n.endswith(".so")}
        if len(abis) != 1 or not abis.issubset(TRIPLES):
            raise ValueError("Expected one Android ABI")
        abi = abis.pop()
        for entry in z.infolist():
            group = size_group(entry.filename)
            sizes[group] = sizes.get(group, 0) + entry.compress_size
            if entry.filename.startswith(f"lib/{abi}/") and entry.filename.endswith(".so"):
                file = Path(tmp) / Path(entry.filename).name
                file.write_bytes(z.read(entry))
                libs[file.name] = symbols(tool, file)
    sysroot = next((ndk / "toolchains/llvm/prebuilt").glob(f"*/sysroot/usr/lib/{TRIPLES[abi]}"))
    report = {}
    for api in range(26, 30):
        available = {name: exports for name, (_, _, exports) in libs.items()}
        issues = {}
        for name, (deps, required, _) in libs.items():
            missing = required.copy()
            for dep in sorted(deps):
                if dep not in available:
                    if Path(dep).name != dep:
                        raise ValueError("Invalid ELF dependency")
                    stub = sysroot / str(api) / dep
                    if not stub.is_file():
                        missing.add(f"library:{dep}")
                        continue
                    available[dep] = symbols(tool, stub)[2]
                missing -= available[dep]
            if missing:
                issues[name] = sorted(missing)
        report[api] = issues
    total = apk.stat().st_size
    sizes["zip_and_signature"] = total - sum(sizes.values())
    return {"abi": abi, "sha256": hashlib.sha256(apk.read_bytes()).hexdigest(),
            "bytes": total, "compressed_bytes": sizes, "unresolved_direct_imports": report}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("--framework-sdk", type=int, help="Use installed API metadata to list calls newer than 26")
    args = parser.parse_args()
    sdk, ndk = resolve_sdk_and_ndk()
    report = audit(args.apk, ndk)
    if args.framework_sdk is not None:
        report["framework_guard_review"] = framework_audit(args.apk, sdk, args.framework_sdk)
    print(json.dumps(report, indent=2))
