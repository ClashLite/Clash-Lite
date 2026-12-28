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
import zipfile

from android import find_readelf, resolve_sdk_and_ndk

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
    args = parser.parse_args()
    print(json.dumps(audit(args.apk, resolve_sdk_and_ndk()[1]), indent=2))
