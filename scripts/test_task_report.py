"""Offline tests for scripts/task_report.py (synthetic temp git repo)."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import task_report


def _git(repo, *args):
    result = subprocess.run(
        ["git", "-C", str(repo), *args], capture_output=True, text=True
    )
    if result.returncode != 0:
        raise AssertionError(f"git {' '.join(args)}: {result.stderr.strip()}")
    return result.stdout.strip()


class TaskReportTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="task-report-test-")
        self.addCleanup(self._tmp.cleanup)
        self.repo = Path(self._tmp.name) / "repo"
        self.repo.mkdir()
        _git(self.repo.parent, "init", "-b", "main", str(self.repo))
        _git(self.repo, "config", "user.email", "test@example.com")
        _git(self.repo, "config", "user.name", "Task Report Test")
        (self.repo / "a.txt").write_text("a\n", encoding="utf-8")
        _git(self.repo, "add", "-A")
        _git(self.repo, "commit", "-q", "-m", "base")
        _git(self.repo, "switch", "-qc", "task/demo")
        (self.repo / "b.txt").write_text("b\n", encoding="utf-8")
        _git(self.repo, "add", "-A")
        _git(self.repo, "commit", "-q", "-m", "task change")

    def build(self, checks):
        return task_report.build_report(
            self.repo, base="main", checks=checks, platform="linux"
        )

    def test_complete_report_has_branch_commit_and_scope(self):
        report = self.build([
            {"name": "fmt", "status": "pass"},
            {"name": "clippy", "status": "pass", "detail": "ok"},
        ])
        self.assertEqual(report["status"], "complete")
        self.assertEqual(report["branch"], "task/demo")
        self.assertEqual(report["commit"], _git(self.repo, "rev-parse", "HEAD"))
        self.assertEqual(report["scope"], ["b.txt"])
        self.assertEqual(report["platform"], "linux")
        self.assertEqual(task_report.validate_report(report), [])

    def test_partial_and_failed_statuses(self):
        partial = self.build([
            {"name": "fmt", "status": "pass"},
            {"name": "clippy", "status": "skip"},
        ])
        self.assertEqual(partial["status"], "partial")
        failed = self.build([
            {"name": "fmt", "status": "pass"},
            {"name": "clippy", "status": "fail"},
        ])
        self.assertEqual(failed["status"], "failed")
        self.assertEqual(self.build([])["status"], "partial")

    def test_redaction_of_home_credentials_and_secrets(self):
        detail = (
            f"see {self.repo}/x https://user:hunter2@example.com "
            "token=abc123 password: pw9"
        )
        report = self.build([{"name": "fmt", "status": "fail", "detail": detail}])
        text = report["checks"][0]["detail"]
        self.assertNotIn(str(self.repo), text)
        self.assertNotIn("hunter2", text)
        self.assertNotIn("abc123", text)
        self.assertNotIn("pw9", text)
        self.assertIn("<REDACTED>", text)

    def test_duplicate_and_invalid_checks_rejected(self):
        with self.assertRaises(task_report.ReportError):
            self.build([
                {"name": "fmt", "status": "pass"},
                {"name": "fmt", "status": "pass"},
            ])
        with self.assertRaises(task_report.ReportError):
            self.build([{"name": "fmt", "status": "maybe"}])

    def test_validate_catches_inconsistent_status(self):
        report = self.build([{"name": "fmt", "status": "pass"}])
        report["status"] = "partial"
        self.assertTrue(
            any("inconsistent" in e for e in task_report.validate_report(report))
        )
        report["status"] = "complete"
        report["commit"] = "deadbeef"
        self.assertTrue(task_report.validate_report(report))

    def test_checks_from_check_json(self):
        payload = {"steps": [
            {"name": "fmt", "status": "ok"},
            {"name": "clippy", "status": "failed", "error": "boom"},
            {"name": "doc-commands", "status": "planned"},
        ]}
        checks = task_report.normalize_checks(
            task_report.checks_from_check_json(payload)
        )
        self.assertEqual([c["status"] for c in checks], ["pass", "fail", "skip"])
        self.assertEqual(task_report.derive_status(checks), "failed")
        with self.assertRaises(task_report.ReportError):
            task_report.checks_from_check_json({"nope": []})

    def test_non_pass_overall_result_never_complete(self):
        for result in ("TARGETED-OK", "PARTIAL", "SCRIPTS-OK", "LIST"):
            payload = {
                "result": result,
                "steps": [{"name": "fmt", "status": "ok"}],
            }
            checks = task_report.normalize_checks(
                task_report.checks_from_check_json(payload)
            )
            self.assertEqual(
                task_report.derive_status(checks), "partial", result
            )
        payload = {
            "result": "PASS",
            "steps": [{"name": "fmt", "status": "ok"}],
        }
        checks = task_report.normalize_checks(
            task_report.checks_from_check_json(payload)
        )
        self.assertEqual(task_report.derive_status(checks), "complete")

    def test_write_and_reload_roundtrip(self):
        report = self.build([{"name": "fmt", "status": "pass"}])
        out = Path(self._tmp.name) / "report.json"
        task_report.write_report(report, out)
        loaded = json.loads(out.read_text(encoding="utf-8"))
        self.assertEqual(loaded, report)

    def test_platform_detection(self):
        self.assertEqual(task_report.detect_platform("darwin"), "macos")
        self.assertEqual(task_report.detect_platform("win32"), "windows")
        self.assertEqual(task_report.detect_platform("linux"), "linux")
        with self.assertRaises(task_report.ReportError):
            task_report.detect_platform("freebsd")


if __name__ == "__main__":
    unittest.main()
