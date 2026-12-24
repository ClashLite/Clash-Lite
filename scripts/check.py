#!/usr/bin/env python3
"""Run all pre-commit checks in one command across Windows, Linux, and macOS.

The final line reports exactly one result:

- ``PASS``: every planned step ran and succeeded (exit 0). Only this result
  satisfies a complete gate.
- ``PARTIAL``: at least one step was skipped via a ``--skip-*`` flag.
- ``BLOCKED``: a tool could not be started or a script test could not be read.
- ``FAIL``: a step failed, stopped at the first failure, or ran zero tests.

``--list`` only prints the plan: it runs nothing and reports no result, so a
listing can never be mistaken for a passed gate.
"""
import argparse
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent

_EXIT_PARTIAL = 2
_EXIT_BLOCKED = 2
_EXIT_EMPTY_TESTS = 1

_RUST_RESULT_RE = re.compile(r"test result:\s+\w+\.\s+(\d+) passed;\s+(\d+) failed")
_SCRIPT_RAN_RE = re.compile(r"^Ran (\d+) tests?\b", re.MULTILINE)


def count_executed_tests(step_name, output):
    """Executed test count for a test step, summed over all of its targets.

    ``cargo test`` prints one ``test result:`` line per target and a target
    may legitimately run zero tests, so only the summed total decides
    emptiness. Returns ``None`` for steps that run no tests.
    """
    if step_name == "cargo-test":
        return sum(int(passed) + int(failed) for passed, failed in _RUST_RESULT_RE.findall(output))
    if step_name.startswith("script:"):
        match = _SCRIPT_RAN_RE.search(output)
        return int(match.group(1)) if match else 0
    return None


def build_steps(skip_clippy=False, skip_tests=False, skip_scripts=False):
    py = sys.executable or "python3"
    steps = [
        ("fmt", ["cargo", "fmt", "--check"]),
    ]
    if not skip_clippy:
        steps.append(
            ("clippy", ["cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings"])
        )
    if not skip_tests:
        steps.append(("cargo-test", ["cargo", "test", "--locked"]))
    if not skip_scripts:
        test_files = sorted((ROOT / "scripts").glob("test_*.py"))
        for test_file in test_files:
            # Skip standalone OS integration scripts that do not define unittest cases.
            # A read failure propagates: the caller reports it as BLOCKED
            # instead of silently dropping a step from the gate.
            if "unittest.TestCase" not in test_file.read_text(encoding="utf-8"):
                continue
            steps.append((f"script:{test_file.name}", [py, "-m", "unittest", str(test_file)]))
        if not any(name.startswith("script:") for name, _ in steps):
            raise OSError("no offline script tests found")
    steps.extend(
        [
            ("changelog-check", [py, str(ROOT / "scripts" / "changelog.py"), "check"]),
            ("changelog-audit", [py, str(ROOT / "scripts" / "changelog.py"), "audit"]),
            ("changelog-preview", [py, str(ROOT / "scripts" / "changelog.py"), "preview"]),
            (
                "changelog-stable",
                [py, str(ROOT / "scripts" / "changelog.py"), "preview", "--stable"],
            ),
            ("diff-check", ["git", "diff", "--check"]),
            ("diff-check-staged", ["git", "diff", "--cached", "--check"]),
        ]
    )
    return steps


def main(argv=None):
    parser = argparse.ArgumentParser(description="Run Clash Lite pre-commit checks.")
    parser.add_argument("--skip-clippy", action="store_true", help="Skip cargo clippy")
    parser.add_argument("--skip-tests", action="store_true", help="Skip cargo test")
    parser.add_argument("--skip-scripts", action="store_true", help="Skip Python script unit tests")
    parser.add_argument("--list", action="store_true", help="Print planned steps without running")
    args = parser.parse_args(argv)

    skipped = args.skip_clippy or args.skip_tests or args.skip_scripts
    try:
        steps = build_steps(
            skip_clippy=args.skip_clippy,
            skip_tests=args.skip_tests,
            skip_scripts=args.skip_scripts,
        )
    except (OSError, UnicodeError) as exc:
        print(f"BLOCKED: cannot list script tests ({exc})", file=sys.stderr)
        print("RESULT: BLOCKED")
        return _EXIT_BLOCKED

    if args.list:
        for name, cmd in steps:
            print(f"{name}: {' '.join(cmd)}")
        return 0

    for name, cmd in steps:
        print(f"==> [{name}] {' '.join(cmd)}", flush=True)
        # Capture test steps so their executed-test count can be checked;
        # other steps keep streaming to the terminal.
        is_test_step = name == "cargo-test" or name.startswith("script:")
        kwargs = {"cwd": str(ROOT)}
        if is_test_step:
            kwargs.update(capture_output=True, text=True)
        try:
            result = subprocess.run(cmd, **kwargs)
        except (OSError, UnicodeError) as exc:
            print(f"BLOCKED: {name} ({exc})", file=sys.stderr)
            print("RESULT: BLOCKED")
            return _EXIT_BLOCKED
        stdout = getattr(result, "stdout", None) or ""
        stderr = getattr(result, "stderr", None) or ""
        if stdout:
            print(stdout, end="")
        if stderr:
            print(stderr, end="", file=sys.stderr)
        if result.returncode != 0:
            print(f"FAILED: {name} (exit {result.returncode})", file=sys.stderr)
            print("RESULT: FAIL")
            return result.returncode
        if is_test_step and count_executed_tests(name, stdout + "\n" + stderr) == 0:
            print(f"FAILED: {name} (no tests executed)", file=sys.stderr)
            print("RESULT: FAIL")
            return _EXIT_EMPTY_TESTS

    if skipped:
        print("RESULT: PARTIAL")
        return _EXIT_PARTIAL
    print("ALL CHECKS PASSED.")
    print("RESULT: PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
