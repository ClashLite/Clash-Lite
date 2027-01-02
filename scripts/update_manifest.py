"""Write the website update manifest from verified release artifacts (Python 3.9+).

The app reads update.json from ClashLite-web before asking the GitHub API.
It accepts an entry only when the URL is the exact release file it would
download and the SHA-256 and size are present, so this script copies both
from SHA256SUMS.txt and the files on disk instead of trusting hand edits.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit
from urllib.request import Request, urlopen

from changelog import VERSION, heading_and_text, is_preview, platform_notes, render_release, validate_notes
from release_matrix import ANDROID_ABIS, FORMATS, TARGETS, filenames, suffix
from verify_release import verify_checksums_file

REPOSITORY = "https://github.com/ClashLite/Clash-Lite"
# The published 0.1.x clients only recognize this repository and file name.
HANDOFF_TAG = "v0.6.2"
HANDOFF_URL = ("https://github.com/ClashLite/ClashLite-Android/releases/download/"
               f"{HANDOFF_TAG}/ClashLite-{HANDOFF_TAG[1:]}-android-arm64-v8a.apk")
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
    return extract_notes(Path(path).read_text(encoding="utf-8"))


def extract_notes(body):
    lines = []
    for line in body.splitlines():
        line = line.strip()
        if heading_and_text(line)[0]:
            lines.append(line)
        elif line and not line.startswith(("#", "|", "<!--")):
            lines.append(line)
    return "\n".join(lines)


def release_channels(version):
    return ["beta"] if is_preview(version) else ["stable", "beta"]


def android_url(tag, abi):
    if not tag.startswith("v") or not VERSION.fullmatch(tag[1:]) or abi not in ANDROID_ABIS:
        raise ValueError("Invalid Android release tag or ABI")
    return f"{REPOSITORY}/releases/download/{tag}/ClashLite-{tag[1:]}-android-{abi}.apk"


def android_entry(tag, abi, size, digest, notes=""):
    if (not isinstance(size, int) or not 4 <= size <= 256 * 1024 * 1024
            or not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest)):
        raise ValueError("Invalid Android size or SHA-256")
    version = tag[1:]
    return dict(platform="android", version=version, url=android_url(tag, abi),
                sha256=digest, size=size, abis=[abi], channels=["*"],
                version_channel=release_channels(version), notes=platform_notes(notes, "android"))


def is_main_arm64(row):
    if row.get("platform") != "android" or row.get("abis") != ["arm64-v8a"]:
        return False
    expected = android_entry("v" + row["version"], "arm64-v8a", row.get("size"), row.get("sha256"))
    return all(row.get(key) == value for key, value in expected.items() if key != "notes")


def validate_handoff(row):
    """Only the last 0.1.x-compatible release may be advertised on the old host."""
    expected = android_entry(HANDOFF_TAG, "arm64-v8a", row.get("size"), row.get("sha256"))
    expected["url"] = HANDOFF_URL
    if expected["size"] > 128 * 1024 * 1024 or any(
        row.get(k) != v for k, v in expected.items() if k != "notes"
    ):
        raise ValueError("Invalid legacy Android handoff entry")


def _legacy_badging(apk):
    # Keep Android build tools out of the desktop and normal manifest paths.
    from android import DEFAULT_SDK, find_build_tool

    sdk = Path(os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT") or DEFAULT_SDK)
    return subprocess.check_output([find_build_tool(sdk, "aapt"), "dump", "badging", apk],
                                   encoding="utf-8", errors="replace")


def check_legacy_minimum(apk, *, android9_handoff=False):
    """Only the explicitly requested dual 0.6.2 release can retire Android 8."""
    lines = [line.strip() for line in _legacy_badging(apk).splitlines()]
    minimum = [line for line in lines if line.startswith("sdkVersion:")]
    if android9_handoff:
        identity = "package: name='app.clashlite' versionCode='8' versionName='0.6.2'"
        if (minimum != ["sdkVersion:'28'"] or not lines[0].startswith(identity)
                or "application-debuggable" in lines
                or [line for line in lines if line.startswith("native-code:")] != ["native-code: 'arm64-v8a'"]):
            raise ValueError("Expected the ARM64 app.clashlite 0.6.2 release for API 28")
    elif minimum != ["sdkVersion:'26'"]:
        raise ValueError("Refusing legacy Android update: 0.1.x requires an API 26 migration APK")


def _apk_digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(block)
    return sha.hexdigest()


def android_entries(tag, directory, sums, notes="", legacy_apk=None, *, handoff_only=False):
    """Only verified release artifacts belong here. Signing is a separate preflight."""
    if not tag.startswith("v") or not VERSION.fullmatch(tag[1:]):
        raise ValueError("Invalid Android release tag")
    if handoff_only and legacy_apk is None:
        raise ValueError("The handoff requires the legacy release download")
    if legacy_apk is not None and tag != HANDOFF_TAG:
        raise ValueError(f"The legacy download is only valid for {HANDOFF_TAG}")
    rows = []
    for abi in ANDROID_ABIS:
        name = f"ClashLite-{tag[1:]}-android-{abi}.apk"
        path = Path(directory) / name
        if not path.is_file() and name not in sums:
            continue
        if handoff_only and abi != "arm64-v8a":
            raise ValueError("Only ARM64 is published for the Android handoff")
        size = path.stat().st_size
        row = android_entry(tag, abi, size, sums.get(name, ""), notes)
        if _apk_digest(path) != row["sha256"]:
            raise ValueError(f"SHA-256 mismatch for {name}")
        if legacy_apk is None:
            # Read the verified APK, not a version inferred from the release tag.
            from android_release import identity
            row["version_code"] = identity(path, tag[1:], abi)
        if not handoff_only:
            rows.append(row)
        if legacy_apk is not None and abi == "arm64-v8a":
            old = Path(legacy_apk)
            if (old.name != name or old.samefile(path) or old.stat().st_size != size
                    or size > 128 * 1024 * 1024 or _apk_digest(old) != row["sha256"]):
                raise ValueError("Expected a separate, identical ARM64 APK from the legacy release")
            rows.append(dict(row, url=HANDOFF_URL))
    if not any(row["abis"] == ["arm64-v8a"] for row in rows):
        raise ValueError("Missing the signed Android ARM64 package")
    return rows


def entries(tag, directory, sums, notes=""):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", tag):
        raise ValueError(f"Release tag must look like v1.2.3: {tag!r}")
    version = tag[1:]
    channels = release_channels(version)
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
                "notes": platform_notes(notes, target["platform"]),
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


def validate_unified(items, tag):
    """The website must describe every updatable package of this four-platform release exactly once."""
    if not tag or not tag.startswith("v") or not VERSION.fullmatch(tag[1:]):
        raise ValueError("Unified verification needs a release tag")
    version = tag[1:]
    validate_platforms(items, tag=tag)
    expected = {}
    for target in TARGETS:
        for fmt in FORMATS[target["platform"]]:
            if fmt in UPDATABLE:
                url = f"{REPOSITORY}/releases/download/{tag}/ClashLite-{version}-{suffix(target, fmt)}"
                expected[url] = target["platform"], ABIS[target["arch"]], PACKAGE_KIND.get(fmt, ["*"])
    for abi in ANDROID_ABIS:
        expected[android_url(tag, abi)] = "android", [abi], ["*"]
    for entry in items:
        if entry.get("version") != version:
            continue
        if entry.get("platform") == "android" and "version_code" in entry:
            code = entry["version_code"]
            if type(code) is not int or not 1 <= code <= 2_100_000_000:
                raise ValueError(f"Invalid Android versionCode for {tag}")
        fields = entry.get("platform"), entry.get("abis"), entry.get("channels")
        if (expected.pop(entry.get("url"), None) != fields or not isinstance(entry.get("size"), int)
                or entry["size"] <= 0 or not re.fullmatch(r"[a-f0-9]{64}", entry.get("sha256", ""))
                or entry.get("version_channel") != release_channels(version)):
            raise ValueError(f"Unexpected or duplicate update entry for {tag}")
    if expected:
        raise ValueError(f"Missing {len(expected)} update entries for {tag}")


def validate_release_notes(tag, sections, body, manifest, site=None):
    """Compare all delivery paths to the archived entries, including each ABI and package format."""
    validate_unified(manifest, tag)
    if tag not in sections or not sections[tag]:
        raise ValueError(f"Missing archived release notes for {tag}")
    expected = validate_notes(sections[tag], sections, tag[1:])
    rendered = render_release(sections[tag])
    # These delimiters also keep download tables and installation instructions out of the app.
    lines = (body or "").splitlines()
    start, end = "## 本版更新", "## 安装与升级"
    if (lines.count(start) != 1 or lines.count(end) != 1 or
            "\n".join(lines[lines.index(start) + 1:lines.index(end)]).strip() != rendered):
        raise ValueError(f"GitHub release notes differ from ChangeLog.md for {tag}")
    for row in manifest:
        if row["version"] == tag[1:] and row.get("notes") != expected[row["platform"]]:
            raise ValueError(f"{row['platform']}: incorrect update.json notes for {row['url']}")
    if site is not None:
        if is_preview(tag[1:]):
            if tag in site:
                raise ValueError(f"Preview {tag} must not appear in stable data/notes.json")
        elif site.get(tag) != extract_notes(rendered):
            raise ValueError(f"Website data/notes.json differs from ChangeLog.md for {tag}")


def verify_live_manifest(
    url,
    expected,
    *,
    tag=None,
    android=False,
    unified=False,
    handoff_only=False,
    timeout=300,
    interval=10,
    fetcher=fetch_json,
    sleep=time.sleep,
    clock=time.monotonic,
):
    """Poll the published manifest URL until it matches the expected manifest."""
    if unified:
        validate_unified(expected, tag)
    elif handoff_only:
        mobile = [e for e in expected if e.get("platform") == "android"]
        if not android or tag != HANDOFF_TAG or len(mobile) != 1:
            raise ValueError("Expected exactly one legacy Android handoff")
        validate_handoff(mobile[0])
    elif tag and android:
        # Desktop and Android versions may advance independently after the handoff.
        if not any(row.get("version") == tag[1:] and is_main_arm64(row) for row in expected):
            raise ValueError("Missing main-repository Android ARM64 entry")
    elif tag:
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
        # Keep the one-time fallback for old clients across subsequent Android releases.
        if mobile and entry["url"] == HANDOFF_URL:
            if entry["version"] == fresh[0]["version"] and not any(
                e["abis"] == ["arm64-v8a"] and e["sha256"] == entry["sha256"]
                and e["size"] == entry["size"] for e in fresh
            ):
                raise ValueError("The published Android handoff cannot change in place")
            if not any(e["url"] == HANDOFF_URL for e in fresh):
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
    # Keep the main download first for readers that only use the first matching ABI.
    def order(e):
        return version_key(e), e["platform"], e["url"] != HANDOFF_URL, e["url"]

    if fresh[0]["platform"] == "android":
        desktop = [e for e in merged if e["platform"] != "android"]
        return desktop + sorted((e for e in merged if e["platform"] == "android"), key=order, reverse=True)
    return sorted(merged, key=order, reverse=True)


def main():
    parser = argparse.ArgumentParser(description="Write and verify update.json for the ClashLite-web site.")
    scope = parser.add_mutually_exclusive_group()
    scope.add_argument("--android", action="store_true", help="Generate Android entries instead of desktop entries.")
    scope.add_argument("--unified", action="store_true", help="Require all desktop and Android packages.")
    parser.add_argument("--legacy-apk", type=Path, help="Also verify the old repository's final ARM64 download.")
    parser.add_argument("--android9-handoff", action="store_true",
                        help="Allow the dual-host API 28 release of 0.6.2. Android 8 cannot install it.")
    parser.add_argument("--handoff-only", action="store_true",
                        help="Advertise only the verified legacy ARM64 download for the one-time migration.")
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
    if args.android9_handoff and (not args.android or args.tag != HANDOFF_TAG or args.handoff_only
                                  or not args.legacy_apk or not args.merge or args.prune_dead):
        parser.error("--android9-handoff requires both verified v0.6.2 Android downloads and --merge")
    if args.handoff_only:
        if not args.android or args.tag != HANDOFF_TAG or args.prune_dead:
            parser.error(f"--handoff-only requires --android --tag {HANDOFF_TAG} without --prune-dead")
        if args.output and not (args.legacy_apk and args.merge):
            parser.error("--handoff-only generation requires --legacy-apk and --merge")
    if args.legacy_apk is not None and not (args.android and args.output):
        parser.error("--legacy-apk requires --android and --output")
    if (args.android or args.unified) and args.merge and not args.merge.is_file():
        parser.error("Refusing to replace a missing website manifest")

    manifest = None
    if args.output is not None:
        if not args.tag or args.dir is None:
            parser.error("--output requires --tag and --dir")
        sums_path = args.sums or args.dir / "SHA256SUMS.txt"
        sums = (verify_checksums_file(sums_path, args.dir, expected=filenames(args.tag[1:]))
                if args.unified else read_sums(sums_path))
        if args.android:
            fresh = android_entries(args.tag, args.dir, sums, read_notes(args.notes), args.legacy_apk,
                                    handoff_only=args.handoff_only)
        else:
            fresh = entries(args.tag, args.dir, sums, read_notes(args.notes))
        existing = []
        if args.merge and args.merge.is_file():
            existing = json.loads(args.merge.read_text(encoding="utf-8"))
        if args.handoff_only or args.android9_handoff:
            if not REQUIRED_PLATFORMS.issubset({row["platform"] for row in existing}):
                parser.error("The handoff requires the current desktop manifest")
            for row in existing:
                if row["platform"] != "android" or row["url"] == HANDOFF_URL:
                    continue
                if args.android9_handoff and any(
                    all(row.get(k) == candidate[k] for k in ("url", "size", "sha256", "version", "abis"))
                    for candidate in fresh
                ):
                    continue
                if version_key(row) >= version_key(fresh[0]):
                    parser.error("Refusing to replace a current or newer Android release")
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
        # The legacy handoff must not reorder or modify any existing desktop records.
        manifest = kept + fresh if args.handoff_only else merge(kept, fresh)
        if args.unified:
            mobile = android_entries(args.tag, args.dir, sums, read_notes(args.notes))
            manifest = merge(manifest, mobile)
            validate_unified(manifest, args.tag)
        if args.legacy_apk:
            check_legacy_minimum(args.legacy_apk, android9_handoff=args.android9_handoff)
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
            android=args.android,
            unified=args.unified,
            handoff_only=args.handoff_only,
            timeout=args.verify_timeout,
            interval=args.verify_interval,
        )
        print(f"Verified live manifest at {args.verify_live}: {_manifest_summary(manifest)}.")

    if args.output is None and not args.verify_live:
        parser.error("Specify --output and/or --verify-live")


if __name__ == "__main__":
    main()
