"""Offline unit tests for scripts/check.py."""
import contextlib
import io
from pathlib import Path
import sys
import unittest
from types import SimpleNamespace
from unittest.mock import patch

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import check


def _result(returncode=0, stdout="", stderr=""):
    return SimpleNamespace(returncode=returncode, stdout=stdout, stderr=stderr)


def _ok_runner(cargo_stdout=None, script_stderr=None):
    """Fake subprocess.run returning success for every step."""

    def fake_run(cmd, cwd=None, **_kwargs):
        if cmd[:2] == ["cargo", "test"]:
            return _result(stdout=cargo_stdout or (
                "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
                "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
                "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
            ))
        if "unittest" in cmd:
            # unittest writes its summary to stderr.
            return _result(stderr=script_stderr or "Ran 2 tests in 0.001s\n\nOK\n")
        return _result()

    return fake_run


class CheckScriptTests(unittest.TestCase):
    def _run_main(self, argv, fake_run):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with patch.object(check.subprocess, "run", side_effect=fake_run) as run:
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                code = check.main(argv)
        return code, stdout.getvalue(), stderr.getvalue(), run

    def test_build_steps_includes_all_required_precommit_gates(self):
        steps = dict(check.build_steps())
        self.assertIn("fmt", steps)
        self.assertIn("clippy", steps)
        self.assertIn("cargo-test", steps)
        self.assertIn("changelog-check", steps)
        self.assertIn("changelog-audit", steps)
        self.assertIn("changelog-preview", steps)
        self.assertIn("changelog-stable", steps)
        self.assertIn("diff-check", steps)
        self.assertIn("diff-check-staged", steps)
        self.assertIn("script:test_changelog.py", steps)
        self.assertIn("script:test_check.py", steps)
        for name in check.OFFLINE_SCRIPT_TESTS:
            self.assertIn(f"script:{name}", steps)
        self.assertNotIn("script:test_linux_egress.py", steps)
        self.assertNotIn("script:test_linux_recovery.py", steps)

    def test_offline_script_list_is_explicit_and_excludes_system_scripts(self):
        self.assertEqual(
            check.OFFLINE_SCRIPT_TESTS,
            (
                "test_changelog.py",
                "test_check.py",
                "test_packaging.py",
                "test_site_notes.py",
                "test_update_manifest.py",
            ),
        )

    def test_build_steps_scripts_only_returns_only_offline_script_steps(self):
        steps = check.build_steps(scripts_only=True)
        names = [name for name, _cmd in steps]
        self.assertEqual(
            names, [f"script:{name}" for name in check.OFFLINE_SCRIPT_TESTS]
        )
        for _name, cmd in steps:
            self.assertEqual(cmd[1:3], ["-m", "unittest"])
            self.assertTrue(cmd[-1].endswith(tuple(check.OFFLINE_SCRIPT_TESTS)))

    def test_script_membership_does_not_depend_on_file_content(self):
        with patch.object(Path, "read_text", return_value=""):
            steps = dict(check.build_steps())
        for name in check.OFFLINE_SCRIPT_TESTS:
            self.assertIn(f"script:{name}", steps)

    def test_build_steps_preserves_relative_order_of_existing_steps(self):
        names = [name for name, _cmd in check.build_steps()]
        existing = [
            "fmt",
            "clippy",
            "cargo-test",
            "changelog-check",
            "changelog-preview",
            "changelog-stable",
            "diff-check",
        ]
        positions = [names.index(name) for name in existing]
        self.assertEqual(positions, sorted(positions))
        self.assertLess(names.index("changelog-check"), names.index("changelog-audit"))
        self.assertLess(names.index("changelog-audit"), names.index("changelog-preview"))
        self.assertLess(names.index("diff-check"), names.index("diff-check-staged"))

    def test_skip_flags_remove_only_requested_steps(self):
        steps = dict(check.build_steps(skip_clippy=True, skip_tests=True, skip_scripts=True))
        self.assertNotIn("clippy", steps)
        self.assertNotIn("cargo-test", steps)
        self.assertFalse(any(k.startswith("script:") for k in steps))
        self.assertIn("fmt", steps)
        self.assertIn("diff-check", steps)
        self.assertIn("diff-check-staged", steps)

    def test_ui_layer_violations_flag_business_references(self):
        cases = {
            "use crate::ui::regions::node_region;": [1],
            "pub(crate) use crate::ui::components::*;": [1],
            "pub(in crate::ui) fn f() {}": [1],
            "mod ui { pub(crate) mod regions; }": [1],
            "let f = ui::regions::node_flag;": [1],
            "use crate::regions::node_region;\nuse crate::ui::x;": [2],
        }
        for source, lines in cases.items():
            with self.subTest(source=source):
                self.assertEqual(check.ui_layer_violations(source), lines)

    def test_ui_layer_violations_ignore_comments_strings_and_lifetimes(self):
        source = (
            "//! Reuses (`crate::ui::regions`) mention.\n"
            "// crate::ui::x\n"
            "/* crate::ui::y /* nested mod ui; */ still comment */\n"
            "let s = \"crate::ui::regions\";\n"
            "let raw = r#\"mod ui;\"#;\n"
            "let quote = '\"';\n"
            "fn f<'a>(x: &'a str) -> &'a str { x }\n"
            "use crate::regions::node_region;\n"
        )
        self.assertEqual(check.ui_layer_violations(source), [])

    def test_ui_layer_real_tree_is_clean(self):
        self.assertEqual(check.find_ui_layer_violations(), [])

    def test_count_executed_tests_sums_rust_targets(self):
        output = (
            "test result: ok. 0 passed; 0 failed; 0 ignored\n"
            "test result: ok. 5 passed; 0 failed; 0 ignored\n"
            "test result: FAILED. 2 passed; 1 failed; 0 ignored\n"
        )
        self.assertEqual(check.count_executed_tests("cargo-test", output), 8)
        self.assertEqual(
            check.count_executed_tests(
                "cargo-test", "test result: ok. 0 passed; 0 failed; 0 ignored\n"
            ),
            0,
        )
        self.assertEqual(check.count_executed_tests("cargo-test", "no summary"), 0)

    def test_count_executed_tests_for_script_and_non_test_steps(self):
        self.assertEqual(
            check.count_executed_tests("script:test_x.py", "Ran 3 tests in 0.001s\nOK\n"), 3
        )
        self.assertEqual(
            check.count_executed_tests("script:test_x.py", "Ran 0 tests in 0.000s\nOK\n"), 0
        )
        self.assertIsNone(check.count_executed_tests("fmt", "Ran 0 tests"))

    def test_pass_only_on_complete_success(self):
        # The 0-test Rust target must not fail this: the summed count is 8.
        code, stdout, _stderr, run = self._run_main([], _ok_runner())
        self.assertEqual(code, 0)
        self.assertIn("RESULT: PASS", stdout)
        self.assertIn("ALL CHECKS PASSED.", stdout)
        self.assertEqual(run.call_count, len(check.build_steps()))

    def test_partial_when_any_skip_flag_given(self):
        for argv in (
            ["--skip-clippy"],
            ["--skip-tests"],
            ["--skip-scripts"],
            ["--skip-clippy", "--skip-tests", "--skip-scripts"],
        ):
            with self.subTest(argv=argv):
                code, stdout, _stderr, _run = self._run_main(argv, _ok_runner())
                self.assertNotEqual(code, 0)
                self.assertIn("RESULT: PARTIAL", stdout)
                self.assertNotIn("RESULT: PASS", stdout)
                self.assertNotIn("ALL CHECKS PASSED.", stdout)

    def test_fail_stops_at_first_failure_and_preserves_exit_code(self):
        def fake_run(cmd, cwd=None, **_kwargs):
            return _result(returncode=3, stderr="boom\n")

        code, stdout, _stderr, run = self._run_main([], fake_run)
        self.assertEqual(code, 3)
        self.assertIn("RESULT: FAIL", stdout)
        self.assertEqual(run.call_count, 1)

    def test_blocked_when_tool_missing(self):
        def fake_run(cmd, cwd=None, **_kwargs):
            raise FileNotFoundError(2, "No such file or directory", "cargo")

        code, stdout, _stderr, run = self._run_main([], fake_run)
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: BLOCKED", stdout)
        self.assertEqual(run.call_count, 1)

    def test_blocked_when_script_listing_cannot_be_read(self):
        def fake_read_text(self, *args, **kwargs):
            if self.name.startswith("test_"):
                raise OSError("read failed")
            raise AssertionError("unexpected read")

        stdout = io.StringIO()
        with patch.object(Path, "read_text", fake_read_text):
            with patch.object(check.subprocess, "run") as run:
                with contextlib.redirect_stdout(stdout):
                    code = check.main([])
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: BLOCKED", stdout.getvalue())
        run.assert_not_called()

    def test_missing_script_suite_blocks_before_execution(self):
        with patch.object(check, "OFFLINE_SCRIPT_TESTS", ("test_no_such_suite.py",)):
            code, output, _, run = self._run_main([], _ok_runner())
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: BLOCKED", output)
        run.assert_not_called()

    def test_undecodable_test_output_blocks_gate(self):
        def unreadable(cmd, **kwargs):
            if cmd[:2] == ["cargo", "test"]:
                raise UnicodeError("invalid output")
            return _result()

        code, output, _, run = self._run_main([], unreadable)
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: BLOCKED", output)
        self.assertEqual(run.call_count, 3)

    def test_empty_rust_tests_fail_even_when_exit_zero(self):
        cargo_stdout = (
            "test result: ok. 0 passed; 0 failed; 0 ignored\n"
            "test result: ok. 0 passed; 0 failed; 0 ignored\n"
        )
        code, stdout, _stderr, run = self._run_main(
            [], _ok_runner(cargo_stdout=cargo_stdout)
        )
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: FAIL", stdout)
        # fmt, clippy, cargo-test ran; later steps must not run.
        self.assertEqual(run.call_count, 3)

    def test_empty_script_tests_fail_even_when_exit_zero(self):
        code, stdout, _stderr, _run = self._run_main(
            [], _ok_runner(script_stderr="Ran 0 tests in 0.000s\n\nOK\n")
        )
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: FAIL", stdout)

    def test_scripts_only_returns_zero_without_overall_pass(self):
        code, stdout, _stderr, run = self._run_main(["--scripts-only"], _ok_runner())
        self.assertEqual(code, 0)
        self.assertNotIn("RESULT: PASS", stdout)
        self.assertNotIn("ALL CHECKS PASSED.", stdout)
        self.assertEqual(run.call_count, len(check.OFFLINE_SCRIPT_TESTS))
        for call in run.call_args_list:
            cmd = call.args[0]
            self.assertIn("unittest", cmd)
            self.assertTrue(cmd[-1].endswith(tuple(check.OFFLINE_SCRIPT_TESTS)))

    def test_scripts_only_empty_script_tests_fail(self):
        code, stdout, _stderr, _run = self._run_main(
            ["--scripts-only"], _ok_runner(script_stderr="Ran 0 tests in 0.000s\n\nOK\n")
        )
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: FAIL", stdout)
        self.assertNotIn("RESULT: PASS", stdout)
        self.assertNotIn("ALL CHECKS PASSED.", stdout)

    def test_scripts_only_list_prints_only_script_steps(self):
        code, stdout, _stderr, run = self._run_main(
            ["--scripts-only", "--list"], _ok_runner()
        )
        self.assertEqual(code, 0)
        run.assert_not_called()
        self.assertIn("script:test_check.py:", stdout)
        self.assertNotIn("clippy:", stdout)
        self.assertNotIn("cargo-test:", stdout)
        self.assertNotIn("RESULT: PASS", stdout)
        self.assertNotIn("ALL CHECKS PASSED.", stdout)

    def test_list_has_no_side_effects_and_is_not_pass(self):
        code, stdout, _stderr, run = self._run_main(["--list"], _ok_runner())
        self.assertEqual(code, 0)
        run.assert_not_called()
        self.assertIn("clippy:", stdout)
        self.assertIn("changelog-audit:", stdout)
        self.assertIn("diff-check-staged:", stdout)
        self.assertNotIn("RESULT: PASS", stdout)
        self.assertNotIn("ALL CHECKS PASSED.", stdout)


if __name__ == "__main__":
    unittest.main()
