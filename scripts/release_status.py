"""Read-only check of public GitHub assets and the live update manifest."""
import argparse
import re
import sys
import time
from urllib.error import HTTPError

from changelog import is_preview, read_log
from release_matrix import FORMATS, TARGETS, filenames, suffix
from update_manifest import (
    ABIS, ANDROID_ABIS, HANDOFF_TAG, HANDOFF_URL, LIVE_MANIFEST_URL, PACKAGE_KIND,
    REPOSITORY, UPDATABLE, android_entry, android_url, fetch_json, is_main_arm64, validate_handoff, version_key,
    validate_release_notes, validate_unified,
)

API = REPOSITORY.replace("https://github.com/", "https://api.github.com/repos/") + "/releases/"
TAG = r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?"


def check_handoff(row, fetcher):
    validate_handoff(row)
    if fetcher is None:
        raise ValueError("Legacy release verification is required")
    release = fetcher("https://api.github.com/repos/ClashLite/ClashLite-Android/releases/tags/" + HANDOFF_TAG)
    if release["tag_name"] != HANDOFF_TAG or release["draft"] or release["prerelease"]:
        raise ValueError("Expected the published stable Android handoff")
    assets = [a for a in release["assets"] if a["name"] == HANDOFF_URL.rsplit("/", 1)[1]]
    if len(assets) != 1:
        raise ValueError("Missing or duplicated Android handoff asset")
    asset = assets[0]
    if (asset["state"] != "uploaded" or asset["browser_download_url"] != HANDOFF_URL
            or asset["size"] != row["size"] or asset.get("digest") != "sha256:" + row["sha256"]):
        raise ValueError("Android handoff differs from the verified legacy release")


def check(release, manifest, tag=None, *, handoff_fetcher=None, unified=False):
    actual = release["tag_name"]
    if not re.fullmatch(TAG, actual) or (tag and actual != tag) or release["draft"]:
        raise ValueError("Unexpected release tag or draft")
    preview = is_preview(actual[1:])
    if release["prerelease"] != preview or (not tag and preview):
        raise ValueError("Unexpected release channel")
    version = actual[1:]
    assets = {a["name"]: a for a in release["assets"] if a["state"] == "uploaded" and a["size"] > 0}
    if "SHA256SUMS.txt" not in assets:
        raise ValueError("Missing SHA256SUMS.txt")
    if unified:
        validate_unified(manifest, actual)
        if len(release["assets"]) != len(assets) or set(assets) != {*filenames(version), "SHA256SUMS.txt"}:
            raise ValueError("Expected all desktop and Android assets and a single checksum file")
        for name, asset in assets.items():
            if (asset.get("browser_download_url") != f"{REPOSITORY}/releases/download/{actual}/{name}"
                    or not re.fullmatch(r"sha256:[0-9a-f]{64}", asset.get("digest") or "")):
                raise ValueError(f"Missing or invalid asset URL or digest for {name}")
    rows = [row for row in manifest if row["version"] == version]
    by_url = {row["url"]: row for row in rows}
    if len(by_url) != len(rows):
        raise ValueError("Duplicate update.json URL")
    packages = 0
    for target in TARGETS:
        for fmt in FORMATS[target["platform"]]:
            name = f"ClashLite-{version}-{suffix(target, fmt)}"
            url = f"{REPOSITORY}/releases/download/{actual}/{name}"
            asset = assets.get(name)
            if not asset or asset["browser_download_url"] != url:
                raise ValueError(f"Missing or invalid GitHub asset {name}")
            packages += 1
            if fmt not in UPDATABLE:
                continue
            row = by_url.pop(url, None)
            if not row:
                raise ValueError(f"Missing update.json entry for {name}")
            if not re.fullmatch(r"[0-9a-f]{64}", row["sha256"]):
                raise ValueError(f"Invalid SHA-256 for {name}")
            expected = {
                "size": asset["size"],
                "sha256": (asset.get("digest") or "").removeprefix("sha256:"),
                "platform": target["platform"],
                "abis": ABIS[target["arch"]],
                "channels": PACKAGE_KIND.get(fmt, ["*"]),
                "version_channel": ["beta"] if preview else ["stable", "beta"],
            }
            for key, value in expected.items():
                if row.get(key) != value:
                    raise ValueError(f"{name} differs in {key} between release and update.json")
    # A desktop tag may also contain Android builds. Validate each advertised
    # ABI against the public asset, including the one-time legacy download.
    for abi in ANDROID_ABIS:
        name = f"ClashLite-{version}-android-{abi}.apk"
        url = android_url(actual, abi)
        urls = [url]
        if actual == HANDOFF_TAG and abi == "arm64-v8a":
            # The old client needs one last APK on its own host. A desktop
            # release with the same version need not contain that Android asset.
            if HANDOFF_URL in by_url and url not in by_url and name not in assets:
                check_handoff(by_url.pop(HANDOFF_URL), handoff_fetcher)
                continue
            urls.append(HANDOFF_URL)
            if HANDOFF_URL in by_url and url not in by_url and not any(
                is_main_arm64(row) and "stable" in row["version_channel"]
                and version_key(row) > version_key(by_url[HANDOFF_URL]) for row in manifest
            ):
                raise ValueError("The legacy download cannot replace the main ARM64 release")
        if not any(key in by_url for key in urls):
            continue
        asset = assets.get(name)
        if not asset or asset["browser_download_url"] != url:
            raise ValueError(f"Missing or invalid GitHub asset {name}")
        digest = asset.get("digest") or ""
        if not digest.startswith("sha256:"):
            raise ValueError(f"Missing SHA-256 for {name}")
        expected = android_entry(actual, abi, asset["size"], digest.removeprefix("sha256:"))
        for key in urls:
            row = by_url.pop(key, None)
            if row is not None and any(row.get(k) != v for k, v in expected.items() if k not in ("notes", "url")):
                raise ValueError(f"Android manifest differs from {name}")
        packages += 1
    if by_url:
        raise ValueError(f"Unexpected update.json entries for {actual}")
    return f"{actual} OK | {packages} packages + SHA256SUMS.txt | {len(rows)} update.json entries"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", help="Check a specific published tag instead of the latest stable")
    parser.add_argument("--unified", action="store_true", help="Expect all desktop and Android assets")
    parser.add_argument("--check-notes", action="store_true",
                        help="Compare GitHub and website notes to the local four-platform release archive")
    args = parser.parse_args(argv)
    if args.check_notes and not args.unified:
        parser.error("--check-notes requires --unified")
    tag = args.tag
    if tag and not re.fullmatch(TAG, tag):
        parser.error("Expected a tag like v1.2.3")
    try:
        release = fetch_json(API + ("tags/" + tag if tag else "latest"))
        manifest = fetch_json(LIVE_MANIFEST_URL)
        result = check(release, manifest, tag, handoff_fetcher=fetch_json, unified=args.unified)
        if args.check_notes:
            site = fetch_json(LIVE_MANIFEST_URL.rsplit("/", 1)[0] + "/data/notes.json")
            if not isinstance(site, dict):
                raise ValueError("Invalid website data/notes.json")
            validate_release_notes(release["tag_name"], read_log(), release.get("body"), manifest, site)
            print("Verified Android, Windows, macOS and Linux release notes.")
        print(result)
    except HTTPError as exc:
        headers = exc.headers or {}
        if exc.code == 429 or (exc.code == 403 and (
            headers.get("X-RateLimit-Remaining") == "0" or "Retry-After" in headers
        )):
            delay = headers.get("Retry-After")
            reset = headers.get("X-RateLimit-Reset", "")
            if not delay and reset.isdigit():
                delay = str(max(1, int(reset) - int(time.time())))
            hint = f"in {delay}s" if delay and delay.isdigit() else "later"
            print(f"Rate limited, retry {hint}", file=sys.stderr)
            return 2
        print(f"HTTP {exc.code} at {exc.filename}", file=sys.stderr)
        return 1
    except (ValueError, KeyError, TypeError, OSError, RuntimeError) as exc:
        print(f"Release check failed: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
