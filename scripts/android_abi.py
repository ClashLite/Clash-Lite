"""Shared single-ABI APK size and NDK linkage checks for scripts/android_audit.py. No device, signing or installation."""
from functools import lru_cache
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

from android import parse_readelf_machine, parse_readelf_needed
from android_compose import ABI, LIB, RUNTIME, check_alignment, check_runtime_symbols

TRIPLES = {"arm64-v8a": "aarch64-linux-android", "armeabi-v7a": "arm-linux-androideabi",
           "x86_64": "x86_64-linux-android"}
LEVELS = (26, 27, 28, 29)


def symbols(table: str) -> tuple[set[str], set[str], set[str]]:
    """Track required and optional imports separately. A non-default version cannot satisfy a bare name."""
    required, optional, exports = set(), set(), set()
    for row in table.splitlines():
        cells = row.split()
        if len(cells) < 8 or not cells[0].endswith(":") or cells[4] not in ("GLOBAL", "WEAK"):
            continue
        name = cells[7]
        if cells[6] == "UND":
            (optional if cells[4] == "WEAK" else required).add(name)
        elif cells[5] in ("DEFAULT", "PROTECTED"):
            exports.add(name.replace("@@", "@"))
            if "@@" in name:
                exports.add(name.partition("@@")[0])
    if not (required or optional or exports):
        raise SystemExit("No readable dynamic symbols")
    return required, optional, exports


def api_note(notes: str) -> int | None:
    match = re.search(r"NT_ANDROID_TYPE_IDENT\s+description data:\s*((?:[\da-fA-F]{2}\s+){4})", notes)
    return int.from_bytes(bytes.fromhex(match[1]), "little") if match else None


def category(name: str) -> str:
    if name.startswith("lib/"):
        return "native"
    if name.startswith("assets/geo/"):
        return "geo"
    if name.startswith("assets/"):
        return "assets"
    if name.endswith(".dex"):
        return "dex"
    if name.startswith("res/") or name == "resources.arsc":
        return "resources"
    if re.fullmatch(r"META-INF/(?:MANIFEST\.MF|[^/]+\.(?:SF|RSA|DSA|EC))", name):
        return "v1_signing_entries"
    if name.startswith("META-INF/"):
        return "meta_inf"
    return "other"


def signing_bytes(bundle: zipfile.ZipFile) -> int:
    """Count the APK signing block, including its padding. This does not verify the signature."""
    end = bundle.start_dir
    fp = bundle.fp
    if fp is None or end < 24:
        return 0
    fp.seek(end - 24)
    length = int.from_bytes(fp.read(8), "little")
    if fp.read(16) != b"APK Sig Block 42":
        return 0
    if not 24 <= length <= end - 8:
        raise SystemExit("Invalid APK signing block size")
    fp.seek(end - length - 8)
    if int.from_bytes(fp.read(8), "little") != length:
        raise SystemExit("Inconsistent APK signing block size")
    return length + 8


def inventory(bundle: zipfile.ZipFile, total: int, abi: str = ABI, *, compose: bool = True) -> tuple[dict, dict]:
    sizes = {}
    native = {}
    for item in bundle.infolist():
        if item.is_dir():
            continue
        group = category(item.filename)
        sizes[group] = sizes.get(group, 0) + item.compress_size
        if group != "native":
            continue
        prefix = f"lib/{abi}/"
        lib = item.filename.removeprefix(prefix)
        if not item.filename.startswith(prefix) or not re.fullmatch(r"lib[\w+.-]+\.so", lib) or lib in native:
            raise SystemExit(f"Unexpected or duplicate {abi} library: {item.filename}")
        native[lib] = item
    if not native:
        raise SystemExit("Expected at least one native library")
    if compose and (missing := set(RUNTIME) - native.keys()):
        raise SystemExit(f"Missing Compose libraries: {sorted(missing)}")
    if compose and "libnsh.so" in native:
        raise SystemExit("Unexpected NSH library in Compose APK")
    sizes["signing_block"] = signing_bytes(bundle)
    sizes["zip_headers_and_padding"] = total - sum(sizes.values())
    if sizes["zip_headers_and_padding"] < 0:
        raise SystemExit("Inconsistent APK size")
    return sizes, native


def read(elf: Path, library: Path, *args: str) -> str:
    return subprocess.check_output([elf, "-W", *args, library], text=True)


def inspect(apk: Path, elf: Path, *, compose: bool = True, sysroot: Path | None = None) -> dict:
    sysroot = sysroot or elf.parent.parent / "sysroot/usr/lib"

    @lru_cache(maxsize=None)
    def provided(api: int, name: str) -> set[str]:
        if not re.fullmatch(r"lib[\w+.-]+\.so", name):
            raise SystemExit(f"Unexpected DT_NEEDED: {name}")
        if name in package_exports:
            return package_exports[name]
        stub = sysroot / TRIPLES[abi] / str(api) / name
        if not stub.is_file():
            raise SystemExit(f"Missing NDK API {api} dependency: {name}")
        return symbols(read(elf, stub, "--dyn-syms"))[2]

    package_exports = {}
    imports = {}
    libraries = {}
    size = apk.stat().st_size
    with apk.open("rb") as contents:
        digest = hashlib.file_digest(contents, "sha256").hexdigest()
    with zipfile.ZipFile(apk) as bundle, tempfile.TemporaryDirectory() as tmp:
        abis = {name.split("/")[1] for name in bundle.namelist() if name.startswith("lib/") and name.endswith(".so")}
        if len(abis) != 1 or not abis <= TRIPLES.keys() or (compose and abis != {ABI}):
            raise SystemExit("Expected one supported ABI (Compose requires arm64-v8a)")
        abi = abis.pop()
        sizes, native = inventory(bundle, size, abi, compose=compose)
        for name, item in sorted(native.items()):
            path = Path(tmp) / name
            with bundle.open(item) as src, path.open("wb") as dest:
                shutil.copyfileobj(src, dest)
            headers = read(elf, path, "-h", "-l", "-d", "-n")
            if compose and parse_readelf_machine(headers) != "AArch64":
                raise SystemExit(f"Unexpected machine: {name}")
            if compose:
                check_alignment(headers, name)
            table = read(elf, path, "--dyn-syms")
            if compose and name == LIB:
                check_runtime_symbols(table)
            strong, weak, package_exports[name] = symbols(table)
            imports[name] = (strong, weak)
            libraries[name] = {
                "bytes": item.file_size,
                "packed_bytes": item.compress_size,
                "build_api_note": api_note(headers),
                "needed": parse_readelf_needed(headers),
                "required_imports": len(strong),
                "optional_imports": len(weak),
                "api": {},
            }
    errors = 0
    for name, lib in libraries.items():
        strong, weak = imports[name]
        for api in LEVELS:
            available = set().union(*(provided(api, dep) for dep in lib["needed"]))
            errors += len(strong - available)
            lib["api"][str(api)] = {
                "missing_required": sorted(strong - available),
                "missing_optional": sorted(weak - available),
            }
    return {
        "apk": apk.name, "sha256": digest, "apk_bytes": size, "packed_bytes": sizes,
        "abi": abi, "libraries": libraries, "unresolved_required_total": errors,
        "scope": "Static ELF and direct DT_NEEDED imports only. Does not verify runtime compatibility.",
    }
