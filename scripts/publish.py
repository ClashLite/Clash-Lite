"""Publish only verified assets. Resume a reserved version without moving its tag."""
import json
import os
from pathlib import Path
import subprocess

from changelog import VERSION, is_preview, read_log, version_key
from release import git
from release_matrix import filenames
from site_notes import load_notes
from update_manifest import validate_release_notes
from verify_release import sha256_file, verify_checksums_file, verify_release


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True).strip()


def verified_assets(tag, directory):
    """Fail before reserving a tag if any runner output was lost or changed."""
    verify_release(directory, tag, root=Path.cwd(), check_release_notes=True)
    sums = directory / "SHA256SUMS.txt"
    digests = verify_checksums_file(sums, directory, expected=filenames(tag[1:]))
    # The CLI is also callable directly. Never rely on an earlier workflow step
    # for the final signer check before the tag becomes externally visible.
    import android_release
    android_release.verify(directory, tag[1:], int(os.environ.get("ANDROID_CODE", "0")))
    digests[sums.name] = sha256_file(sums)
    return {name: ((directory / name).stat().st_size, "sha256:" + digest)
            for name, digest in digests.items()}


def verify_notes_files(tag, mode, root=Path(".")):
    """Reject a stale template, bundle or merged website before committing a version or tag."""
    sections = read_log(root / "ChangeLog.md")
    body = (root / "notes.md").read_text(encoding="utf-8")
    validate_release_notes(tag, sections, body, json.loads((root / "update.json").read_bytes()))
    if mode == "publish":
        web = root / "clashlite-web"
        validate_release_notes(tag, sections, body, json.loads((web / "update.json").read_bytes()),
                               load_notes(web / "data/notes.json"))


def verify_draft(tag, expected):
    # Drafts are not visible to the public releases/tags endpoint.
    pages = json.loads(gh("api", "--paginate", "--slurp", "repos/{owner}/{repo}/releases?per_page=100"))
    drafts = [r for page in pages for r in page if r["tag_name"] == tag and r["draft"]]
    if len(drafts) != 1:
        raise ValueError("Expected exactly one draft before publication")
    assets = drafts[0]["assets"]
    actual = {a["name"]: (a["size"], a.get("digest")) for a in assets if a["state"] == "uploaded"}
    if len(assets) != len(actual) or expected != actual:
        raise ValueError("Draft assets differ from the verified release. Inspect the draft before resuming.")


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

    assets = verified_assets(tag, Path("artifacts"))
    verify_notes_files(tag, mode)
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
    verify_draft(tag, assets)
    if mode == "publish":
        gh("release", "edit", tag, "--draft=false", "--notes-file", "notes.md",
           "--prerelease=true" if preview else "--prerelease=false",
           "--latest=false" if preview else "--latest=true")


if __name__ == "__main__":
    env = os.environ
    publish(env["GITHUB_REF"], env["SOURCE"], env["TAG"], env["MODE"], env["RESUME"])
