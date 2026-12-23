"""Plan a manual release against all branches' tags, then prepare disposable checkouts."""
import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess

from changelog import VERSION, archive, changes, read_log, render, version_key
from release_matrix import matrix
from verify_release import cargo_version


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def next_version(current, bump, channel):
    key = version_key(current)
    core = list(key[:3])
    if bump == "continue":
        if key[3] == 3:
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
    if version_key(version) <= key:
        raise ValueError("Cannot move backwards to an earlier release channel")
    return version


def plan(ref, platform, mode, bump, channel, resume=""):
    if not ref.startswith("refs/heads/"):
        raise ValueError("Select a branch, not a tag")
    publishing = mode in ("draft", "publish")
    if publishing and platform != "all":
        raise ValueError("Every release requires all platforms")
    tags = [t[1:] for t in git("tag", "--list", "v*").splitlines() if VERSION.fullmatch(t[1:])]
    local = cargo_version(Path.cwd())
    latest = max([local, *tags], key=version_key)
    base = latest
    sections = read_log()
    source = git("rev-parse", "HEAD")
    if resume:
        resume_version = resume.removeprefix("v")
        resume_tags = tags if "-" in resume_version else [t for t in tags if "-" not in t]
        resume_latest = max([local, *resume_tags], key=version_key)
        if (not publishing or resume != f"v{resume_latest}" or local != resume_latest or resume_latest not in tags
                or git("log", "-1", "--format=%B", f"refs/tags/{resume}") != f"Release {resume}\n\nRelease-Ref: {ref}"):
            raise ValueError("Resume only the latest release commit on its original branch")
        source = git("rev-parse", f"refs/tags/{resume}^{{commit}}")
        git("merge-base", "--is-ancestor", source, "HEAD")
        base = resume_latest
        version = resume_latest
        items = sections[resume]
    else:
        # Allow main to keep cutting 0.5.x stable patches while a newer 0.6.0-alpha.x
        # preview line already exists on another branch.
        if channel == "stable" and bump != "continue":
            stable_tags = [t for t in tags if "-" not in t]
            base = max([local, *stable_tags], key=version_key)
        version = next_version(base, bump, channel)
        items = changes(sections, "-" not in version)
        if publishing and (not items or f"v{version}" in sections or version in tags):
            raise ValueError("Empty or duplicate release")
    if publishing and "-" not in version and ref != "refs/heads/main":
        raise ValueError("Stable releases require main")
    return {
        "version": version, "tag": f"v{version}", "previous": base, "source": source,
        "day": datetime.now(timezone.utc).date().isoformat(),
        "matrix": matrix(platform), "entries": len(items),
    }, render(items)


def prepare(version):
    version_key(version)
    old = cargo_version(Path.cwd())
    for filename in ("Cargo.toml", "Cargo.lock"):
        path = Path(filename)
        text = path.read_text(encoding="utf-8")
        pattern = r'(^name = "clashlite"\nversion = ")' + re.escape(old) + r'"'
        updated, count = re.subn(pattern, lambda m: m[1] + version + '"', text, flags=re.M)
        if count != 1:
            raise ValueError(f"Expected one clashlite {old} in {filename}")
        path.write_text(updated, encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=("plan", "prepare", "archive"))
    args = parser.parse_args()
    env = os.environ
    if args.command == "plan":
        data, notes = plan(env["GITHUB_REF"], env["PLATFORM"], env["MODE"],
                           env["BUMP"], env["CHANNEL"], env["RESUME"])
        with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            for key, value in data.items():
                print(f"{key}={json.dumps(value) if isinstance(value, dict) else value}", file=output)
        with open(env["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(f"### {env['MODE']} · {data['previous']} → {data['tag']}", file=summary)
            print(", ".join(t["name"] for t in data["matrix"]["include"]), file=summary)
            print(f"\n{data['entries']} 条更新\n\n{notes}", file=summary)
    else:
        prepare(env["VERSION"])
        if args.command == "archive" and not env["RESUME"]:
            archive("v" + env["VERSION"], env["DAY"])
