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

_RUST_RESULT_RE = re.compile(r"test result:\s+\w+\.\s+(\d+) passed;\s+(\d+) failed")
_SCRIPT_RAN_RE = re.compile(r"^Ran (\d+) tests?\b", re.MULTILINE)

# Offline script suites shared by the full gate, ``--scripts-only`` and CI.
# The Linux recovery/egress scripts need system isolation and stay out.
OFFLINE_SCRIPT_TESTS = (
    "test_changelog.py",
    "test_check.py",
    "test_packaging.py",
    "test_site_notes.py",
    "test_task_tree.py",
    "test_update_manifest.py",
)


def count_executed_tests(step_name, output):
    """Executed test count for a test step, summed over all of its targets.

    ``cargo test`` prints one ``test result:`` line per target and a target
    may legitimately run zero tests, so only the summed total decides
    emptiness. Returns ``None`` for steps that run no tests.
    """
    if step_name.startswith("cargo-test"):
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


def build_steps(skip_clippy=False, skip_tests=False, skip_scripts=False, scripts_only=False):
    if scripts_only and (skip_clippy or skip_tests or skip_scripts):
        raise ValueError("--scripts-only cannot be combined with --skip-* flags")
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


def _step_record(name, cmd, duration_s, tests, exit_code, error, status, log_path=None):
    return {
        "name": name,
        "command": [check_changes.redact_output(str(part)) for part in cmd],
        "duration_s": round(duration_s, 6) if duration_s is not None else None,
        "tests": tests,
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


def _targeted_steps(plan):
    py = sys.executable or "python3"
    steps = _script_steps(py, plan.script_tests) if plan.script_tests else []
    for target in plan.cargo_targets:
        if target.test_target:
            steps.append(
                (
                    f"cargo-test:test:{target.test_target}",
                    ["cargo", "test", "--locked", "--test", target.test_target],
                )
            )
        else:
            steps.append(
                (f"cargo-test:{target.filter}", ["cargo", "test", "--locked", target.filter])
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
    args = parser.parse_args(argv)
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
                steps = build_steps()
            else:
                plan = check_changes.plan_changes(
                    changes, script_tests=OFFLINE_SCRIPT_TESTS
                )
                mode, reasons = plan.mode, plan.reasons
                steps = _targeted_steps(plan) if plan.mode == "targeted" else build_steps()
        else:
            steps = build_steps(
                skip_clippy=args.skip_clippy,
                skip_tests=args.skip_tests,
                skip_scripts=args.skip_scripts,
                scripts_only=args.scripts_only,
            )
    except (OSError, UnicodeError) as exc:
        if not args.json:
            print(f"BLOCKED: cannot list script tests ({exc})", file=sys.stderr)
        return finish("BLOCKED", _EXIT_BLOCKED)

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
        log_path = _write_redacted_log(name, combined) if want_log else None
        if not args.json:
            if stdout:
                print(stdout, end="")
            if stderr:
                print(stderr, end="", file=sys.stderr)
            if args.changed:
                print(f"step {name}: duration={duration:.3f}s tests={tests} log={log_path}")
        if result.returncode != 0:
            records.append(
                _step_record(
                    name, cmd, duration, tests, result.returncode,
                    check_changes.find_error_location(combined) or f"{name} exit {result.returncode}",
                    "failed", log_path,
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
                    steps = build_steps()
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
                    f"{name}: no tests executed", "failed", log_path,
                )
            )
            if not args.json:
                print(f"FAILED: {name} (no tests executed)", file=sys.stderr)
            return finish("FAIL", _EXIT_EMPTY_TESTS)
        records.append(
            _step_record(name, cmd, duration, tests, result.returncode, None, "ok", log_path)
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
