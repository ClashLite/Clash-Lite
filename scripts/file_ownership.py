#!/usr/bin/env python3
"""并行任务共享文件所有权：声明、冲突检测与释放。

状态默认存于 ``git rev-parse --git-common-dir`` 下的 ``task-ownership.json``
（不进仓库），因此同一仓库的多个工作树共享一份登记。声明按相对路径或
目录前缀匹配：``src/ui`` 覆盖其下文件，``scripts/*.py`` 覆盖匹配的路径。
不同所有者的声明重叠即冲突，拒绝写入；同所有者重复声明幂等。释放只能
释放自己的声明。所有写操作带简单文件锁并原子替换状态文件。
"""
import argparse
from contextlib import contextmanager
import fnmatch
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

SCHEMA_VERSION = 1
STATE_NAME = "task-ownership.json"
_OWNER_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
_DRIVE_RE = re.compile(r"^[A-Za-z]:")
_GLOB_CHARS = "*?["


class OwnershipError(RuntimeError):
    """登记文件损坏、路径或所有者不合法、释放越权。"""


class OwnershipConflict(OwnershipError):
    """与他人声明重叠；conflicts 为明细列表。"""

    def __init__(self, conflicts):
        self.conflicts = conflicts
        detail = "; ".join(
            f"{c['pattern']} (owned by {c['owner']} via {c['claimed']})" for c in conflicts
        )
        super().__init__(f"ownership conflict: {detail}")


def default_state_path(repo="."):
    result = subprocess.run(
        ["git", "-C", str(repo), "rev-parse", "--git-common-dir"],
        capture_output=True, text=True,
    )
    if result.returncode == 0 and result.stdout.strip():
        common = Path(result.stdout.strip())
        if not common.is_absolute():
            common = Path(repo).resolve() / common
        return common / STATE_NAME
    raise OwnershipError(f"not a git repository: {repo}")


def validate_owner(owner):
    if not _OWNER_RE.match(owner or ""):
        raise OwnershipError(f"invalid owner id: {owner!r}")
    return owner


def normalize_pattern(pattern):
    """规范为仓库相对 posix 路径；拒绝绝对路径与 ``..``。"""
    text = str(pattern).replace("\\", "/").strip()
    if not text or text.startswith("/") or _DRIVE_RE.match(text):
        raise OwnershipError(f"pattern must be a relative path: {pattern!r}")
    parts = []
    for part in text.split("/"):
        if part in ("", "."):
            continue
        if part == "..":
            raise OwnershipError(f"pattern must not contain '..': {pattern!r}")
        parts.append(part)
    if not parts:
        raise OwnershipError(f"pattern must be a relative path: {pattern!r}")
    return "/".join(parts)


def _has_glob(pattern):
    return any(char in pattern for char in _GLOB_CHARS)


def _literal_prefix(pattern):
    cut = len(pattern)
    for char in _GLOB_CHARS:
        index = pattern.find(char)
        if index != -1:
            cut = min(cut, index)
    return pattern[:cut].rstrip("/")


def _prefixes(path):
    parts = path.split("/")
    return ["/".join(parts[:i]) for i in range(1, len(parts) + 1)]


def patterns_conflict(a, b):
    """两个声明模式是否可能覆盖同一文件。"""
    if a == b:
        return True
    if not _has_glob(a) and not _has_glob(b):
        return a.startswith(b + "/") or b.startswith(a + "/")
    if _has_glob(a) and fnmatch.fnmatchcase(b, a):
        return True
    if _has_glob(b) and fnmatch.fnmatchcase(a, b):
        return True
    # 目录前缀匹配 glob 覆盖的任一级路径，或 glob 的字面前缀互为目录前缀。
    if _has_glob(a) and any(fnmatch.fnmatchcase(p, a) for p in _prefixes(b)):
        return True
    if _has_glob(b) and any(fnmatch.fnmatchcase(p, b) for p in _prefixes(a)):
        return True
    la, lb = _literal_prefix(a), _literal_prefix(b)
    # 两个通配模式的固定前缀兼容时，保守地视为可能重叠。
    if _has_glob(a) and _has_glob(b):
        return la.startswith(lb) or lb.startswith(la)
    prefix, literal = (la, b) if _has_glob(a) else (lb, a)
    return prefix == literal or prefix.startswith(literal + "/")


def _load(state_path):
    path = Path(state_path)
    if not path.exists():
        return {"version": SCHEMA_VERSION, "claims": {}}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise OwnershipError(f"corrupt ownership state {path}: {exc}") from exc
    if (
        not isinstance(data, dict)
        or data.get("version") != SCHEMA_VERSION
        or not isinstance(data.get("claims"), dict)
        or not all(
            isinstance(owner, str) and isinstance(patterns, list)
            and all(isinstance(p, str) for p in patterns)
            for owner, patterns in data["claims"].items()
        )
    ):
        raise OwnershipError(f"corrupt ownership state {path}: bad schema")
    return data


@contextmanager
def _locked(state_path):
    lock_path = Path(str(state_path) + ".lock")
    lock_path.parent.mkdir(parents=True, exist_ok=True)
    deadline = time.time() + 5
    fd = None
    while fd is None:
        try:
            fd = os.open(str(lock_path), os.O_CREAT | os.O_EXCL | os.O_WRONLY)
        except FileExistsError:
            if time.time() > deadline:
                raise OwnershipError(f"ownership state locked: {lock_path}")
            time.sleep(0.02)
    try:
        yield
    finally:
        os.close(fd)
        try:
            lock_path.unlink()
        except OSError:
            pass


def _save(state_path, data):
    path = Path(state_path)
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(dir=str(path.parent), prefix=".ownership-", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            json.dump(data, handle, ensure_ascii=False, indent=2, sort_keys=True)
            handle.write("\n")
        os.replace(tmp_name, path)
    except BaseException:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise


def conflicts_for(owner, patterns, state_path=None):
    """dry-run 冲突明细：他人声明与 patterns 构成重叠的条目。"""
    validate_owner(owner)
    wanted = [normalize_pattern(p) for p in patterns]
    if state_path is None:
        state_path = default_state_path()
    data = _load(state_path)
    conflicts = []
    for other, claimed in data["claims"].items():
        if other == owner:
            continue
        for pattern in wanted:
            for known in claimed:
                if patterns_conflict(pattern, known):
                    conflicts.append(
                        {"pattern": pattern, "owner": other, "claimed": known}
                    )
    return conflicts


def claim(owner, patterns, state_path=None, *, force=False):
    """声明所有权；重叠他人声明且未 force 时抛 OwnershipConflict。"""
    validate_owner(owner)
    wanted = []
    for pattern in patterns:
        normalized = normalize_pattern(pattern)
        if normalized not in wanted:
            wanted.append(normalized)
    if not wanted:
        raise OwnershipError("claim requires at least one path pattern")
    if state_path is None:
        state_path = default_state_path()
    with _locked(state_path):
        data = _load(state_path)
        conflicts = []
        for other, claimed in data["claims"].items():
            if other == owner:
                continue
            for pattern in wanted:
                for known in claimed:
                    if patterns_conflict(pattern, known):
                        conflicts.append(
                            {"pattern": pattern, "owner": other, "claimed": known}
                        )
        if conflicts and not force:
            raise OwnershipConflict(conflicts)
        if conflicts:  # force：从原所有者摘除被覆盖声明
            for other in {c["owner"] for c in conflicts}:
                removed = {c["claimed"] for c in conflicts if c["owner"] == other}
                remaining = [p for p in data["claims"][other] if p not in removed]
                if remaining:
                    data["claims"][other] = remaining
                else:
                    del data["claims"][other]
        mine = set(data["claims"].get(owner, [])) | set(wanted)
        data["claims"][owner] = sorted(mine)
        _save(state_path, data)
    return sorted(wanted)


def release(owner, patterns=None, state_path=None):
    """释放自己的声明；无 patterns 时释放全部。不属于自己的抛错。"""
    validate_owner(owner)
    if state_path is None:
        state_path = default_state_path()
    with _locked(state_path):
        data = _load(state_path)
        mine = list(data["claims"].get(owner, []))
        if patterns is None:
            released = mine
        else:
            wanted = [normalize_pattern(p) for p in patterns]
            missing = [p for p in wanted if p not in mine]
            if missing:
                raise OwnershipError(f"{owner} does not own: {', '.join(missing)}")
            released = wanted
        remaining = [p for p in mine if p not in released]
        if remaining:
            data["claims"][owner] = remaining
        else:
            data["claims"].pop(owner, None)
        _save(state_path, data)
    return sorted(released)


def list_claims(state_path=None):
    if state_path is None:
        state_path = default_state_path()
    return {owner: sorted(p) for owner, p in _load(state_path)["claims"].items()}


def main(argv=None):
    parser = argparse.ArgumentParser(description="Shared-file ownership for parallel tasks.")
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("claim", "release", "check"):
        child = sub.add_parser(name)
        child.add_argument("--state", help="State file (default: <git-common-dir>/task-ownership.json)")
        child.add_argument("--owner", help="Task owner id")
        child.add_argument("paths", nargs="*" if name == "release" else "+")
    list_parser = sub.add_parser("list")
    list_parser.add_argument("--state", help="State file (default: <git-common-dir>/task-ownership.json)")
    claim_parser = sub.choices["claim"]
    claim_parser.add_argument("--force", action="store_true", help="Take over conflicting claims")
    args = parser.parse_args(argv)
    try:
        if args.command == "list":
            for owner, patterns in sorted(list_claims(args.state).items()):
                for pattern in patterns:
                    print(f"{owner}\t{pattern}")
            return 0
        if not args.owner:
            parser.error("--owner is required for claim/release/check")
        if args.command == "claim":
            for pattern in claim(args.owner, args.paths, args.state, force=args.force):
                print(f"claimed: {pattern}")
        elif args.command == "release":
            for pattern in release(args.owner, args.paths or None, args.state):
                print(f"released: {pattern}")
        else:
            conflicts = conflicts_for(args.owner, args.paths, args.state)
            for conflict in conflicts:
                print(
                    f"conflict: {conflict['pattern']} owned by {conflict['owner']} "
                    f"via {conflict['claimed']}"
                )
            return 1 if conflicts else 0
    except OwnershipConflict as exc:
        print(f"file_ownership: {exc}", file=sys.stderr)
        return 1
    except OwnershipError as exc:
        print(f"file_ownership: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
