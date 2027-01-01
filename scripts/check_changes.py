"""Changed-path collection and safe targeted-plan inference for check.py.

Pure-ish helpers: git ``-z`` parsing never quotes paths, and planning only
targets paths whose test mapping is unambiguous. Anything unknown, shared,
deleted, renamed, copied, type-changed, empty, or without a matching test
falls back to the full gate. This module never runs tests itself.
"""
from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parent.parent

# scripts/<module>.py -> offline test file that covers it.
SCRIPT_TEST_MAP = {
    "changelog": "test_changelog.py",
    "change_fragments": "test_change_fragments.py",
    "file_ownership": "test_file_ownership.py",
    "task_report": "test_task_report.py",
    "verify_integration": "test_verify_integration.py",
    "check": "test_check.py",
    "check_website_sync": "test_website_sync.py",
    "check_changes": "test_check.py",
    "ci_targets": "test_check.py",
    "desktop_ci": "test_packaging.py",
    "installer": "test_packaging.py",
    "android_ci": "test_android.py",
    "android_release": "test_android_release.py",
    "doctor": "test_tooling.py",
    "install_nsh_skills": "test_tooling.py",
    "task_tree": "test_task_tree.py",
    "package": "test_packaging.py",
    "site_notes": "test_site_notes.py",
    "update_manifest": "test_update_manifest.py",
}

# Module prefixes whose regression suites live outside implementation files.
MODULE_SUITES = ("ui", "features/network", "subscriptions", "network", "service")
MEMBER_SUITES = frozenset({
    "clashlite-common", "clashlite-compat", "clashlite-enhance", "clashlite-js",
    "clashlite-migration", "clashlite-nodes", "clashlite-regions", "clashlite-yaml",
})

_UNSAFE_STATUSES = {"D", "R", "C", "T"}


class ChangeError(RuntimeError):
    pass


@dataclass(frozen=True)
class Change:
    status: str  # A/M/D/R/C/T from diff; U = untracked
    path: str
    old_path: str | None = None


@dataclass(frozen=True)
class CargoTarget:
    filter: str | None = None  # substring test-name filter
    test_target: str | None = None  # --test <stem> for integration tests
    package: str | None = None  # -p <package> for a workspace-member crate


@dataclass(frozen=True)
class Plan:
    mode: str  # "targeted" | "full"
    reasons: tuple = ()
    changes: tuple = ()
    script_tests: tuple = ()  # test filenames, e.g. "test_check.py"
    cargo_targets: tuple = ()  # CargoTarget entries


def _tokens(data):
    if isinstance(data, (bytes, bytearray)):
        raw = bytes(data).split(b"\0")
        return [t.decode("utf-8", "surrogateescape") for t in raw]
    return str(data).split("\0")


def parse_name_status_z(data):
    """Parse ``git diff --name-status -z`` output.

    Records are ``STATUS NUL path NUL``; renames/copies add the source path:
    ``R100 NUL old NUL new NUL``. ``-z`` keeps newlines/spaces in paths raw.
    """
    toks = [t for t in _tokens(data)]
    changes, i = [], 0
    while i < len(toks):
        if not toks[i]:
            i += 1
            continue
        status = toks[i][:1]
        i += 1
        if status in ("R", "C") and i + 1 < len(toks):
            changes.append(Change(status, toks[i + 1], toks[i]))
            i += 2
        elif i < len(toks):
            changes.append(Change(status, toks[i]))
            i += 1
    return changes


def parse_untracked_z(data):
    """Parse ``git ls-files --others -z`` output: one path per NUL record."""
    return [Change("U", t) for t in _tokens(data) if t]


def merge_changes(*groups):
    """Flatten change groups, dropping exact duplicates, order preserved."""
    seen, out = set(), []
    for group in groups:
        for change in group:
            key = (change.status, change.path, change.old_path)
            if key not in seen:
                seen.add(key)
                out.append(change)
    return out


def _git_z(args):
    result = subprocess.run(
        ["git", "-c", "core.quotepath=false", *args], cwd=str(ROOT), capture_output=True
    )
    if result.returncode != 0:
        detail = (result.stderr or b"").decode("utf-8", "replace").strip().splitlines()
        raise ChangeError(detail[0] if detail else f"git {' '.join(args)} failed")
    return result.stdout or b""


def validate_base_ref(base):
    """Reject option/range injection in a --base ref (syntax only).

    Existence is checked separately in collect_changes via rev-parse, so
    only a real commit can reach the diff. A leading ``-`` would be parsed
    by git as an option; whitespace/control, ``..`` ranges and refspec or
    glob characters have no place in a single commit ref either.
    """
    if not isinstance(base, str) or not base or base != base.strip():
        raise ChangeError("empty or padded base ref")
    if base.startswith("-") or ".." in base:
        raise ChangeError(f"unsafe base ref {base!r}")
    if any(ord(c) < 0x20 or ord(c) == 0x7F or c.isspace() for c in base):
        raise ChangeError(f"unsafe base ref {base!r}")
    if any(c in base for c in ':?*[\\'):
        raise ChangeError(f"unsafe base ref {base!r}")
    return base


def collect_changes(base=None):
    """Merge unstaged, staged, untracked, and optional baseline diffs.

    With ``base``, the baseline diff is ``base..HEAD`` (two commits), and
    ``base`` must first verify as an existing commit.
    """
    if base is not None:
        validate_base_ref(base)
        _git_z(["rev-parse", "--verify", "--quiet", f"{base}^{{commit}}"])
    name_status = ["diff", "--name-status", "-z", "-M"]
    groups = [
        parse_name_status_z(_git_z([*name_status])),
        parse_name_status_z(_git_z(["diff", "--cached", *name_status[1:]])),
        parse_untracked_z(_git_z(["ls-files", "--others", "--exclude-standard", "-z"])),
    ]
    if base is not None:
        groups.append(parse_name_status_z(_git_z([*name_status, base, "HEAD"])))
    return merge_changes(*groups)


def _rust_has_tests(path):
    try:
        text = (ROOT / path).read_text(encoding="utf-8")
    except (OSError, UnicodeError):
        return False
    return "#[test]" in text or "#[cfg(test)]" in text


def _module_filter(path):
    parts = Path(path).parts[1:]  # drop src/
    if parts[-1] == "mod.rs":
        parts = parts[:-1]
    else:
        parts = (*parts[:-1], parts[-1][:-3])  # strip .rs
    return "::".join(parts)


def _classify(path, script_tests, has_rust_tests):
    """Return ("script", file) | ("cargo", CargoTarget) | ("shared"/"unknown", why)."""
    if not path or path.startswith(("/", "~")) or ".." in Path(path).parts:
        return "unknown", f"unsafe path {path!r}"
    parts = Path(path).parts
    if path == "ChangeLog.md" and "test_changelog.py" in script_tests:
        return "script", "test_changelog.py"
    if len(parts) == 2 and parts[0] == "locales" and path.endswith(".json"):
        return "cargo", CargoTarget(filter="i18n::")
    if path == "scripts/bench/screenshots.py" and "test_tooling.py" in script_tests:
        return "script", "test_tooling.py"
    if path == "scripts/bench/screenshot_compare.py" \
            and "test_screenshot_compare.py" in script_tests:
        return "script", "test_screenshot_compare.py"
    if parts[0] == "scripts" and len(parts) == 2:
        name = parts[1]
        if name.startswith("test_") and name.endswith(".py"):
            return ("script", name) if name in script_tests else ("unknown", path)
        if name.endswith(".py"):
            test = SCRIPT_TEST_MAP.get(name[:-3])
            if test and test in script_tests:
                return "script", test
        return "unknown", path
    if parts[:1] == ("tests",) and len(parts) == 2 and path.endswith(".rs") and parts[-1] != ".rs":
        # Only direct children of tests/ are Cargo integration targets;
        # deeper files are helpers, not runnable test targets.
        return "cargo", CargoTarget(test_target=parts[-1][:-3])
    if parts[:1] == ("src",) and path.endswith(".rs"):
        # Crate wiring and top-level modules are shared: a targeted filter
        # would miss callers elsewhere. mod.rs files declare siblings.
        if len(parts) < 3 or parts[-1] == "mod.rs":
            return "shared", path
        # These suites keep regression tests in sibling files. Run the
        # owning module, including its inline tests, once per change set.
        for module in MODULE_SUITES:
            if path.startswith(f"src/{module}/"):
                return "cargo", CargoTarget(filter=module.replace("/", "::") + "::")
        if not has_rust_tests(path):
            return "unknown", f"no tests in {path}"
        return "cargo", CargoTarget(filter=_module_filter(path))
    if parts[:1] == ("crates",):
        if len(parts) >= 3 and parts[1] in MEMBER_SUITES:
            if parts[1] == "clashlite-common" or (parts[2] == "src" and path.endswith(".rs")):
                return "cargo", CargoTarget(package=parts[1])
        return "shared", path
    return "unknown", path


def plan_changes(changes, script_tests=(), has_rust_tests=None):
    """Decide targeted vs full. Only a fully classifiable, non-empty,
    add/modify-only change set with at least one matched test is targeted."""
    changes = tuple(changes)
    if has_rust_tests is None:
        has_rust_tests = _rust_has_tests
    if not changes:
        return Plan("full", ("empty",), changes)
    reasons, scripts, cargo = [], [], []
    for change in changes:
        if change.status in _UNSAFE_STATUSES or change.old_path is not None:
            reasons.append(f"{change.status}:{change.old_path or change.path}")
            continue
        kind, value = _classify(change.path, tuple(script_tests), has_rust_tests)
        if kind == "script":
            if value not in scripts:
                scripts.append(value)
        elif kind == "cargo":
            if value not in cargo:
                cargo.append(value)
        else:
            reasons.append(f"{kind}:{value}")
    if reasons:
        return Plan("full", tuple(reasons), changes)
    if not scripts and not cargo:
        return Plan("full", ("zero-match",), changes)
    return Plan("targeted", (), changes, tuple(scripts), tuple(cargo))


_SECRET_RE = re.compile(
    r"(?i)(bearer\s+)\S+|((?:authorization\s*[:=]\s*(?:bearer\s+)?)|"
    r"(?:token|password|passwd|secret|api[_-]?key)\s*[:=]\s*)\S+"
)
_URL_CRED_RE = re.compile(r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/@:]+(?::[^\s/@]*)?@")
_WIN_HOME_RE = re.compile(r"[A-Za-z]:\\Users\\[^\\]+\\")
_UNIX_HOME_RE = re.compile(r"/(?:Users|home)/[^/\s]+/")


def redact_output(text, root=None):
    """Strip repo/home paths and obvious credentials from log text."""
    if not text:
        return ""
    out = str(text)
    out = _URL_CRED_RE.sub(r"\1<redacted>@", out)
    out = _SECRET_RE.sub(lambda m: (m.group(1) or (m.group(2) or "")) + "<redacted>", out)
    # Match a repository inside the home directory before its parent.
    for known, marker in ((str(root or ROOT), "<repo>"), (str(Path.home()), "<home>")):
        if known and known != "/":
            out = out.replace(known, marker)
    out = _WIN_HOME_RE.sub(r"<home>\\", out)
    return _UNIX_HOME_RE.sub("<home>/", out)


_RUST_ARROW_RE = re.compile(r"-->\s*((?:[A-Za-z]:)?[^\s]+?):(\d+)(?::\d+)?(?:\s|$|:)")
_ERROR_RES = (
    re.compile(r'File "([^"]+)", line (\d+)'),
    re.compile(r"panicked at ([^\s:]+:\d+)"),
    re.compile(r"^(?:FAILED|ERROR|error(?:\[|:)[^\n]*|assertion[^\n]*failed[^\n]*)$", re.MULTILINE),
)


def find_error_location(output):
    """First plausible failure location (redacted, truncated), or None.

    A Rust diagnostic arrow (``--> path/file.rs:LINE:COL``) wins over any
    other location in the output, wherever it appears.
    """
    if not output:
        return None
    match = _RUST_ARROW_RE.search(output)
    if match:
        return redact_output(f"{match.group(1)}:{match.group(2)}"[:200]).strip()
    for index, pattern in enumerate(_ERROR_RES):
        match = pattern.search(output)
        if match:
            text = next((g for g in match.groups() if g), match.group(0))
            prefix = "line " if index == 0 else ""
            suffix = f":{match.group(2)}" if index == 0 else ""
            return redact_output(f"{prefix}{text}{suffix}"[:200]).strip()
    return None
