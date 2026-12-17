"""Verify all release artifacts, version consistency, magic headers, and SHA256SUMS.txt (Python 3.9+)."""
import argparse
import hashlib
from pathlib import Path
import re
import zipfile

ROOT = Path(__file__).resolve().parent.parent

EXPECTED_SUFFIXES = (
    "windows-x64-setup.exe",
    "windows-x64.zip",
    "macos-arm64.dmg",
    "macos-arm64.pkg",
    "macos-arm64.zip",
    "linux-x64.deb",
    "linux-x64.rpm",
    "linux-x64.tar.gz",
    "linux-x64.zip",
)

MAGIC_BY_EXT = {
    ".exe": b"MZ",
    ".zip": b"PK\x03\x04",
    ".pkg": b"xar!",
    ".deb": b"!<arch>\n",
    ".rpm": b"\xed\xab\xee\xdb",
    ".gz": b"\x1f\x8b",
}


def cargo_version(root=ROOT):
    text = (Path(root) / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'^version = "([^"]+)"', text, re.M)
    if not match:
        raise ValueError("Could not parse version from Cargo.toml")
    return match.group(1)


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
    if not path.is_file():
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
    if path.suffix.lower() == ".zip":
        with zipfile.ZipFile(path, "r") as z:
            bad = z.testzip()
            if bad is not None:
                raise ValueError(f"Corrupt ZIP entry {bad} in {path.name}")
    return path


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
    if not tag.startswith("v") or len(tag) < 2:
        raise ValueError(f"Release tag must start with 'v': {tag!r}")
    version = tag[1:]
    if check_version:
        pkg_ver = cargo_version(root)
        if pkg_ver != version:
            raise ValueError(f"Tag version {version} does not match Cargo.toml version {pkg_ver}")
    if check_release_notes:
        notes = Path(root) / "docs/releases" / f"{tag}.md"
        if not notes.is_file() or not notes.read_text(encoding="utf-8").strip():
            raise FileNotFoundError(f"Missing or empty release notes: {notes}")

    directory = Path(directory)
    files = []
    checksums = []
    for name in expected_filenames(version):
        path = verify_artifact_file(directory / name, min_size=min_size)
        files.append(path)
        checksums.append((sha256_file(path), name))

    if write_sums is not None:
        sums_path = Path(write_sums)
        content = "".join(f"{digest}  {name}\n" for digest, name in checksums)
        sums_path.write_text(content, encoding="utf-8")
        verify_checksums_file(sums_path, directory)
    return files


def verify_checksums_file(sums_path, directory):
    directory = Path(directory)
    lines = Path(sums_path).read_text(encoding="utf-8").splitlines()
    if not lines:
        raise ValueError(f"Empty checksum file: {sums_path}")
    for line in lines:
        parts = line.split("  ", 1)
        if len(parts) != 2:
            raise ValueError(f"Malformed checksum line: {line!r}")
        expected, name = parts
        actual = sha256_file(directory / name)
        if actual != expected:
            raise ValueError(f"Checksum mismatch for {name}: {actual} != {expected}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Verify Clash Lite release artifacts and generate SHA256SUMS.txt.")
    parser.add_argument("--tag", required=True, help="Release tag, e.g. v0.2.5")
    parser.add_argument("--dir", type=Path, default=Path("."), help="Directory containing release artifacts.")
    parser.add_argument("--write-sums", type=Path, help="Write and verify SHA256SUMS.txt at this path.")
    parser.add_argument("--check-release-notes", action="store_true", help="Verify docs/releases/<tag>.md exists.")
    parser.add_argument("--skip-version-check", action="store_true", help="Skip comparing tag with Cargo.toml.")
    parser.add_argument("--min-size", type=int, default=1024 * 1024, help="Minimum expected bytes per artifact.")
    args = parser.parse_args()
    verified = verify_release(
        args.dir,
        args.tag,
        check_version=not args.skip_version_check,
        check_release_notes=args.check_release_notes,
        write_sums=args.write_sums,
        min_size=args.min_size,
    )
    print(f"Verified {len(verified)} release artifacts for {args.tag}.")
