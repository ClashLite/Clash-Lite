#!/usr/bin/env python3
"""Run offline checks in an isolated git worktree for one parallel task.

Creates ``<root>/worktree`` on a fresh ``-b`` branch via ``git worktree add``
in the given repository, then runs only that worktree's ``scripts/check.py``
with the caller's check arguments. The client is never started. Each run
gets its own ``CARGO_TARGET_DIR`` and data directory under ``root`` plus a
``CLASH_LITE_TASK_INSTANCE_ID`` in the child environment, so concurrent
tasks share neither build output nor data. A caller-supplied ``root`` is
owned (and left) by the caller; an internally created one is removed.

``prepare_task`` additionally creates-or-verifies a task tree: an existing
worktree is reused only when its path, registered branch, HEAD and
target/data/tmp layout match the request, and verification never cleans,
resets or removes uncommitted changes in it.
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
_INSTANCE_FILE = "instance.txt"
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


@dataclass(frozen=True)
class TaskLayout:
    branch: str
    instance_id: str
    root: Path
    worktree: Path
    target_dir: Path
    data_dir: Path
    tmp_dir: Path
    head: str
    dirty: tuple = ()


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


def _git_ok(repo, *args):
    result = subprocess.run(
        ["git", "-C", str(repo), *args], capture_output=True, text=True
    )
    return result.returncode == 0, result.stdout.strip()


def _branch_exists(repo, branch):
    ok, _ = _git_ok(repo, "rev-parse", "--verify", "--quiet", f"refs/heads/{branch}")
    return ok


def _registered_worktrees(repo):
    """path -> branch (or 'detached (HEAD)') from ``git worktree list``."""
    output = _git(repo, "worktree", "list", "--porcelain")
    entries = {}
    current = {}
    for line in output.splitlines():
        if not line.strip():
            if current.get("worktree"):
                entries[str(Path(current["worktree"]).resolve())] = current.get(
                    "branch", "detached (HEAD)"
                )
            current = {}
        elif line.startswith("worktree "):
            current["worktree"] = line[len("worktree "):]
        elif line.startswith("branch "):
            ref = line[len("branch "):]
            current["branch"] = ref.removeprefix("refs/heads/")
    if current.get("worktree"):
        entries[str(Path(current["worktree"]).resolve())] = current.get(
            "branch", "detached (HEAD)"
        )
    return entries


def _is_within(path, parent):
    return path == parent or parent in path.parents


def _dirty_paths(worktree):
    result = subprocess.run(
        ["git", "-C", str(worktree), "status", "--porcelain"],
        capture_output=True, text=True,
    )
    if result.returncode != 0:
        raise TaskTreeError(f"git status failed: {(result.stderr or '').strip()}")
    output = result.stdout
    paths = []
    for line in output.splitlines():
        if len(line) > 3:
            paths.append(line[3:].split(" -> ")[-1].strip().strip('"'))
    return tuple(paths)


def verify_task_tree(worktree, branch=None, root=None):
    """只读验证既有工作树：登记、分支、布局与 HEAD；不改动其中任何文件。"""
    worktree = Path(worktree).resolve()
    if branch is not None:
        _validate_branch(branch)
    if not (worktree / ".git").exists():
        raise TaskTreeError(f"not a git worktree: {worktree}")
    top = Path(_git(worktree, "rev-parse", "--show-toplevel")).resolve()
    if top != worktree:
        raise TaskTreeError(f"worktree top-level mismatch: {top} != {worktree}")
    current = _git(worktree, "branch", "--show-current")
    if branch is not None and current != branch:
        raise TaskTreeError(
            f"worktree branch mismatch: expected {branch!r}, found {current!r}"
        )
    if not current:
        raise TaskTreeError(f"worktree is detached, not on {branch!r}: {worktree}")
    head = _git(worktree, "rev-parse", "HEAD")
    if not re.fullmatch(r"[0-9a-f]{40,64}", head):
        raise TaskTreeError(f"invalid HEAD in {worktree}: {head!r}")
    if root is not None:
        root = Path(root).resolve()
        if worktree != root / "worktree":
            raise TaskTreeError(f"worktree {worktree} is not under task root {root}")
        for name in ("target", "data", "tmp"):
            if not (root / name).is_dir() or (root / name).resolve() != root / name:
                raise TaskTreeError(f"task root {root} is missing {name}/ directory")
        registered = _registered_worktrees(worktree)
        if registered.get(str(worktree)) != current:
            raise TaskTreeError(f"worktree not registered for branch {current!r}: {worktree}")
    instance_id = ""
    instance_file = (Path(root).resolve() if root else worktree.parent) / _INSTANCE_FILE
    if instance_file.is_symlink():
        raise TaskTreeError("instance file must not be a symlink")
    if instance_file.is_file():
        instance_id = instance_file.read_text(encoding="utf-8").strip()
    return TaskLayout(
        branch=current,
        instance_id=instance_id,
        root=Path(root).resolve() if root else worktree.parent,
        worktree=worktree,
        target_dir=(Path(root).resolve() / "target") if root else worktree.parent / "target",
        data_dir=(Path(root).resolve() / "data") if root else worktree.parent / "data",
        tmp_dir=(Path(root).resolve() / "tmp") if root else worktree.parent / "tmp",
        head=head,
        dirty=_dirty_paths(worktree),
    )


def prepare_task(repo, branch, *, root=None, instance_id=None, base="HEAD"):
    """创建新工作树或安全复用既有任务工作树，返回经验证的布局。

    既有工作树的复用条件：路径即 ``<root>/worktree``、git 已登记到该分支、
    target/data/tmp 布局齐备、实例标识与登记一致。未提交修改原样保留。
    新建时分支不存在则从 ``base`` 建新分支，已存在但未被任何工作树占用
    则直接使用该分支。
    """
    _validate_branch(branch)
    if not _BASE_VALUE_RE.match(base or ""):
        raise TaskTreeError(f"invalid base ref: {base!r}")
    repo = Path(repo).resolve()
    repo_top = Path(_git(repo, "rev-parse", "--show-toplevel")).resolve()

    if root is None:
        root = Path(tempfile.mkdtemp(prefix="clashlite-task-tree-")).resolve()
        created_root = True
    else:
        root = Path(root).resolve()
        created_root = False
        if _is_within(root, repo_top):
            raise TaskTreeError(f"task root must not be inside the repository: {root}")
    worktree = root / "worktree"
    registered = _registered_worktrees(repo_top)
    if branch in registered.values() and str(worktree) not in registered:
        where = next(p for p, b in registered.items() if b == branch)
        raise TaskTreeError(f"branch {branch!r} is already checked out at {where}")

    instance_file = root / _INSTANCE_FILE
    if instance_id is not None and not _INSTANCE_RE.match(instance_id):
        raise TaskTreeError(f"invalid instance id: {instance_id!r}")

    if worktree.exists():
        if registered.get(str(worktree)) != branch:
            raise TaskTreeError("worktree is not registered in the requested repository")
        layout = verify_task_tree(worktree, branch, root)
        if instance_id is not None and layout.instance_id and layout.instance_id != instance_id:
            raise TaskTreeError(
                f"instance id mismatch for {worktree}: stored {layout.instance_id!r}, "
                f"requested {instance_id!r}"
            )
        if not _INSTANCE_RE.fullmatch(layout.instance_id):
            raise TaskTreeError("missing or invalid task instance identifier")
        return layout

    if root.exists() and not created_root and any(root.iterdir()):
        raise TaskTreeError(f"task root exists without a worktree: {root}")
    resolved_instance = _make_instance_id(branch, instance_id)
    root.mkdir(parents=True, exist_ok=True)
    (root / "tmp").mkdir(exist_ok=True)
    (root / "target").mkdir(parents=True, exist_ok=True)
    (root / "data").mkdir(parents=True, exist_ok=True)
    instance_file.write_text(resolved_instance + "\n", encoding="utf-8")
    with _WORKTREE_LOCK:
        if _branch_exists(repo_top, branch):
            _git(repo_top, "worktree", "add", str(worktree), branch)
        else:
            _git(repo_top, "worktree", "add", "-b", branch, str(worktree), base)
    return verify_task_tree(worktree, branch, root)


def run_task(repo, branch, check_args=(), *, root=None, instance_id=None, keep=False, base="HEAD"):
    """Add (or safely reuse) an isolated worktree and run check.py inside it."""
    check_args = validate_check_args(check_args)
    _validate_branch(branch)
    repo = Path(repo).resolve()
    _git(repo, "rev-parse", "--show-toplevel")

    owned = root is None and not keep
    layout = prepare_task(repo, branch, root=root, instance_id=instance_id, base=base)
    worktree, target_dir, data_dir, tmp_dir = (
        layout.worktree, layout.target_dir, layout.data_dir, layout.tmp_dir,
    )
    instance_id = layout.instance_id
    root = layout.root

    try:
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
            if not worktree.exists():
                shutil.rmtree(root, ignore_errors=True)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Run scripts/check.py in an isolated task worktree."
    )
    parser.add_argument("--repo", default=".", help="Repository for the worktree")
    parser.add_argument("--branch", required=True, help="Branch for this task")
    parser.add_argument("--root", help="Runtime root (worktree/target/data under it)")
    parser.add_argument("--instance-id", help="Instance identifier for the child env")
    parser.add_argument(
        "--keep",
        action="store_true",
        help="Keep an internally created runtime root instead of removing it",
    )
    parser.add_argument(
        "--ensure-only",
        action="store_true",
        help="Create or verify the task worktree only; do not run checks",
    )
    parser.add_argument("--from-ref", default="HEAD", help="Base ref for a new branch")
    parser.add_argument("check_args", nargs=argparse.REMAINDER, help="-- <check.py args>")
    args = parser.parse_args(argv)
    check_args = args.check_args
    if check_args[:1] == ["--"]:
        check_args = check_args[1:]
    try:
        if args.ensure_only:
            if check_args:
                parser.error("--ensure-only cannot be combined with check arguments")
            layout = prepare_task(
                args.repo, args.branch, root=args.root,
                instance_id=args.instance_id, base=args.from_ref,
            )
            print(
                f"branch={layout.branch} instance_id={layout.instance_id} "
                f"head={layout.head} worktree={layout.worktree} "
                f"target_dir={layout.target_dir} data_dir={layout.data_dir} "
                f"tmp_dir={layout.tmp_dir} dirty={','.join(layout.dirty) or '-'}"
            )
            return 0
        result = run_task(
            args.repo,
            args.branch,
            check_args,
            root=args.root,
            instance_id=args.instance_id,
            keep=args.keep,
            base=args.from_ref,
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
