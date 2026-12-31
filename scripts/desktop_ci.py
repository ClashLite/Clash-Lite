"""Plan one desktop build and stage exactly the requested artifacts."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

import installer
import package
from release_matrix import FORMATS, matrix
from verify_release import sha256_file, verify_artifact_file


def stage(job, archive, out_dir, stem, version):
    """Keep intermediate portable payloads out of installer-only uploads."""
    formats = job["formats"]
    system = "darwin" if job["platform"] == "macos" else job["platform"]
    native = [fmt for fmt in formats if fmt != "zip"]
    if native:
        installer.build_installers(archive, out_dir, system=system, formats=",".join(native),
                                   version=version, arch_name=job["arch"], stem=stem)
    if "zip" in formats:
        shutil.copyfile(archive, out_dir / f"{stem}.zip")
    expected = [out_dir / (f"{stem}-setup.exe" if fmt == "exe" else f"{stem}.{fmt}") for fmt in formats]
    if not expected or set(out_dir.iterdir()) != set(expected):
        raise ValueError(f"Unexpected output for {job['name']}: expected {[p.name for p in expected]}")
    for path in expected:
        verify_artifact_file(path)
    return expected


def build(platform, arch, fmt, out_dir):
    jobs = matrix(platform, arch, fmt)["include"]
    if len(jobs) != 1 or jobs[0]["rust"] != package.RUST_TARGET or package.RUST_TARGET != package.HOST_TARGET:
        raise ValueError("Build one target on the matching native runner")
    job = jobs[0]
    out_dir = Path(out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=False)
    now = time.localtime()
    stamp = package.artifact_stem(now=now)
    version = package.artifact_version(now=now)
    if platform == "linux" and not package.is_official_release():
        # RPM and Debian reject the human-readable Dev timestamp.
        version = package.APP_VERSION.split("-")[0] + time.strftime("-dev.%Y%m%d%H%M", now)
    with tempfile.TemporaryDirectory(dir=out_dir.parent) as tmp:
        # The signed Mac bundle is also used by the isolated runtime tests.
        directory = package.TARGET if platform == "macos" else Path(tmp)
        payload = package.package(output_dir=directory)
        if platform == "macos" and os.environ.get("GITHUB_ENV"):
            digest = sha256_file(payload / "Contents/MacOS/concord")
            with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
                print(f"CLASHLITE_CONCORD_SHA256={digest}", file=env)
        paths = stage(job, payload, out_dir, stamp, version)
    if platform == "macos":
        subprocess.run(["hdiutil", "verify", paths[0]], check=True)
    lines = [f"### {job['name']}", "", "| File | Size | SHA-256 |", "| --- | ---: | --- |"]
    for path in paths:
        lines.append(f"| {path.name} | {path.stat().st_size / 1048576:.2f} MiB | {sha256_file(path)} |")
    print("\n".join(lines))
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as stream:
            print("\n".join(lines), file=stream)
    return paths


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["plan", "build"])
    parser.add_argument("--mode", choices=["check", "build", "full"], default="check")
    parser.add_argument("--platform", choices=[*FORMATS, "all"], required=True)
    parser.add_argument("--arch", choices=["x64", "arm64", "all", "default"], required=True)
    parser.add_argument("--format", required=True)
    parser.add_argument("--out", type=Path, default=Path("verified"))
    options = parser.parse_args()
    if options.command == "plan":
        jobs = matrix(options.platform, options.arch, options.format)
        print("matrix=" + json.dumps(jobs, separators=(",", ":")))
    else:
        build(options.platform, options.arch, options.format, options.out)
