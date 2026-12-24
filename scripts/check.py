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

``--scripts-only`` runs only the offline script tests listed in
``OFFLINE_SCRIPT_TESTS`` (the same suite CI runs). It is an independent
suite: success exits 0 without reporting the overall PASS result above.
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

# Offline script suites shared by the full gate, ``--scripts-only`` and CI.
# The Linux recovery/egress scripts need system isolation and stay out.
OFFLINE_SCRIPT_TESTS = (
    "test_changelog.py",
    "test_check.py",
    "test_packaging.py",
    "test_site_notes.py",
    "test_update_manifest.py",
)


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


_UI_REF_RES = (
    re.compile(r"\bcrate\s*::\s*ui\b"),
    re.compile(r"(?m)^[ \t]*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+ui\b"),
    re.compile(r"\bui\s*::\s*[A-Za-z_]"),
)
_CHAR_LITERAL_RE = re.compile(r"'(\\(?:[nrt\\'\"]|x[0-9a-fA-F]{2}|u\{[^}]*\})|[^'\\\n])'")
_RAW_STR_RE = re.compile(r"(?:br|r)(#*)\"")


def _strip_rust_noncode(source):
    """Blank comments, strings and char literals, preserving line numbers."""
    out = []
    i, n = 0, len(source)
    while i < n:
        if source.startswith("//", i):
            end = source.find("\n", i)
            end = n if end < 0 else end
            out.append(" " * (end - i))
            i = end
        elif source.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if source.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif source.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            out.append("".join("\n" if c == "\n" else " " for c in source[i:j]))
            i = j
        elif source[i] == '"' or (
            _RAW_STR_RE.match(source, i)
            and not (i and (source[i - 1].isalnum() or source[i - 1] == "_"))
        ):
            raw = _RAW_STR_RE.match(source, i)
            start = raw.end() if raw else i + 1
            if raw:
                close = '"' + raw.group(1)
                end = source.find(close, start)
                j = n if end < 0 else end + len(close)
            else:
                j = start
                while j < n:
                    if source[j] == "\\":
                        j += 2
                    elif source[j] == '"':
                        j += 1
                        break
                    else:
                        j += 1
            out.append("".join("\n" if c == "\n" else " " for c in source[i:j]))
            i = j
        elif source[i] == "'" and (m := _CHAR_LITERAL_RE.match(source, i)):
            out.append(" " * (m.end() - i))
            i = m.end()
        else:
            out.append(source[i])
            i += 1
    return "".join(out)


def ui_layer_violations(source):
    """1-based lines where Rust code (not comments/strings) references `ui`."""
    code = _strip_rust_noncode(source)
    lines = set()
    for pattern in _UI_REF_RES:
        for match in pattern.finditer(code):
            lines.add(code.count("\n", 0, match.start()) + 1)
    return sorted(lines)


def find_ui_layer_violations(root=None):
    """Business `.rs` files under `src/` that reference the UI layer.

    `src/ui/**` and `src/ui.rs` are the UI itself and `src/main.rs` is the
    desktop entry that legitimately declares it; everything else, including
    the headless agent entry, must not reach into UI.
    """
    src = (ROOT if root is None else Path(root)) / "src"
    violations = []
    for path in sorted(src.rglob("*.rs")):
        rel = path.relative_to(src)
        if rel.parts[0] == "ui" or rel in (Path("main.rs"), Path("ui.rs")):
            continue
        for line in ui_layer_violations(path.read_text(encoding="utf-8")):
            violations.append(f"{rel}:{line}: business code references UI")
    return violations


def _script_steps(py):
    if not OFFLINE_SCRIPT_TESTS:
        raise OSError("no offline script tests found")
    steps = []
    for name in OFFLINE_SCRIPT_TESTS:
        test_file = ROOT / "scripts" / name
        # Membership comes from the explicit list above, never from file
        # content. Reading only proves the suite is present and decodable;
        # a failure propagates so the caller reports BLOCKED before any
        # step runs instead of silently dropping a suite from the gate.
        test_file.read_text(encoding="utf-8")
        steps.append((f"script:{name}", [py, "-m", "unittest", str(test_file)]))
    return steps


def build_steps(skip_clippy=False, skip_tests=False, skip_scripts=False, scripts_only=False):
    py = sys.executable or "python3"
    if scripts_only:
        return _script_steps(py)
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
        steps.extend(_script_steps(py))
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
    parser.add_argument(
        "--scripts-only",
        action="store_true",
        help="Run only the offline Python script tests; success does not report overall PASS",
    )
    parser.add_argument("--list", action="store_true", help="Print planned steps without running")
    args = parser.parse_args(argv)

    skipped = not args.scripts_only and (
        args.skip_clippy or args.skip_tests or args.skip_scripts
    )
    try:
        steps = build_steps(
            skip_clippy=args.skip_clippy,
            skip_tests=args.skip_tests,
            skip_scripts=args.skip_scripts,
            scripts_only=args.scripts_only,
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

    if args.scripts_only:
        print("SCRIPTS-ONLY: OK")
        return 0
    if skipped:
        print("RESULT: PARTIAL")
        return _EXIT_PARTIAL
    print("ALL CHECKS PASSED.")
    print("RESULT: PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
