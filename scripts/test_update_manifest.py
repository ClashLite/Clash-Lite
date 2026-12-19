"""Build update.json from synthetic artifacts in a temporary directory."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).parent))
import update_manifest  # noqa: E402
from release_matrix import filenames  # noqa: E402


class ManifestTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)

    def release(self, tag):
        version = tag[1:]
        lines = []
        for i, name in enumerate(filenames(version)):
            (self.dir / name).write_bytes(b"x" * (100 + i))
            lines.append(f"{i:064x}  {name}")
        (self.dir / "SHA256SUMS.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        sums = update_manifest.read_sums(self.dir / "SHA256SUMS.txt")
        return update_manifest.entries(tag, self.dir, sums, "1. **A**：说明")

    def test_lists_only_packages_the_app_can_install(self):
        fresh = self.release("v1.2.0")
        urls = [e["url"] for e in fresh]
        self.assertFalse(any(u.endswith((".pkg", ".tar.gz")) for u in urls))
        self.assertTrue(any(u.endswith("-macos-arm64.dmg") for u in urls))
        self.assertTrue(any(u.endswith("-linux-arm64.AppImage") for u in urls))
        self.assertTrue(any(u.endswith("-windows-x64-setup.exe") for u in urls))
        for entry in fresh:
            name = entry["url"].rsplit("/", 1)[1]
            self.assertTrue(entry["url"].startswith(
                "https://github.com/ClashLite/Clash-Lite/releases/download/v1.2.0/"))
            self.assertEqual(entry["size"], (self.dir / name).stat().st_size)
            self.assertRegex(entry["sha256"], r"^[0-9a-f]{64}$")
            self.assertEqual(entry["version_channel"], ["stable", "beta"])

    def test_numeric_preview_order(self):
        self.assertGreater(update_manifest.version_key({"version": "1.0.0-beta.10"}),
                           update_manifest.version_key({"version": "1.0.0-beta.9"}))

    def test_missing_checksum_is_an_error(self):
        self.release("v1.2.0")
        with self.assertRaises(ValueError):
            update_manifest.entries("v1.2.0", self.dir, {})
        with self.assertRaises(ValueError):
            update_manifest.entries("1.2.0", self.dir, {})

    def test_preview_keeps_stable_and_stable_replaces_older(self):
        stable = self.release("v1.2.0")
        preview = self.release("v1.3.0-beta.1")
        self.assertEqual(preview[0]["version_channel"], ["beta"])
        merged = update_manifest.merge(stable, preview)
        self.assertEqual({e["version"] for e in merged}, {"1.2.0", "1.3.0-beta.1"})
        newer = self.release("v1.3.0")
        merged = update_manifest.merge(merged, newer)
        self.assertEqual({e["version"] for e in merged}, {"1.3.0"})

    def test_command_line_writes_json(self):
        self.release("v1.2.0")
        notes = self.dir / "notes.md"
        notes.write_text("# v1.2.0\n\n1. **A**：说明\n", encoding="utf-8")
        out = self.dir / "update.json"
        subprocess.run(
            [sys.executable, str(Path(__file__).with_name("update_manifest.py")),
             "--tag", "v1.2.0", "--dir", str(self.dir), "--notes", str(notes),
             "--output", str(out)],
            check=True, capture_output=True,
        )
        data = json.loads(out.read_text(encoding="utf-8"))
        self.assertTrue(data)
        self.assertEqual(data[0]["notes"], "1. **A**：说明")


if __name__ == "__main__":
    unittest.main()
