"""Exercise changelog commands in a disposable local repository."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


class ChangelogTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.pending = self.root / "docs/releases/pending"
        self.pending.mkdir(parents=True)
        (self.root / "scripts").mkdir()
        shutil.copy(Path(__file__).with_name("changelog.py"), self.root / "scripts")
        self.git("init", "-q")
        self.git("config", "user.name", "Tester")
        self.git("config", "user.email", "tester@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.commit("base")
        self.git("tag", "v1.0.0")
        self.note = self.pending / "a.md"
        self.note.write_text("**A**：说明", encoding="utf-8")

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root)

    def commit(self, message):
        self.git("add", ".")
        self.git("commit", "-qm", message)

    def cli(self, *args, ok=True):
        result = subprocess.run(
            [sys.executable, "scripts/changelog.py", *args], cwd=self.root,
            capture_output=True, encoding="utf-8",
        )
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        return result.stdout

    def test_audit_and_collect(self):
        (self.pending / "b.md").write_text("**B**：说明", encoding="utf-8")
        self.commit("feature")
        (self.root / "code").touch()
        self.commit("unrecorded")
        report = self.cli("check")
        self.assertIn("Tester · a.md", report)
        self.assertRegex(report, r"请核对\] .*unrecorded")
        self.assertRegex(report, r"随附记录\] .*feature")
        self.cli("release", "v1.1.0")
        output = self.pending.parent / "v1.1.0.md"
        self.assertEqual(output.read_text(encoding="utf-8"), "1. **A**：说明\n2. **B**：说明\n")
        self.assertFalse(list(self.pending.iterdir()))
        self.assertFalse(self.git("diff", "--cached"))

    def test_pre_releases_keep_pending_notes(self):
        self.commit("feature")
        self.cli("release", "v1.1.0-alpha.1")
        output = self.pending.parent / "v1.1.0-alpha.1.md"
        self.assertEqual(output.read_text(encoding="utf-8"), "1. **A**：说明\n")
        self.assertTrue(self.note.exists())
        for tag in ("v1.1.0-", "v1.1.0-alpha..1", "v1.1.0-alpha/1"):
            with self.subTest(tag=tag):
                self.cli("release", tag, ok=False)

    def test_protect_inputs_and_existing_notes(self):
        self.cli("release", "v1.1.0", ok=False)
        self.commit("feature")
        self.cli("release", "../bad", ok=False)
        output = self.pending.parent / "v1.1.0.md"
        output.write_bytes(b"original")
        self.cli("release", "v1.1.0", ok=False)
        self.assertEqual(output.read_bytes(), b"original")
        self.assertTrue(self.note.exists())

    def test_reject_duplicate_and_invalid_entries(self):
        for line in ("**A**：说明", "plain", "**B**：first\nsecond", ""):
            with self.subTest(line=line):
                (self.pending / "b.md").write_text(line, encoding="utf-8")
                self.cli("preview", ok=False)
