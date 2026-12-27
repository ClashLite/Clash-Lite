#!/usr/bin/env python3
"""汇集 Linux/Windows/macOS 三端验收报告并严格验证集成结果。

三端报告必须来自同一完整提交（且与 ``--commit`` 一致）、同一分支、
同一基线与范围，各自状态为 ``complete`` 且覆盖要求的 Desktop checks
核心步骤（默认对应 ``scripts/check.py`` 完整门禁的 fmt、ui-layer、
unsafe-safety、clippy、cargo-test、doc-commands 与 changelog/diff 步骤）。
缺失、重复、失败、部分通过或任何不一致都判失败、退出码 1。

接线：新工作流 ``integration-acceptance.yml`` 在三端以相同提交运行
``check.py --json`` 并用 ``task_report.py --from-check-json`` 生成报告，
收集任务运行本脚本；也可手工收集三端报告后运行::

    python3 scripts/verify_integration.py --reports-dir <目录> --commit <完整SHA>
"""
import argparse
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import task_report  # noqa: E402

PLATFORMS = task_report.PLATFORMS
DEFAULT_REQUIRED_CHECKS = (
    "fmt",
    "ui-layer",
    "unsafe-safety",
    "clippy",
    "cargo-test",
    "doc-commands",
    "changelog-check",
    "changelog-audit",
    "changelog-preview",
    "changelog-stable",
    "diff-check",
    "diff-check-staged",
)


def verify_reports(reports, expected_commit=None, required_checks=None):
    """reports: list[(来源名, dict)]。返回 (是否通过, 错误列表, 摘要)。"""
    required = tuple(required_checks or DEFAULT_REQUIRED_CHECKS)
    errors = []
    by_platform = {}
    for source, report in reports:
        for error in task_report.validate_report(report):
            errors.append(f"{source}: {error}")
        platform = report.get("platform") if isinstance(report, dict) else None
        if platform in PLATFORMS:
            if platform in by_platform:
                errors.append(f"duplicate report for platform {platform}: {source}")
            else:
                by_platform[platform] = report
    for platform in PLATFORMS:
        if platform not in by_platform:
            errors.append(f"missing report for platform {platform}")

    commits = {r.get("commit") for r in by_platform.values()}
    branches = {r.get("branch") for r in by_platform.values()}
    bases = {str(r.get("base")) for r in by_platform.values()}
    scopes = {tuple(r.get("scope") or ()) for r in by_platform.values()}
    if len(by_platform) == len(PLATFORMS):
        if len(commits) != 1:
            errors.append(f"commit mismatch across platforms: {sorted(map(str, commits))}")
        if len(branches) != 1:
            errors.append(f"branch mismatch across platforms: {sorted(map(str, branches))}")
        if len(bases) != 1:
            errors.append(f"base mismatch across platforms: {sorted(bases)}")
        if len(scopes) != 1:
            errors.append("scope mismatch across platforms")
        commit = next(iter(commits)) if len(commits) == 1 else None
        if expected_commit and commit != expected_commit:
            errors.append(f"commit {commit!r} != expected {expected_commit!r}")
    elif expected_commit:
        commit = expected_commit
    else:
        commit = next(iter(commits)) if len(commits) == 1 else None

    for platform, report in sorted(by_platform.items()):
        if report.get("status") != "complete":
            errors.append(
                f"{platform}: status is {report.get('status')!r}, expected 'complete'"
            )
        names = {c.get("name") for c in report.get("checks") or []}
        missing = [name for name in required if name not in names]
        if missing:
            errors.append(f"{platform}: missing required checks: {', '.join(missing)}")

    summary = {
        "result": "PASS" if not errors else "FAIL",
        "commit": commit,
        "branch": next(iter(branches)) if len(branches) == 1 else None,
        "platforms": {
            platform: {
                "status": report.get("status"),
                "checks": len(report.get("checks") or []),
            }
            for platform, report in sorted(by_platform.items())
        },
        "errors": errors,
    }
    return not errors, errors, summary


def load_reports(paths):
    reports, errors = [], []
    for path in paths:
        try:
            data = json.loads(Path(path).read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            errors.append(f"{path}: unreadable report: {exc}")
            continue
        reports.append((str(path), data))
    return reports, errors


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Verify Linux/Windows/macOS acceptance reports for one commit."
    )
    parser.add_argument("reports", nargs="*", help="Report JSON files")
    parser.add_argument("--reports-dir", help="Directory of report JSON files")
    parser.add_argument("--commit", help="Expected full commit SHA")
    parser.add_argument(
        "--require-check", action="append", default=[], metavar="NAME",
        help="Required check name (repeatable; replaces the default set)",
    )
    args = parser.parse_args(argv)
    paths = list(args.reports)
    if args.reports_dir:
        directory = Path(args.reports_dir)
        if not directory.is_dir():
            print(f"verify_integration: reports dir not found: {directory}", file=sys.stderr)
            return 1
        paths.extend(str(p) for p in sorted(directory.glob("*.json")))
    if not paths:
        parser.error("give report files or --reports-dir")
    if args.commit and not task_report._COMMIT_RE.match(args.commit):
        print(f"verify_integration: invalid --commit: {args.commit!r}", file=sys.stderr)
        return 2
    reports, load_errors = load_reports(paths)
    required = args.require_check or None
    ok, errors, summary = verify_reports(
        reports, expected_commit=args.commit, required_checks=required
    )
    errors = load_errors + errors
    summary["errors"] = errors
    summary["result"] = "PASS" if not errors else "FAIL"
    print(json.dumps(summary, ensure_ascii=False, indent=2, sort_keys=True))
    return 0 if not errors else 1


if __name__ == "__main__":
    raise SystemExit(main())
