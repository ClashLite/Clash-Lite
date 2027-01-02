"""Offline unit tests for scripts/check.py."""
import contextlib
import io
import json
import re
from pathlib import Path
import sys
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import check
import check_changes


def _result(returncode=0, stdout="", stderr=""):
    return SimpleNamespace(returncode=returncode, stdout=stdout, stderr=stderr)


def _ok_runner(cargo_stdout=None, script_stderr=None):
    """Fake subprocess.run returning success for every step."""

    def fake_run(cmd, cwd=None, **_kwargs):
        if cmd[:3] == ["cargo", "nextest", "run"]:
            if cargo_stdout is not None:
                return _result(stdout=cargo_stdout)
            return _result(
                stderr="Summary [  0.123s] 7 tests run: 7 passed, 3 skipped\n"
            )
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
    def _run_main(self, argv, fake_run, nextest_available=False):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with patch.object(check, "has_nextest", return_value=nextest_available):
            with patch.object(check.subprocess, "run", side_effect=fake_run) as run:
                with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                    code = check.main(argv)
        return code, stdout.getvalue(), stderr.getvalue(), run

    def test_build_steps_includes_all_required_precommit_gates(self):
        steps = dict(check.build_steps())
        self.assertIn("fmt", steps)
        self.assertIn("ui-layer", steps)
        self.assertIn("unsafe-safety", steps)
        self.assertIn("clippy", steps)
        self.assertIn("cargo-test", steps)
        self.assertIn("changelog-check", steps)
        self.assertIn("website-sync", steps)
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

    def test_build_steps_clippy_and_cargo_test_run_across_workspace(self):
        # --workspace keeps members such as crates/clashlite-regions in the
        # full gate; without it cargo would only check the root package.
        steps = dict(check.build_steps(test_runner="cargo-test"))
        self.assertEqual(
            steps["clippy"],
            ["cargo", "clippy", "--locked", "--workspace", "--all-targets", "--", "-D", "warnings"],
        )
        self.assertEqual(
            steps["cargo-test"], ["cargo", "test", "--locked", "--workspace"]
        )

    def test_offline_script_list_is_explicit_and_excludes_system_scripts(self):
        self.assertEqual(
            check.OFFLINE_SCRIPT_TESTS,
            (
                "test_android.py",
                "test_android_compact.py",
                "test_android_release.py",
                "test_android_metrics.py",
                "test_android_routes.py",
                "test_changelog.py",
                "test_change_fragments.py",
                "test_file_ownership.py",
                "test_task_report.py",
                "test_verify_integration.py",
                "test_check.py",
                "test_packaging.py",
                "test_screenshot_compare.py",
                "test_site_notes.py",
                "test_website_sync.py",
                "test_task_tree.py",
                "test_tooling.py",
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
        # The full gate carries unsafe-safety as its own step; under
        # --scripts-only the suite itself enforces it via the real-tree
        # test in UnsafeSafetyTests below.
        self.assertNotIn("unsafe-safety", names)

    def test_scripts_only_rejects_any_skip_flag(self):
        with self.assertRaises(ValueError):
            check.build_steps(scripts_only=True, skip_tests=True)
        for flag in ("--skip-clippy", "--skip-tests", "--skip-scripts"):
            with self.subTest(flag=flag):
                with contextlib.redirect_stderr(io.StringIO()):
                    with self.assertRaises(SystemExit):
                        check.main(["--scripts-only", flag])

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
            if cmd[:2] == ["cargo", "test"] or cmd[:3] == ["cargo", "nextest", "run"]:
                raise UnicodeError("invalid output")
            return _result()

        code, output, _, run = self._run_main([], unreadable)
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: BLOCKED", output)
        self.assertEqual(run.call_count, 6)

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
        # fmt, ui-layer, cpui-check, unsafe-safety, clippy, cargo-test ran; later steps must not run.
        self.assertEqual(run.call_count, 6)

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


class UnsafeSafetyTests(unittest.TestCase):
    def _find_in_tree(self, files):
        with tempfile.TemporaryDirectory() as root:
            for rel, source in files.items():
                path = Path(root) / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(source, encoding="utf-8")
            return check.find_unsafe_safety_violations(root)

    def test_safety_comment_within_window_passes(self):
        cases = {
            "// SAFETY: pointers are valid for the call.\nunsafe { foo() }\n": [],
            "// SAFETY: first line of the explanation.\n// More detail.\n// Still covered.\nunsafe { foo() }\n": [],
            "// SAFETY: the buffer outlives the call.\nlet value = unsafe { foo() };\n": [],
            "// SAFETY: split statement.\nlet value =\n    unsafe { foo() };\n": [],
            "/* SAFETY: same line covers the block. */ unsafe { foo() }\n": [],
        }
        for source in cases:
            with self.subTest(source=source):
                self.assertEqual(check.unsafe_safety_violations(source), [])

    def test_bare_unsafe_block_fails_with_line_number(self):
        self.assertEqual(check.unsafe_safety_violations("unsafe { foo() }\n"), [1])
        self.assertEqual(
            check.unsafe_safety_violations("fn f() {}\nunsafe { foo() }\n"), [2]
        )

    def test_safety_comment_outside_window_does_not_cover(self):
        source = (
            "// SAFETY: covers only the statement right below it.\n"
            "let a = 1;\n"
            "let b = 2;\n"
            "let c = 3;\n"
            "let d = 4;\n"
            "let e = 5;\n"
            "unsafe { foo() }\n"
        )
        self.assertEqual(check.unsafe_safety_violations(source), [7])

    def test_pseudo_unsafe_in_comments_and_strings_is_ignored(self):
        source = (
            "// unsafe { mentioned in a line comment }\n"
            "let text = \"unsafe { mentioned in a string }\";\n"
            "let raw = r#\"unsafe { mentioned in a raw string }\"#;\n"
            "/* unsafe { mentioned in a block comment } */\n"
            "let brace = '{';\n"
        )
        self.assertEqual(check.unsafe_safety_violations(source), [])

    def test_unsafe_declarations_are_not_blocks(self):
        source = (
            "unsafe fn helper() {}\n"
            "unsafe impl Send for Thing {}\n"
            "unsafe extern \"C\" { fn foreign(); }\n"
        )
        self.assertEqual(check.unsafe_safety_violations(source), [])

    def test_cfg_test_blocks_are_ignored_but_following_code_is_not(self):
        cases = {
            (
                "#[cfg(test)]\n"
                "mod tests {\n"
                "    fn t() { unsafe { foo() } }\n"
                "}\n"
                "// SAFETY: production block.\n"
                "unsafe { bar() }\n"
            ): [],
            (
                "#[cfg(test)]\n"
                "fn helper() { unsafe { foo() } }\n"
                "unsafe { bar() }\n"
            ): [3],
            "#[cfg(any(test, debug_assertions))]\nmod tests { unsafe { foo() } }\n": [],
            "#[cfg(test)]\nmod tests;\nunsafe { foo() }\n": [3],
        }
        for source, lines in cases.items():
            with self.subTest(source=source):
                self.assertEqual(check.unsafe_safety_violations(source), lines)

    def test_find_flags_bare_blocks_in_non_allowlisted_files(self):
        violations = self._find_in_tree(
            {"src/business.rs": "unsafe { foo() }\nunsafe { bar() }\n"}
        )
        self.assertEqual(len(violations), 2)
        self.assertTrue(violations[0].startswith("src/business.rs:1:"), violations)
        self.assertTrue(violations[1].startswith("src/business.rs:2:"), violations)

    def test_find_allowlist_cap_passes_at_cap_and_fails_beyond(self):
        three = "unsafe { a() }\nunsafe { b() }\nunsafe { c() }\n"
        self.assertEqual(
            self._find_in_tree({"src/alloc_probe.rs": three, "crates/x/lib.rs": "// ok\n"}),
            [],
        )
        violations = self._find_in_tree(
            {"src/alloc_probe.rs": three + "unsafe { d() }\n"}
        )
        self.assertEqual(len(violations), 1)
        self.assertTrue(violations[0].startswith("src/alloc_probe.rs:4:"), violations)

    def test_find_ignores_external_test_files(self):
        violations = self._find_in_tree(
            {
                "src/feature/tests.rs": "unsafe { foo() }\n",
                "src/feature/watch_tests.rs": "unsafe { foo() }\n",
                "src/tests/helper.rs": "unsafe { foo() }\n",
            }
        )
        self.assertEqual(violations, [])

    def test_unsafe_safety_check_flag_reports_path_and_line_on_failure(self):
        message = "src/example.rs:7: unsafe block without // SAFETY: within 5 lines above"
        stderr = io.StringIO()
        with patch.object(
            check, "find_unsafe_safety_violations", return_value=[message]
        ):
            with contextlib.redirect_stderr(stderr):
                code = check.main(["--unsafe-safety-check"])
        self.assertEqual(code, 1)
        self.assertIn(message, stderr.getvalue())

    def test_unsafe_safety_check_flag_passes_when_clean(self):
        with patch.object(check, "find_unsafe_safety_violations", return_value=[]):
            self.assertEqual(check.main(["--unsafe-safety-check"]), 0)

    def test_unsafe_safety_real_tree_is_clean_and_allowlist_matches_counts(self):
        self.assertEqual(check.find_unsafe_safety_violations(), [])
        for rel, (cap, reason) in sorted(check._UNSAFE_BARE_ALLOWLIST.items()):
            with self.subTest(rel=rel):
                self.assertTrue(reason)
                self.assertGreater(cap, 0)
                path = check.ROOT / rel
                self.assertTrue(path.is_file())
                bare = check.unsafe_safety_violations(
                    path.read_text(encoding="utf-8")
                )
                self.assertEqual(len(bare), cap)


class CheckChangesTests(unittest.TestCase):
    def test_parse_name_status_z_handles_rename_delete_and_odd_paths(self):
        data = b"M\x00src/a b.rs\x00D\x00old.rs\x00R100\x00old name.rs\x00new\nname.rs\x00"
        self.assertEqual(
            check_changes.parse_name_status_z(data),
            [
                check_changes.Change("M", "src/a b.rs"),
                check_changes.Change("D", "old.rs"),
                check_changes.Change("R", "new\nname.rs", "old name.rs"),
            ],
        )

    def test_parse_untracked_z_and_merge_dedupes(self):
        changes = check_changes.merge_changes(
            check_changes.parse_untracked_z(b"a\nb.rs\x00c.rs\x00"),
            [check_changes.Change("U", "c.rs"), check_changes.Change("M", "c.rs")],
        )
        self.assertEqual([c.path for c in changes], ["a\nb.rs", "c.rs", "c.rs"])

    def test_collect_changes_merges_four_git_sources_with_z(self):
        payloads = {
            "unstaged": b"M\x00scripts/check.py\x00",
            "staged": b"R100\x00old.py\x00scripts/new.py\x00",
            "untracked": b"notes\nfile.txt\x00",
            "base": b"A\x00src/features/nodes/regions.rs\x00",
        }

        def fake_run(cmd, cwd=None, **_kw):
            if "rev-parse" in cmd:
                return SimpleNamespace(returncode=0, stdout=b"0" * 40 + b"\n", stderr=b"")
            if "ls-files" in cmd:
                body = payloads["untracked"]
            elif "--cached" in cmd:
                body = payloads["staged"]
            elif "HEAD~1" in cmd:
                body = payloads["base"]
            else:
                body = payloads["unstaged"]
            return SimpleNamespace(returncode=0, stdout=body, stderr=b"")

        with patch.object(check_changes.subprocess, "run", side_effect=fake_run) as run:
            changes = check_changes.collect_changes(base="HEAD~1")
        self.assertEqual(run.call_count, 5)
        self.assertTrue(
            any(call.args[0][-2:] == ["HEAD~1", "HEAD"] for call in run.call_args_list)
        )
        self.assertTrue(any("rev-parse" in call.args[0] for call in run.call_args_list))
        for call in run.call_args_list[1:]:
            self.assertIn("-z", call.args[0])
        self.assertIn(check_changes.Change("M", "scripts/check.py"), changes)
        self.assertIn(check_changes.Change("R", "scripts/new.py", "old.py"), changes)
        self.assertIn(check_changes.Change("U", "notes\nfile.txt"), changes)
        self.assertIn(check_changes.Change("A", "src/features/nodes/regions.rs"), changes)

    def test_collect_rejects_injected_base_without_running_git(self):
        with patch.object(check_changes.subprocess, "run") as run:
            for bad in ("--upload-pack=x", "-h", "HEAD..main", "HEAD main", "", "main:evil"):
                with self.subTest(base=bad):
                    with self.assertRaises(check_changes.ChangeError):
                        check_changes.collect_changes(base=bad)
        run.assert_not_called()

    def test_collect_rejects_unknown_commit_base(self):
        seen = []

        def fake_run(cmd, cwd=None, **_kw):
            seen.append(cmd)
            return SimpleNamespace(returncode=1, stdout=b"", stderr=b"unknown\n")

        with patch.object(check_changes.subprocess, "run", side_effect=fake_run):
            with self.assertRaises(check_changes.ChangeError):
                check_changes.collect_changes(base="no-such-ref")
        self.assertTrue(all("rev-parse" in cmd for cmd in seen))

    def _plan(self, changes):
        return check_changes.plan_changes(
            changes,
            script_tests=check.OFFLINE_SCRIPT_TESTS,
            has_rust_tests=lambda p: p == "src/features/nodes/regions.rs",
        )

    def test_plan_targets_only_safely_mapped_scripts(self):
        plan = self._plan([check_changes.Change("M", "scripts/check.py")])
        self.assertEqual(plan.mode, "targeted")
        self.assertEqual(plan.script_tests, ("test_check.py",))
        plan = self._plan([check_changes.Change("U", "scripts/check_changes.py")])
        self.assertEqual(plan.script_tests, ("test_check.py",))
        plan = self._plan([check_changes.Change("M", "scripts/test_changelog.py")])
        self.assertEqual(plan.script_tests, ("test_changelog.py",))

    def test_platform_build_scripts_select_their_owning_suites(self):
        for script, target in (
            ("installer", "test_packaging.py"),
            ("desktop_ci", "test_packaging.py"),
            ("android_ci", "test_android.py"),
            ("android_release", "test_android_release.py"),
            ("ci_targets", "test_check.py"),
            ("check_website_sync", "test_website_sync.py"),
        ):
            with self.subTest(script=script):
                changes = [check_changes.Change("M", f"scripts/{script}.py")]
                plan = self._plan(changes)
                self.assertEqual(plan.mode, "targeted")
                self.assertEqual(plan.script_tests, (target,))
                # An unavailable suite must fall back to the full check.
                self.assertEqual(check_changes.plan_changes(changes, script_tests=()).mode, "full")

    def test_companion_files_select_owning_suites_once(self):
        plan = self._plan([check_changes.Change("M", path) for path in (
            "ChangeLog.md", "locales/en.json", "locales/zh-CN.json",
            "src/ui/pages/groups.rs", "src/ui/tests.rs",
            "src/features/network/actions.rs", "src/subscriptions/links.rs",
            "scripts/package.py", "scripts/task_tree.py", "scripts/bench/screenshots.py",
        )])
        self.assertEqual(plan.mode, "targeted")
        self.assertEqual([t.filter for t in plan.cargo_targets],
                         ["i18n::", "ui::", "features::network::", "subscriptions::"])
        self.assertEqual(plan.script_tests, ("test_changelog.py", "test_packaging.py",
                                             "test_task_tree.py", "test_tooling.py"))
        self.assertIn("changelog-check", dict(check._targeted_steps(plan, "cargo-test")))

    def test_plan_targets_rust_leaf_with_tests_and_integration_file(self):
        plan = self._plan([check_changes.Change("M", "src/features/nodes/regions.rs")])
        self.assertEqual(plan.mode, "targeted")
        self.assertEqual(plan.cargo_targets[0].filter, "features::nodes::regions")
        plan = self._plan([check_changes.Change("A", "tests/it_foo.rs")])
        self.assertEqual(plan.cargo_targets[0].test_target, "it_foo")

    def test_plan_falls_back_for_shared_unknown_empty_delete_rename_and_zero_match(self):
        cases = [
            [],
            [check_changes.Change("M", "src/session.rs")],  # shared top-level module
            [check_changes.Change("M", "src/features/nodes/mod.rs")],  # wiring
            [check_changes.Change("M", "docs/GUIDE.md")],  # unknown
            [check_changes.Change("M", "scripts/unmapped.py")],  # zero-match
            [check_changes.Change("D", "scripts/check.py")],  # deletion
            [check_changes.Change("R", "src/features/nodes/regions.rs", "src/features/nodes/old.rs")],
            [check_changes.Change("M", "src/features/nodes/other.rs")],  # no tests found
            [check_changes.Change("M", "tests/support/helper.rs")],  # not a direct child
        ]
        for changes in cases:
            with self.subTest(changes=changes):
                self.assertEqual(self._plan(changes).mode, "full")

    def test_member_sources_and_service_siblings_use_their_own_suites(self):
        for package in check_changes.MEMBER_SUITES:
            plan = self._plan([check_changes.Change("M", f"crates/{package}/src/lib.rs")])
            self.assertEqual(plan.cargo_targets, (check_changes.CargoTarget(package=package),))
        for module in ("service", "network"):
            plan = self._plan([check_changes.Change("M", f"src/{module}/tests.rs")])
            self.assertEqual(plan.cargo_targets[0].filter, module + "::")

    def test_unmapped_members_and_shared_manifests_use_full_gate(self):
        for path in (
            "crates/clashlite-regions/Cargo.toml",
            "crates/other/src/nodes/regions.rs",
        ):
            with self.subTest(path=path):
                plan = self._plan([check_changes.Change("M", path)])
                self.assertEqual(plan.mode, "full")
                self.assertIn(f"shared:{path}", plan.reasons)

    def test_plan_routes_clashlite_common_to_its_own_package_target(self):
        # clashlite-common is routed explicitly to its own package test
        # target (cargo test -p clashlite-common), not the full gate.
        for path in (
            "crates/clashlite-common/src/lib.rs",
            "crates/clashlite-common/Cargo.toml",
        ):
            with self.subTest(path=path):
                plan = self._plan([check_changes.Change("M", path)])
                self.assertEqual(plan.mode, "targeted")
                self.assertEqual(len(plan.cargo_targets), 1)
                self.assertEqual(plan.cargo_targets[0].package, "clashlite-common")
                self.assertEqual(
                    plan.cargo_targets[0],
                    check_changes.CargoTarget(package="clashlite-common"),
                )
                cargo_steps = check._targeted_steps(plan, test_runner="cargo-test")
                self.assertEqual(
                    cargo_steps,
                    [("cargo-test:pkg:clashlite-common", ["cargo", "test", "--locked", "-p", "clashlite-common"])],
                )
                nextest_steps = check._targeted_steps(plan, test_runner="nextest")
                self.assertEqual(
                    nextest_steps,
                    [("cargo-test:pkg:clashlite-common", ["cargo", "nextest", "run", "--locked", "-p", "clashlite-common"])],
                )

    def test_redaction_distinguishes_repo_from_home(self):
        home = Path.home()
        if home == home.parent:
            self.skipTest("no distinct home prefix")
        root = home / "source"
        self.assertEqual(check_changes.redact_output(f"{root} {home}", root), "<repo> <home>")

    def test_redact_and_error_location(self):
        out = check_changes.redact_output(
            "at /Users/alice/repo/x.py token=supersecret Bearer abc123 C:\\Users\\alice\\y"
        )
        self.assertNotIn("alice", out)
        self.assertNotIn("supersecret", out)
        self.assertNotIn("abc123", out)
        loc = check_changes.find_error_location('File "/Users/alice/x.py", line 7, in f')
        self.assertIn("x.py:7", loc)

    def test_redact_authorization_bearer_and_url_credentials(self):
        out = check_changes.redact_output(
            "Authorization: Bearer abc123 https://user:pw123@example.com/x"
            " git@x token=tokengone https://onlyuser@host/y"
        )
        for leaked in ("abc123", "pw123", "user:pw123", "tokengone", "onlyuser"):
            self.assertNotIn(leaked, out)
        self.assertIn("Authorization: Bearer <redacted>", out)
        self.assertIn("https://<redacted>@example.com/x", out)

    def test_rust_arrow_error_location_wins_and_is_redacted(self):
        out = 'File "/Users/alice/x.py", line 7, in f\nerror: boom\n --> src/main.rs:42:9\n'
        loc = check_changes.find_error_location(out)
        self.assertEqual(loc, "src/main.rs:42")
        loc = check_changes.find_error_location(" --> /Users/alice/src/main.rs:42:9\n")
        self.assertNotIn("alice", loc)
        self.assertTrue(loc.endswith("src/main.rs:42"))

    def test_count_executed_tests_accepts_targeted_cargo_names(self):
        out = "test result: ok. 3 passed; 1 failed; 0 ignored\n"
        self.assertEqual(check.count_executed_tests("cargo-test:features::x", out), 4)


class ChangedMainTests(unittest.TestCase):
    def _run_changed(self, argv, changes, fake_run, nextest_available=False):
        stdout, stderr = io.StringIO(), io.StringIO()
        with patch.object(check.check_changes, "collect_changes", return_value=changes):
            with patch.object(check, "has_nextest", return_value=nextest_available):
                with patch.object(check.subprocess, "run", side_effect=fake_run) as run:
                    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                        code = check.main(argv)
        return code, stdout.getvalue(), run

    def test_changed_targeted_script_never_reports_overall_pass(self):
        changes = [check_changes.Change("M", "scripts/check.py")]
        code, out, run = self._run_changed(["--changed"], changes, _ok_runner())
        self.assertEqual(code, 0)
        self.assertEqual(run.call_count, 2)
        self.assertIn("unittest", run.call_args_list[0].args[0])
        self.assertTrue(run.call_args_list[0].args[0][-1].endswith("test_check.py"))
        self.assertTrue(run.call_args.args[0][-1].endswith("check_website_sync.py"))
        self.assertIn("TARGETED-OK", out)
        self.assertNotIn("ALL CHECKS PASSED.", out)
        self.assertNotIn("RESULT: PASS", out)

    def test_changed_unknown_path_falls_back_to_full_gate(self):
        changes = [check_changes.Change("M", "unknown/file.txt")]
        code, out, run = self._run_changed(["--changed"], changes, _ok_runner())
        self.assertEqual(code, 0)
        self.assertEqual(run.call_count, len(check.build_steps()))
        self.assertIn("ALL CHECKS PASSED.", out)

    def test_changed_member_manifest_falls_back_to_full_workspace_gate(self):
        changes = [check_changes.Change("M", "crates/clashlite-regions/Cargo.toml")]
        code, out, run = self._run_changed(["--changed"], changes, _ok_runner())
        self.assertEqual(code, 0)
        self.assertEqual(run.call_count, len(check.build_steps()))
        commands = [call.args[0] for call in run.call_args_list]
        self.assertIn(
            ["cargo", "clippy", "--locked", "--workspace", "--all-targets", "--", "-D", "warnings"],
            commands,
        )
        self.assertIn(["cargo", "test", "--locked", "--workspace"], commands)
        self.assertIn("ALL CHECKS PASSED.", out)

    def test_changed_list_is_targeted_and_runs_nothing(self):
        changes = [check_changes.Change("M", "scripts/check.py")]
        code, out, run = self._run_changed(["--changed", "--list"], changes, _ok_runner())
        self.assertEqual(code, 0)
        run.assert_not_called()
        self.assertIn("mode: targeted", out)
        self.assertIn("script:test_check.py:", out)
        self.assertNotIn("clippy:", out)

    def test_changed_json_single_object_with_redacted_log(self):
        def fake_run(cmd, **_kw):
            return _result(
                stderr="Ran 2 tests\nOK token=supersecret /Users/alice/repo/x\n"
            )

        changes = [check_changes.Change("M", "scripts/check_changes.py")]
        code, out, run = self._run_changed(["--changed", "--json"], changes, fake_run)
        self.assertEqual(code, 0)
        self.assertEqual(out.strip().count("\n"), 0)
        payload = json.loads(out)
        self.assertEqual(payload["result"], "TARGETED-OK")
        self.assertFalse(payload["overall_pass"])
        self.assertEqual(payload["mode"], "targeted")
        self.assertEqual(len(payload["steps"]), 2)
        self.assertEqual(payload["steps"][1]["name"], "website-sync")
        step = payload["steps"][0]
        self.assertEqual(step["tests"], 2)
        self.assertGreaterEqual(step["duration_s"], 0)
        self.assertEqual(step["status"], "ok")
        raw_log_path = step["log_path"]
        # On Windows temp files live under %USERPROFILE%, so JSON redacts the
        # home prefix to `<home>`. Resolve it back when opening the temp file.
        if raw_log_path.startswith("<home>"):
            raw_log_path = str(Path.home()) + raw_log_path[len("<home>") :]
        log = Path(raw_log_path)
        try:
            content = log.read_text(encoding="utf-8")
        finally:
            log.unlink(missing_ok=True)
        self.assertNotIn("supersecret", content)
        self.assertNotIn("alice", content)

    def test_json_failure_reports_error_location(self):
        def fake_run(cmd, **_kw):
            return _result(
                returncode=1,
                stderr='File "/Users/alice/x.py", line 7, in <module>\nAssertionError\n',
            )

        changes = [check_changes.Change("M", "scripts/check.py")]
        code, out, _run = self._run_changed(["--changed", "--json"], changes, fake_run)
        self.assertEqual(code, 1)
        payload = json.loads(out)
        self.assertEqual(payload["result"], "FAIL")
        self.assertEqual(payload["steps"][0]["status"], "failed")
        self.assertIn("x.py:7", payload["steps"][0]["error_location"])

    def test_json_full_pass_is_single_json(self):
        stdout = io.StringIO()
        with patch.object(check.subprocess, "run", side_effect=_ok_runner()):
            with contextlib.redirect_stdout(stdout):
                code = check.main(["--json"])
        self.assertEqual(code, 0)
        self.assertEqual(stdout.getvalue().strip().count("\n"), 0)
        payload = json.loads(stdout.getvalue())
        self.assertEqual(payload["result"], "PASS")
        self.assertTrue(payload["overall_pass"])
        self.assertEqual(len(payload["steps"]), len(check.build_steps()))

    def test_nextest_exit_four_retries_only_confirmed_empty_selection(self):
        for summary, expected in (("Summary [ 0.1s] 0 tests run: 0 passed", 0),
                                  ("runner error", 4)):
            def run(cmd, **kwargs):
                if "ui::" in cmd:
                    return _result(returncode=4, stderr=summary)
                return _ok_runner()(cmd)

            changes = [check_changes.Change("M", "src/ui/pages/groups.rs")]
            code, out, _ = self._run_changed(["--changed"], changes, run, True)
            self.assertEqual(code, expected)
            self.assertEqual("ALL CHECKS PASSED." in out, expected == 0)

    def test_changed_zero_tests_falls_back_once_to_full_gate(self):
        ok = _ok_runner()
        calls = {"n": 0}

        def fake_run(cmd, **_kw):
            calls["n"] += 1
            if calls["n"] == 1:
                return _result(stderr="Ran 0 tests\nOK\n")
            return ok(cmd)

        changes = [check_changes.Change("M", "scripts/check.py")]
        code, out, run = self._run_changed(["--changed"], changes, fake_run)
        self.assertEqual(code, 0)
        self.assertIn("ALL CHECKS PASSED.", out)
        self.assertEqual(run.call_count, 1 + len(check.build_steps()))

    def test_changed_zero_tests_in_full_gate_does_not_loop(self):
        def fake_run(cmd, **_kw):
            if cmd[:2] == ["cargo", "test"]:
                return _result(stdout="test result: ok. 0 passed; 0 failed; 0 ignored\n")
            if "unittest" in cmd:
                return _result(stderr="Ran 0 tests\nOK\n")
            return _result()

        changes = [check_changes.Change("M", "scripts/check.py")]
        code, out, run = self._run_changed(["--changed"], changes, fake_run)
        self.assertEqual(code, check._EXIT_EMPTY_TESTS)
        self.assertNotIn("ALL CHECKS PASSED.", out)
        self.assertLessEqual(run.call_count, 1 + len(check.build_steps()))

    def test_base_option_injection_rejected_by_parser(self):
        for bad in ("--upload-pack=x", "HEAD..main", "", "HEAD main"):
            with self.subTest(base=bad):
                with contextlib.redirect_stderr(io.StringIO()):
                    with self.assertRaises(SystemExit):
                        check.main(["--changed", f"--base={bad}"])

    def test_json_command_redacts_user_paths(self):
        changes = [check_changes.Change("M", "scripts/check.py")]
        code, out, _run = self._run_changed(
            ["--changed", "--json"], changes, _ok_runner()
        )
        self.assertEqual(code, 0)
        payload = json.loads(out)
        for part in payload["steps"][0]["command"]:
            self.assertNotIn(str(check.ROOT), part)
            self.assertNotIn("/Users/", part)
            self.assertNotIn(str(Path.home()), part)

    def test_json_list_writes_no_log_and_runs_nothing(self):
        changes = [check_changes.Change("M", "scripts/check.py")]
        code, out, run = self._run_changed(
            ["--changed", "--json", "--list"], changes, _ok_runner()
        )
        self.assertEqual(code, 0)
        run.assert_not_called()
        payload = json.loads(out)
        self.assertEqual(payload["result"], "LIST")
        self.assertFalse(payload["overall_pass"])
        self.assertTrue(payload["steps"])
        self.assertTrue(all(s["log_path"] is None for s in payload["steps"]))


class NextestRunnerTests(unittest.TestCase):
    def _run_main(self, argv, fake_run, nextest_available=False):
        stdout, stderr = io.StringIO(), io.StringIO()
        with patch.object(check, "has_nextest", return_value=nextest_available):
            with patch.object(check.subprocess, "run", side_effect=fake_run) as run:
                with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                    code = check.main(argv)
        return code, stdout.getvalue(), stderr.getvalue(), run

    def _run_changed(self, argv, changes, fake_run, nextest_available=False):
        stdout, stderr = io.StringIO(), io.StringIO()
        with patch.object(check.check_changes, "collect_changes", return_value=changes):
            with patch.object(check, "has_nextest", return_value=nextest_available):
                with patch.object(check.subprocess, "run", side_effect=fake_run) as run:
                    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                        code = check.main(argv)
        return code, stdout.getvalue(), stderr.getvalue(), run

    @staticmethod
    def _commands(run):
        return [call.args[0] for call in run.call_args_list]

    def test_has_nextest_uses_shutil_which(self):
        with patch.object(check.shutil, "which", return_value="/usr/bin/cargo-nextest") as which:
            self.assertTrue(check.has_nextest())
        which.assert_called_once_with("cargo-nextest")
        with patch.object(check.shutil, "which", return_value=None):
            self.assertFalse(check.has_nextest())

    def test_auto_detected_nextest_builds_nextest_command(self):
        with patch.object(check, "has_nextest", return_value=True):
            self.assertEqual(check.resolve_test_runner("auto"), "nextest")
            steps = dict(check.build_steps())
        self.assertEqual(
            steps["cargo-test"],
            ["cargo", "nextest", "run", "--locked", "--workspace"],
        )

    def test_auto_detected_main_uses_nextest_without_fallback_notice(self):
        code, out, err, run = self._run_main([], _ok_runner(), nextest_available=True)
        self.assertEqual(code, 0)
        self.assertIn("RESULT: PASS", out)
        self.assertIn(
            ["cargo", "nextest", "run", "--locked", "--workspace"], self._commands(run)
        )
        self.assertNotIn("falling back to cargo test", out + err)

    def test_auto_missing_falls_back_to_cargo_test_and_logs(self):
        with patch.object(check, "has_nextest", return_value=False):
            steps = dict(check.build_steps())
        self.assertEqual(
            steps["cargo-test"], ["cargo", "test", "--locked", "--workspace"]
        )
        code, out, _err, run = self._run_main([], _ok_runner())
        self.assertEqual(code, 0)
        self.assertIn("cargo-nextest not found; falling back to cargo test", out)
        self.assertIn(
            ["cargo", "test", "--locked", "--workspace"], self._commands(run)
        )
        self.assertNotIn(
            ["cargo", "nextest", "run", "--locked", "--workspace"], self._commands(run)
        )

    def test_explicit_test_runner_switches_command(self):
        with patch.object(check, "has_nextest", return_value=False):
            self.assertEqual(
                dict(check.build_steps(test_runner="nextest"))["cargo-test"],
                ["cargo", "nextest", "run", "--locked", "--workspace"],
            )
        with patch.object(check, "has_nextest", return_value=True):
            self.assertEqual(
                dict(check.build_steps(test_runner="cargo-test"))["cargo-test"],
                ["cargo", "test", "--locked", "--workspace"],
            )
        code, _out, _err, run = self._run_main(
            ["--test-runner", "cargo-test"], _ok_runner(), nextest_available=True
        )
        self.assertEqual(code, 0)
        self.assertIn(
            ["cargo", "test", "--locked", "--workspace"], self._commands(run)
        )
        code, _out, _err, run = self._run_main(
            ["--test-runner", "nextest"], _ok_runner(), nextest_available=True
        )
        self.assertEqual(code, 0)
        self.assertIn(
            ["cargo", "nextest", "run", "--locked", "--workspace"], self._commands(run)
        )

    def test_explicit_nextest_missing_is_blocked_before_running(self):
        code, out, err, run = self._run_main(
            ["--test-runner", "nextest"], _ok_runner(), nextest_available=False
        )
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: BLOCKED", out)
        self.assertIn("cargo-nextest not found", err)
        run.assert_not_called()

    def test_changed_nextest_filter_and_test_target_commands(self):
        plan = check_changes.Plan(
            "targeted",
            (),
            (),
            (),
            (
                check_changes.CargoTarget(filter="features::x"),
                check_changes.CargoTarget(test_target="mytest"),
            ),
        )
        steps = dict(check._targeted_steps(plan, test_runner="nextest"))
        self.assertEqual(
            steps["cargo-test:features::x"],
            ["cargo", "nextest", "run", "--locked", "--workspace", "features::x"],
        )
        self.assertEqual(
            steps["cargo-test:test:mytest"],
            ["cargo", "nextest", "run", "--locked", "--test", "mytest"],
        )
        cargo_steps = dict(check._targeted_steps(plan, test_runner="cargo-test"))
        self.assertEqual(
            cargo_steps["cargo-test:features::x"],
            ["cargo", "test", "--locked", "features::x"],
        )
        changes = [check_changes.Change("M", "tests/mytest.rs")]
        code, out, _err, run = self._run_changed(
            ["--changed", "--test-runner", "nextest"],
            changes,
            _ok_runner(),
            nextest_available=True,
        )
        self.assertEqual(code, 0)
        self.assertIn("TARGETED-OK", out)
        self.assertIn(
            ["cargo", "nextest", "run", "--locked", "--test", "mytest"],
            self._commands(run),
        )

    def test_parse_nextest_summary_counts(self):
        cases = [
            (
                "Summary [ 12.345s] 725 tests run: 725 passed, 49 skipped\n",
                {"passed": 725, "failed": 0, "ignored": 49, "tests": 725},
            ),
            (
                "Summary [   1.000s] 10 tests run: 7 passed, 2 failed, 1 skipped\n",
                {"passed": 7, "failed": 2, "ignored": 1, "tests": 9},
            ),
            (
                "Summary [   0.001s] 0 tests run: 0 passed, 0 skipped\n",
                {"passed": 0, "failed": 0, "ignored": 0, "tests": 0},
            ),
            (
                "Summary [   0.100s] 1 test run: 1 passed\n",
                {"passed": 1, "failed": 0, "ignored": 0, "tests": 1},
            ),
            (
                "\x1b[32mSummary\x1b[0m [ 12.345s] \x1b[32m725 tests run: "
                "725 passed, 49 skipped\x1b[0m\n",
                {"passed": 725, "failed": 0, "ignored": 49, "tests": 725},
            ),
        ]
        for output, expected in cases:
            with self.subTest(output=output):
                self.assertEqual(check.parse_test_counts(output), expected)
                self.assertEqual(
                    check.count_executed_tests("cargo-test", output), expected["tests"]
                )
                parsed = check.parse_nextest_summary(output)
                self.assertIsNotNone(parsed)
                self.assertEqual(parsed["passed"], expected["passed"])
                self.assertEqual(parsed["failed"], expected["failed"])
                self.assertEqual(parsed["skipped"], expected["ignored"])

    def test_parse_nextest_summary_empty_and_cargo_fallback(self):
        self.assertIsNone(check.parse_nextest_summary(""))
        self.assertIsNone(check.parse_nextest_summary("no summary\n"))
        self.assertEqual(
            check.parse_test_counts(""),
            {"passed": 0, "failed": 0, "ignored": 0, "tests": 0},
        )
        self.assertEqual(check.count_executed_tests("cargo-test", ""), 0)
        cargo = (
            "test result: ok. 5 passed; 0 failed; 3 ignored\n"
            "test result: FAILED. 2 passed; 1 failed; 0 ignored\n"
        )
        self.assertEqual(
            check.parse_test_counts(cargo),
            {"passed": 7, "failed": 1, "ignored": 3, "tests": 8},
        )

    def test_nextest_zero_tests_fail_empty_gate(self):
        code, out, _err, _run = self._run_main(
            ["--test-runner", "nextest"],
            _ok_runner(
                cargo_stdout="Summary [  0.001s] 0 tests run: 0 passed, 0 skipped\n"
            ),
            nextest_available=True,
        )
        self.assertNotEqual(code, 0)
        self.assertIn("RESULT: FAIL", out)

    def test_json_nextest_counts_match_cargo_semantics(self):
        code, out, _err, _run = self._run_main(
            ["--test-runner", "nextest", "--json"],
            _ok_runner(
                cargo_stdout="Summary [ 12.345s] 725 tests run: 725 passed, 49 skipped\n"
            ),
            nextest_available=True,
        )
        self.assertEqual(code, 0)
        self.assertEqual(out.strip().count("\n"), 0)
        payload = json.loads(out)
        step = next(s for s in payload["steps"] if s["name"] == "cargo-test")
        self.assertEqual(step["tests"], 725)
        self.assertEqual(step["passed"], 725)
        self.assertEqual(step["failed"], 0)
        self.assertEqual(step["ignored"], 49)


_PR_TRIGGER_NAMES = frozenset({"pull_request", "pull_request_target"})
_WORKFLOW_ON_RE = re.compile(r"^(?:on|\"on\"|'on')\s*:\s*(.*?)\s*$")


def _strip_yaml_comment(value):
    """Drop a YAML trailing comment, ignoring `#` inside quotes."""
    in_single = in_double = False
    for idx, ch in enumerate(value):
        if ch == "'" and not in_double:
            in_single = not in_single
        elif ch == '"' and not in_single:
            in_double = not in_double
        elif ch == "#" and not in_single and not in_double:
            if idx == 0 or value[idx - 1] in " \t":
                return value[:idx].rstrip()
    return value


def _unquote_yaml(token):
    token = token.strip().strip(",")
    if len(token) >= 2 and token[0] == token[-1] and token[0] in "\"'":
        return token[1:-1].strip()
    return token.split()[0] if token.split() else token


def _split_flow_top_level(inner):
    """Split a flow collection body on commas not nested in [] or {}."""
    parts, depth, current = [], 0, []
    for ch in inner:
        if ch in "[{":
            depth += 1
        elif ch in "]}":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append("".join(current))
            current = []
        else:
            current.append(ch)
    if current:
        parts.append("".join(current))
    return parts


def _extract_flow_body(text):
    """Body of a balanced flow collection at the start of `text`, or None."""
    depth = 0
    for idx, ch in enumerate(text):
        if ch in "[{":
            depth += 1
        elif ch in "]}":
            depth -= 1
            if depth == 0:
                return text[1:idx]
    return None


def _flow_trigger_names(text):
    """Trigger names from a flow sequence/mapping body (brackets stripped)."""
    names = set()
    for part in _split_flow_top_level(text):
        part = _strip_yaml_comment(part).strip()
        if not part:
            continue
        # Mapping entries are keyed (`pull_request: {...}`); sequence
        # entries are bare scalars. Only the key/first token is a trigger.
        if ":" in part:
            part = part.split(":", 1)[0]
        name = _unquote_yaml(part)
        if name:
            names.add(name)
    return names


def _workflow_trigger_names(text):
    """Parse the top-level `on:` value of a workflow without a YAML parser.

    Covers the shapes GitHub Actions accepts: a single-line scalar, a
    single- or multi-line flow sequence/mapping, a block mapping (keys at
    the shallowest indent) and a block sequence. Only the `on:` block is
    considered, so later job/run text mentioning an event name is ignored.
    """
    lines = text.splitlines()
    start = inline = None
    for idx, line in enumerate(lines):
        match = _WORKFLOW_ON_RE.match(line)
        if match:
            start, inline = idx, _strip_yaml_comment(match.group(1)).strip()
            break
    if start is None:
        return set()
    if inline:
        if inline[0] in "[{":
            body, idx = inline, start
            while _extract_flow_body(body) is None and idx + 1 < len(lines):
                idx += 1
                body += " " + _strip_yaml_comment(lines[idx]).strip()
            extracted = _extract_flow_body(body)
            return _flow_trigger_names(extracted if extracted is not None else body[1:])
        return {_unquote_yaml(inline)}
    block = []
    for line in lines[start + 1:]:
        stripped = _strip_yaml_comment(line)
        if not stripped.strip():
            continue
        if stripped[0] not in " \t":
            break
        block.append(stripped)
    if not block:
        return set()
    joined = " ".join(line.strip() for line in block)
    if joined[0] in "[{":
        extracted = _extract_flow_body(joined)
        return _flow_trigger_names(extracted if extracted is not None else joined[1:])
    min_indent = min(len(line) - len(line.lstrip()) for line in block)
    names = set()
    for line in block:
        if len(line) - len(line.lstrip()) != min_indent:
            continue
        item = line.strip()
        if item.startswith("-"):
            item = item[1:].strip()
            if ":" in item:
                item = item.split(":", 1)[0]
        elif ":" in item:
            item = item.split(":", 1)[0]
        name = _unquote_yaml(item)
        if name:
            names.add(name)
    return names


class CiTargetsTests(unittest.TestCase):
    def test_push_unions_changes_and_never_builds(self):
        import ci_targets as ci
        cases = [
            (["android/app/build.gradle.kts", "src/platform/android/apps.rs"], {"android"}),
            (["crates/clashlite-android-ffi/src/lib.rs", "src/network/android.rs"], {"android"}),
            (["src/ui/pages/nodes.rs", "README.md"], ci.DESKTOP),
            (["src/platform/windows.rs", "android/tests/a.py"], {"windows", "android"}),
            (["src/platform/macos_tun.rs", ".github/workflows/linux.yml"], {"macos", "linux"}),
            (["scripts/android_ci.py", "docs/ANDROID.md"], {"android"}),
            ([".github/actions/desktop-build/action.yml"], ci.DESKTOP),
            (["scripts/concord.lock"], ci.ALL),
            (["src/network/windows.rs", "src/ui/windows_icons.rs"], {"windows"}),
            (["src/network/kde.rs", "src/network/linux.rs"], {"linux"}),
            (["src/network/macos.rs", "src/network/macos.m", "src/network/macos_proxy_helper.m",
              "src/network/macos_proxy_rules.h", "src/ui/macos_icon.rs", "src/ui/macos.m"], {"macos"}),
            (["src/network/macos.rs", "android/app/build.gradle.kts"], {"macos", "android"}),
            (["src/network.rs", "src/network/windows.rs"], ci.ALL),
            (["scripts/concord-android.lock"], {"android"}),
            (["README.md", "docs/GUIDE.md", "ChangeLog.md"], set()),
            (["scripts/check_website_sync.py", "scripts/test_website_sync.py"], set()),
            ([], ci.ALL),
        ]
        for name in ["src/service.rs", "src/service/session.rs", "src/rules.rs", "src/subscriptions/a.rs",
                     "Cargo.toml", "Cargo.lock", "assets/geo/example.dat", "crates/clashlite-nodes/src/lib.rs",
                     ".github/workflows/ci.yml", "unknown", "scripts/release_matrix.py"]:
            cases.append(([name], ci.ALL))
        for paths, expected in cases:
            with self.subTest(paths=paths):
                result = ci.route("push", "full", "all", "all", set(), paths)
                self.assertEqual({p for p in ci.ALL if result[p] == "true"}, expected)
                self.assertEqual((result["mode"], result["android_mode"]), ("check", "check"))
                self.assertEqual(result["abi"], "arm64-v8a")

    def test_rename_deletion_and_unknown_history(self):
        import ci_targets as ci
        base, head = "1" * 40, "2" * 40
        with patch.object(ci.subprocess, "check_output", return_value=b"src/ui/old.rs\0android/new.kt\0") as git:
            paths = ci.changed_paths(base, head)
            self.assertIn("--no-renames", git.call_args.args[0])
            self.assertIn("-z", git.call_args.args[0])
            self.assertEqual(paths, ["src/ui/old.rs", "android/new.kt"])
            self.assertEqual(ci.changed_paths("0" * 40, head), [])
            self.assertEqual(ci.changed_paths("--help", head), [])
            git.assert_called_once()
            git.side_effect = ci.subprocess.CalledProcessError(128, "git")
            self.assertEqual(ci.changed_paths(base, head), [])

    def test_manual_combinations_defaults_and_invalid_inputs(self):
        import ci_targets as ci
        def plan(mode="build", scope="custom", custom=(), coverage="default"):
            return ci.route("workflow_dispatch", mode, scope, coverage, custom, [])
        for count in range(1, 16):
            selected = {p for i, p in enumerate(sorted(ci.ALL)) if count & (1 << i)}
            result = plan(custom=selected)
            self.assertEqual({p for p in ci.ALL if result[p] == "true"}, selected)
        self.assertTrue(all(plan("check", "website")[os] == "false" for os in ci.ALL))
        with self.assertRaises(ValueError):
            plan("build", "website")
        self.assertEqual(plan(scope="desktop")["android"], "false")
        self.assertEqual(plan(scope="windows")["windows_format"], "exe")
        self.assertEqual(plan(scope="macos")["macos_arch"], "arm64")
        self.assertEqual(plan(scope="android")["abi"], "arm64-v8a")
        self.assertEqual(plan(scope="linux")["linux_format"], "deb")
        result = plan("full", "all")
        self.assertEqual((result["mode"], result["android_mode"]), ("full", "build"))
        for k in ("abi", "windows_arch", "windows_format", "macos_arch", "linux_arch", "linux_format"):
            self.assertEqual(result[k], "all")
        for args in [(), ("build", "custom", ["bad"]), ("full", "android"), ("check", "bad"),
                     ("publish", "all"), ("check", "all", [], "unknown")]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                plan(*args)
        with self.assertRaises(ValueError):
            ci.route("schedule", "check", "all", "all", set(), [])

    def test_dispatch_routes_outputs_without_passing_paths_to_the_shell(self):
        import ci_targets as ci
        with tempfile.TemporaryDirectory() as tmp:
            summary = Path(tmp) / "summary"
            env = dict(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_SHA="b" * 40,
                       MODE="build", SCOPE="custom", RUN_MACOS="true", RUN_ANDROID="true",
                       COVERAGE="default", GITHUB_STEP_SUMMARY=str(summary))
            with contextlib.redirect_stdout(io.StringIO()) as out:
                ci.main(env)
            values = dict(line.split("=", 1) for line in out.getvalue().splitlines())
            self.assertEqual(values["windows"], "false")
            self.assertEqual(values["macos"], "true")
            self.assertEqual(values["android_mode"], "build")
            self.assertIn("android, macos", summary.read_text(encoding="utf8"))


class WorkflowGuardTests(unittest.TestCase):
    def test_ci_routes_pushes_through_one_read_only_entry(self):
        workflows = SCRIPTS_DIR.parent / ".github/workflows"
        ci = (workflows / "ci.yml").read_text(encoding="utf-8")
        self.assertEqual(_workflow_trigger_names(ci), {"workflow_dispatch", "push"})
        self.assertRegex(ci, r"(?m)^    branches: \[main, Dev\]$")
        self.assertIn("scripts/ci_targets.py", ci)
        self.assertIn("fetch-depth: 0", ci)
        self.assertIn("contents: read", ci)
        self.assertNotIn("write", ci)
        self.assertNotIn("secrets.", ci)
        self.assertNotIn("release.yml", ci)
        for platform in ("windows", "macos", "linux", "android"):
            self.assertIn(f"if: needs.plan.outputs.{platform} == 'true'", ci)
            self.assertIn(f"uses: ./.github/workflows/{platform}.yml", ci)
        self.assertIn("github.event_name == 'workflow_dispatch' && needs.plan.outputs.mode == 'full'", ci)
        self.assertIn("commit: ${{ github.sha }}", ci)
        self.assertIn("branch: ${{ github.ref_name }}", ci)
        acceptance = (workflows / "integration-acceptance.yml").read_text(encoding="utf-8")
        self.assertEqual(_workflow_trigger_names(acceptance), {"workflow_dispatch", "workflow_call"})
        for path in workflows.glob("*.yml"):
            if path.name not in ("android.yml", "ci.yml"):
                self.assertNotIn("push", _workflow_trigger_names(path.read_text(encoding="utf-8")))

    def test_trigger_parser_covers_single_line_array_and_block_forms(self):
        positives = {
            "scalar": "on: pull_request\njobs: {}\n",
            "scalar-target": "on: pull_request_target\n",
            "quoted-scalar": "on: 'pull_request'\n",
            "array-single-line": "on: [push, pull_request]\n",
            "array-quoted": 'on: ["pull_request_target", push]\n',
            "array-multi-line": "on: [\n  push,\n  pull_request,\n]\njobs: {}\n",
            "flow-mapping": "on: {push: {branches: [main]}, pull_request: {branches: [main]}}\n",
            "block-mapping": "on:\n  pull_request:\n    branches: [main]\n  push:\n    branches: [main, Dev]\n",
            "block-mapping-target": "on:\n  workflow_dispatch:\n  pull_request_target:\n",
            "block-sequence": "on:\n  - push\n  - pull_request\njobs: {}\n",
            "block-flow": "on:\n  [push, pull_request]\n",
            "quoted-key": "'on':\n  \"pull_request\":\n",
            "block-mistyped-indent": "on:\n    pull_request:\n    push:\n",
        }
        for label, text in positives.items():
            with self.subTest(label=label):
                self.assertTrue(
                    _PR_TRIGGER_NAMES & _workflow_trigger_names(text),
                    msg=f"parser missed PR trigger in {label!r} form",
                )
        negatives = {
            "push-only": "on:\n  push:\n    branches: [main, Dev]\n  workflow_dispatch:\njobs: {}\n",
            "branch-named-like-event": "on:\n  push:\n    branches: [pull_request]\njobs: {}\n",
            "comment": "on: push  # pull_request mentioned in a comment\n",
            "later-job-text": "on: push\njobs:\n  run: echo pull_request\n",
            "flow-branch-named-like-event": "on: {push: {branches: [pull_request]}}\n",
        }
        for label, text in negatives.items():
            with self.subTest(label=label):
                self.assertFalse(
                    _PR_TRIGGER_NAMES & _workflow_trigger_names(text),
                    msg=f"parser false-positive on {label!r} form",
                )

    def test_no_workflow_uses_pull_request_triggers_or_event_logic(self):
        workflows_dir = Path(__file__).resolve().parents[1] / ".github/workflows"
        files = sorted(workflows_dir.glob("*.yml")) + sorted(workflows_dir.glob("*.yaml"))
        self.assertTrue(files, msg="expected at least one workflow file")
        for wf in files:
            text = wf.read_text(encoding="utf-8")
            with self.subTest(workflow=wf.name):
                self.assertFalse(
                    _PR_TRIGGER_NAMES & _workflow_trigger_names(text),
                    msg=f"{wf.name} must not trigger checks on a PR event",
                )
                self.assertNotIn(
                    "github.event.pull_request",
                    text,
                    msg=f"{wf.name} must not use PR-event-specific logic",
                )
        root_agents = Path(__file__).resolve().parents[1] / "AGENTS.md"
        agents_text = root_agents.read_text(encoding="utf-8")
        self.assertIn("禁止恢复或新增 PR 自动检查", agents_text)
        self.assertIn("禁止 Agent 在 PR 事件上或代 PR 自动调用检查工作流", agents_text)

    def test_android_push_is_read_only_and_builds_require_explicit_mode(self):
        workflows = SCRIPTS_DIR.parent / ".github/workflows"
        android = (workflows / "android.yml").read_text(encoding="utf-8")
        self.assertEqual(_workflow_trigger_names(android), {"push", "workflow_dispatch", "workflow_call"})
        self.assertRegex(android, r"(?m)^  push:\n    branches: \[android\]$")
        self.assertIn("contents: read", android)
        self.assertNotIn("contents: write", android)
        package = android.split("\n  package-apk:", 1)[1].split("\n    steps:", 1)[0]
        self.assertIn("if: inputs.mode == 'build'", package)
        self.assertNotIn("github.event_name == 'push'", package)
        self.assertEqual(android.count("default: arm64-v8a"), 2)
        self.assertIn("inputs.abi || 'arm64-v8a'", android)
        self.assertNotIn("default: all", android)
        self.assertNotIn("secrets.", android)
        release = (workflows / "release.yml").read_text(encoding="utf-8")
        self.assertEqual(_workflow_trigger_names(release), {"workflow_dispatch"})
        self.assertIn("default: false", release.split("include_android:", 1)[1].split("concurrency:", 1)[0])
        desktop = (workflows / "desktop.yml").read_text(encoding="utf-8")
        self.assertEqual(_workflow_trigger_names(desktop), {"workflow_dispatch", "workflow_call"})

    def test_release_requires_both_families_before_writing(self):
        workflows = SCRIPTS_DIR.parent / ".github/workflows"
        release = (workflows / "release.yml").read_text(encoding="utf-8")
        self.assertEqual(_workflow_trigger_names(release), {"workflow_dispatch"})
        self.assertEqual(release.count("contents: write"), 1)
        bump = release.split("\n      bump:", 1)[1].split("\n      channel:", 1)[0]
        mode = release.split("\n      mode:", 1)[1].split("\n      resume:", 1)[0]
        self.assertIn("default: continue", bump)
        self.assertIn("default: preview", mode)
        self.assertNotIn("secrets: inherit", release)
        android = release.split("\n  android:\n", 1)[1].split("\n  android-plan:", 1)[0]
        self.assertIn("(inputs.mode == 'build' && inputs.include_android)", android)
        self.assertIn("needs.signing-ready.result == 'success'", android)
        self.assertIn("[preview, build, draft, publish, android]", mode)
        ready = release.split("\n  signing-ready:\n", 1)[1].split("\n  validate:", 1)[0]
        self.assertIn("environment: android-release", ready)
        self.assertIn("refs/heads/main", ready)
        self.assertNotIn("actions/checkout", ready)
        self.assertIn("inputs.mode == 'draft' || inputs.mode == 'publish' || inputs.mode == 'android'", ready)
        self.assertIn("source: ${{ needs.validate.outputs.source }}", android)
        self.assertIn("abi: arm64-v8a", android)
        self.assertIn("scripts/android_ci.py plan --abi arm64-v8a", release)
        self.assertNotIn("--abi all", release)
        self.assertIn('gh release view "$RESUME"', release)
        build = release.split("\n  build:\n", 1)[1].split("\n  publish:", 1)[0]
        self.assertIn("inputs.mode != 'android'", build)
        candidate = release.split("\n  android-candidate:", 1)[1].split("\n  android-sign:", 1)[0]
        self.assertIn("needs: [validate, android, android-plan]", candidate)
        self.assertIn("ref: ${{ needs.validate.outputs.source }}", candidate)
        self.assertIn("android_release.py build", candidate)
        self.assertNotIn("secrets.", candidate)
        sign = release.split("\n  android-sign:", 1)[1].split("\n  build:", 1)[0]
        self.assertIn("needs: [validate, android-plan, android-candidate, build]", sign)
        self.assertIn("environment: android-release", sign)
        # download-artifact v7 extracts one match directly into path, even with a pattern.
        self.assertIn("name: unsigned-android-${{ matrix.abi }}", candidate)
        self.assertIn("name: unsigned-android-arm64-v8a\n          path: candidates/unsigned-android-arm64-v8a\n", sign)
        self.assertIn("android_release.py sign --dir candidates ", sign)
        self.assertNotIn("pattern: unsigned-android-", sign)
        self.assertIn("ref: ${{ github.sha }}", sign)
        self.assertIn("needs.android-candidate.result == 'success'", sign)
        self.assertIn("inputs.mode == 'android' && needs.build.result == 'skipped'", sign)
        self.assertIn("needs.build.result == 'success'", sign)
        self.assertLess(sign.index("android_release.py verify"), sign.index("actions/upload-artifact"))
        self.assertIn("android_release.py sign", sign)
        for command in ("gradlew", "cargo ", "scripts/release.py prepare", "contents: write"):
            self.assertNotIn(command, sign)
        for key in ("CLASHLITE_KEYSTORE_BASE64", "CLASHLITE_KEYSTORE_PASSWORD", "CLASHLITE_KEY_ALIAS"):
            self.assertEqual(release.count("secrets." + key), 2)
            self.assertEqual(ready.count("secrets." + key + " != ''"), 1)
            self.assertIn("secrets." + key, sign)
            for path in workflows.glob("*.yml"):
                if path.name != "release.yml":
                    self.assertNotIn(key, path.read_text(encoding="utf8"))
        final = release.split("\n  publish:", 1)[1]
        self.assertIn("needs: [validate, build, android-plan, android-sign]", final)
        self.assertIn("environment: desktop-release", final)
        self.assertIn("if: inputs.mode == 'draft' || inputs.mode == 'publish'\n", final)
        self.assertNotIn("inputs.mode == 'android'", final)
        self.assertIn("contents: write", final)
        self.assertNotIn("merge-multiple: true", final)
        self.assertEqual(final.count("update_manifest.py --unified"), 3)
        self.assertIn("python3 scripts/release.py notes", final)
        publish = final.index("python scripts/publish.py")
        for gate in ("--from-jobs release-jobs", "android_release.py verify",
                     "android_release.py baseline", "--merge clashlite-web/update.json", "Check website sync token"):
            self.assertLess(final.index(gate), publish)
        self.assertLess(publish, final.index("git -C clashlite-web push"))
        notes_check = final.index('release_status.py --unified --tag "$TAG" --check-notes')
        self.assertLess(final.index("--verify-live"), notes_check)

    def test_standalone_desktop_entries_use_one_native_job_by_default(self):
        import release_matrix
        configs = {
            "windows": ("x64", "exe"),
            "linux": ("x64", "deb"),
            "macos": ("arm64", "dmg"),
        }
        repo = SCRIPTS_DIR.parent
        workflows = repo / ".github/workflows"
        for platform, (arch, fmt) in configs.items():
            with self.subTest(platform=platform):
                text = (workflows / f"{platform}.yml").read_text(encoding="utf-8")
                self.assertEqual(_workflow_trigger_names(text), {"workflow_call", "workflow_dispatch"})
                self.assertIn("uses: ./.github/workflows/desktop.yml", text)
                self.assertIn("options: [check, build]", text)
                self.assertIn(f"platform: {platform}", text)
                self.assertIn("contents: read", text)
                self.assertNotIn("write", text)
                self.assertNotIn("secrets", text)
                self.assertEqual(text.count(f"default: {arch}"), 2)
                if platform == "macos":
                    self.assertIn("format: dmg", text)
                else:
                    self.assertEqual(text.count(f"default: {fmt}"), 2)
                    choices = ", ".join([*release_matrix.FORMATS[platform], "all"])
                    self.assertIn(f"options: [{choices}]", text)
                job, = release_matrix.matrix(platform, arch, fmt)["include"]
                self.assertEqual(job["formats"], [fmt])
        for file in ("desktop.yml", "release.yml"):
            text = (workflows / file).read_text(encoding="utf-8")
            self.assertIn("uses: ./.github/actions/desktop-build", text)
            self.assertIn("format: ${{ matrix.format }}", text)
        desktop = (workflows / "desktop.yml").read_text(encoding="utf-8")
        self.assertIn("if: inputs.mode == 'build' || inputs.mode == 'full'", desktop)
        self.assertIn("CLASHLITE_OFFICIAL_RELEASE: '0'", desktop)
        self.assertNotIn("secrets.", desktop)
        action = (repo / ".github/actions/desktop-build/action.yml").read_text(encoding="utf-8")
        self.assertIn("scripts/desktop_ci.py build", action)
        self.assertIn("inputs.format == 'exe' || inputs.format == 'all'", action)
        self.assertIn("inputs.format == 'AppImage' || inputs.format == 'all'", action)
        self.assertIn("path: verified/", action)
        self.assertNotIn("path: target/", action)
        self.assertNotIn("secrets.", action)

    def test_pr_checks_use_read_only_checkout_and_no_release_trigger(self):
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        desktop = (workflows / "desktop.yml").read_text(encoding="utf-8")
        self.assertIn("workflow_dispatch:", desktop)
        self.assertIn("workflow_call:", desktop)
        self.assertIn("contents: read", desktop)
        self.assertIn("persist-credentials: false", desktop)
        self.assertIn("python scripts/check_docs.py", desktop)
        release = (workflows / "release.yml").read_text(encoding="utf-8")
        self.assertIn("workflow_dispatch:", release)
        self.assertIn("contents: write", release)


    def test_workflows_avoid_falsy_ternary_and_keep_linux_full_history(self):
        workflows_dir = Path(__file__).resolve().parent.parent / ".github/workflows"
        for wf in sorted(workflows_dir.glob("*.yml")):
            text = wf.read_text(encoding="utf-8")
            # In GitHub Actions expressions, `cond && 0 || fallback` always evaluates
            # to `fallback` because numeric `0` is falsy.
            self.assertNotRegex(
                text,
                r"&&\s*(?:0|false)\s*\|\|",
                msg=f"{wf.name} contains a falsy GitHub Actions ternary expression",
            )
        desktop = (workflows_dir / "desktop.yml").read_text(encoding="utf-8")
        import release_matrix
        for item in release_matrix.matrix()["include"]:
            self.assertEqual(item["fetch_depth"], 0 if item["platform"] == "linux" else 1)
        self.assertIn("python3 scripts/desktop_ci.py plan", desktop)
        self.assertIn("fetch-depth: ${{ matrix.fetch_depth }}", desktop)

    def test_release_description_renders_marker_table_and_rc_heading(self):
        import release
        stable = release.render_description("v0.7.1", "0.7.1", "12", "ClashLite/Clash-Lite", "1. **修复**：说明\n")
        self.assertIn("## 下载 Clash Lite v0.7.1\n", stable)
        self.assertNotIn("RC 候选版", stable)
        self.assertIn("<!-- clashlite-android-version-code: 12 -->", stable)
        self.assertIn("ClashLite-0.7.1", stable)
        self.assertIn("1. **修复**：说明", stable)
        self.assertIn("## 安装与升级", stable)
        rc = release.render_description("v0.8.0-rc.1", "0.8.0-rc.1", "13", "ClashLite/Clash-Lite", "1. **预览**：说明\n")
        self.assertIn("## 下载 Clash Lite v0.8.0-rc.1（RC 候选版）\n", rc)

    def test_workflows_share_setup_action_and_unified_action_versions(self):
        root = Path(__file__).resolve().parent.parent / ".github"
        files = sorted((root / "workflows").glob("*.yml")) + sorted((root / "actions").glob("*/action.yml"))
        for path in files:
            text = path.read_text(encoding="utf-8")
            with self.subTest(file=path.relative_to(root).as_posix()):
                self.assertNotRegex(text, r"actions/checkout@v[1-6]\b")
                self.assertNotRegex(text, r"actions/setup-python@v[1-6]\b")
                self.assertNotRegex(text, r"actions/upload-artifact@v[1-6]\b")
        for name in ("desktop.yml", "integration-acceptance.yml"):
            self.assertIn("uses: ./.github/actions/desktop-setup", (root / "workflows" / name).read_text(encoding="utf-8"))
        release = (root / "workflows/release.yml").read_text(encoding="utf-8")
        self.assertEqual(release.count("mode: verify"), 3)
        android = (root / "workflows/android.yml").read_text(encoding="utf-8")
        self.assertIn("cancel-in-progress: ${{ github.event_name == 'push' }}", android)
        acceptance = (root / "workflows/integration-acceptance.yml").read_text(encoding="utf-8")
        collect = acceptance.split("\n  collect:", 1)[1]
        self.assertIn("timeout-minutes:", collect)


if __name__ == "__main__":
    unittest.main()
