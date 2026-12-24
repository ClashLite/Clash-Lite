"""Offline tests for scripts/task_tree.py using a synthetic temp git repo.

Both parallel tasks run a stub ``scripts/check.py`` committed in the temp
repo: it binds a random loopback port, waits until the sibling stub is
also bound (so the two really overlap), then writes the same-named file
and a result record into its own worktree/data dir. The main repo's
sentinel file must stay untouched; nothing here touches the real repo.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import task_tree

_STUB_CHECK = r'''
import json
import os
import socket
import time
from pathlib import Path

sock = socket.socket()
sock.bind(("127.0.0.1", 0))
port = sock.getsockname()[1]
cwd = Path.cwd()
(cwd / ".task-ready").write_text("ready")
# Hold the bound port until the sibling task is bound too, so the two
# ports provably coexisted; fail loudly instead of passing serialized.
roots = cwd.parents[1]
if (roots / ".barrier").exists():
    deadline = time.time() + 10
    while time.time() < deadline:
        ready = list(roots.glob("*/worktree/.task-ready"))
        if len(ready) >= 2:
            break
        time.sleep(0.02)
    else:
        raise SystemExit("sibling task never ran in parallel")
instance = os.environ["CLASH_LITE_TASK_INSTANCE_ID"]
(cwd / "same.txt").write_text(instance)
data = Path(os.environ["CLASH_LITE_DATA_DIR"])
assert data == cwd.parent / "data"
assert all(Path(os.environ[k]) == cwd.parent / "tmp" for k in ("TMPDIR", "TEMP", "TMP"))
(data / "result.json").write_text(json.dumps({
    "port": port,
    "instance": instance,
    "target_dir": os.environ["CARGO_TARGET_DIR"],
    "data_dir": str(data),
}))
print("stub-check ok")
'''


def _git(repo, *args):
    result = subprocess.run(
        ["git", "-C", str(repo), *args], capture_output=True, text=True
    )
    if result.returncode != 0:
        raise AssertionError(f"git {' '.join(args)}: {result.stderr.strip()}")
    return result.stdout.strip()


class TaskTreeTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="task-tree-test-")
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name)
        self.repo = self.tmp / "main-repo"
        (self.repo / "scripts").mkdir(parents=True)
        (self.repo / "scripts" / "check.py").write_text(_STUB_CHECK, encoding="utf-8")
        (self.repo / "sentinel.txt").write_text("main-sentinel\n", encoding="utf-8")
        _git(self.tmp, "init", "-b", "main", str(self.repo))
        _git(self.repo, "config", "user.email", "test@example.com")
        _git(self.repo, "config", "user.name", "Task Tree Test")
        _git(self.repo, "add", "-A")
        _git(self.repo, "commit", "-q", "-m", "synthetic repo")

    def test_parallel_tasks_are_fully_isolated(self):
        sentinel_before = (self.repo / "sentinel.txt").read_text(encoding="utf-8")
        worktrees_before = _git(self.repo, "worktree", "list", "--porcelain")
        (self.tmp / ".barrier").write_text("on", encoding="utf-8")
        jobs = [
            ("task/a", "task-a", (self.tmp / "root-a").resolve()),
            ("task/b", "task-b", (self.tmp / "root-b").resolve()),
        ]
        env_before = dict(os.environ)
        with ThreadPoolExecutor(max_workers=2) as pool:
            futures = [
                pool.submit(
                    task_tree.run_task,
                    self.repo,
                    branch,
                    ("--scripts-only",),
                    root=root,
                    instance_id=instance,
                )
                for branch, instance, root in jobs
            ]
            results = [future.result(timeout=30) for future in futures]

        records = []
        for (branch, instance, root), result in zip(jobs, results):
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.branch, branch)
            self.assertEqual(result.instance_id, instance)
            self.assertEqual(result.worktree, root / "worktree")
            self.assertEqual(result.target_dir, root / "target")
            self.assertEqual(result.data_dir, root / "data")
            self.assertEqual(_git(result.worktree, "branch", "--show-current"), branch)
            # Same-named file written per task, no cross-overwrite.
            self.assertEqual(
                (result.worktree / "same.txt").read_text(encoding="utf-8"), instance
            )
            record = json.loads(
                (result.data_dir / "result.json").read_text(encoding="utf-8")
            )
            self.assertEqual(record["instance"], instance)
            self.assertEqual(record["target_dir"], str(root / "target"))
            self.assertEqual(record["data_dir"], str(root / "data"))
            self.assertGreater(record["port"], 0)
            records.append(record)

        # Bound at the same time (stub barrier), so ports cannot collide.
        self.assertNotEqual(records[0]["port"], records[1]["port"])
        self.assertNotEqual(results[0].target_dir, results[1].target_dir)
        self.assertNotEqual(results[0].data_dir, results[1].data_dir)

        # Main repo / main process untouched by the parallel tasks.
        self.assertEqual(
            (self.repo / "sentinel.txt").read_text(encoding="utf-8"), sentinel_before
        )
        self.assertFalse((self.repo / "same.txt").exists())
        self.assertEqual(_git(self.repo, "status", "--porcelain"), "")
        self.assertEqual(dict(os.environ), env_before)
        after = _git(self.repo, "worktree", "list", "--porcelain")
        self.assertTrue(after.startswith(worktrees_before))

    def test_rejects_non_check_arguments_and_bad_branch(self):
        for bad in [("--bogus",), ("scripts/package.py",), ("--", "x"), ("--base",)]:
            with self.subTest(bad=bad):
                with self.assertRaises(task_tree.TaskTreeError):
                    task_tree.validate_check_args(bad)
        self.assertEqual(
            task_tree.validate_check_args(("--scripts-only", "--json")),
            ("--scripts-only", "--json"),
        )
        self.assertEqual(
            task_tree.validate_check_args(("--changed", "--base", "main")),
            ("--changed", "--base", "main"),
        )
        with self.assertRaises(task_tree.TaskTreeError):
            task_tree.run_task(self.repo, "../evil", (), root=self.tmp / "root-x")
        self.assertFalse((self.tmp / "root-x").exists())

    def test_existing_branch_fails_without_creating_worktree(self):
        root = self.tmp / "root-dup"
        first = task_tree.run_task(
            self.repo, "task/dup", (), root=root, instance_id="task-dup"
        )
        self.assertEqual(first.returncode, 0, first.stderr)
        with self.assertRaises(task_tree.TaskTreeError):
            task_tree.run_task(
                self.repo, "task/dup", (), root=self.tmp / "root-dup-2"
            )
        self.assertFalse((self.tmp / "root-dup-2" / "worktree").exists())


if __name__ == "__main__":
    unittest.main()
