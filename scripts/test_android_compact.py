from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import android_audit
import android_compact


class MobileBuildTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.source = Path(work.name) / "original"
        self.output = self.source.with_name("staged")
        self.source.mkdir()

    def test_staging_does_not_change_the_checkout_or_replace_an_existing_directory(self):
        desktop = self.source / "bins/desktop"
        (desktop / "src").mkdir(parents=True)
        (desktop / "Cargo.toml").write_text("[dependencies]\n", encoding="utf-8")
        original = 'fn main() -> ExitCode {\n    let mut args = std::env::args().skip(1);\n}\n'
        (desktop / "src/main.rs").write_text(original, encoding="utf-8")
        lock = '[[package]]\nname = "concord-desktop"\ndependencies = [\n]\n\n[[package]]\nname = "other"\n'
        (self.source / "Cargo.lock").write_text(lock, encoding="utf-8")
        android_compact.stage(self.source, self.output)
        self.assertEqual((self.source / "Cargo.lock").read_text(encoding="utf-8"), lock)
        self.assertEqual((desktop / "src/main.rs").read_text(encoding="utf-8"), original)
        self.assertFalse((desktop / "src/shared.rs").exists())
        self.assertIn('"concord-android"', (self.output / "Cargo.lock").read_text(encoding="utf-8"))
        entry = (self.output / "bins/desktop/src/shared.rs").read_text(encoding="utf-8")
        self.assertIn("clashlite_concord_cli", entry)
        self.assertNotIn("std::env::args()", entry)
        with self.assertRaises(FileExistsError):
            android_compact.stage(self.source, self.output)

    def test_unexpected_source_layout_rejected(self):
        for changed in ("", "pattern pattern"):
            with self.assertRaises(ValueError):
                android_compact.replace_once(changed, "pattern", "renamed")
        with self.assertRaises(ValueError):
            android_compact.stage(self.source, self.source / "nested")

    def test_apk_size_classification(self):
        self.assertEqual(android_audit.size_group("assets/geo/GeoSite.dat"), "geo")
        self.assertEqual(android_audit.size_group("assets/geo/Country.mmdb"), "geo")
        self.assertEqual(android_audit.size_group("assets/icon.otf"), "fonts")
        self.assertEqual(android_audit.size_group("lib/arm64-v8a/liblite.so"), "liblite.so")
        self.assertEqual(android_audit.size_group("classes.dex"), "other")


if __name__ == "__main__":
    unittest.main()
