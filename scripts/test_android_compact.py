from pathlib import Path
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

sys.path.insert(0, str(Path(__file__).resolve().parent))

import android_audit
import android_compact


class FrameworkAuditTests(unittest.TestCase):
    versions = ET.fromstring("""
    <api>
      <class name="sdk/Base" since="25">
        <method name="start(I)V" />
        <method name="start(J)V" since="34" />
      </class>
      <class name="sdk/New" since="28"><field name="value"/></class>
    </api>""")

    def test_dex_calls_follow_superclass_and_match_exact_overload(self):
        dump = """
          Class descriptor  : 'Ltest/Tile;'
          Superclass        : 'Lsdk/Base;'
          invoke-virtual {v1}, Ltest/Tile;.start:(I)V // method@0001
          invoke-virtual {v1}, Ltest/Tile;.start:(J)V // method@0002
          iget v0, v1, Lsdk/New;.value:I // field@0003
        """
        self.assertEqual(android_audit.framework_calls([dump, iter(dump.splitlines())], self.versions),
                         android_audit.framework_calls([iter(dump.splitlines())], self.versions))
        self.assertEqual(android_audit.framework_calls([dump, dump], self.versions), [
            {"since": 28, "caller": "test/Tile", "member": "sdk/New.value"},
            {"since": 34, "caller": "test/Tile", "member": "sdk/Base.start(J)V"},
        ])

    def test_empty_input_cannot_claim_compatibility(self):
        for dumps in ([], ["invalid"]):
            with self.assertRaises(ValueError):
                android_audit.framework_calls(dumps, self.versions)

    def test_minimum_is_inclusive(self):
        dump = """Class descriptor : 'Ltest/Tile;'
          iget v0, v1, Lsdk/New;.value:I // field@0003"""
        self.assertEqual(android_audit.framework_calls([dump], self.versions, minimum=28), [])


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
        original = (
            '#[cfg(unix)]\nuse concord_platform::runs_as_root as is_privileged;\n'
            'fn main() -> ExitCode {\n    let mut args = std::env::args().skip(1);\n}\n'
            'fn options() -> Options { Options { privileged: is_privileged(), } }\n'
        )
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
        self.assertNotIn("runs_as_root", entry)
        self.assertNotIn("is_privileged()", entry)
        self.assertIn("privileged: false,", entry)
        with self.assertRaises(FileExistsError):
            android_compact.stage(self.source, self.output)

    def test_size_overrides_are_arm64_only_and_keep_runtime_contract(self):
        for abi, (target, _) in android_compact.android.ABI_TARGETS.items():
            cmd = android_compact.mobile_build_command(abi)
            self.assertEqual(cmd[cmd.index("--target") + 1], target)
            self.assertIn("--locked", cmd)
            self.assertIn("--release", cmd)
            self.assertIn("link-arg=-Wl,-soname,libconcord_mobile.so", cmd)
            self.assertNotIn("--no-default-features", cmd)
            options = [cmd[i + 1] for i, arg in enumerate(cmd) if arg == "--config"]
            if abi == "arm64-v8a":
                self.assertIn('profile.release.package.concord-proxy.opt-level="z"', options)
                self.assertIn("link-arg=-Wl,--icf=safe", cmd[cmd.index("--"):])
                for option in options:
                    self.assertRegex(option, r'^profile\.release\.package\.[a-z-]+\.opt-level="z"$')
                    self.assertNotRegex(option, r'\.(tokio|quinn|concord-(?:tun|tls|net|rules|config))\.')
            else:
                self.assertEqual(options, [])
                self.assertNotIn("link-arg=-Wl,--icf=safe", cmd)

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
