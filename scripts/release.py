"""Plan a manual release against all branches' tags, then prepare disposable checkouts."""
import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess

from changelog import VERSION, archive, changes, is_preview, read_log, render_release, validate_notes, version_key
from release_matrix import ANDROID_ABIS, matrix
from verify_release import (
    check_workspace_versions,
    replace_section_version,
    workspace_package_names,
)


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def next_version(current, bump, channel, suffix=""):
    if suffix not in ("", "fix"):
        raise ValueError(f"Unsupported suffix: {suffix}")
    if channel not in ("rc", "stable"):
        raise ValueError("Only rc and stable releases are supported")
    if suffix == "fix" and channel != "stable":
        raise ValueError("The -fix suffix is only supported for stable releases")
    key = version_key(current)
    core = list(key[:3])
    if bump == "continue":
        # A -fix build continues the stable line itself; plain stable has no preview to continue.
        if key[3] == 4:
            raise ValueError("Already a fix release; bump patch for the next fix")
        if key[3] == 3 and suffix != "fix":
            raise ValueError("Continue requires an existing preview")
    else:
        index = ("major", "minor", "patch").index(bump)
        core[index] += 1
        core[index + 1:] = [0] * (2 - index)
    version = ".".join(map(str, core))
    rank = ("alpha", "beta", "rc", "stable").index(channel)
    if channel != "stable":
        number = key[4] + 1 if bump == "continue" and rank == key[3] else 1
        version += f"-{channel}.{number}"
    elif suffix == "fix":
        version += "-fix"
    if version_key(version) <= key:
        raise ValueError("Cannot move backwards to an earlier release channel")
    return version


def plan(ref, platform, mode, bump, channel, resume="", suffix=""):
    if not ref.startswith("refs/heads/"):
        raise ValueError("Select a branch, not a tag")
    if mode == "android" and (ref != "refs/heads/main" or not resume.startswith("v")
                              or not VERSION.fullmatch(resume[1:])):
        raise ValueError("Android backfill requires main and an existing release tag")
    publishing = mode in ("draft", "publish", "android")
    if publishing and platform != "all":
        raise ValueError("Every release requires all platforms")
    tags = [t[1:] for t in git("tag", "--list", "v*").splitlines() if VERSION.fullmatch(t[1:])]
    local = check_workspace_versions(Path.cwd())
    latest = max([local, *tags], key=version_key)
    base = latest
    sections = read_log()
    source = git("rev-parse", "HEAD")
    if resume:
        resume_version = resume.removeprefix("v")
        resume_tags = tags if is_preview(resume_version) else [t for t in tags if not is_preview(t)]
        resume_latest = max([local, *resume_tags], key=version_key)
        if (not publishing or resume != f"v{resume_latest}" or local != resume_latest or resume_latest not in tags
                or git("log", "-1", "--format=%B", f"refs/tags/{resume}") != f"Release {resume}\n\nRelease-Ref: {ref}"):
            raise ValueError("Resume only the latest release commit on its original branch")
        source = git("rev-parse", f"refs/tags/{resume}^{{commit}}")
        git("merge-base", "--is-ancestor", source, "HEAD")
        base = resume_latest
        version = resume_latest
        items = sections[resume]
        if mode != "android":
            validate_notes(items, sections, version)
    else:
        # Allow main to keep cutting stable patches while a newer rc preview
        # line already exists on another branch. A -fix release likewise
        # continues the latest stable line instead of promoting a newer preview.
        if channel == "stable" and (bump != "continue" or suffix == "fix"):
            stable_tags = [t for t in tags if not is_preview(t)]
            base = max([local, *stable_tags], key=version_key)
        version = next_version(base, bump, channel, suffix)
        items = changes(sections, not is_preview(version), version)
        if publishing and (not items or f"v{version}" in sections or version in tags):
            raise ValueError("Empty or duplicate release")
    if publishing and not is_preview(version) and ref != "refs/heads/main":
        raise ValueError("Stable releases require main")
    return {
        "version": version, "tag": f"v{version}", "previous": base, "source": source,
        "day": datetime.now(timezone.utc).date().isoformat(),
        "matrix": matrix(platform), "entries": len(items),
    }, render_release(items)


def prepare(version):
    version_key(version)
    root = Path.cwd()
    old = check_workspace_versions(root)
    names = workspace_package_names(root)

    cargo_path = root / "Cargo.toml"
    cargo_text = cargo_path.read_text(encoding="utf-8")
    cargo_path.write_text(
        replace_section_version(cargo_text, "workspace.package", old, version),
        encoding="utf-8",
    )

    lock_path = root / "Cargo.lock"
    lock_text = lock_path.read_text(encoding="utf-8")
    for name in names:
        pattern = r'(^name = "' + re.escape(name) + r'"\nversion = ")' + re.escape(old) + r'"'
        lock_text, count = re.subn(pattern, lambda m: m[1] + version + '"', lock_text, flags=re.M)
        if count != 1:
            raise ValueError(f"Expected one {name} {old} in Cargo.lock")
    lock_path.write_text(lock_text, encoding="utf-8")
    check_workspace_versions(root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=("plan", "prepare", "archive"))
    args = parser.parse_args()
    env = os.environ
    if args.command == "plan":
        data, notes = plan(env["GITHUB_REF"], env["PLATFORM"], env["MODE"],
                           env["BUMP"], env["CHANNEL"], env["RESUME"],
                           "" if env.get("SUFFIX") == "none" else env.get("SUFFIX", ""))
        with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            for key, value in data.items():
                print(f"{key}={json.dumps(value) if isinstance(value, dict) else value}", file=output)
        with open(env["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(f"### {env['MODE']} · {data['previous']} → {data['tag']}", file=summary)
            if env["MODE"] != "android":
                print(", ".join(t["name"] for t in data["matrix"]["include"]), file=summary)
            else:
                print(f"仅补打原标签提交 {data['source']}，不修改标签和发布页。", file=summary)
            if env["MODE"] in {"draft", "publish", "android"} or (env["MODE"] == "preview" and env["PLATFORM"] == "all"):
                print("\nAndroid · " + ", ".join(ANDROID_ABIS) + " · 正式签名", file=summary)
            elif env["MODE"] == "build" and env.get("INCLUDE_ANDROID") == "true":
                print("\nAndroid · arm64-v8a · Dev", file=summary)
            print(f"\n{data['entries']} 条更新\n\n{notes}", file=summary)
    else:
        prepare(env["VERSION"])
        if args.command == "archive" and not env["RESUME"]:
            archive("v" + env["VERSION"], env["DAY"])
