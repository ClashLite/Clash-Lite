"""Read the branch-local release history. Only the release job archives entries."""
import argparse
from datetime import date
from pathlib import Path
import re
import subprocess

VERSION = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(alpha|beta)\.([1-9]\d*))?")
ENTRY = re.compile(r"(?:-|\d+\.) \*\*(撤销·)?([^*]+)\*\*：(\S.*)")
LOG = Path("ChangeLog.md")


def version_key(version):
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError(f"Invalid release version: {version}")
    major, minor, patch, channel, number = match.groups()
    return (int(major), int(minor), int(patch), ("alpha", "beta", None).index(channel), int(number or 0))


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
            items[match[2]] = (bool(match[1]), match[3])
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
        if "-" not in tag:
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
    items = changes(sections, "-" not in tag)
    if not tag.startswith("v") or tag in sections or not items:
        raise ValueError(f"Invalid, duplicate or empty release: {tag}")
    original = path.read_text(encoding="utf-8")
    header, _, rest = original.partition("## Unreleased\n")
    history = re.search(r"^## v", rest, re.M)
    tail = "\n" + rest[history.start():] if history else ""
    path.write_text(f"{header}## Unreleased\n\n## {tag} - {day}\n\n{render(items)}\n{tail}", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=("preview", "check", "notes"))
    parser.add_argument("--stable", action="store_true")
    parser.add_argument("--tag")
    parser.add_argument("--base")
    args = parser.parse_args()
    log = read_log()
    if args.command == "notes":
        print(render(log[args.tag]))
    else:
        print(render(changes(log, args.stable)))
    if args.command == "check" and args.base and args.base.strip("0"):
        files = subprocess.check_output(
            ["git", "diff", "--name-only", f"{args.base}...HEAD"], text=True
        ).splitlines()
        if LOG.name not in files and any(f.startswith(("src/", "assets/", "locales/", "icons/")) for f in files):
            print("::warning::Check for missing user-facing changes in ChangeLog.md")
