"""Offline tests for scripts/verify_integration.py (synthetic reports)."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import task_report
import verify_integration

COMMIT = "a" * 40
REQUIRED = ("fmt", "clippy")


def make_report(platform, commit=COMMIT, branch="task/demo", status_checks=None, scope=None):
    checks = status_checks or [
        {"name": "fmt", "status": "pass"},
        {"name": "clippy", "status": "pass"},
    ]
    report = {
        "schema_version": 1,
        "branch": branch,
        "commit": commit,
        "platform": platform,
        "base": "main",
        "scope": scope if scope is not None else ["src/lib.rs"],
        "checks": checks,
        "status": task_report.derive_status(
            task_report.normalize_checks(checks)
        ),
        "generated_at": "2026-12-27T00:00:00Z",
    }
    return report


def trio(**overrides):
    return [
        (f"{p}.json", make_report(p, **overrides.get(p, {})))
        for p in ("linux", "windows", "macos")
    ]


class VerifyIntegrationTests(unittest.TestCase):
    def verify(self, reports, **kwargs):
        kwargs.setdefault("required_checks", REQUIRED)
        return verify_integration.verify_reports(reports, **kwargs)

    def test_same_commit_three_platforms_passes(self):
        ok, errors, summary = self.verify(trio(), expected_commit=COMMIT)
        self.assertTrue(ok, errors)
        self.assertEqual(summary["result"], "PASS")
        self.assertEqual(summary["commit"], COMMIT)
        self.assertEqual(set(summary["platforms"]), {"linux", "windows", "macos"})

    def test_missing_platform_fails(self):
        ok, errors, _ = self.verify(trio()[:2])
        self.assertFalse(ok)
        self.assertTrue(any("missing report for platform macos" in e for e in errors))

    def test_duplicate_platform_fails(self):
        reports = trio() + [("extra.json", make_report("linux"))]
        ok, errors, _ = self.verify(reports)
        self.assertFalse(ok)
        self.assertTrue(any("duplicate report" in e for e in errors))

    def test_commit_mismatch_and_expected_commit(self):
        ok, errors, _ = self.verify(trio(windows={"commit": "b" * 40}))
        self.assertFalse(ok)
        self.assertTrue(any("commit mismatch" in e for e in errors))
        ok, errors, _ = self.verify(trio(), expected_commit="c" * 40)
        self.assertFalse(ok)
        self.assertTrue(any("expected" in e for e in errors))

    def test_partial_and_failed_reports_fail(self):
        partial = [{"name": "fmt", "status": "pass"}, {"name": "clippy", "status": "skip"}]
        ok, errors, _ = self.verify(trio(linux={"status_checks": partial}))
        self.assertFalse(ok)
        self.assertTrue(any("linux: status is 'partial'" in e for e in errors))

    def test_missing_required_check_fails(self):
        only_fmt = [{"name": "fmt", "status": "pass"}]
        ok, errors, _ = self.verify(trio(macos={"status_checks": only_fmt}))
        self.assertFalse(ok)
        self.assertTrue(any("macos: missing required checks: clippy" in e for e in errors))

    def test_branch_and_scope_mismatch_fail(self):
        ok, errors, _ = self.verify(trio(windows={"branch": "task/other"}))
        self.assertFalse(ok)
        self.assertTrue(any("branch mismatch" in e for e in errors))
        ok, errors, _ = self.verify(trio(macos={"scope": ["src/main.rs"]}))
        self.assertFalse(ok)
        self.assertTrue(any("scope mismatch" in e for e in errors))

    def test_structurally_invalid_report_fails(self):
        reports = trio()
        reports[0][1]["status"] = "complete"
        reports[0][1]["checks"][0]["status"] = "fail"  # 状态与 checks 不自洽
        ok, errors, _ = self.verify(reports)
        self.assertFalse(ok)
        self.assertTrue(any("linux.json" in e for e in errors))

    def test_load_reports_bad_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.json"
            bad.write_text("not json", encoding="utf-8")
            reports, errors = verify_integration.load_reports([bad])
            self.assertEqual(reports, [])
            self.assertTrue(errors)
            good = Path(tmp) / "linux.json"
            good.write_text(json.dumps(make_report("linux")), encoding="utf-8")
            reports, errors = verify_integration.load_reports([good])
            self.assertEqual(errors, [])
            self.assertEqual(reports[0][1]["platform"], "linux")


class IntegrationWorkflowTests(unittest.TestCase):
    def test_workflow_pins_detached_full_history_and_env_passes_inputs(self):
        workflow = (
            Path(__file__).resolve().parents[1]
            / ".github/workflows/integration-acceptance.yml"
        )
        text = workflow.read_text(encoding="utf-8")
        # 完整历史检出，输入只经环境变量进入 shell，不直接插值。
        self.assertEqual(text.count("fetch-depth: 0"), 2)
        self.assertIn("ref: ${{ inputs.commit }}", text)
        self.assertNotRegex(text, r"run:[^\n]*\$\{\{\s*inputs\.")
        self.assertNotRegex(text, r"--commit\s+\$\{\{")
        self.assertIn('"$EXPECTED_COMMIT"', text)
        self.assertIn('"$ACCEPTANCE_BRANCH"', text)


if __name__ == "__main__":
    unittest.main()
