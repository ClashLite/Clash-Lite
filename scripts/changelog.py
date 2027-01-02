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
# Rust marks the note truncated at >= 16 KiB. The Android Binder response also
# takes at most 8,000 Unicode scalar values, after the Rust formatting pass.
NOTE_BYTE_LIMIT = 16 * 1024
ANDROID_CHAR_LIMIT = 8000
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


PLATFORMS = {"Android": "android", "macOS": "macos", "Linux": "linux", "Windows": "windows"}
DESKTOP = frozenset(PLATFORMS.values()) - {"android"}


GROUP = re.compile(r"(?:###\s+)?\[([^\]\n]+)\]\s*[:：]\s*(.*)")
NUMBERED = re.compile(r"^[1-9]\d{0,2}\.(?!\d)\s*(\S.*)")
LABELS = {name.casefold(): name for name in PLATFORMS}


def canonical_scope(value):
    if value in ("桌面端", "全平台"):
        return value
    names = [LABELS.get(s.strip().casefold()) for s in re.split("[、，,+]", value)]
    if None in names or len(set(names)) != len(names):
        return ""
    targets = {PLATFORMS[name] for name in names}
    if targets == DESKTOP or len(targets) == len(PLATFORMS):
        return ""
    return "、".join(name for name in PLATFORMS if name in names)


def scope_targets(scope):
    if scope == "全平台":
        return frozenset(PLATFORMS.values())
    if scope == "桌面端":
        return DESKTOP
    names = canonical_scope(scope)
    return frozenset(PLATFORMS[name] for name in names.split("、")) if names else frozenset()


def heading_and_text(line):
    match = GROUP.fullmatch(line.strip())
    if match:
        return canonical_scope(match[1]), match[2]
    if line.startswith("### ") and (scope := canonical_scope(line[4:].strip())):
        return scope, ""
    return None, line


def numbered_lines(line):
    # Split compact "1.xxx 2.yyy" lists without splitting version numbers.
    if NUMBERED.match(line):
        return re.split(r"[ \t]+(?=[1-9]\d{0,2}\.(?!\d)\s*\S)", line)
    return [line]


def normalize_entries(body):
    """Turn a scoped block into the existing unique title keys, keeping source line numbers."""
    scope, pending = "", False
    for line_number, line in enumerate(body.splitlines(), 1):
        if not line.strip():
            continue
        group, text = heading_and_text(line)
        if group is not None:
            if not group or pending:
                raise ValueError(f"Invalid or empty platform group on line {line_number}")
            scope, pending = group, True
            if not text:
                continue
        if not scope:
            yield line_number, line
            continue
        for item in numbered_lines(text.strip()):
            if match := ENTRY.fullmatch(item):
                removed, label, detail = match.groups()
            else:
                content = NUMBERED.match(item)
                value = content[1] if content else item
                if (not content and group is None) or "**" in value:
                    raise ValueError(f"Expected a numbered platform entry on line {line_number}")
                label, _, detail = value.partition("：")
                label = label.strip()
                detail = detail.strip() or label
                removed = ""
            # A fragment merged into a grouped log can carry its own explicit platform.
            if "·" not in label or not canonical_scope(label.partition("·")[0]):
                label = f"{scope}·{label}"
            yield line_number, f"- **{removed or ''}{label}**：{detail}"
            pending = False
    if pending:
        raise ValueError(f"Empty platform group: {scope}")


def check_scopes(items, previous=None):
    """Only newly written entries are required to carry a platform prefix."""
    previous = previous or {}
    for title, entry in items.items():
        if previous.get(title) == entry:
            continue
        scope, _, label = title.partition("·")
        if not scope_targets(scope) or not label.strip() or label.strip() != label:
            raise ValueError(f"Missing or invalid platform in '{title}'. "
                             "Use Android·标题 / macOS·标题 / Linux·标题 / Windows·标题 / "
                             "桌面端·标题 / 全平台·标题 or a platform list separated by 、")


def previous_unreleased(base):
    # Check uncommitted edits locally and the complete push range in CI.
    ref = base if base and base.strip("0") else "HEAD"
    old = subprocess.run(["git", "show", f"{ref}:ChangeLog.md"], capture_output=True, encoding="utf-8")
    if old.returncode:
        return {}
    block = old.stdout.partition("## Unreleased\n")[2].split("\n## ", 1)[0]
    return {m[2]: (bool(m[1]), m[3]) for _, line in normalize_entries(block) if (m := ENTRY.fullmatch(line))}


def _blocks(items):
    blocks = {}
    for title, entry in items.items():
        scope, _, label = title.partition("·")
        scope = canonical_scope(scope)
        if not scope:
            scope, label = "", title
        blocks.setdefault(scope, []).append((label, entry))
    return blocks


def render_release(items):
    """Keep archive/withdrawal keys intact. Group only rendered release notes."""
    blocks = _blocks(items)
    result = []
    if "" in blocks:
        result.append(render(dict(blocks.pop(""))))
    for scope, group in blocks.items():
        result.append(f"### [{scope}]:\n\n{_render_rows(group, compact=True)}")
    return "\n\n".join(result)


def platform_notes(notes, platform):
    """Select the same sections as the client's GitHub fallback. Preserve legacy notes."""
    visible, grouped = True, False
    lines = []
    number = 0
    for line in notes.splitlines():
        scope, text = heading_and_text(line)
        if scope is not None:
            visible = platform in scope_targets(scope)
            grouped = True
        if not visible or not text:
            continue
        for item in numbered_lines(text):
            # Each section starts at 1. Keep one sequence after stripping the headings.
            if NUMBERED.match(item):
                number += 1
                if grouped:
                    item = str(number) + item[item.index("."):]
            lines.append(item)
    return "\n".join(lines).strip()


def _visible_rows(blocks, platform):
    return [row for scope, rows in blocks.items() if platform in scope_targets(scope) for row in rows]


def validate_notes(items, sections=None, version=None):
    """Check the final set, not only the entries edited in this checkout.

    Project the structured rows independently of the Markdown parser. This
    catches missing/extra entries, numbering drift and leaked headings.
    """
    check_scopes(items)
    prior = max((t for t in sections or () if t != "Unreleased" and not is_preview(t[1:])
                 and (not version or version_key(t[1:]) < version_key(version))),
                key=lambda t: version_key(t[1:]), default=None)
    previous = _blocks(sections[prior]) if prior else {}
    blocks = _blocks(items)
    rendered = render_release(items)
    expected = {}
    for platform in PLATFORMS.values():
        seen = set()
        published = set(_visible_rows(previous, platform))
        rows = _visible_rows(blocks, platform)
        for row in rows:
            if row in published:
                raise ValueError(f"{platform}: '{row[0]}' already published in {prior}")
            if row in seen:
                raise ValueError(f"{platform}: duplicate release note '{row[0]}'")
            seen.add(row)
        text = _render_rows(rows, compact=True)
        if text != platform_notes(rendered, platform):
            raise ValueError(f"{platform}: platform grouping or numbering differs after rendering")
        # Generated rows use 'N. **title**：detail' or plain 'N. title'.
        # Match note_text() in src/updater.rs before measuring payload limits.
        plain = text.replace("**", "").replace("`", "")
        if any(len(line) > MAX_LINE_LEN for line in plain.splitlines()):
            raise ValueError(f"{platform}: release note exceeds {MAX_LINE_LEN} characters")
        if len(plain.encode("utf-8")) >= NOTE_BYTE_LIMIT:
            raise ValueError(f"{platform}: release notes reach {NOTE_BYTE_LIMIT} UTF-8 bytes")
        if platform == "android" and len(plain) > ANDROID_CHAR_LIMIT:
            raise ValueError(f"android: release notes exceed {ANDROID_CHAR_LIMIT} characters")
        expected[platform] = text
    return expected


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


def read_sections(path=LOG):
    """Keep source text for the website alongside the validated entries."""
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
        for _, line in normalize_entries(body):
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
        sections[key] = (body, items)
    if "Unreleased" not in sections:
        raise ValueError("Missing ## Unreleased")
    return sections


def read_log(path=LOG):
    return {key: items for key, (_, items) in read_sections(path).items()}


def changes(sections, stable, version=None):
    """Include only previews on the way to the requested stable version."""
    result = {}
    if stable:
        for tag in sorted(set(sections) - {"Unreleased"}, key=lambda t: version_key(t[1:])):
            if version and version_key(tag[1:]) >= version_key(version):
                break
            if not is_preview(tag[1:]):
                result.clear()
            else:
                result.update(sections[tag])
    result.update(sections["Unreleased"])
    if stable:
        result = {title: entry for title, entry in result.items() if not entry[0]}
    validate_notes(result, sections, version)
    return result


def render(items):
    return _render_rows(items.items())


def _render_rows(rows, *, compact=False):
    lines = []
    for number, (title, (removed, description)) in enumerate(rows, 1):
        if compact and not removed and title == description:
            lines.append(f"{number}. {title}")
        else:
            lines.append(f"{number}. **{'撤销·' if removed else ''}{title}**：{description}")
    return "\n".join(lines)


def archive(tag, day, path=LOG):
    sections = read_log(path)
    version_key(tag.removeprefix("v"))
    date.fromisoformat(day)
    items = changes(sections, not is_preview(tag.removeprefix("v")), tag.removeprefix("v"))
    if not tag.startswith("v") or tag in sections or not items:
        raise ValueError(f"Invalid, duplicate or empty release: {tag}")
    original = path.read_text(encoding="utf-8")
    header, _, rest = original.partition("## Unreleased\n")
    history = re.search(r"^## v", rest, re.M)
    tail = "\n" + rest[history.start():] if history else ""
    path.write_text(f"{header}## Unreleased\n\n## {tag} - {day}\n\n{render_release(items)}\n{tail}", encoding="utf-8")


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
        print(render_release(log[args.tag]))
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
        print(render_release(changes(log, args.stable)))
    if args.command == "check":
        import change_fragments
        check_scopes(log["Unreleased"], previous_unreleased(args.base))
        change_fragments.aggregate(dry_run=True)
        for warning in unreleased_warnings(log):
            print(f"::warning::{warning}")
        if args.base and args.base.strip("0"):
            for warning in audit_warnings(log, args.base):
                print(f"::warning::{warning}")
