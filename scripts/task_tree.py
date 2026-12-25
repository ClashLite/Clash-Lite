#!/usr/bin/env python3
"""Run offline checks in an isolated git worktree for one parallel task.

Creates ``<root>/worktree`` on a fresh ``-b`` branch via ``git worktree add``
in the given repository, then runs only that worktree's ``scripts/check.py``
with the caller's check arguments. The client is never started. Each run
gets its own ``CARGO_TARGET_DIR`` and data directory under ``root`` plus a
``CLASH_LITE_TASK_INSTANCE_ID`` in the child environment, so concurrent
tasks share neither build output nor data. A caller-supplied ``root`` is
owned (and left) by the caller; an internally created one is removed.
"""
import argparse
import os
from dataclasses import dataclass
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import uuid

_BRANCH_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]*$")
_INSTANCE_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
# Only scripts/check.py arguments may be forwarded, never a client binary
# or an arbitrary command. --base takes the following token as its value.
_CHECK_FLAGS = frozenset(
    {
        "--skip-clippy",
        "--skip-tests",
        "--skip-scripts",
        "--scripts-only",
        "--list",
        "--changed",
        "--json",
    }
)
_BASE_VALUE_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]*$")
# Serializes `git worktree add` between threads of this process (git's own
# lock would otherwise make truly concurrent adds fail); the check runs
# themselves still proceed in parallel.
_WORKTREE_LOCK = threading.Lock()


class TaskTreeError(RuntimeError):
    """Worktree setup or argument validation failed."""


@dataclass(frozen=True)
class TaskResult:
    branch: str
    instance_id: str
    worktree: Path
    target_dir: Path
    data_dir: Path
    returncode: int
    stdout: str
    stderr: str


def validate_check_args(check_args):
    """Return check_args as a tuple, rejecting anything check.py won't take."""
    args = tuple(check_args)
    index = 0
    while index < len(args):
        arg = args[index]
        if arg == "--base":
            if index + 1 >= len(args) or not _BASE_VALUE_RE.match(args[index + 1]):
                raise TaskTreeError("--base requires a plain ref value")
            if ".." in args[index + 1] or args[index + 1].endswith("/"):
                raise TaskTreeError(f"invalid --base value: {args[index + 1]!r}")
            index += 2
            continue
        if arg not in _CHECK_FLAGS:
            raise TaskTreeError(f"unsupported check argument: {arg!r}")
        index += 1
    return args


def _validate_branch(branch):
    if (
        not _BRANCH_RE.match(branch)
        or ".." in branch
        or "//" in branch
        or branch.endswith(("/", "."))
    ):
        raise TaskTreeError(f"invalid branch name: {branch!r}")


def _make_instance_id(branch, instance_id):
    if instance_id is not None:
        if not _INSTANCE_RE.match(instance_id):
            raise TaskTreeError(f"invalid instance id: {instance_id!r}")
        return instance_id
    slug = re.sub(r"[^A-Za-z0-9._-]", "-", branch).strip("-.") or "task"
    return f"{slug}-{uuid.uuid4().hex[:12]}"


def _git(repo, *args):
    result = subprocess.run(
        ["git", "-C", str(repo), *args], capture_output=True, text=True
    )
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        raise TaskTreeError(f"git {' '.join(args)} failed: {detail}")
    return result.stdout.strip()


def run_task(repo, branch, check_args=(), *, root=None, instance_id=None, keep=False):
    """Add an isolated worktree for ``branch`` and run check.py inside it."""
    check_args = validate_check_args(check_args)
    _validate_branch(branch)
    instance_id = _make_instance_id(branch, instance_id)
    repo = Path(repo).resolve()
    _git(repo, "rev-parse", "--show-toplevel")

    owned = root is None and not keep
    if root is None:
        root = Path(tempfile.mkdtemp(prefix="clashlite-task-tree-"))
    else:
        root = Path(root).resolve()
        try:
            root.mkdir(parents=True)
        except FileExistsError as exc:
            raise TaskTreeError("task root must be a new directory") from exc
    worktree = root / "worktree"
    target_dir = root / "target"
    data_dir = root / "data"
    if worktree.exists():
        raise TaskTreeError(f"worktree path already exists: {worktree}")
    tmp_dir = root / "tmp"
    tmp_dir.mkdir()
    target_dir.mkdir(parents=True, exist_ok=True)
    data_dir.mkdir(parents=True, exist_ok=True)

    try:
        with _WORKTREE_LOCK:
            _git(repo, "worktree", "add", "-b", branch, str(worktree), "HEAD")
        check_py = worktree / "scripts" / "check.py"
        if not check_py.is_file():
            raise TaskTreeError(f"no scripts/check.py in worktree: {check_py}")
        env = dict(os.environ)
        env["CARGO_TARGET_DIR"] = str(target_dir)
        env["CLASH_LITE_DATA_DIR"] = str(data_dir)
        for key in ("TMPDIR", "TEMP", "TMP"):
            env[key] = str(tmp_dir)
        env["CLASH_LITE_TASK_INSTANCE_ID"] = instance_id
        result = subprocess.run(
            [sys.executable, str(check_py), *check_args],
            cwd=str(worktree),
            env=env,
            capture_output=True,
            text=True,
        )
        return TaskResult(
            branch=branch,
            instance_id=instance_id,
            worktree=worktree,
            target_dir=target_dir,
            data_dir=data_dir,
            returncode=result.returncode,
            stdout=result.stdout,
            stderr=result.stderr,
        )
    finally:
        if owned:
            # Never force removal of edits or prune unrelated worktrees.
            if (worktree / ".git").is_file():
                _git(repo, "worktree", "remove", str(worktree))
            shutil.rmtree(root, ignore_errors=True)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Run scripts/check.py in an isolated task worktree."
    )
    parser.add_argument("--repo", default=".", help="Repository for the worktree")
    parser.add_argument("--branch", required=True, help="New branch for this task")
    parser.add_argument("--root", help="Runtime root (worktree/target/data under it)")
    parser.add_argument("--instance-id", help="Instance identifier for the child env")
    parser.add_argument(
        "--keep",
        action="store_true",
        help="Keep an internally created runtime root instead of removing it",
    )
    parser.add_argument("check_args", nargs=argparse.REMAINDER, help="-- <check.py args>")
    args = parser.parse_args(argv)
    check_args = args.check_args
    if check_args[:1] == ["--"]:
        check_args = check_args[1:]
    try:
        result = run_task(
            args.repo,
            args.branch,
            check_args,
            root=args.root,
            instance_id=args.instance_id,
            keep=args.keep,
        )
    except TaskTreeError as exc:
        print(f"task_tree: {exc}", file=sys.stderr)
        return 2
    if result.stdout:
        print(result.stdout, end="")
    if result.stderr:
        print(result.stderr, end="", file=sys.stderr)
    print(
        f"branch={result.branch} instance_id={result.instance_id} "
        f"worktree={result.worktree} target_dir={result.target_dir} "
        f"data_dir={result.data_dir}", file=sys.stderr,
    )
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
