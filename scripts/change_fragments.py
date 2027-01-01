#!/usr/bin/env python3
"""独立变更片段（``.changes/*.md``）的校验与聚合。

每个片段文件写一行或多行现有更新日志条目（``- **标题**：说明``），
标题与长度沿用 ``changelog.py`` 对 Unreleased 的校验。聚合是可重复的：
标题已在 Unreleased 且内容完全一致时跳过（重跑为无操作），标题相同但
内容不同是冲突，拒绝写入任何内容。片段默认保留在原处（``--consume``
在成功后才删除），因此并行任务各自提交片段、集成时一次聚合即可进入
根目录 ``ChangeLog.md``，发布流程只读该文件、保持不变。
"""
import argparse
import os
from dataclasses import dataclass
from pathlib import Path
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import changelog  # noqa: E402

DEFAULT_DIR = Path(".changes")
README_NAME = "README.md"


class FragmentError(ValueError):
    """片段格式、重复或聚合冲突。"""


@dataclass(frozen=True)
class Fragment:
    path: Path
    entries: tuple  # tuple[(removed: bool, title: str, description: str)]


def parse_fragment_text(text, source="<fragment>"):
    entries = []
    seen = {}
    try:
        rows = list(changelog.normalize_entries(text))
    except ValueError as exc:
        raise FragmentError(f"{source}: {exc}") from exc
    for lineno, line in rows:
        if not line.strip():
            continue
        if not line.startswith("- "):
            raise FragmentError(f"{source}:{lineno}: fragment lines must start with '- '")
        match = changelog.ENTRY.fullmatch(line)
        if not match or not match[2].strip():
            raise FragmentError(f"{source}:{lineno}: invalid entry: {line}")
        removed = bool(match[1])
        title, description = match[2], match[3]
        if len(title) > changelog.MAX_TITLE_LEN:
            raise FragmentError(
                f"{source}:{lineno}: title exceeds {changelog.MAX_TITLE_LEN} chars: {title}"
            )
        rendered = len(f"99. {'撤销·' if removed else ''}{title}：{description}")
        if rendered > changelog.MAX_LINE_LEN:
            raise FragmentError(f"{source}:{lineno}: entry exceeds {changelog.MAX_LINE_LEN} chars: {title}")
        try:
            changelog.check_scopes({title: (removed, description)})
        except ValueError as exc:
            raise FragmentError(f"{source}:{lineno}: {exc}") from exc
        if title in seen:
            raise FragmentError(f"{source}:{lineno}: duplicate title in fragment: {title}")
        seen[title] = lineno
        entries.append((removed, title, description))
    if not entries:
        raise FragmentError(f"{source}: empty fragment")
    return tuple(entries)


def collect(changes_dir=DEFAULT_DIR):
    """按文件名排序收集片段；不存在目录返回空元组。"""
    changes_dir = Path(changes_dir)
    if not changes_dir.exists():
        return ()
    if not changes_dir.is_dir():
        raise FragmentError(f"changes path is not a directory: {changes_dir}")
    fragments = []
    owners = {}
    for path in sorted(changes_dir.iterdir(), key=lambda p: p.name):
        if path.name == README_NAME:
            continue
        if path.is_symlink() or not path.is_file():
            raise FragmentError(f"expected regular fragment file: {path.name}")
        if path.suffix != ".md":
            raise FragmentError(f"fragment must be a .md file: {path.name}")
        entries = parse_fragment_text(path.read_text(encoding="utf-8"), source=str(path))
        for _, title, _ in entries:
            if title in owners:
                raise FragmentError(
                    f"duplicate title '{title}' in {owners[title]} and {path}"
                )
            owners[title] = str(path)
        fragments.append(Fragment(path, entries))
    return tuple(fragments)


def _render_line(entry):
    removed, title, description = entry
    return f"- **{'撤销·' if removed else ''}{title}**：{description}"


def _plan(unreleased, fragments):
    """返回 (新增条目, 已一致存在的标题)；冲突抛 FragmentError。"""
    added, present = [], []
    for fragment in fragments:
        for entry in fragment.entries:
            title = entry[1]
            if title in unreleased:
                if unreleased[title] != (entry[0], entry[2]):
                    raise FragmentError(
                        f"conflicting entry for '{title}' in {fragment.path}: "
                        "Unreleased already has a different description"
                    )
                present.append(title)
            else:
                added.append(entry)
    return added, present


def aggregate(log_path=None, changes_dir=DEFAULT_DIR, *, consume=False, dry_run=False):
    """把片段聚合进 ChangeLog 的 Unreleased 区，返回摘要字典。"""
    log_path = Path(log_path or changelog.LOG)
    sections = changelog.read_log(log_path)
    fragments = collect(changes_dir)
    if any(f.path.resolve() == log_path.resolve() for f in fragments):
        raise FragmentError("log cannot be a fragment")
    added, present = _plan(sections["Unreleased"], fragments)
    summary = {
        "added": [title for _, title, _ in added],
        "already_present": present,
        "fragments": [str(f.path) for f in fragments],
    }
    if dry_run:
        return summary
    if added:
        lines = log_path.read_text(encoding="utf-8").splitlines(keepends=True)
        start = next(i for i, l in enumerate(lines) if l.rstrip("\n") == "## Unreleased")
        end = next(
            (i for i in range(start + 1, len(lines)) if lines[i].startswith("## ")),
            len(lines),
        )
        insert_at = end
        while insert_at > start + 1 and not lines[insert_at - 1].strip():
            insert_at -= 1
        if not lines[insert_at - 1].endswith("\n"):
            lines[insert_at - 1] += "\n"
        new_lines = lines[:insert_at] + [f"{_render_line(e)}\n" for e in added] + lines[insert_at:]
        # 先写同目录临时文件并按现有日志规则整体校验，通过后原子替换。
        fd, tmp_name = tempfile.mkstemp(
            dir=str(log_path.parent), prefix=".changelog-", suffix=".tmp"
        )
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as handle:
                handle.write("".join(new_lines))
            changelog.read_log(Path(tmp_name))
            os.replace(tmp_name, log_path)
        except BaseException:
            try:
                os.unlink(tmp_name)
            except OSError:
                pass
            raise
    if consume:
        for fragment in fragments:
            fragment.path.unlink()
    return summary


def main(argv=None):
    parser = argparse.ArgumentParser(description="Validate or aggregate .changes/ fragments.")
    parser.add_argument("command", choices=("check", "aggregate"))
    parser.add_argument("--dir", default=str(DEFAULT_DIR), help="Fragments directory (.changes)")
    parser.add_argument("--log", help="ChangeLog path (default ChangeLog.md)")
    parser.add_argument("--consume", action="store_true", help="Aggregate only: delete fragments after success")
    parser.add_argument("--dry-run", action="store_true", help="Report what would be added; write nothing")
    args = parser.parse_args(argv)
    if args.consume and args.command != "aggregate":
        parser.error("--consume requires aggregate")
    if args.consume and args.dry_run:
        parser.error("--consume cannot be combined with --dry-run")
    try:
        if args.command == "check":
            summary = aggregate(args.log, args.dir, dry_run=True)
        else:
            summary = aggregate(
                args.log, args.dir, consume=args.consume, dry_run=args.dry_run
            )
    except (FragmentError, ValueError, OSError) as exc:
        print(f"change_fragments: {exc}", file=sys.stderr)
        return 1
    for title in summary["added"]:
        print(f"{'would add' if args.dry_run or args.command == 'check' else 'added'}: {title}")
    for title in summary["already_present"]:
        print(f"already present: {title}")
    if not summary["added"] and not summary["already_present"]:
        print("no fragments")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
