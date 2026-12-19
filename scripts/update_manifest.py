"""Write the website update manifest from verified release artifacts (Python 3.9+).

The app reads update.json from ClashLite-web before asking the GitHub API.
It accepts an entry only when the URL is the exact release file it would
download and the SHA-256 and size are present, so this script copies both
from SHA256SUMS.txt and the files on disk instead of trusting hand edits.
"""
import argparse
import json
from pathlib import Path
import re

from release_matrix import FORMATS, TARGETS, suffix

REPOSITORY = "https://github.com/ClashLite/Clash-Lite"
# Packages the in-app updater can install. PKG and TAR.GZ stay download-only.
UPDATABLE = ("exe", "dmg", "deb", "rpm", "AppImage", "zip")
ABIS = {"x64": ["x86_64", "x64"], "arm64": ["arm64", "aarch64"]}
PACKAGE_KIND = {"deb": ["deb"], "rpm": ["rpm"], "AppImage": ["appimage"], "zip": ["zip"]}


def read_sums(path):
    sums = {}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        match = re.fullmatch(r"([0-9a-fA-F]{64}) [ *]?(.+)", line.strip())
        if match:
            sums[Path(match.group(2)).name] = match.group(1).lower()
    return sums


def read_notes(path):
    if path is None:
        return ""
    lines = []
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line and not line.startswith(("#", "|", "<!--")):
            lines.append(line)
    return "\n".join(lines)


def entries(tag, directory, sums, notes=""):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", tag):
        raise ValueError(f"Release tag must look like v1.2.3: {tag!r}")
    version = tag[1:]
    channels = ["beta"] if "-" in version else ["stable", "beta"]
    directory = Path(directory)
    result = []
    for target in TARGETS:
        for fmt in FORMATS[target["platform"]]:
            if fmt not in UPDATABLE:
                continue
            name = f"ClashLite-{version}-{suffix(target, fmt)}"
            if name not in sums:
                raise ValueError(f"{name} is missing from SHA256SUMS.txt")
            path = directory / name
            if not path.is_file():
                raise FileNotFoundError(f"Missing release artifact: {path}")
            result.append({
                "platform": target["platform"],
                "version": version,
                "url": f"{REPOSITORY}/releases/download/{tag}/{name}",
                "sha256": sums[name],
                "size": path.stat().st_size,
                "abis": ABIS[target["arch"]],
                "channels": PACKAGE_KIND.get(fmt, ["*"]),
                "version_channel": channels,
                "notes": notes,
            })
    return result


def version_key(entry):
    core, _, pre = entry["version"].partition("-")
    return tuple(int(part) for part in core.split(".")), pre == "", tuple((0, int(x)) if x.isdigit() else (1, x) for x in pre.split("."))


def merge(existing, fresh):
    """A stable release replaces everything older; a preview keeps the current stable."""
    newest = max(version_key(e) for e in fresh)
    stable = "stable" in fresh[0]["version_channel"]
    kept = []
    for entry in existing:
        if entry["version"] == fresh[0]["version"]:
            continue
        if stable and (version_key(entry) < newest or "stable" in entry["version_channel"]):
            continue
        if not stable and "stable" not in entry["version_channel"]:
            continue
        kept.append(entry)
    merged = kept + fresh
    merged.sort(key=lambda e: (version_key(e), e["platform"], e["url"]), reverse=True)
    return merged


def main():
    parser = argparse.ArgumentParser(description="Write update.json for the ClashLite-web site.")
    parser.add_argument("--tag", required=True, help="Release tag, e.g. v0.4.1 or v0.5.0-beta.1")
    parser.add_argument("--dir", type=Path, required=True, help="Directory with the verified artifacts.")
    parser.add_argument("--sums", type=Path, help="SHA256SUMS.txt (defaults to the one in --dir).")
    parser.add_argument("--notes", type=Path, help="Extracted release notes for this version.")
    parser.add_argument("--merge", type=Path, help="Existing update.json to update in place of a fresh file.")
    parser.add_argument("--output", type=Path, required=True, help="Where to write update.json.")
    args = parser.parse_args()
    sums = read_sums(args.sums or args.dir / "SHA256SUMS.txt")
    fresh = entries(args.tag, args.dir, sums, read_notes(args.notes))
    existing = []
    if args.merge and args.merge.is_file():
        existing = json.loads(args.merge.read_text(encoding="utf-8"))
    manifest = merge(existing, fresh)
    args.output.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {len(manifest)} entries for {args.tag} to {args.output}.")


if __name__ == "__main__":
    main()
