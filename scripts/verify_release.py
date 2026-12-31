"""Verify all release artifacts, version consistency, magic headers, and SHA256SUMS.txt (Python 3.9+)."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import zipfile

ROOT = Path(__file__).resolve().parent.parent

from release_matrix import ANDROID_ABIS, FORMATS, TARGETS, expected_suffixes, suffix
from changelog import VERSION, read_log

EXPECTED_SUFFIXES = tuple(expected_suffixes())

MAGIC_BY_EXT = {
    ".exe": b"MZ",
    ".zip": b"PK\x03\x04",
    ".apk": b"PK\x03\x04",
    ".pkg": b"xar!",
    ".deb": b"!<arch>\n",
    ".rpm": b"\xed\xab\xee\xdb",
    ".gz": b"\x1f\x8b",
    ".appimage": b"\x7fELF",
}


def _section_span(lines, section):
    """Return `(start, end)` line indices for a top-level `[section]` table body."""
    target = f"[{section}]"
    start = None
    for idx, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("["):
            if start is not None:
                return (start, idx)
            if not stripped.startswith("[[") and stripped.split("#", 1)[0].strip() == target:
                start = idx + 1
    if start is not None:
        return (start, len(lines))
    return None


def _toml_section(text, section):
    """Return the raw body text of a top-level `[section]` table, or None."""
    lines = text.splitlines(keepends=True)
    span = _section_span(lines, section)
    return "".join(lines[span[0]:span[1]]) if span is not None else None


def _parse_section_version(text, section):
    """Return `('workspace', True)` or `('literal', str)` for a section's version."""
    body = _toml_section(text, section)
    if body is None:
        return None
    if re.search(r"^version\.workspace\s*=\s*true\s*(?:#.*)?$", body, re.M):
        return ("workspace", True)
    match = re.search(r'^version\s*=\s*"([^"]+)"\s*(?:#.*)?$', body, re.M)
    if match:
        return ("literal", match.group(1))
    return None


def workspace_members(root=ROOT):
    """Return member directories declared in root `[workspace].members`."""
    text = (Path(root) / "Cargo.toml").read_text(encoding="utf-8")
    body = _toml_section(text, "workspace")
    if body is None:
        return ["."]
    cleaned = "\n".join(line.split("#", 1)[0] for line in body.splitlines())
    match = re.search(r"^members\s*=\s*\[(.*?)\]", cleaned, re.M | re.S)
    if not match:
        return ["."]
    return re.findall(r'"([^"]+)"', match.group(1))


def workspace_package_names(root=ROOT):
    """Return package names for all members in the Cargo workspace."""
    root = Path(root)
    names = []
    for member in workspace_members(root):
        manifest = (root / member / "Cargo.toml").read_text(encoding="utf-8")
        body = _toml_section(manifest, "package")
        if body is None:
            raise ValueError(f"Missing [package] section in {member}/Cargo.toml")
        match = re.search(r'^name\s*=\s*"([^"]+)"\s*(?:#.*)?$', body, re.M)
        if not match:
            raise ValueError(f"Missing package name in {member}/Cargo.toml")
        names.append(match.group(1))
    return names


def cargo_version(root=ROOT):
    """Read the single workspace version from `[workspace.package]` in root `Cargo.toml`."""
    text = (Path(root) / "Cargo.toml").read_text(encoding="utf-8")
    ws = _parse_section_version(text, "workspace.package")
    pkg = _parse_section_version(text, "package")
    if ws is None or ws[0] != "literal":
        raise ValueError("Could not parse [workspace.package].version from Cargo.toml")
    if pkg is not None and pkg[0] == "literal":
        raise ValueError(
            f"Root [package] must use version.workspace = true instead of version = {pkg[1]!r}"
        )
    return ws[1]


def check_workspace_versions(root=ROOT):
    """Verify root manifest, every workspace member, and Cargo.lock share one version."""
    root = Path(root)
    version = cargo_version(root)
    root_text = (root / "Cargo.toml").read_text(encoding="utf-8")
    if _parse_section_version(root_text, "package") != ("workspace", True):
        raise ValueError("Root [package] must use version.workspace = true")
    names = []
    for member in workspace_members(root):
        member_path = root / member / "Cargo.toml"
        text = member_path.read_text(encoding="utf-8")
        parsed = _parse_section_version(text, "package")
        if parsed != ("workspace", True):
            raise ValueError(
                f"{member}/Cargo.toml must use version.workspace = true (got {parsed!r})"
            )
        body = _toml_section(text, "package")
        name_match = re.search(r'^name\s*=\s*"([^"]+)"\s*(?:#.*)?$', body, re.M)
        if not name_match:
            raise ValueError(f"Missing package name in {member}/Cargo.toml")
        names.append(name_match.group(1))
    lock_path = root / "Cargo.lock"
    if lock_path.is_file():
        lock_text = lock_path.read_text(encoding="utf-8")
        for name in names:
            pattern = r'(^name = "' + re.escape(name) + r'"\nversion = ")([^"]+)"'
            matches = re.findall(pattern, lock_text, flags=re.M)
            if len(matches) != 1:
                raise ValueError(f"Expected one {name} entry in Cargo.lock (found {len(matches)})")
            actual = matches[0][1]
            if actual != version:
                raise ValueError(
                    f"Cargo.lock version mismatch for {name}: {actual} != {version}"
                )
    return version


def replace_section_version(text, section, old, new):
    """Replace the single `version = "<old>"` entry inside `[section]` with `<new>`."""
    lines = text.splitlines(keepends=True)
    span = _section_span(lines, section)
    if span is None:
        raise ValueError(f"Missing [{section}] section in Cargo.toml")
    pattern = re.compile(r'^(version\s*=\s*")' + re.escape(old) + r'("(?:\s*(?:#.*)?)?\r?\n?)$')
    start, end = span
    hits = []
    for idx in range(start, end):
        match = pattern.match(lines[idx])
        if match:
            hits.append((idx, match))
    if len(hits) != 1:
        raise ValueError(
            f"Expected one [{section}] version {old} in Cargo.toml (found {len(hits)})"
        )
    idx, match = hits[0]
    lines[idx] = f"{match.group(1)}{new}{match.group(2)}"
    return "".join(lines)


def sha256_file(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 256), b""):
            digest.update(chunk)
    return digest.hexdigest()


def expected_filenames(version):
    return [f"ClashLite-{version}-{suffix}" for suffix in EXPECTED_SUFFIXES]


def verify_artifact_file(path, *, min_size=1024 * 1024):
    path = Path(path)
    if path.is_symlink() or not path.is_file():
        raise FileNotFoundError(f"Missing release artifact: {path.name}")
    size = path.stat().st_size
    if size < min_size:
        raise ValueError(f"Release artifact too small ({size} bytes < {min_size}): {path.name}")
    magic = MAGIC_BY_EXT.get(path.suffix.lower())
    if magic is not None:
        with path.open("rb") as f:
            head = f.read(len(magic))
        if head != magic:
            raise ValueError(f"Invalid file header for {path.name}: {head!r} != {magic!r}")
    if path.suffix.lower() in (".zip", ".apk"):
        with zipfile.ZipFile(path, "r") as z:
            if path.suffix.lower() == ".apk":
                abi = path.stem.rsplit("-android-", 1)[-1]
                libs = {n.split("/")[1] for n in z.namelist() if n.startswith("lib/") and n.endswith(".so")}
                if ("AndroidManifest.xml" not in z.namelist() or "classes.dex" not in z.namelist()
                        or abi not in ANDROID_ABIS or libs != {abi}
                        or f"lib/{abi}/libconcord_mobile.so" not in z.namelist()):
                    raise ValueError(f"Unexpected Android package contents or ABI: {path.name}")
            bad = z.testzip()
            if bad is not None:
                raise ValueError(f"Corrupt ZIP entry {bad} in {path.name}")
    return path


def collect_artifacts(jobs, directory, version):
    """Do not merge runner directories blindly. A duplicate must never replace a verified package."""
    if not VERSION.fullmatch(version):
        raise ValueError("Invalid package version")
    groups = {
        f"ClashLite-{t['platform']}-{t['arch']}": {
            f"ClashLite-{version}-{suffix(t, fmt)}" for fmt in FORMATS[t["platform"]]
        } for t in TARGETS
    }
    groups["ClashLite-android"] = {f"ClashLite-{version}-android-{abi}.apk" for abi in ANDROID_ABIS}
    if {d.name for d in jobs.iterdir()} != set(groups):
        raise ValueError("Missing or unexpected release jobs")
    selected = {}
    for job, names in groups.items():
        folder = jobs / job
        if folder.is_symlink() or not folder.is_dir() or {p.name for p in folder.iterdir()} != names:
            raise ValueError(f"Missing or unexpected artifacts in {job}")
        for name in names:
            item = folder / name
            if name in selected or item.is_symlink() or not item.is_file():
                raise ValueError(f"Duplicate or unsafe release artifact: {name}")
            selected[name] = item
    directory.mkdir()
    for name, item in selected.items():
        shutil.copyfile(item, directory / name)


def verify_release(
    directory,
    tag,
    *,
    root=ROOT,
    check_version=True,
    check_release_notes=False,
    write_sums=None,
    min_size=1024 * 1024,
):
    if not tag.startswith("v") or not VERSION.fullmatch(tag[1:]):
        raise ValueError(f"Release tag must start with 'v': {tag!r}")
    version = tag[1:]
    if check_version:
        pkg_ver = check_workspace_versions(root)
        if pkg_ver != version:
            raise ValueError(f"Tag version {version} does not match Cargo.toml version {pkg_ver}")
    if check_release_notes:
        if tag not in read_log(Path(root) / "ChangeLog.md"):
            raise ValueError(f"Missing release notes: {tag}")

    directory = Path(directory)
    files = []
    checksums = []
    expected = expected_filenames(version)
    extras = {p.name for p in directory.iterdir()} - set(expected) - {"SHA256SUMS.txt"}
    if extras or (directory / "SHA256SUMS.txt").is_symlink():
        raise ValueError("Unexpected release directory entries")
    for name in expected:
        path = verify_artifact_file(directory / name, min_size=min_size)
        files.append(path)
        checksums.append((sha256_file(path), name))

    if write_sums is not None:
        sums_path = Path(write_sums)
        content = "".join(f"{digest}  {name}\n" for digest, name in checksums)
        sums_path.write_text(content, encoding="utf-8")
        verify_checksums_file(sums_path, directory, expected=expected)
    return files


def verify_checksums_file(sums_path, directory, *, expected=None):
    directory = Path(directory)
    path = Path(sums_path)
    if path.is_symlink() or not path.is_file():
        raise ValueError("Missing checksum file")
    checksums = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        match = re.fullmatch(r"([a-f0-9]{64})  (ClashLite-[a-zA-Z0-9._-]+)", line)
        if not match or match[2] in checksums:
            raise ValueError(f"Malformed or duplicate checksum line: {line!r}")
        digest, name = match.groups()
        file = directory / name
        if file.is_symlink() or not file.is_file() or digest != sha256_file(file):
            raise ValueError(f"Checksum mismatch for {name}")
        checksums[name] = digest
    if not checksums or (expected is not None and set(checksums) != set(expected)):
        raise ValueError("Missing or unexpected release checksums")
    return checksums


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Verify Clash Lite release artifacts and generate SHA256SUMS.txt.")
    parser.add_argument("--tag", required=True, help="Release tag, e.g. v0.2.5")
    parser.add_argument("--dir", type=Path, default=Path("."), help="Directory containing release artifacts.")
    parser.add_argument("--from-jobs", type=Path, help="Collect per-job outputs into a new --dir first.")
    parser.add_argument("--write-sums", type=Path, help="Write and verify SHA256SUMS.txt at this path.")
    parser.add_argument("--check-release-notes", action="store_true", help="Verify the archived ChangeLog.md section.")
    parser.add_argument("--skip-version-check", action="store_true", help="Skip comparing tag with Cargo.toml.")
    parser.add_argument("--min-size", type=int, default=1024 * 1024, help="Minimum expected bytes per artifact.")
    args = parser.parse_args()
    if args.from_jobs:
        if not args.tag.startswith("v"):
            parser.error("Expected a version tag")
        collect_artifacts(args.from_jobs, args.dir, args.tag[1:])
    verified = verify_release(
        args.dir,
        args.tag,
        check_version=not args.skip_version_check,
        check_release_notes=args.check_release_notes,
        write_sums=args.write_sums,
        min_size=args.min_size,
    )
    print(f"Verified {len(verified)} release artifacts for {args.tag}.")
