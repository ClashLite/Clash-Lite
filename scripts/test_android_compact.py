from contextlib import redirect_stderr
import io
import os
from pathlib import Path
import subprocess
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

    def write_checkout(self, privilege_import):
        desktop = self.source / "bins/desktop"
        (desktop / "src").mkdir(parents=True, exist_ok=True)
        (desktop / "Cargo.toml").write_text("[dependencies]\n", encoding="utf-8")
        original = (
            'use concord_ipc::{FramedChannel, Token};\n'
            f'{privilege_import}'
            'use concord_rpc::Server;\n'
            'fn main() -> ExitCode {\n    let mut args = std::env::args().skip(1);\n}\n'
            'fn options() -> Options { Options { privileged: is_privileged(), } }\n'
        )
        (desktop / "src/main.rs").write_text(original, encoding="utf-8")
        lock = '[[package]]\nname = "concord-desktop"\ndependencies = [\n]\n\n[[package]]\nname = "other"\n'
        (self.source / "Cargo.lock").write_text(lock, encoding="utf-8")
        return desktop, original, lock

    def test_staging_does_not_change_the_checkout_or_replace_an_existing_directory(self):
        desktop, original, lock = self.write_checkout(
            '#[cfg(unix)]\nuse concord_platform::runs_as_root as is_privileged;\n'
        )
        android_compact.stage(self.source, self.output)
        self.assertEqual((self.source / "Cargo.lock").read_text(encoding="utf-8"), lock)
        self.assertEqual((desktop / "src/main.rs").read_text(encoding="utf-8"), original)
        self.assertFalse((desktop / "src/shared.rs").exists())
        self.assertIn('"concord-android"', (self.output / "Cargo.lock").read_text(encoding="utf-8"))
        entry = (self.output / "bins/desktop/src/shared.rs").read_text(encoding="utf-8")
        self.assertIn("clashlite_concord_cli", entry)
        self.assertNotIn("std::env::args()", entry)
        self.assertNotIn("runs_as_root", entry)
        self.assertIn("use concord_ipc::{FramedChannel, Token};\nuse concord_rpc::Server;", entry)
        self.assertNotIn("is_privileged()", entry)
        self.assertIn("privileged: false,", entry)
        with self.assertRaises(FileExistsError):
            android_compact.stage(self.source, self.output)

    def test_shared_cli_stays_unprivileged_with_unified_platform_import(self):
        self.write_checkout("use concord_platform::is_privileged;\n")
        android_compact.stage(self.source, self.output)
        entry = (self.output / "bins/desktop/src/shared.rs").read_text(encoding="utf-8")
        self.assertIn("privileged: false,", entry)
        self.assertNotIn("is_privileged", entry)
        self.assertIn("use concord_ipc::{FramedChannel, Token};\nuse concord_rpc::Server;", entry)
        self.assertIn("clashlite_concord_cli", entry)

    def test_ambiguous_or_changed_privilege_import_stops_packaging(self):
        legacy = "#[cfg(unix)]\nuse concord_platform::runs_as_root as is_privileged;\n"
        unified = "use concord_platform::is_privileged;\n"
        for case, declaration in (
            ("missing", ""),
            ("renamed", "use concord_platform::check_privileges as is_privileged;\n"),
            ("duplicate", unified * 2),
            ("mixed", legacy + unified),
            ("commented", "// " + unified),
            ("unknown_guard", "#[cfg(windows)]\n" + unified),
            ("comment_after_guard", "#[cfg(windows)]\n// conditional import\n" + unified),
            ("multiline_guard", "#[cfg(any(\n    windows,\n    unix,\n))]\n" + unified),
        ):
            with self.subTest(case=case):
                self.write_checkout(declaration)
                dest = self.output.with_name(case)
                with self.assertRaisesRegex(ValueError, "Concord layout changed"):
                    android_compact.stage(self.source, dest)
                self.assertFalse((dest / "bins/desktop/src/shared.rs").exists())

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

    def test_windows_retries_only_sccache_command_overflow_without_the_wrapper(self):
        # Cargo may use a global build.rustc-wrapper when RUSTC_WRAPPER is absent.
        env = dict(os.environ)
        env.pop("RUSTC_WRAPPER", None)
        command = [sys.executable, "-c", """
import os, sys
if os.getenv("RUSTC_WRAPPER") != "":
    print("sccache: caused by: filename too long (os error 206)", file=sys.stderr)
    sys.exit(101)
print("done", file=sys.stderr)
"""]
        with redirect_stderr(io.StringIO()) as log:
            android_compact.run_windows_cargo(command, self.source, env)
        self.assertNotIn("RUSTC_WRAPPER", env)
        self.assertIn("os error 206", log.getvalue())
        self.assertIn("done", log.getvalue())

    def test_windows_does_not_retry_other_failures_or_hide_a_second_failure(self):
        for message, expected in (("rustc: os error 206", 101), ("sccache: os error 2", 101),
                                  ("sccache: caused by: os error 206", 42)):
            with self.subTest(message=message), redirect_stderr(io.StringIO()):
                command = [sys.executable, "-c", """
import os, sys
print(sys.argv[1], file=sys.stderr)
sys.exit(42 if os.getenv("RUSTC_WRAPPER") == "" else 101)
""", message]
                with self.assertRaises(subprocess.CalledProcessError) as error:
                    android_compact.run_windows_cargo(command, self.source, {**os.environ, "RUSTC_WRAPPER": "sccache"})
                self.assertEqual(error.exception.returncode, expected)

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
