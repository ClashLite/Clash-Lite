"""Keep the website's offline stable-release notes in sync with ChangeLog.md.

The site reads data/notes.json before GitHub Releases and relies on it when the
API is rate limited or unreachable. Stable releases append or refresh their
entry here; alpha, beta, and rc releases never touch the file.
"""
import argparse
import json
from pathlib import Path

from changelog import VERSION, heading_and_text, is_preview, read_sections, render, version_key
from update_manifest import extract_notes, read_notes


def load_notes(path):
    if path is None or not Path(path).is_file():
        return {}
    try:
        notes = json.loads(Path(path).read_text(encoding="utf-8"))
    except json.JSONDecodeError as err:
        raise ValueError(f"Invalid notes JSON {path}: {err}") from err
    if not isinstance(notes, dict) or not all(
        isinstance(tag, str) and isinstance(body, str) for tag, body in notes.items()
    ):
        raise ValueError(f"Notes JSON must map version tags to strings: {path}")
    for tag in notes:
        if not tag.startswith("v") or not VERSION.fullmatch(tag[1:]) or is_preview(tag[1:]):
            raise ValueError(f"Notes JSON contains a non-stable version tag: {tag}")
    return notes


def archived_stable(path):
    notes = {}
    for tag, (body, items) in read_sections(path).items():
        if tag == "Unreleased" or is_preview(tag[1:]):
            continue
        # Old titles may contain a platform prefix without being a grouped release.
        grouped = any(heading_and_text(line)[0] for line in body.splitlines())
        notes[tag] = extract_notes(body) if grouped else render(items)
    return notes


def update_notes(existing, tag, release_notes, log=None):
    """Return notes with stable releases in version order.

    The current stable release always replaces its own entry so a resumed or
    corrected publication refreshes the fallback. Older existing entries are
    left untouched; versions archived in the log are added only when missing.
    """
    if not tag.startswith("v") or not VERSION.fullmatch(tag[1:]):
        raise ValueError(f"Invalid release tag: {tag}")
    if is_preview(tag[1:]):
        return dict(existing)
    body = read_notes(release_notes) if isinstance(release_notes, Path) else extract_notes(str(release_notes))
    if not body:
        raise ValueError(f"No release notes to write for {tag}")
    merged = dict(existing)
    if log is not None:
        for archived_tag, archived_body in archived_stable(log).items():
            merged.setdefault(archived_tag, archived_body)
    merged[tag] = body
    return dict(sorted(merged.items(), key=lambda item: version_key(item[0][1:])))


def main():
    parser = argparse.ArgumentParser(description="Sync stable release notes into ClashLite-web/data/notes.json.")
    parser.add_argument("--tag", required=True, help="Release tag, e.g. v1.2.0 or v1.3.0-alpha.1.")
    parser.add_argument("--notes", required=True, type=Path, help="Extracted release notes for this version.")
    parser.add_argument("--log", type=Path, help="ChangeLog.md used to backfill missing stable releases.")
    parser.add_argument("--merge", type=Path, help="Existing data/notes.json to update in place of an empty file.")
    parser.add_argument("--output", required=True, type=Path, help="Where to write data/notes.json.")
    args = parser.parse_args()

    existing = load_notes(args.merge)
    merged = update_notes(existing, args.tag, args.notes, args.log)
    if is_preview(args.tag[1:]):
        print(f"Skipped {args.tag}: only stable releases are archived on the website.")
        return
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(merged, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"Wrote {len(merged)} stable release note(s) to {args.output}; current {args.tag}.")


if __name__ == "__main__":
    main()
