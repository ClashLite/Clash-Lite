"""Keep the website fallback capture complete across stable and preview releases."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import site_notes  # noqa: E402


class SiteNotesTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.log = self.dir / "ChangeLog.md"
        self.log.write_text(
            "# 更新日志\n\n## Unreleased\n\n- **未发布**：说明\n\n"
            "## v1.2.0 - 2026-01-03\n\n1. **当前版**：新版说明\n\n"
            "## v1.1.0-beta.1 - 2026-01-02\n\n1. **预览**：预览说明\n\n"
            "## v1.1.0 - 2026-01-02\n\n1. **补录版**：旧版说明\n",
            encoding="utf-8",
        )

    def test_stable_release_replaces_its_entry_and_keeps_manual_history(self):
        existing = {"v1.0.0": "manual notes", "v1.2.0": "stale notes"}
        merged = site_notes.update_notes(
            existing, "v1.2.0", "1. **当前版**：新版说明\n2. **补充**：第二条说明\n"
        )
        self.assertEqual(merged, {
            "v1.0.0": "manual notes",
            "v1.2.0": "1. **当前版**：新版说明\n2. **补充**：第二条说明",
        })

    def test_log_backfills_only_missing_stable_versions_in_order(self):
        existing = {"v1.1.0": "manual notes", "v1.0.0": "older notes"}
        merged = site_notes.update_notes(
            existing, "v1.3.0", "1. **新版**：说明\n", self.log
        )
        self.assertEqual(list(merged), ["v1.0.0", "v1.1.0", "v1.2.0", "v1.3.0"])
        self.assertEqual(merged["v1.1.0"], "manual notes")
        self.assertEqual(merged["v1.2.0"], "1. **当前版**：新版说明")
        self.assertEqual(merged["v1.3.0"], "1. **新版**：说明")
        self.assertNotIn("v1.1.0-beta.1", merged)

    def test_grouped_fallback_matches_release_file_without_regrouping_legacy_notes(self):
        groups = "### [Android]:\n\n1. 手机\n\n### [桌面端]:\n1. 窗口"
        self.log.write_text("# 更新日志\n\n## Unreleased\n\n## v1.3.0 - 2026-02-20\n" + groups +
                            "\n\n## v1.2.0 - 2026-02-01\n1. **macOS·菜单**：保留原格式\n",
                            encoding="utf-8")
        current = self.dir / "changes.md"
        current.write_text("## 本版更新\n" + groups, encoding="utf-8")
        saved = site_notes.update_notes({}, "v1.4.0", current, self.log)
        self.assertEqual(saved["v1.4.0"], groups.replace("\n\n", "\n"))
        self.assertEqual(saved["v1.3.0"], saved["v1.4.0"])
        self.assertEqual(saved["v1.2.0"], "1. **macOS·菜单**：保留原格式")
        self.assertEqual(site_notes.update_notes({}, "v1.4.0", groups, self.log), saved)
        self.assertEqual(site_notes.update_notes({"v1.3.0": "手动校正"}, "v1.4.0", current,
                                                 self.log)["v1.3.0"], "手动校正")

    def test_fix_is_a_stable_release_for_archive_merge_and_reread(self):
        tag = "v1.2.0-fix"
        changes = "### [Android]:\n1. **连接**：修复说明"
        self.log.write_text("# 更新日志\n\n## Unreleased\n\n## " + tag + " - 2026-02-20\n" + changes,
                            encoding="utf-8")
        self.assertEqual(site_notes.archived_stable(self.log), {tag: changes})
        merged = site_notes.update_notes({"v1.2.0": "旧版"}, tag, changes)
        self.assertEqual(list(merged), ["v1.2.0", tag])
        saved = self.dir / "notes.json"
        saved.write_text(json.dumps(merged), encoding="utf-8")
        self.assertEqual(site_notes.load_notes(saved), merged)

    def test_preview_release_leaves_notes_unchanged(self):
        existing = {"v1.0.0": "old"}
        merged = site_notes.update_notes(existing, "v1.3.0-alpha.1", "1. **预览**：说明\n", self.log)
        self.assertEqual(merged, existing)
        self.assertEqual(existing, {"v1.0.0": "old"})

    def test_invalid_or_empty_notes_are_rejected(self):
        bad = self.dir / "notes.json"
        bad.write_text('{"v1.0.0": 1}', encoding="utf-8")
        with self.assertRaises(ValueError):
            site_notes.load_notes(bad)
        bad.write_text("{broken", encoding="utf-8")
        with self.assertRaises(ValueError):
            site_notes.load_notes(bad)
        with self.assertRaisesRegex(ValueError, "No release notes"):
            site_notes.update_notes({}, "v1.3.0", "\n")

    def test_command_line_backfills_and_preserves_existing_file_for_preview(self):
        current = self.dir / "changes.md"
        current.write_text("1. **最新版**：说明\n", encoding="utf-8")
        existing = self.dir / "notes.json"
        existing.write_text(json.dumps({"v1.2.0": "old but kept"}, ensure_ascii=False), encoding="utf-8")
        command = [
            sys.executable, str(Path(__file__).with_name("site_notes.py")),
            "--tag", "v1.3.0", "--notes", str(current), "--log", str(self.log),
            "--merge", str(existing), "--output", str(existing),
        ]
        subprocess.run(command, check=True, capture_output=True)
        data = json.loads(existing.read_text(encoding="utf-8"))
        self.assertEqual(list(data), ["v1.1.0", "v1.2.0", "v1.3.0"])
        self.assertEqual(data["v1.2.0"], "old but kept")
        before = existing.read_bytes()
        command[command.index("v1.3.0")] = "v1.4.0-alpha.1"
        subprocess.run(command, check=True, capture_output=True)
        self.assertEqual(existing.read_bytes(), before)


if __name__ == "__main__":
    unittest.main()
