#!/usr/bin/env python3
"""每任务一份结构化、脱敏的验收报告（JSON）。

报告含任务分支、提交（完整 SHA）、范围（相对基线变更文件）与逐项检查
结果，并按固定规则导出总体状态：任一项失败为 ``failed``；全部通过且
至少一项为 ``complete``；其余（含无检查、含跳过）为 ``partial``。
路径与详情先经 ``check_changes.redact_output`` 脱敏再截断，不写入原始
日志。``--from-check-json`` 可直接把 ``scripts/check.py --json`` 的
步骤结果转成报告检查项（ok->pass、failed/blocked->fail、planned->skip）。
"""
import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_changes  # noqa: E402

SCHEMA_VERSION = 1
PLATFORMS = ("linux", "windows", "macos")
CHECK_STATUSES = ("pass", "fail", "skip")
REPORT_STATUSES = ("complete", "partial", "failed")
_BRANCH_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]*$")
_CHECK_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._:/-]*$")
_COMMIT_RE = re.compile(r"^[0-9a-f]{40,64}$")
_SECRET_RE = re.compile(r"(?i)\b(token|secret|password|api[_-]?key)\s*[:=]\s*\S+")
_MAX_DETAIL = 200


class ReportError(ValueError):
    """报告输入或结构不合法。"""


def detect_platform(raw=None):
    raw = (raw or sys.platform).lower()
    if raw.startswith("win"):
        return "windows"
    if raw.startswith("darwin") or raw.startswith("mac"):
        return "macos"
    if raw.startswith("linux"):
        return "linux"
    raise ReportError(f"unsupported platform: {raw!r}")


def redact(text, root=None):
    out = check_changes.redact_output(str(text), root=str(root) if root else None)
    if root:
        # macOS 把 /var、/tmp 解析到 /private 前缀，两种写法都要遮盖。
        root_text = str(root)
        variants = {root_text}
        if root_text.startswith("/private/"):
            variants.add(root_text[len("/private"):])
        elif root_text.startswith(("/var/", "/tmp/")):
            variants.add("/private" + root_text)
        for variant in variants:
            out = out.replace(variant, "<repo>")
    out = _SECRET_RE.sub(r"\1=<REDACTED>", out)
    return out[:_MAX_DETAIL]


def derive_status(checks):
    statuses = [c["status"] for c in checks]
    if "fail" in statuses:
        return "failed"
    if statuses and all(s == "pass" for s in statuses):
        return "complete"
    return "partial"


def normalize_checks(checks, root=None):
    normalized, seen = [], set()
    for item in checks:
        if isinstance(item, str):
            name, _, status = item.partition(":")
            detail = ""
        else:
            name, status, detail = item.get("name"), item.get("status"), item.get("detail", "")
        if not name or not _CHECK_NAME_RE.match(str(name)):
            raise ReportError(f"invalid check name: {name!r}")
        if status not in CHECK_STATUSES:
            raise ReportError(f"invalid status for check {name!r}: {status!r}")
        if name in seen:
            raise ReportError(f"duplicate check name: {name}")
        seen.add(name)
        normalized.append(
            {"name": str(name), "status": status, "detail": redact(detail or "", root)}
        )
    return normalized


def checks_from_check_json(payload):
    """把 check.py --json 载荷的 steps 转成报告检查项。"""
    if not isinstance(payload, dict) or not isinstance(payload.get("steps"), list):
        raise ReportError("--from-check-json expects a check.py --json payload with steps")
    mapping = {"ok": "pass", "failed": "fail", "blocked": "fail", "planned": "skip"}
    checks = []
    for step in payload["steps"]:
        name = step.get("name")
        status = mapping.get(str(step.get("status", "")))
        if not name or status is None:
            raise ReportError(f"invalid check.py step: {step!r}")
        detail = step.get("error") or ""
        checks.append({"name": name, "status": status, "detail": detail})
    # 整体结果不是 PASS 时（TARGETED-OK/PARTIAL/SCRIPTS-OK/LIST 等定向或
    # 部分运行），即使已执行步骤全过也不能算完整通过；FAIL 已由步骤呈现，
    # 仍补记整体结果以免载荷自相矛盾时误判 complete。
    result = str(payload.get("result") or "")
    if result and result != "PASS":
        checks.append(
            {"name": "overall-result", "status": "skip", "detail": result}
        )
    return checks


def _git(repo, *args):
    result = subprocess.run(
        ["git", "-C", str(repo), *args], capture_output=True, text=True
    )
    if result.returncode != 0:
        raise ReportError(f"git {' '.join(args)} failed: {(result.stderr or '').strip()}")
    return result.stdout


def _scope(repo, base):
    paths = set()
    if base:
        out = _git(repo, "diff", "--name-only", f"{base}...HEAD")
        paths.update(line.strip() for line in out.splitlines() if line.strip())
    out = _git(repo, "status", "--porcelain")
    for line in out.splitlines():
        if len(line) > 3:
            paths.add(line[3:].split(" -> ")[-1].strip().strip('"'))
    return sorted(paths)


def build_report(repo=".", branch=None, base=None, checks=(), commit=None,
                 platform=None, now=None):
    repo_path = Path(repo).resolve()
    toplevel = Path(_git(repo_path, "rev-parse", "--show-toplevel").strip()).resolve()
    branch = branch or _git(repo_path, "branch", "--show-current").strip()
    if not branch or not _BRANCH_RE.match(branch) or ".." in branch:
        raise ReportError(f"invalid branch: {branch!r}")
    commit = commit or _git(repo_path, "rev-parse", "HEAD").strip()
    if not _COMMIT_RE.match(commit):
        raise ReportError(f"invalid commit: {commit!r}")
    normalized = normalize_checks(checks, root=toplevel)
    moment = now or datetime.now(timezone.utc)
    if isinstance(moment, datetime) and moment.tzinfo is None:
        moment = moment.replace(tzinfo=timezone.utc)
    return {
        "schema_version": SCHEMA_VERSION,
        "branch": branch,
        "commit": commit,
        "platform": detect_platform(platform),
        "base": base,
        "scope": [redact(p, toplevel) for p in _scope(repo_path, base)],
        "checks": normalized,
        "status": derive_status(normalized),
        "generated_at": moment.astimezone(timezone.utc).isoformat().replace("+00:00", "Z"),
    }


def validate_report(report):
    """返回结构错误列表（空列表表示合法且状态自洽）。"""
    errors = []
    if not isinstance(report, dict):
        return ["report must be a JSON object"]
    if report.get("schema_version") != SCHEMA_VERSION:
        errors.append(f"unsupported schema_version: {report.get('schema_version')!r}")
    branch = report.get("branch")
    if not isinstance(branch, str) or not _BRANCH_RE.match(branch) or ".." in branch:
        errors.append(f"invalid branch: {branch!r}")
    if not _COMMIT_RE.match(str(report.get("commit", ""))):
        errors.append(f"invalid commit: {report.get('commit')!r}")
    if report.get("platform") not in PLATFORMS:
        errors.append(f"invalid platform: {report.get('platform')!r}")
    if not isinstance(report.get("scope"), list) or not all(
        isinstance(p, str) for p in report.get("scope", [])
    ):
        errors.append("scope must be a list of strings")
    try:
        normalized = normalize_checks(report.get("checks") or [])
    except ReportError as exc:
        errors.append(str(exc))
        normalized = []
    if report.get("status") not in REPORT_STATUSES:
        errors.append(f"invalid status: {report.get('status')!r}")
    elif normalized and report["status"] != derive_status(normalized):
        errors.append(
            f"status {report['status']!r} inconsistent with checks "
            f"(expected {derive_status(normalized)!r})"
        )
    elif not normalized and report["status"] != derive_status([]):
        errors.append("status inconsistent with empty checks (expected 'partial')")
    return errors


def write_report(report, path):
    errors = validate_report(report)
    if errors:
        raise ReportError("; ".join(errors))
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(dir=str(path.parent), prefix=".report-", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            json.dump(report, handle, ensure_ascii=False, indent=2, sort_keys=True)
            handle.write("\n")
        os.replace(tmp_name, path)
    except BaseException:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise
    return path


def main(argv=None):
    parser = argparse.ArgumentParser(description="Build or verify a redacted task acceptance report.")
    parser.add_argument("--repo", default=".", help="Task worktree/repository")
    parser.add_argument("--branch", help="Task branch (default: current branch)")
    parser.add_argument("--base", help="Base ref; scope is base...HEAD plus working tree")
    parser.add_argument("--platform", choices=PLATFORMS, help="Override detected platform")
    parser.add_argument("--check", action="append", default=[], metavar="NAME:STATUS",
                        help="Check result, STATUS in pass/fail/skip (repeatable)")
    parser.add_argument("--from-check-json", help="check.py --json output file to convert")
    parser.add_argument("--out", help="Write report JSON here instead of stdout")
    parser.add_argument("--verify", metavar="REPORT", help="Validate an existing report file")
    args = parser.parse_args(argv)
    try:
        if args.verify:
            report = json.loads(Path(args.verify).read_text(encoding="utf-8"))
            errors = validate_report(report)
            for error in errors:
                print(f"task_report: {error}", file=sys.stderr)
            if not errors:
                print(f"status={report['status']} branch={report['branch']} commit={report['commit']}")
            return 1 if errors else 0
        checks = list(args.check)
        if args.from_check_json:
            payload = json.loads(Path(args.from_check_json).read_text(encoding="utf-8"))
            checks.extend(checks_from_check_json(payload))
        report = build_report(
            args.repo, branch=args.branch, base=args.base, checks=checks,
            platform=args.platform,
        )
        if args.out:
            write_report(report, args.out)
            print(f"wrote {args.out} status={report['status']}")
        else:
            print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))
    except (ReportError, ValueError, OSError) as exc:
        print(f"task_report: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
