"""Build unsigned candidates, sign in isolation and verify Android release identity."""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

import android
import android_ci
import android_compose as compose
from changelog import VERSION
from verify_release import cargo_version

# The public signer fingerprint of 0.1.2. Never trust a release input to change it.
CERT = "fbe9e1e7cff1f091ae1a73a02f5ec15facdfbd474040c6ddda58de7e64502ac1"
REPO = "ClashLite/Clash-Lite"
BASE_CODE = 8  # 0.6.2, the Android 9 handoff
MAX_CODE = 2_100_000_000
MOBILE = "libconcord_mobile.so"
SECRETS = ("CLASHLITE_KEYSTORE_BASE64", "CLASHLITE_KEYSTORE_PASSWORD", "CLASHLITE_KEY_ALIAS")


def filename(version, abi):
    if not VERSION.fullmatch(version) or abi not in android.ABI_TARGETS:
        raise ValueError("Unexpected release version or ABI")
    return f"ClashLite-{version}-android-{abi}.apk"


def tool(name):
    sdk, _ = android.resolve_sdk_and_ndk()
    return android.find_build_tool(sdk, name)


def check_signer(path):
    text = subprocess.check_output([tool("apksigner"), "verify", "--verbose", "--print-certs", path],
                                   text=True, encoding="utf8", errors="replace")
    # Build Tools 35/36 report "Signer #1", 37 can say "V3.0 Signer:".
    counts = re.findall(r"^Number of signers: (\d+)$", text, re.M)
    digests = re.findall(r"^.*certificate sha-256 digest: (\S+)$", text.lower(), re.M)
    if counts != ["1"] or digests != [CERT]:
        raise ValueError("Expected the single Android 0.1.2 signer")


def identity(path, version, abi, code=None):
    info = subprocess.check_output([tool("aapt"), "dump", "badging", path],
                                   text=True, encoding="utf8", errors="replace")
    match = re.search(r"^package: name='app\.clashlite' versionCode='(\d+)'", info, re.M)
    if not match:
        raise ValueError("Expected a production app.clashlite APK")
    actual = int(match[1])
    compose.check_manifest(info, abi, android.MIN_API, version, actual, minified=True)
    if actual < BASE_CODE or actual > MAX_CODE or (code is not None and actual != code):
        raise ValueError("Unexpected Android versionCode")
    return actual


def baselines(releases):
    """Pick the latest published mobile APK on each channel, ignoring drafts."""
    selected = {}
    for release in sorted(releases, key=lambda r: r.get("published_at") or "", reverse=True):
        tag = release["tag_name"]
        channel = release["prerelease"]
        if release["draft"] or channel in selected or not tag.startswith("v") or not VERSION.fullmatch(tag[1:]):
            continue
        assets = [a for a in release["assets"] if a["name"].endswith(".apk")]
        if not assets:
            continue
        name = filename(tag[1:], compose.ABI)
        matches = [a for a in assets if a["name"] == name]
        if len(matches) != 1 or not 0 < matches[0]["size"] <= 256 * 1024 * 1024:
            raise ValueError(f"Cannot establish signed Android baseline at {tag}")
        selected[channel] = tag, matches[0]
    if False not in selected:
        raise ValueError("Missing stable Android baseline")
    return list(selected.values())


def next_code():
    pages = json.loads(subprocess.check_output(
        ["gh", "api", "--paginate", "--slurp", f"repos/{REPO}/releases?per_page=100"]))
    current = BASE_CODE
    with tempfile.TemporaryDirectory() as tmp:
        for tag, asset in baselines([release for page in pages for release in page]):
            path = Path(tmp) / asset["name"]
            subprocess.run(["gh", "release", "download", tag, "-R", REPO, "-p", path.name, "-D", tmp],
                           check=True)
            if path.stat().st_size != asset["size"] or (
                asset.get("digest") and asset["digest"] != "sha256:" + android.sha256_file(path)
            ):
                raise ValueError(f"Baseline download mismatch for {tag}")
            check_signer(path)
            current = max(current, identity(path, tag[1:], compose.ABI))
    if current >= MAX_CODE:
        raise ValueError("Android versionCode exhausted")
    return current + 1


def fingerprint(apk, abi):
    """Signatures may change the APK container, never its installed contents."""
    with zipfile.ZipFile(apk) as bundle:
        names = bundle.namelist()
        if len(names) != len(set(names)) or any(n.startswith(("/", "\\")) or ".." in n.split("/") for n in names):
            raise ValueError("Duplicate or unsafe APK entry")
        libs = {n for n in names if n.startswith("lib/") and n.endswith(".so")}
        required = {f"lib/{abi}/{lib}" for lib in compose.RUNTIME}
        if not required <= libs <= required | {f"lib/{abi}/libandroidx.graphics.path.so"}:
            raise ValueError("Unexpected ABI or runtime library")
        compose.check_profiles(bundle)
        compose.check_payload(bundle, android.MIN_API)
        hashes = {}
        for name in sorted(names):
            with bundle.open(name) as entry:
                hashes[name] = hashlib.file_digest(entry, "sha256").hexdigest()
        return hashes[f"lib/{abi}/{MOBILE}"], hashlib.sha256(json.dumps(hashes).encode()).hexdigest()


def metadata(version, code, source, abi):
    if not BASE_CODE < code <= MAX_CODE or not re.fullmatch("[0-9a-f]{40}", source):
        raise ValueError("Expected a newer Android versionCode and full source commit")
    return {"version": version, "code": code, "source": source, "abi": abi, "name": filename(version, abi)}


def candidate(version, code, source, abi, core, out, *, offline=False):
    info = metadata(version, code, source, abi)
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    if head != source or cargo_version() != version:
        raise ValueError("Release checkout or workspace version changed")
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as tmp:
        dev = android_ci.build_dev(abi, "dev", core, Path(tmp) / "dev", offline=offline)
        measured, _ = fingerprint(dev, abi)
    if measured != android.sha256_file(core):
        raise ValueError("Concord differs from the measured Dev package")
    android_ci.gradle(abi, core, f"-PclashLiteUpgradeCode={code}", f"-PclashLiteSharedDigest={measured}",
                      ":app:assembleRelease", offline=offline)
    build = android_ci.BUILD / "migration" / abi
    path = out / ("unsigned-" + info["name"])
    subprocess.run([tool("zipalign"), "-P", "16", "4",
                    build / "outputs/apk/release/app-release-unsigned.apk", path], check=True)
    compose.verify_packaged(build / "generated/engine", path, abi, version=version, upgrade_code=code,
                            minified=True)
    runtime, payload = fingerprint(path, abi)
    if runtime != measured:
        raise ValueError("Release discarded the measured Concord library")
    info.update(sha256=android.sha256_file(path), core=runtime, payload=payload)
    (out / "candidate.json").write_text(json.dumps(info, sort_keys=True) + "\n", encoding="utf8")


def verify_file(path, version, code, abi):
    check_signer(path)
    identity(path, version, abi, code)
    subprocess.run([tool("zipalign"), "-c", "-P", "16", "4", path], check=True)
    return fingerprint(path, abi)


def signing_inputs(directory, version, code, source):
    expects = {f"unsigned-android-{abi}" for abi in android.ABI_TARGETS}
    if {p.name for p in directory.iterdir()} != expects:
        raise ValueError("Missing or unexpected unsigned Android jobs")
    inputs = []
    for abi in android.ABI_TARGETS:
        folder = directory / f"unsigned-android-{abi}"
        meta = metadata(version, code, source, abi)
        path = folder / ("unsigned-" + meta["name"])
        record = folder / "candidate.json"
        if set(folder.iterdir()) != {path, record} or any(p.is_symlink() for p in [folder, path, record]):
            raise ValueError("Expected one unsigned APK and build record")
        identity(path, version, abi, code)
        core, payload = fingerprint(path, abi)
        meta.update(sha256=android.sha256_file(path), core=core, payload=payload)
        if json.loads(record.read_text(encoding="utf8")) != meta:
            raise ValueError(f"Unsigned APK does not match the {abi} build record")
        inputs.append((path, meta))
    return inputs


def sign(directory, out, version, code, source):
    # Read these only in the protected job. Neither Gradle nor Cargo gets a key.
    encoded, password, alias = (os.environ.pop(name, "") for name in SECRETS)
    if not encoded or not password or not alias:
        raise ValueError("Android signing secrets are missing")
    inputs = signing_inputs(directory, version, code, source)
    if out.exists() or out.is_symlink():
        raise FileExistsError(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    # Keep partial signatures private. Only a complete, verified set becomes an artifact.
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        pending = Path(tmp) / "signed"
        pending.mkdir()
        key = Path(tmp) / "signing.p12"
        key.write_bytes(base64.b64decode(encoded.strip(), validate=True))
        key.chmod(0o600)
        for unsigned, info in inputs:
            path = pending / info["name"]
            # The minimum supported API is 28. A v1 signature would add JAR
            # entries, so keep signatures outside the measured ZIP payload.
            process = subprocess.run(
                [tool("apksigner"), "sign", "--ks", key, "--ks-key-alias", alias,
                 "--ks-pass", "env:CLASHLITE_SIGN_PASS", "--key-pass", "env:CLASHLITE_SIGN_PASS",
                 "--v1-signing-enabled", "false", "--v2-signing-enabled", "true",
                 "--v3-signing-enabled", "true", "--v4-signing-enabled", "false",
                 "--out", path, unsigned],
                env={**os.environ, "CLASHLITE_SIGN_PASS": password}, capture_output=True)
            if process.returncode:
                raise ValueError("Android signing failed; check the protected keystore settings")
            if verify_file(path, version, code, info["abi"]) != (info["core"], info["payload"]):
                raise ValueError(f"APK contents changed during signing: {path.name}")
            print(f"Verified {path.name} · {android.sha256_file(path)}")
        if set(pending.iterdir()) != {pending / info["name"] for _, info in inputs}:
            raise ValueError("Unexpected signing output")
        pending.rename(out)


def verify(directory, version, code):
    if not BASE_CODE < code <= MAX_CODE:
        raise ValueError("Android versionCode must advance")
    expected = {filename(version, abi) for abi in android.ABI_TARGETS}
    if {p.name for p in directory.iterdir() if p.name.lower().endswith(".apk")} != expected:
        raise ValueError("Expected one release APK per Android ABI")
    with tempfile.TemporaryDirectory() as tmp:
        for abi in android.ABI_TARGETS:
            path = directory / filename(version, abi)
            verify_file(path, version, code, abi)
            android_ci.audit(path, Path(tmp) / f"{abi}.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("baseline")
    build = commands.add_parser("build")
    build.add_argument("--abi", choices=android.ABI_TARGETS, required=True)
    build.add_argument("--core", type=Path, required=True)
    build.add_argument("--out", type=Path, required=True)
    build.add_argument("--offline", action="store_true")
    signer = commands.add_parser("sign")
    signer.add_argument("--dir", type=Path, required=True)
    signer.add_argument("--out", type=Path, required=True)
    commands.add_parser("verify").add_argument("--dir", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "baseline":
        print(f"code={next_code()}")
        return
    version, code = os.environ["VERSION"], int(os.environ["ANDROID_CODE"])
    if args.command == "build":
        candidate(version, code, os.environ["SOURCE"], args.abi, args.core, args.out, offline=args.offline)
    elif args.command == "sign":
        sign(args.dir, args.out, version, code, os.environ["SOURCE"])
    else:
        verify(args.dir, version, code)


if __name__ == "__main__":
    main()
