"""Write the website update manifest from verified release artifacts (Python 3.9+).

The app reads update.json from ClashLite-web before asking the GitHub API.
It accepts an entry only when the URL is the exact release file it would
download and the SHA-256 and size are present, so this script copies both
from SHA256SUMS.txt and the files on disk instead of trusting hand edits.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import re
import time
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit
from urllib.request import Request, urlopen

from release_matrix import FORMATS, TARGETS, suffix

REPOSITORY = "https://github.com/ClashLite/Clash-Lite"
LIVE_MANIFEST_URL = "https://clashlite.github.io/ClashLite-web/update.json"
USER_AGENT = "Clash-Lite-Release-Sync/1.0"
REQUIRED_PLATFORMS = frozenset({"windows", "linux", "macos"})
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
    validate_platforms(result, tag=tag)
    return result


def validate_platforms(items, *, tag=None):
    version = tag[1:] if tag else None
    scoped = [e for e in items if version is None or e.get("version") == version]
    present = {e.get("platform") for e in scoped}
    missing = sorted(REQUIRED_PLATFORMS - present)
    if missing:
        label = f" for {tag}" if tag else ""
        raise ValueError(f"Manifest entries{label} missing required platforms: {', '.join(missing)}")


def version_key(entry):
    core, _, pre = entry["version"].partition("-")
    rank = {"alpha": 0, "beta": 1, "rc": 2, "fix": 4}.get(pre.split(".", 1)[0], 3)
    return tuple(int(part) for part in core.split(".")), rank, tuple((0, int(x)) if x.isdigit() else (1, x) for x in pre.split("."))


def url_exists(url, *, timeout=15, retries=2):
    """Return True when a release download URL is live, False on 404/410."""
    parsed = urlsplit(url)
    if parsed.scheme not in ("http", "https") or not parsed.netloc:
        return False
    last_error = None
    for attempt in range(retries + 1):
        for method, extra_headers in (("HEAD", {}), ("GET", {"Range": "bytes=0-0"})):
            req = Request(
                url,
                method=method,
                headers={"User-Agent": USER_AGENT, **extra_headers},
            )
            try:
                with urlopen(req, timeout=timeout) as resp:
                    if resp.status in (200, 206):
                        return True
                    last_error = f"HTTP {resp.status}"
                    break
            except HTTPError as err:
                if err.code in (404, 410):
                    return False
                if method == "HEAD" and err.code in (405, 501):
                    continue
                last_error = f"HTTP {err.code}"
                break
            except (URLError, TimeoutError, OSError) as err:
                last_error = str(err)
                break
        if attempt < retries:
            time.sleep(1.0 * (attempt + 1))
    raise RuntimeError(f"Could not verify release URL {url}: {last_error}")


def prune_dead(items, *, checker=url_exists, max_workers=6):
    """Drop entries whose release download URLs no longer exist."""
    urls = list(dict.fromkeys(e.get("url", "") for e in items))
    if not urls:
        return [], []
    workers = max(1, min(max_workers, len(urls)))
    with ThreadPoolExecutor(max_workers=workers) as pool:
        results = dict(zip(urls, pool.map(checker, urls)))
    live = []
    removed = []
    for entry in items:
        if results.get(entry.get("url", ""), False):
            live.append(entry)
        else:
            removed.append(entry)
    return live, removed


def _cache_bust(url, token):
    parts = urlsplit(url)
    query = [(k, v) for k, v in parse_qsl(parts.query, keep_blank_values=True) if k != "_"]
    query.append(("_", str(token)))
    return urlunsplit((parts.scheme, parts.netloc, parts.path, urlencode(query), parts.fragment))


def fetch_json(url, *, timeout=15):
    req = Request(
        _cache_bust(url, int(time.time() * 1000)),
        headers={
            "User-Agent": USER_AGENT,
            "Cache-Control": "no-cache",
            "Pragma": "no-cache",
        },
    )
    with urlopen(req, timeout=timeout) as resp:
        if resp.status != 200:
            raise RuntimeError(f"HTTP {resp.status}")
        return json.loads(resp.read().decode("utf-8"))


def _manifest_summary(items):
    if not isinstance(items, list):
        return f"non-list ({type(items).__name__})"
    by_version = {}
    for entry in items:
        if isinstance(entry, dict):
            ver = str(entry.get("version", "?"))
            by_version.setdefault(ver, set()).add(str(entry.get("platform", "?")))
    parts = [f"{v}:[{','.join(sorted(plats))}]" for v, plats in sorted(by_version.items(), reverse=True)]
    return f"{len(items)} entries ({'; '.join(parts) or 'empty'})"


def verify_live_manifest(
    url,
    expected,
    *,
    tag=None,
    timeout=300,
    interval=10,
    fetcher=fetch_json,
    sleep=time.sleep,
    clock=time.monotonic,
):
    """Poll the published manifest URL until it matches the expected manifest."""
    if tag:
        validate_platforms(expected, tag=tag)
    deadline = clock() + max(0.0, float(timeout))
    last_reason = "no response received"
    attempt = 0
    while True:
        attempt += 1
        try:
            live = fetcher(url)
            if live == expected:
                return live
            last_reason = (
                f"mismatch (live={_manifest_summary(live)}, "
                f"expected={_manifest_summary(expected)})"
            )
        except Exception as err:
            last_reason = str(err)
        remaining = deadline - clock()
        if remaining <= 0:
            raise RuntimeError(
                f"Live manifest {url} did not match expected content after {attempt} attempt(s): {last_reason}"
            )
        sleep(min(float(interval), remaining))


def filter_existing(existing, fresh):
    """Select existing entries that survive merging with fresh entries."""
    mobile = fresh[0]["platform"] == "android"
    newest = max(version_key(e) for e in fresh)
    stable = "stable" in fresh[0]["version_channel"]
    kept = []
    for entry in existing:
        # Android and desktop have independent release schedules and version numbers.
        if (entry["platform"] == "android") != mobile:
            kept.append(entry)
            continue
        if entry["version"] == fresh[0]["version"]:
            continue
        if stable and (version_key(entry) < newest or "stable" in entry["version_channel"]):
            continue
        if not stable and "stable" not in entry["version_channel"]:
            continue
        kept.append(entry)
    return kept


def merge(existing, fresh):
    """Within a release family, stable replaces older entries; a preview keeps the current stable."""
    merged = filter_existing(existing, fresh) + fresh
    merged.sort(key=lambda e: (version_key(e), e["platform"], e["url"]), reverse=True)
    return merged


def main():
    parser = argparse.ArgumentParser(description="Write and verify update.json for the ClashLite-web site.")
    parser.add_argument("--tag", help="Release tag, e.g. v0.4.1 or v0.5.0-beta.1")
    parser.add_argument("--dir", type=Path, help="Directory with the verified artifacts.")
    parser.add_argument("--sums", type=Path, help="SHA256SUMS.txt (defaults to the one in --dir).")
    parser.add_argument("--notes", type=Path, help="Extracted release notes for this version.")
    parser.add_argument("--merge", type=Path, help="Existing update.json to update in place of a fresh file.")
    parser.add_argument("--output", type=Path, help="Where to write update.json.")
    parser.add_argument(
        "--prune-dead",
        action="store_true",
        help="Check existing manifest download URLs and remove entries returning 404/410.",
    )
    parser.add_argument(
        "--verify-live",
        metavar="URL",
        help="Poll a published update.json URL until it matches --expected (or --output).",
    )
    parser.add_argument(
        "--expected",
        type=Path,
        help="Local update.json file to compare against --verify-live (defaults to --output).",
    )
    parser.add_argument("--verify-timeout", type=int, default=300, help="Seconds to wait for --verify-live.")
    parser.add_argument("--verify-interval", type=int, default=10, help="Seconds between --verify-live polls.")
    args = parser.parse_args()

    manifest = None
    if args.output is not None:
        if not args.tag or args.dir is None:
            parser.error("--output requires --tag and --dir")
        sums = read_sums(args.sums or args.dir / "SHA256SUMS.txt")
        fresh = entries(args.tag, args.dir, sums, read_notes(args.notes))
        existing = []
        if args.merge and args.merge.is_file():
            existing = json.loads(args.merge.read_text(encoding="utf-8"))
        kept = filter_existing(existing, fresh)
        if args.prune_dead and kept:
            desktop, removed = prune_dead([e for e in kept if e["platform"] != "android"])
            kept = desktop + [e for e in kept if e["platform"] == "android"]
            if removed:
                versions = sorted({e.get("version", "?") for e in removed})
                print(
                    f"Pruned {len(removed)} dead manifest entries "
                    f"(versions: {', '.join(versions)})."
                )
        manifest = merge(kept, fresh)
        args.output.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"Wrote {len(manifest)} entries for {args.tag} to {args.output}.")

    if args.verify_live:
        expected_path = args.expected or args.output
        if manifest is None:
            if expected_path is None or not expected_path.is_file():
                parser.error("--verify-live requires --expected or --output")
            manifest = json.loads(expected_path.read_text(encoding="utf-8"))
        verify_live_manifest(
            args.verify_live,
            manifest,
            tag=args.tag,
            timeout=args.verify_timeout,
            interval=args.verify_interval,
        )
        print(f"Verified live manifest at {args.verify_live}: {_manifest_summary(manifest)}.")

    if args.output is None and not args.verify_live:
        parser.error("Specify --output and/or --verify-live")


if __name__ == "__main__":
    main()
