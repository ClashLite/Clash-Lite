"""Publish only verified assets. Resume a reserved version without moving its tag."""
import json
import os
from pathlib import Path
import subprocess

from changelog import VERSION, is_preview, version_key
from release import git
from release_matrix import filenames


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True).strip()


def publish(ref, sha, tag, mode, resume):
    if mode not in ("draft", "publish") or not ref.startswith("refs/heads/"):
        raise ValueError("Manual branch publication required")
    version = tag.removeprefix("v")
    preview = is_preview(version)
    if not preview and ref != "refs/heads/main":
        raise ValueError("Stable releases require main")
    if git("rev-parse", "HEAD") != sha or (not resume and git("ls-remote", "origin", ref).split()[0] != sha):
        raise ValueError("Branch changed during build. Start a new run.")
    git("fetch", "origin", "--tags")
    versions = [t[1:] for t in git("tag", "-l", "v*").splitlines() if VERSION.fullmatch(t[1:])]
    # Stable patches on main advance independently from newer preview lines (e.g. 0.5.x while 0.6.0-alpha.x exists).
    line_versions = versions if preview else [v for v in versions if not is_preview(v)]
    latest = max(line_versions, key=version_key, default=None)
    if resume:
        if resume != tag or latest != version or git("rev-parse", f"{tag}^{{commit}}") != sha:
            raise ValueError("Invalid resume tag")
    elif version in versions or (latest and version_key(latest) >= version_key(version)):
        raise ValueError("Another release already reserved this version or a later one")

    # A tag alone is not a published release. Finish interrupted uploads before
    # letting the next run advance the changelog boundary.
    releases = json.loads(gh("release", "list", "--limit", "100", "--json", "tagName,isDraft"))
    states = {r["tagName"]: r["isDraft"] for r in releases}
    if tag in states and (not resume or not states[tag]):
        raise ValueError(f"Release already exists: {tag}")
    if latest and not resume:
        previous = "v" + latest
        if states.get(previous, True) and "Release-Ref: " in git("log", "-1", "--format=%B", previous):
            raise ValueError(f"Finish {previous} with resume before starting another release")

    if not resume:
        git("config", "user.name", "github-actions[bot]")
        git("config", "user.email", "41898282+github-actions[bot]@users.noreply.github.com")
        git("add", "--", "ChangeLog.md", "Cargo.toml", "Cargo.lock")
        git("commit", "-m", f"Release {tag}", "-m", f"Release-Ref: {ref}")
        git("tag", tag)
        git("push", "--atomic", "origin", f"HEAD:{ref}", f"refs/tags/{tag}")

    if tag not in states:
        gh("release", "create", tag, "--verify-tag", "--draft", "--title", f"Clash Lite {tag}",
           "--notes-file", "notes.md", *(["--prerelease"] if preview else []))
    files = [str(Path("artifacts") / name) for name in [*filenames(version), "SHA256SUMS.txt"]]
    gh("release", "upload", tag, *files, "--clobber")
    if mode == "publish":
        gh("release", "edit", tag, "--draft=false", "--notes-file", "notes.md",
           "--prerelease=true" if preview else "--prerelease=false",
           "--latest=false" if preview else "--latest=true")


if __name__ == "__main__":
    env = os.environ
    publish(env["GITHUB_REF"], env["SOURCE"], env["TAG"], env["MODE"], env["RESUME"])
