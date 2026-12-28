"""Read the branch-local release history. Only the release job archives entries."""
import argparse
from datetime import date
from pathlib import Path
import re
import subprocess

VERSION = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(alpha|beta|rc)\.([1-9]\d*)|-(fix))?")
ENTRY = re.compile(r"(?:-|\d+\.) \*\*(撤销·)?([^*]+)\*\*：(\S.*)")
COMMIT_TYPE = re.compile(r"^([a-z]+)(?:\([^)]*\))?: ")
LOG = Path("ChangeLog.md")
# Keep Unreleased entries compatible with in-app update dialog (title <= 24) and updater (line <= 512).
MAX_TITLE_LEN = 24
MAX_LINE_LEN = 512
WARN_DESC_LEN = 180
WARN_SEMICOLONS = 2
RUNTIME_PREFIXES = ("src/", "assets/", "locales/", "icons/")
RUNTIME_FILES = frozenset(
    {
        "scripts/package.py",
        "scripts/installer.py",
        "scripts/windows.iss",
        "scripts/ChineseSimplified.isl",
    }
)
EXEMPT_COMMIT_TYPES = frozenset({"ci", "test", "docs", "style", "chore", "build", "release"})


def is_preview(version):
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError(f"Invalid release version: {version}")
    return match.group(4) is not None


def version_key(version):
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError(f"Invalid release version: {version}")
    major, minor, patch, channel, number, fix = match.groups()
    rank = ("alpha", "beta", "rc", None, "fix").index("fix" if fix else channel)
    return (int(major), int(minor), int(patch), rank, int(number or 0))


def read_log(path=LOG):
    sections = {}
    for section in re.split(r"^## ", path.read_text(encoding="utf-8"), flags=re.M)[1:]:
        heading, _, body = section.partition("\n")
        if heading == "Unreleased":
            if sections:
                raise ValueError("Unreleased must be first")
            key = heading
        else:
            key, day = heading.split(" - ")
            date.fromisoformat(day)
            if not key.startswith("v"):
                raise ValueError(heading)
            version_key(key[1:])
        if key in sections:
            raise ValueError(f"Duplicate heading: {key}")
        items = {}
        for line in body.splitlines():
            if not line.strip():
                continue
            match = ENTRY.fullmatch(line)
            if not match or not match[2].strip() or match[2] in items:
                raise ValueError(f"Invalid or duplicate entry in {heading}: {line}")
            removed = bool(match[1])
            title, description = match[2], match[3]
            if key == "Unreleased":
                if len(title) > MAX_TITLE_LEN:
                    raise ValueError(f"Title exceeds {MAX_TITLE_LEN} chars in {heading}: {title}")
                rendered_len = len(f"99. {'撤销·' if removed else ''}{title}：{description}")
                if rendered_len > MAX_LINE_LEN:
                    raise ValueError(f"Entry exceeds {MAX_LINE_LEN} chars in {heading}: {title}")
            items[title] = (removed, description)
        if not items and key != "Unreleased":
            raise ValueError(f"Empty release: {key}")
        sections[key] = items
    if "Unreleased" not in sections:
        raise ValueError("Missing ## Unreleased")
    return sections


def changes(sections, stable):
    if not stable:
        return sections["Unreleased"]
    # Only history present in this checkout counts, even when other branches own newer tags.
    result = {}
    for tag in sorted(set(sections) - {"Unreleased"}, key=lambda t: version_key(t[1:])):
        if not is_preview(tag[1:]):
            result.clear()
        else:
            result.update(sections[tag])
    result.update(sections["Unreleased"])
    return {title: entry for title, entry in result.items() if not entry[0]}


def render(items):
    return "\n".join(
        f"{i}. **{'撤销·' if removed else ''}{title}**：{description}"
        for i, (title, (removed, description)) in enumerate(items.items(), 1)
    )


def archive(tag, day, path=LOG):
    sections = read_log(path)
    version_key(tag.removeprefix("v"))
    date.fromisoformat(day)
    items = changes(sections, not is_preview(tag.removeprefix("v")))
    if not tag.startswith("v") or tag in sections or not items:
        raise ValueError(f"Invalid, duplicate or empty release: {tag}")
    original = path.read_text(encoding="utf-8")
    header, _, rest = original.partition("## Unreleased\n")
    history = re.search(r"^## v", rest, re.M)
    tail = "\n" + rest[history.start():] if history else ""
    path.write_text(f"{header}## Unreleased\n\n## {tag} - {day}\n\n{render(items)}\n{tail}", encoding="utf-8")


def latest_archived_tag(sections):
    tags = set(sections) - {"Unreleased"}
    if not tags:
        return None
    return max(tags, key=lambda t: version_key(t[1:]))


def unreleased_warnings(sections):
    warnings = []
    for title, (_, description) in sections["Unreleased"].items():
        if len(description) > WARN_DESC_LEN:
            warnings.append(
                f"Entry '{title}' is {len(description)} chars (>{WARN_DESC_LEN}); "
                "split multiple changes into separate entries instead of summarizing"
            )
        elif description.count("；") >= WARN_SEMICOLONS:
            warnings.append(
                f"Entry '{title}' contains {description.count('；')} semicolons; "
                "split independent changes into separate entries instead of summarizing"
            )
    return warnings


def _is_test_path(path):
    name = Path(path).name
    return (
        path.endswith(("/tests.rs", "_test.rs", "_tests.rs"))
        or "/tests/" in path
        or name.startswith("test_")
    )


def _is_runtime_path(path):
    return (path.startswith(RUNTIME_PREFIXES) or path in RUNTIME_FILES) and not _is_test_path(path)


def _is_exempt_subject(subject):
    if subject.startswith("Release v"):
        return True
    match = COMMIT_TYPE.match(subject)
    return bool(match and match[1] in EXEMPT_COMMIT_TYPES)


def candidate_commits(base):
    output = subprocess.check_output(
        ["git", "log", "--no-merges", "--name-only", "--format=COMMIT\x1f%h\x1f%s", f"{base}..HEAD"],
        encoding="utf-8",
        errors="replace",
    )
    commits = []
    current = None
    for line in output.splitlines():
        if line.startswith("COMMIT\x1f"):
            if current is not None:
                commits.append(current)
            _, short_hash, subject = line.split("\x1f", 2)
            current = {"hash": short_hash, "subject": subject, "files": []}
        elif current is not None and line.strip():
            current["files"].append(line.strip())
    if current is not None:
        commits.append(current)
    result = []
    for item in commits:
        if _is_exempt_subject(item["subject"]):
            continue
        if any(_is_runtime_path(f) for f in item["files"]):
            item["has_changelog"] = LOG.name in item["files"]
            result.append(item)
    return result


def audit_warnings(sections, base):
    warnings = []
    files = subprocess.check_output(
        ["git", "diff", "--name-only", f"{base}...HEAD"],
        encoding="utf-8",
        errors="replace",
    ).splitlines()
    if LOG.name not in files and any(_is_runtime_path(f) for f in files):
        warnings.append("Check for missing user-facing changes in ChangeLog.md")
    candidates = candidate_commits(base)
    unreleased_count = len(sections["Unreleased"])
    try:
        import change_fragments

        pending = {
            title
            for fragment in change_fragments.collect()
            for _, title, _ in fragment.entries
        }
        unreleased_count += len(pending - set(sections["Unreleased"]))
    except Exception as exc:  # 片段损坏时就地提示，不让审计崩溃
        warnings.append(f"Invalid .changes/ fragments: {exc}")
    if candidates and unreleased_count < len(candidates):
        warnings.append(
            f"Found {len(candidates)} runtime commit(s) since {base} but only {unreleased_count} "
            f"Unreleased changelog entry/entries; record each concrete change individually "
            f"(run: python3 scripts/changelog.py audit --base {base})"
        )
    return warnings


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=("preview", "check", "notes", "audit"))
    parser.add_argument("--stable", action="store_true")
    parser.add_argument("--tag")
    parser.add_argument("--base")
    args = parser.parse_args()
    log = read_log()
    if args.command == "notes":
        print(render(log[args.tag]))
    elif args.command == "audit":
        base = args.base or latest_archived_tag(log)
        if not base:
            raise SystemExit("No archived version found; pass --base <ref>")
        candidates = candidate_commits(base)
        print(f"Base: {base} | Unreleased entries: {len(log['Unreleased'])} | Candidate commits: {len(candidates)}")
        for item in candidates:
            mark = "[ChangeLog]" if item["has_changelog"] else "[未改日志]"
            print(f"  {mark} {item['hash']} {item['subject']}")
        for warning in unreleased_warnings(log):
            print(f"Warning: {warning}")
    else:
        print(render(changes(log, args.stable)))
    if args.command == "check":
        import change_fragments
        change_fragments.aggregate(dry_run=True)
        for warning in unreleased_warnings(log):
            print(f"::warning::{warning}")
        if args.base and args.base.strip("0"):
            for warning in audit_warnings(log, args.base):
                print(f"::warning::{warning}")
