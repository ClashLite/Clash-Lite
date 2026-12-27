"""Offline tests for scripts/change_fragments.py (synthetic logs only)."""
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import change_fragments
import changelog

BASE_LOG = "# 更新日志\n\n## Unreleased\n- **已有·条目**：已有说明。\n\n## v1.0.0 - 2026-01-01\n\n1. **旧·条目**：旧说明。\n"


class FragmentTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="fragments-test-")
        self.addCleanup(self._tmp.cleanup)
        self.root = Path(self._tmp.name)
        self.changes = self.root / ".changes"
        self.changes.mkdir()
        self.log = self.root / "ChangeLog.md"
        self.log.write_text(BASE_LOG, encoding="utf-8")

    def fragment(self, name, text):
        path = self.changes / name
        path.write_text(text, encoding="utf-8")
        return path

    def test_collect_sorted_and_readme_ignored(self):
        self.fragment("README.md", "说明，不是条目\n")
        self.fragment("b.md", "- **乙·条目**：乙说明。\n")
        self.fragment("a.md", "- **甲·条目**：甲说明。\n")
        fragments = change_fragments.collect(self.changes)
        self.assertEqual([f.path.name for f in fragments], ["a.md", "b.md"])
        self.assertEqual(fragments[0].entries, ((False, "甲·条目", "甲说明。"),))

    def test_missing_dir_is_empty(self):
        self.assertEqual(change_fragments.collect(self.root / "nope"), ())

    def test_invalid_fragments_rejected(self):
        bad = [
            ("empty.md", "\n\n"),
            ("plain.md", "没有条目标记\n"),
            ("numbered.md", "1. **编号·条目**：编号说明。\n"),
            ("long.md", f"- **{'长' * 25}**：说明。\n"),
            ("dup.md", "- **同·题**：一。\n- **同·题**：二。\n"),
        ]
        for name, text in bad:
            with self.subTest(name=name):
                self.fragment(name, text)
                with self.assertRaises(change_fragments.FragmentError):
                    change_fragments.collect(self.changes)
                (self.changes / name).unlink()

    def test_cross_fragment_duplicate_title_rejected(self):
        self.fragment("a.md", "- **同·题**：一。\n")
        self.fragment("b.md", "- **同·题**：一。\n")
        with self.assertRaises(change_fragments.FragmentError):
            change_fragments.collect(self.changes)

    def test_aggregate_inserts_in_filename_order_and_is_idempotent(self):
        self.fragment("b.md", "- **乙·条目**：乙说明。\n")
        self.fragment("a.md", "- **甲·条目**：甲说明。\n- **已有·条目**：已有说明。\n")
        summary = change_fragments.aggregate(self.log, self.changes)
        self.assertEqual(summary["added"], ["甲·条目", "乙·条目"])
        self.assertEqual(summary["already_present"], ["已有·条目"])
        entries = changelog.read_log(self.log)["Unreleased"]
        self.assertEqual(list(entries), ["已有·条目", "甲·条目", "乙·条目"])
        again = change_fragments.aggregate(self.log, self.changes)
        self.assertEqual(again["added"], [])
        self.assertEqual(
            changelog.read_log(self.log)["Unreleased"], entries,
        )

    def test_conflict_writes_nothing(self):
        self.fragment("a.md", "- **已有·条目**：不同说明。\n- **甲·条目**：甲说明。\n")
        before = self.log.read_text(encoding="utf-8")
        with self.assertRaises(change_fragments.FragmentError):
            change_fragments.aggregate(self.log, self.changes)
        self.assertEqual(self.log.read_text(encoding="utf-8"), before)

    def test_dry_run_and_consume(self):
        path = self.fragment("a.md", "- **甲·条目**：甲说明。\n")
        change_fragments.aggregate(self.log, self.changes, dry_run=True)
        self.assertTrue(path.exists())
        self.assertNotIn("甲·条目", changelog.read_log(self.log)["Unreleased"])
        change_fragments.aggregate(self.log, self.changes, consume=True)
        self.assertFalse(path.exists())
        self.assertIn("甲·条目", changelog.read_log(self.log)["Unreleased"])

    def test_audit_counts_pending_fragments(self):
        self.fragment("a.md", "- **甲·条目**：甲说明。\n")
        before = Path.cwd()
        try:
            os.chdir(self.root)
            with patch.object(
                changelog.subprocess, "check_output", return_value=""
            ), patch.object(
                changelog, "candidate_commits",
                return_value=[{"hash": "x", "subject": "feat: x", "files": [], "has_changelog": False}],
            ):
                warnings = changelog.audit_warnings(changelog.read_log(), "v1.0.0")
        finally:
            os.chdir(before)
        self.assertEqual(warnings, [])


if __name__ == "__main__":
    unittest.main()
