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

``--changed`` runs only tests safely mapped from changed paths (see
``check_changes.py``); anything unknown/shared/empty falls back to the
full gate. Targeted success reports ``TARGETED-OK``, never overall PASS.
``--json`` prints exactly one JSON object to stdout (steps, durations,
test counts, error locations, redacted log paths).
"""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)
import check_changes  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent

_EXIT_PARTIAL = 2
_EXIT_BLOCKED = 2
_EXIT_EMPTY_TESTS = 1

_RUST_RESULT_RE = re.compile(
    r"test result:\s+\w+\.\s+(\d+) passed;\s+(\d+) failed;\s+(\d+) ignored"
)
_SCRIPT_RAN_RE = re.compile(r"^Ran (\d+) tests?\b", re.MULTILINE)
_ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-]")
_NEXTEST_SUMMARY_RE = re.compile(
    r"Summary\s*\[[^\]]*\]\s*(\d+)\s+tests?\s+run:\s*([^\n\r]*)"
)
_NEXTEST_SUMMARY_LOOSE_RE = re.compile(
    r"^\s*(\d+)\s+tests?\s+run:\s*([^\n\r]*)", re.MULTILINE
)


def strip_ansi(text):
    """Remove ANSI escape sequences so summaries can be parsed reliably."""
    return _ANSI_RE.sub("", text or "")


def _count_in(segment, label):
    match = re.search(r"(\d+)\s+" + label + r"\b", segment)
    return int(match.group(1)) if match else 0


def parse_nextest_summary(output):
    """Parse the last cargo-nextest ``Summary`` line, or ``None``.

    Accepts e.g. ``Summary [ 12.345s] 725 tests run: 725 passed, 49
    skipped`` and the failure variant with a ``failed`` count in any
    position. ``skipped`` maps to ``ignored`` (the ``cargo test`` term).
    """
    clean = strip_ansi(output)
    matches = list(_NEXTEST_SUMMARY_RE.finditer(clean)) or list(
        _NEXTEST_SUMMARY_LOOSE_RE.finditer(clean)
    )
    if not matches:
        return None
    match = matches[-1]
    segment = match.group(2)
    passed = _count_in(segment, "passed")
    failed = _count_in(segment, "failed")
    skipped = _count_in(segment, "skipped")
    return {
        "passed": passed,
        "failed": failed,
        "skipped": skipped,
        "ignored": skipped,
        "tests_run": int(match.group(1)),
        "tests": passed + failed,
    }


def parse_test_counts(output):
    """Passed/failed/ignored counts for Rust output (cargo test or nextest).

    A nextest ``Summary`` wins over per-target ``test result:`` lines so
    counts are never double-counted when nextest echoes binary output.
    Returns zeros for empty/unrecognisable output.
    """
    clean = strip_ansi(output)
    nextest = parse_nextest_summary(clean)
    if nextest is not None:
        return {
            "passed": nextest["passed"],
            "failed": nextest["failed"],
            "ignored": nextest["ignored"],
            "tests": nextest["tests"],
        }
    passed = failed = ignored = 0
    for p, f, i in _RUST_RESULT_RE.findall(clean):
        passed += int(p)
        failed += int(f)
        ignored += int(i)
    return {
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
        "tests": passed + failed,
    }


# Offline script suites shared by the full gate, ``--scripts-only`` and CI.
# The Linux recovery/egress scripts need system isolation and stay out.
OFFLINE_SCRIPT_TESTS = (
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
)


def count_executed_tests(step_name, output):
    """Executed test count for a test step, summed over all of its targets.

    ``cargo test`` prints one ``test result:`` line per target and a target
    may legitimately run zero tests, so only the summed total decides
    emptiness. Returns ``None`` for steps that run no tests.
    """
    if step_name.startswith("cargo-test"):
        return parse_test_counts(output)["tests"]
    if step_name.startswith("script:"):
        match = _SCRIPT_RAN_RE.search(strip_ansi(output))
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

    `src/ui/**` and `src/ui.rs` are the UI itself; `src/main.rs` is the
    desktop crate root that legitimately declares/wires it under the `ui`
    feature. The library root `src/lib.rs` must stay UI-free; everything
    else, including the headless agent entry, must not reach into UI.
    """
    src = (ROOT if root is None else Path(root)) / "src"
    violations = []
    for path in sorted(src.rglob("*.rs")):
        rel = path.relative_to(src)
        # `ui/`, `ui_cpui/` and `ui_shared/` are the two frontends and their
        # shared layer, all declared by the desktop binary root (`main.rs`);
        # the business library still must not reference any of them.
        if rel.parts[0] in ("ui", "ui_cpui", "ui_shared") or rel in (
            Path("main.rs"),
            Path("ui.rs"),
        ):
            continue
        for line in ui_layer_violations(path.read_text(encoding="utf-8")):
            violations.append(f"{rel}:{line}: business code references UI")
    return violations


_UNSAFE_BLOCK_RE = re.compile(r"\bunsafe\s*\{")
_SAFETY_COMMENT_RE = re.compile(r"(?://|/\*)\s*SAFETY:")
_CFG_ATTR_RE = re.compile(r"#\[\s*cfg\s*\((?P<inner>.*?)\)\s*\]", re.DOTALL)
# A // SAFETY: comment covers an unsafe block when it starts within this
# many lines above the block (same line counts too). Five lines fits the
# multi-line SAFETY explanations already in the tree without letting a
# SAFETY comment from an earlier statement cover later blocks.
_UNSAFE_SAFETY_WINDOW = 5

# Grandfathered bare `unsafe {}` blocks (no // SAFETY: within the window
# above), per exact repo-relative path: (current bare count, reason). This
# is a count cap, not a module exemption: bare blocks beyond the cap, and
# any bare block in a file not listed here, fail unsafe-safety. Raise a cap
# only for a platform FFI / low-level boundary that cannot carry a SAFETY
# comment yet; prefer adding // SAFETY: and lowering the cap.
_UNSAFE_BARE_ALLOWLIST = {
    # GlobalAlloc trampoline: the three blocks only forward to System
    # inside the `unsafe impl`; the impl itself is the safety contract.
    "src/alloc_probe.rs": (3, "GlobalAlloc forwarding to System"),
    # Two msg_send! delegate creations; sibling blocks carry SAFETY:.
    "src/mac_agent_tray.rs": (2, "Objective-C delegate super-init"),
    # CStr::from_ptr parse after the null check; the ownership SAFETY:
    # for the returned pointer sits 6-7 lines above, outside the window.
    "src/network/macos.rs": (2, "parse of native strdup string after null check"),
    # IsUserAnAdmin: scalar-argument Win32 call with no pointer contract.
    "src/network/windows.rs": (1, "IsUserAnAdmin scalar FFI"),
    # Win32 Job Object, process power throttling, and the named wake
    # event used by the Windows process supervisor.
    "src/platform/windows.rs": (7, "Win32 job/event/power-throttling FFI"),
    # Two mem::zeroed() buffers, each filled by the following
    # SAFETY:-documented libc/Win32 call.
    "src/traffic.rs": (2, "mem::zeroed buffers for tz calls"),
    # Windows-only COM ShellLink, ToolHelp process snapshot, and COM
    # init/uninit in the application collector.
    # OpenProcess/query and WIC icon extraction for running executables.
}


def _cfg_test_ranges(code):
    """Brace ranges of items annotated `#[cfg(test)]` in stripped code."""
    ranges = []
    for match in _CFG_ATTR_RE.finditer(code):
        if not re.search(r"\btest\b", match.group("inner")):
            continue
        brace = code.find("{", match.end())
        semi = code.find(";", match.end())
        if brace < 0 or (0 <= semi < brace):
            continue  # declaration without a body, e.g. `mod tests;`
        depth = 0
        for index in range(brace, len(code)):
            if code[index] == "{":
                depth += 1
            elif code[index] == "}":
                depth -= 1
                if depth == 0:
                    ranges.append((brace, index))
                    break
    return ranges


def _is_test_rs_path(rel):
    """True for external test files (`tests.rs`, `*_tests.rs`, `tests/**`)."""
    if "tests" in rel.parts[:-1]:
        return True
    return rel.stem == "tests" or rel.stem.endswith("_tests")


def unsafe_safety_violations(source):
    """1-based lines of bare `unsafe {}` blocks in one Rust source.

    Blocks inside `#[cfg(test)]` items are skipped, as are pseudo
    `unsafe {}` text in comments/strings (blanked by `_strip_rust_noncode`).
    A block is covered when a `// SAFETY:` comment sits on its line or
    within `_UNSAFE_SAFETY_WINDOW` lines above it. `unsafe fn`/`impl`/
    `extern` declarations are not blocks and are not counted here.
    """
    code = _strip_rust_noncode(source)
    lines = source.splitlines()
    ranges = _cfg_test_ranges(code)
    violations = []
    for match in _UNSAFE_BLOCK_RE.finditer(code):
        if any(start <= match.start() <= end for start, end in ranges):
            continue
        line = code.count("\n", 0, match.start()) + 1
        column = match.start() - (code.rfind("\n", 0, match.start()) + 1)
        if _SAFETY_COMMENT_RE.search(lines[line - 1][:column]):
            continue
        window = lines[max(0, line - 1 - _UNSAFE_SAFETY_WINDOW) : line - 1]
        if any(_SAFETY_COMMENT_RE.search(text) for text in window):
            continue
        violations.append(line)
    return violations


def find_unsafe_safety_violations(root=None):
    """Bare `unsafe {}` blocks beyond the per-file allowlist caps.

    Scans non-test `.rs` files under `src/` and `crates/`. For a listed
    file the first cap bare blocks are grandfathered and any further
    bare blocks are reported; for every other file each bare block is
    reported. Reports carry the repo-relative path and 1-based line.
    """
    base = ROOT if root is None else Path(root)
    violations = []
    for sub in ("src", "crates"):
        scan_root = base / sub
        if not scan_root.is_dir():
            continue
        for path in sorted(scan_root.rglob("*.rs")):
            rel = path.relative_to(scan_root)
            if _is_test_rs_path(rel):
                continue
            bare = unsafe_safety_violations(path.read_text(encoding="utf-8"))
            cap = _UNSAFE_BARE_ALLOWLIST.get(path.relative_to(base).as_posix(), (0, ""))[0]
            for line in bare[cap:]:
                violations.append(
                    f"{path.relative_to(base).as_posix()}:{line}: "
                    f"unsafe block without // SAFETY: within "
                    f"{_UNSAFE_SAFETY_WINDOW} lines above"
                )
    return violations


def _script_steps(py, names=None):
    names = OFFLINE_SCRIPT_TESTS if names is None else tuple(names)
    if not names:
        raise OSError("no offline script tests found")
    steps = []
    for name in names:
        test_file = ROOT / "scripts" / name
        # Membership comes from the explicit list above, never from file
        # content. Reading only proves the suite is present and decodable;
        # a failure propagates so the caller reports BLOCKED before any
        # step runs instead of silently dropping a suite from the gate.
        test_file.read_text(encoding="utf-8")
        steps.append((f"script:{name}", [py, "-m", "unittest", str(test_file)]))
    return steps


def has_nextest():
    """True when a ``cargo-nextest`` executable is on PATH (or XDG/bin)."""
    return shutil.which("cargo-nextest") is not None


def resolve_test_runner(test_runner="auto"):
    """Effective runner: ``nextest`` or ``cargo-test``.

    Explicit ``nextest`` resolves to ``nextest`` even when the binary is
    missing so callers can report BLOCKED with a clear hint; ``auto``
    falls back to ``cargo-test`` when nextest is unavailable.
    """
    if test_runner == "nextest":
        return "nextest"
    if test_runner == "cargo-test":
        return "cargo-test"
    if test_runner == "auto":
        return "nextest" if has_nextest() else "cargo-test"
    raise ValueError(f"unknown test runner: {test_runner!r}")


def _rust_test_command(effective_runner, name_filter=None, test_target=None, package=None):
    if effective_runner == "nextest":
        if package:
            return ["cargo", "nextest", "run", "--locked", "-p", package]
        if test_target:
            return ["cargo", "nextest", "run", "--locked", "--test", test_target]
        if name_filter is not None:
            # nextest takes the substring filter as a positional argument.
            return ["cargo", "nextest", "run", "--locked", "--workspace", name_filter]
        return ["cargo", "nextest", "run", "--locked", "--workspace"]
    if package:
        return ["cargo", "test", "--locked", "-p", package]
    if test_target:
        return ["cargo", "test", "--locked", "--test", test_target]
    if name_filter is not None:
        return ["cargo", "test", "--locked", name_filter]
    return ["cargo", "test", "--locked", "--workspace"]


def build_steps(
    skip_clippy=False,
    skip_tests=False,
    skip_scripts=False,
    scripts_only=False,
    test_runner="auto",
):
    if scripts_only and (skip_clippy or skip_tests or skip_scripts):
        raise ValueError("--scripts-only cannot be combined with --skip-* flags")
    py = sys.executable or "python3"
    if scripts_only:
        return _script_steps(py)
    steps = [
        ("fmt", ["cargo", "fmt", "--check"]),
        (
            "ui-layer",
            [py, str(ROOT / "scripts" / "check.py"), "--ui-layer-check"],
        ),
        (
            "cpui-check",
            [
                "cargo",
                "check",
                "--locked",
                "--no-default-features",
                "--features",
                "ui-cpui",
                "--bin",
                "clashlite",
            ],
        ),
        (
            "unsafe-safety",
            [py, str(ROOT / "scripts" / "check.py"), "--unsafe-safety-check"],
        ),
    ]
    if not skip_clippy:
        steps.append(
            (
                "clippy",
                ["cargo", "clippy", "--locked", "--workspace", "--all-targets", "--", "-D", "warnings"],
            )
        )
    if not skip_tests:
        steps.append(
            ("cargo-test", _rust_test_command(resolve_test_runner(test_runner)))
        )
        steps.append(("doc-commands", [py, str(ROOT / "scripts" / "check_docs.py")]))
    if not skip_scripts:
        steps.extend(_script_steps(py))
    steps.extend(
        [
            ("changelog-check", [py, str(ROOT / "scripts" / "changelog.py"), "check"]),
            ("website-sync", [py, str(ROOT / "scripts" / "check_website_sync.py")]),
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


def _step_record(
    name,
    cmd,
    duration_s,
    tests,
    exit_code,
    error,
    status,
    log_path=None,
    passed=None,
    failed=None,
    ignored=None,
):
    return {
        "name": name,
        "command": [check_changes.redact_output(str(part)) for part in cmd],
        "duration_s": round(duration_s, 6) if duration_s is not None else None,
        "tests": tests,
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
        "exit_code": exit_code,
        "error_location": check_changes.redact_output(error)[:200] if error else None,
        "status": status,
        "log_path": check_changes.redact_output(log_path) if log_path else None,
    }


def _write_redacted_log(name, text):
    safe = re.sub(r"[^A-Za-z0-9_.-]+", "-", name).strip("-") or "step"
    try:
        with tempfile.NamedTemporaryFile(
            "w", encoding="utf-8", prefix=f"clashlite-check-{safe}-", suffix=".log", delete=False
        ) as handle:
            handle.write(check_changes.redact_output(text))
            return handle.name
    except OSError:
        return None


def _targeted_steps(plan, test_runner="auto"):
    effective = resolve_test_runner(test_runner)
    py = sys.executable or "python3"
    steps = _script_steps(py, plan.script_tests) if plan.script_tests else []
    if any(change.path == "ChangeLog.md" for change in plan.changes):
        steps.append(("changelog-check", [py, str(ROOT / "scripts" / "changelog.py"), "check"]))
    for target in plan.cargo_targets:
        if target.package:
            steps.append(
                (
                    f"cargo-test:pkg:{target.package}",
                    _rust_test_command(effective, package=target.package),
                )
            )
        elif target.test_target:
            steps.append(
                (
                    f"cargo-test:test:{target.test_target}",
                    _rust_test_command(effective, test_target=target.test_target),
                )
            )
        else:
            steps.append(
                (
                    f"cargo-test:{target.filter}",
                    _rust_test_command(effective, name_filter=target.filter),
                )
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
    parser.add_argument(
        "--changed",
        action="store_true",
        help="Run only tests safely mapped from changed paths; else full gate. Never overall PASS",
    )
    parser.add_argument("--base", metavar="REF", help="With --changed, also diff against REF")
    parser.add_argument("--json", action="store_true", help="Print exactly one JSON object to stdout")
    parser.add_argument(
        "--test-runner",
        choices=("auto", "nextest", "cargo-test"),
        default="auto",
        help="Rust test runner: auto (nextest when installed), nextest, or cargo-test",
    )
    parser.add_argument("--unsafe-safety-check", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--ui-layer-check", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if args.ui_layer_check:
        if (
            args.unsafe_safety_check
            or args.changed
            or args.scripts_only
            or args.list
            or args.json
            or args.base is not None
            or args.skip_clippy
            or args.skip_tests
            or args.skip_scripts
            or args.test_runner != "auto"
        ):
            parser.error("--ui-layer-check cannot be combined with other modes")
        violations = find_ui_layer_violations()
        for violation in violations:
            print(violation, file=sys.stderr)
        return 1 if violations else 0
    if args.unsafe_safety_check:
        if (
            args.ui_layer_check
            or args.changed
            or args.scripts_only
            or args.list
            or args.json
            or args.base is not None
            or args.skip_clippy
            or args.skip_tests
            or args.skip_scripts
            or args.test_runner != "auto"
        ):
            parser.error("--unsafe-safety-check cannot be combined with other modes")
        violations = find_unsafe_safety_violations()
        for violation in violations:
            print(violation, file=sys.stderr)
        return 1 if violations else 0
    if args.base is not None and not args.changed:
        parser.error("--base requires --changed")
    if args.base is not None:
        try:
            check_changes.validate_base_ref(args.base)
        except check_changes.ChangeError as exc:
            parser.error(f"invalid --base: {exc}")
    if args.scripts_only and (args.skip_clippy or args.skip_tests or args.skip_scripts):
        parser.error("--scripts-only cannot be combined with --skip-* flags")
    if args.changed and args.scripts_only:
        parser.error("--changed cannot be combined with --scripts-only")
    if args.changed and (args.skip_clippy or args.skip_tests or args.skip_scripts):
        parser.error("--changed cannot be combined with --skip-* flags")

    skipped = not args.scripts_only and (
        args.skip_clippy or args.skip_tests or args.skip_scripts
    )
    mode, reasons, changes, records = "full", (), (), []

    def finish(result, code):
        if args.json:
            payload = {
                "result": result,
                "overall_pass": result == "PASS",
                "mode": mode,
                "reasons": [check_changes.redact_output(r) for r in reasons],
                "base": check_changes.redact_output(args.base) if args.base else args.base,
                "changes": [
                    {
                        "status": c.status,
                        "path": check_changes.redact_output(c.path),
                        "old_path": check_changes.redact_output(c.old_path) if c.old_path else c.old_path,
                    }
                    for c in changes
                ],
                "steps": records,
                "tests": sum(r["tests"] or 0 for r in records),
            }
            print(json.dumps(payload, ensure_ascii=False))
        elif result == "PASS":
            print("ALL CHECKS PASSED.")
            print("RESULT: PASS")
        elif result == "SCRIPTS-OK":
            print("SCRIPTS-ONLY: OK")
        elif result != "LIST":
            print(f"RESULT: {result}")
        return code

    try:
        if args.changed:
            try:
                changes = tuple(check_changes.collect_changes(base=args.base))
            except Exception as exc:  # unknown diff -> safe full fallback
                reasons = (f"git-error:{check_changes.redact_output(str(exc))}",)
                steps = build_steps(test_runner=args.test_runner)
            else:
                plan = check_changes.plan_changes(
                    changes, script_tests=OFFLINE_SCRIPT_TESTS
                )
                mode, reasons = plan.mode, plan.reasons
                steps = (
                    _targeted_steps(plan, test_runner=args.test_runner)
                    if plan.mode == "targeted"
                    else build_steps(test_runner=args.test_runner)
                )
        else:
            steps = build_steps(
                skip_clippy=args.skip_clippy,
                skip_tests=args.skip_tests,
                skip_scripts=args.skip_scripts,
                scripts_only=args.scripts_only,
                test_runner=args.test_runner,
            )
    except (OSError, UnicodeError) as exc:
        if not args.json:
            print(f"BLOCKED: cannot list script tests ({exc})", file=sys.stderr)
        return finish("BLOCKED", _EXIT_BLOCKED)

    if args.changed:
        if mode == "targeted":
            steps.append(("website-sync", [sys.executable or "python3", str(ROOT / "scripts" / "check_website_sync.py")]))
        if args.base:
            for name, command in steps:
                if name == "website-sync":
                    command.extend(["--base", args.base])

    has_cargo_test = any(name.startswith("cargo-test") for name, _cmd in steps)
    if (
        has_cargo_test
        and not args.list
        and args.test_runner == "nextest"
        and not has_nextest()
    ):
        hint = (
            "cargo-nextest not found; install cargo-nextest "
            "(e.g. taiki-e/install-action@nextest) or use "
            "--test-runner cargo-test"
        )
        print(f"BLOCKED: {hint}", file=sys.stderr)
        return finish("BLOCKED", _EXIT_BLOCKED)
    if has_cargo_test and args.test_runner == "auto" and not has_nextest():
        notice = "cargo-nextest not found; falling back to cargo test"
        if args.json:
            print(notice, file=sys.stderr, flush=True)
        else:
            print(notice, flush=True)

    if args.list:
        if args.json:
            records.extend(
                _step_record(name, cmd, None, None, None, None, "planned") for name, cmd in steps
            )
            return finish("LIST", 0)
        if args.changed:
            suffix = f" ({'; '.join(reasons)})" if reasons else ""
            print(f"mode: {mode}{suffix}")
        for name, cmd in steps:
            print(f"{name}: {' '.join(cmd)}")
        return 0

    if args.changed and not args.json:
        suffix = f" ({'; '.join(reasons)})" if reasons else ""
        print(f"==> changed: mode={mode}{suffix}", flush=True)

    fallback_done = False
    step_index = 0
    while step_index < len(steps):
        name, cmd = steps[step_index]
        step_index += 1
        if not args.json:
            print(f"==> [{name}] {' '.join(cmd)}", flush=True)
        # Capture test steps so their executed-test count can be checked;
        # other steps keep streaming to the terminal. JSON/changed steps are
        # captured too, for durations, counts, and a redacted temp log.
        is_test_step = name.startswith("cargo-test") or name.startswith("script:")
        want_log = args.json or args.changed
        kwargs = {"cwd": str(ROOT)}
        if is_test_step or want_log:
            kwargs.update(capture_output=True, text=True)
        started = time.perf_counter()
        try:
            result = subprocess.run(cmd, **kwargs)
        except (OSError, UnicodeError) as exc:
            records.append(
                _step_record(name, cmd, time.perf_counter() - started, None, None, str(exc), "blocked")
            )
            if not args.json:
                print(f"BLOCKED: {name} ({exc})", file=sys.stderr)
            return finish("BLOCKED", _EXIT_BLOCKED)
        duration = time.perf_counter() - started
        stdout = getattr(result, "stdout", None) or ""
        stderr = getattr(result, "stderr", None) or ""
        combined = stdout + "\n" + stderr
        tests = count_executed_tests(name, combined) if is_test_step else None
        rust_counts = (
            parse_test_counts(combined) if name.startswith("cargo-test") else None
        )
        count_kwargs = (
            {
                "passed": rust_counts["passed"],
                "failed": rust_counts["failed"],
                "ignored": rust_counts["ignored"],
            }
            if rust_counts is not None
            else {}
        )
        log_path = _write_redacted_log(name, combined) if want_log else None
        if not args.json:
            if stdout:
                print(stdout, end="")
            if stderr:
                print(stderr, end="", file=sys.stderr)
            if args.changed:
                print(f"step {name}: duration={duration:.3f}s tests={tests} log={log_path}")
        # nextest exits 4 on an empty selection. Only a parsed empty
        # summary may trigger the same full retry as cargo test.
        empty_selection = (
            mode == "targeted" and cmd[:2] == ["cargo", "nextest"]
            and result.returncode == 4 and tests == 0
            and (parse_nextest_summary(combined) or {}).get("tests_run") == 0
        )
        if result.returncode != 0 and not empty_selection:
            records.append(
                _step_record(
                    name, cmd, duration, tests, result.returncode,
                    check_changes.find_error_location(combined) or f"{name} exit {result.returncode}",
                    "failed", log_path, **count_kwargs,
                )
            )
            if not args.json:
                print(f"FAILED: {name} (exit {result.returncode})", file=sys.stderr)
            return finish("FAIL", result.returncode)
        if is_test_step and tests == 0:
            if args.changed and mode == "targeted" and not fallback_done:
                # A targeted filter that matched nothing proves nothing:
                # restart once as the full gate instead of failing. The
                # mode switch (and fallback_done) keeps this from looping;
                # a zero-test step inside the full gate still fails below.
                fallback_done = True
                mode = "full"
                reasons = (*reasons, "zero-tests-fallback")
                records.clear()
                try:
                    steps = build_steps(test_runner=args.test_runner)
                except (OSError, UnicodeError) as exc:
                    if not args.json:
                        print(f"BLOCKED: cannot list script tests ({exc})", file=sys.stderr)
                    return finish("BLOCKED", _EXIT_BLOCKED)
                step_index = 0
                if not args.json:
                    print(
                        f"FAILED: {name} (no tests executed); falling back to full gate",
                        file=sys.stderr,
                    )
                continue
            records.append(
                _step_record(
                    name, cmd, duration, tests, result.returncode,
                    f"{name}: no tests executed", "failed", log_path, **count_kwargs,
                )
            )
            if not args.json:
                print(f"FAILED: {name} (no tests executed)", file=sys.stderr)
            return finish("FAIL", _EXIT_EMPTY_TESTS)
        records.append(
            _step_record(
                name, cmd, duration, tests, result.returncode, None, "ok", log_path,
                **count_kwargs,
            )
        )

    if args.scripts_only:
        return finish("SCRIPTS-OK", 0)
    if skipped:
        return finish("PARTIAL", _EXIT_PARTIAL)
    if args.changed and mode == "targeted":
        return finish("TARGETED-OK", 0)
    return finish("PASS", 0)


if __name__ == "__main__":
    raise SystemExit(main())
