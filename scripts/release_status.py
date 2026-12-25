"""Read-only check of public GitHub assets and the live desktop updater."""
import argparse
import re
import sys
import time
from urllib.error import HTTPError

from release_matrix import FORMATS, TARGETS, suffix
from update_manifest import ABIS, LIVE_MANIFEST_URL, PACKAGE_KIND, REPOSITORY, UPDATABLE, fetch_json

API = REPOSITORY.replace("https://github.com/", "https://api.github.com/repos/") + "/releases/"
TAG = r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?"


def check(release, manifest, tag=None):
    actual = release["tag_name"]
    if not re.fullmatch(TAG, actual) or (tag and actual != tag) or release["draft"]:
        raise ValueError("Unexpected release tag or draft")
    preview = "-" in actual
    if release["prerelease"] != preview or (not tag and preview):
        raise ValueError("Unexpected release channel")
    version = actual[1:]
    assets = {a["name"]: a for a in release["assets"] if a["state"] == "uploaded" and a["size"] > 0}
    if "SHA256SUMS.txt" not in assets:
        raise ValueError("Missing SHA256SUMS.txt")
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
    if by_url:
        raise ValueError(f"Unexpected update.json entries for {actual}")
    return f"{actual} OK | {packages} packages + SHA256SUMS.txt | {len(rows)} update.json entries"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", help="Check a specific published tag instead of the latest stable")
    tag = parser.parse_args(argv).tag
    if tag and not re.fullmatch(TAG, tag):
        parser.error("Expected a tag like v1.2.3")
    try:
        release = fetch_json(API + ("tags/" + tag if tag else "latest"))
        print(check(release, fetch_json(LIVE_MANIFEST_URL), tag))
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
