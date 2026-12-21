#!/usr/bin/env python3
"""Run all pre-commit checks in one command across Windows, Linux, and macOS."""
import argparse
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent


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
            try:
                if "unittest.TestCase" not in test_file.read_text(encoding="utf-8"):
                    continue
            except OSError:
                continue
            steps.append((f"script:{test_file.name}", [py, "-m", "unittest", str(test_file)]))
    steps.extend(
        [
            ("changelog-check", [py, str(ROOT / "scripts" / "changelog.py"), "check"]),
            ("changelog-preview", [py, str(ROOT / "scripts" / "changelog.py"), "preview"]),
            (
                "changelog-stable",
                [py, str(ROOT / "scripts" / "changelog.py"), "preview", "--stable"],
            ),
            ("diff-check", ["git", "diff", "--check"]),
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

    steps = build_steps(
        skip_clippy=args.skip_clippy,
        skip_tests=args.skip_tests,
        skip_scripts=args.skip_scripts,
    )
    if args.list:
        for name, cmd in steps:
            print(f"{name}: {' '.join(cmd)}")
        return 0

    for name, cmd in steps:
        print(f"==> [{name}] {' '.join(cmd)}", flush=True)
        result = subprocess.run(cmd, cwd=str(ROOT))
        if result.returncode != 0:
            print(f"FAILED: {name} (exit {result.returncode})", file=sys.stderr)
            return result.returncode
    print("ALL CHECKS PASSED.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
