"""Offline website impact report. Never write to either checkout or run site code."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

import check_changes as changes
import update_manifest as updates

ROOT = changes.ROOT
ASSETS = tuple(f"{page}-{lang}-{tone}.webp" for page in ("home", "android")
               for lang in ("zh", "en") for tone in ("light", "dark"))
SCOPES = {
    "android": ("Android 界面或行为", "首页 Android 预览、中英文亮暗截图、使用手册", "审核过的正式版截图"),
    "desktop": ("桌面界面", "首页交互演示、桌面亮暗预览、使用手册", "审核过的正式版截图"),
    "guide": ("功能或文案", "中英文功能介绍、使用手册、常见问题", ""),
    "network": ("代理、TUN 或 DNS", "使用手册、网络说明、常见问题", ""),
    "settings": ("设置项或外观", "设置演示、亮暗主题、常见问题", ""),
    "routing": ("订阅、节点、规则或连接", "对应演示及使用说明", ""),
    "download": ("平台、安装包或系统要求", "平台检测、下载页、兼容性与安装说明", "正式版附件大小"),
    "release": ("更新或发布", "更新清单、通道、分平台发布说明及迁移记录", "发布流程生成的更新清单与正式版日志"),
    "brand": ("品牌资源", "品牌页、首页、组织主页", ""),
    "performance": ("实测报告", "设备条件、统计口径、样本与来源", "通过审核的标准报告"),
    "roadmap": ("开发进度", "公开看板、路线图、实验中心与资源菜单", "公开 Issue 与 PR"),
    "preview": ("公开截图", "亮暗主题与中英文配对、敏感内容", "正式版截图"),
    "rules": ("分流规则", "规则中心的预设与统计", "最近两个有效规则版本"),
}
# Path and changed text are suggestions, not hard validation failures.
HINTS = {
    "download": r"minsdk|minimumsystemversion|deployment_target|最低系统|glibc\s*[0-9]|min_android_api",
    "network": r"\b(?:tun|dns|system[_ -]?proxy|vpnservice)\b|系统代理|域名解析",
    "settings": r"settings?|preferences?|theme|主题|设置项",
    "routing": r"subscri|proxy.group|node\b|chain.proxy|rule.provider|订阅|节点|分流|连接管理",
    "rules": r"clashlite-rules|smart.routing|智能分流",
    "roadmap": r"\b(?:closes?|fixes|resolves)\s+#\d+|实验中心|体验包|experimental build",
}


def git(*args, optional=False):
    p = subprocess.run(["git", *args], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if p.returncode and not optional:
        raise changes.ChangeError("无法读取 Git 范围或工作区")
    return None if p.returncode else p.stdout


def resolve(ref):
    changes.validate_base_ref(ref)
    raw = git("rev-parse", "--verify", "--quiet", "--end-of-options", f"{ref}^{{commit}}", optional=True)
    return raw.decode().strip() if raw else None


def collect(base=None, after=None, fork=False):
    """A range is immutable. A lone --base additionally includes local work."""
    notices, diffs, groups = [], [], []
    if after is None:
        groups.append(changes.collect_changes())
        diffs.extend([(), ("--cached",)])
    if base is not None:
        head = resolve(after or "HEAD")
        if not head:
            raise changes.ChangeError("目标提交不存在")
        if re.fullmatch("0{40}|0{64}", base):
            # A newly pushed ref has no 'before' commit. Compare the entire tree.
            files = git("ls-tree", "-r", "-z", "--name-only", head).split(b"\0")
            groups.append([changes.Change("A", f.decode("utf-8", "surrogateescape")) for f in files if f])
        else:
            left = resolve(base)
            if left and fork:
                raw = git("merge-base", left, head, optional=True)
                left = raw.decode().strip() if raw else None
            if left:
                groups.append(changes.parse_name_status_z(
                    git("diff", "--no-ext-diff", "--no-textconv", "--name-status", "-z", "-M", left, head, "--")))
                diffs.append((left, head))
            else:
                notices.append("基准提交或共同祖先不可用，未推断提交差异。请补齐历史后复核。")
    return changes.merge_changes(*groups), diffs, notices


def classify(path):
    p = path.lower()
    if (p.startswith(("tests/", "scripts/test_", "android/app/src/test/", "android/app/src/androidtest/"))
            or "/tests/" in p or p.endswith(("_test.rs", "test.kt", ".md.bak"))):
        return set()
    if p.startswith("docs/preview/"):
        return {"preview"} if p.split("/")[-1] in ASSETS else {"guide"}
    if p.startswith("docs/benchmarks/"):
        return {"performance"}
    if p.startswith(("icons/", "assets/")):
        return {"brand"}
    if p in {"docs/roadmap.md", "roadmap.md"}:
        return {"roadmap"}
    if p in {"changelog.md", "scripts/site_notes.py", "scripts/update_manifest.py",
             "scripts/release.py", "src/updater.rs", ".github/workflows/release.yml"} or p.startswith(".changes/"):
        return {"release"}
    if p in {"scripts/release_matrix.py", "scripts/package.py", "scripts/android_release.py",
             "android/app/build.gradle.kts", "android/app/src/main/androidmanifest.xml"}:
        return {"download", "release"}
    if p.startswith(("docs/guide", "docs/android", "docs/faq", "readme", "locales/")):
        return {"guide"}
    found = set()
    if p.startswith(("android/app/", "crates/clashlite-android", "src/platform/android")):
        found.add("android")
    if p.startswith(("src/ui/", "src/ui.rs")):
        found.add("desktop")
    if p.startswith(("src/", "crates/", "android/app/")):
        found.update(k for k, pat in HINTS.items() if re.search(pat, p.replace("_", "-")))
        if re.search(r"[/_-](?:rules?|nodes?|connections?|proxies)(?:[./_-]|$)", p):
            found.add("routing")
        if re.search(r"[/_-](?:network|tun|dns|vpn)(?:[./_-]|$)", p):
            found.add("network")
    return found


def content_hints(items, diffs):
    """Inspect only tracked product text and small new files. Never print the diff."""
    selected = []
    found = set()

    def scan(data):
        text = data.decode("utf-8", "replace")
        found.update(k for k, pat in HINTS.items() if re.search(pat, text, re.I))

    for item in items:
        name = item.path
        if not (name.startswith(("src/", "android/app/src/main/", "locales/", "crates/", "docs/GUIDE"))
                or name in ("Cargo.toml", "ChangeLog.md", "android/app/build.gradle.kts")):
            continue
        if (not name.endswith((".rs", ".kt", ".kts", ".xml", ".md", ".json", ".toml", ".yml"))
                or "/tests/" in name or name.endswith(("_test.rs", "Test.kt"))):
            continue
        if item.status == "U":
            path = ROOT / name
            if path.is_file() and not path.is_symlink() and path.stat().st_size <= 256_000:
                scan(path.read_bytes())
        elif name not in selected:
            selected.append(name)
    # Keep the argv bounded on Windows too.
    for i in range(0, len(selected), 25):
        for args in diffs:
            raw = git("--literal-pathspecs", "diff", "--no-ext-diff", "--no-textconv", "-U0",
                      *args, "--", *selected[i:i + 25])
            scan(b"\n".join(line[1:] for line in raw.splitlines() if line[:1] in (b"+", b"-")
                            and not line.startswith((b"+++", b"---"))))
    return found


def website(explicit):
    if explicit:
        return Path(explicit).resolve()
    common = Path(git("rev-parse", "--git-common-dir").decode().strip())
    candidates = [ROOT.parent, (ROOT / common).resolve().parent.parent]
    return next((p / "ClashLite-web" for p in candidates if (p / "ClashLite-web").is_dir()), None)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def manifest(path, errors):
    try:
        entries = json.loads(path.read_text(encoding="utf-8"))
    except (ValueError, OSError):
        errors.append("update.json 不可读或 JSON 已损坏")
        return {}
    if not isinstance(entries, list) or not entries:
        errors.append("update.json 必须是非空数组")
        return {}
    stable, urls = {}, set()
    for index, entry in enumerate(entries, 1):
        try:
            platform, version, url = (entry[k] for k in ("platform", "version", "url"))
            channels = entry["version_channel"]
            if (not isinstance(platform, str) or platform not in (updates.REQUIRED_PLATFORMS | {"android"})
                    or not updates.VERSION.fullmatch(version)
                    or not (re.fullmatch(re.escape(updates.REPOSITORY + "/releases/download/v" + version)
                                         + r"/[^/#?\s]+", url) or
                            (url == updates.HANDOFF_URL and platform == "android" and "v" + version == updates.HANDOFF_TAG))
                    or not re.fullmatch("[a-fA-F0-9]{64}", entry["sha256"])
                    or type(entry["size"]) is not int or entry["size"] < 1
                    or not isinstance(channels, list) or not channels
                    or not all(c in ("beta", "stable") for c in channels)
                    or ("stable" in channels and updates.is_preview(version))):
                raise ValueError
        except (KeyError, TypeError, ValueError):
            errors.append(f"update.json 第 {index} 项字段、版本、通道或下载信息异常")
            continue
        if url in urls:
            errors.append(f"update.json 第 {index} 项重复")
        urls.add(url)
        if "stable" in channels:
            previous = stable.get(platform)
            if not previous or updates.version_key(entry) > updates.version_key(previous):
                stable[platform] = entry
    return {p: row["version"] for p, row in sorted(stable.items())}


def compare(web, notices, errors):
    """An in-progress change should never be mistaken for a broken public asset."""
    result = {"resources": {}, "stable": {}}
    if not web or not web.is_dir() or not (web / "assets").is_dir():
        notices.append("未找到官网工作区，可用 --web 指定，仅输出客户端影响。")
        return result
    stable = result["stable"] = manifest(web / "update.json", errors)
    cargo = ROOT / "Cargo.toml"
    if cargo.is_file():
        match = re.search(r'(?m)^version\s*=\s*"([^"]+)"', cargo.read_text(encoding="utf-8"))
        if match:
            result["workspace_version"] = match.group(1)
    for name in (*ASSETS, "icon.svg"):
        client = ("icons/" if name == "icon.svg" else "docs/preview/") + name
        src, dest = ROOT / client, web / "assets" / name
        if not dest.is_file() or dest.is_symlink() or dest.stat().st_size == 0:
            errors.append(f"官网公开资源缺失或为空 {name}")
            continue
        data = dest.read_bytes()
        if name.endswith(".webp") and (data[:4] != b"RIFF" or data[8:12] != b"WEBP"):
            errors.append(f"官网图片类型错误 {name}")
            continue
        state = result["resources"][name] = {}
        state["workspace"] = ("same" if digest(src.read_bytes()) == digest(data) else "review"
                              ) if src.is_file() else "missing"
        if name == "icon.svg":
            continue
        # Only compare against published product versions, never an arbitrary branch.
        candidates = {v for k, v in stable.items() if (k == "android") == name.startswith("android-")}
        if len(candidates) != 1:
            notices.append(f"无法确定对应正式版 {name}")
            continue
        version, = candidates
        blob = git("show", f"refs/tags/v{version}:{client}", optional=True)
        state["release"] = "unknown" if blob is None else "same" if data == blob else "different"
        if blob is None:
            notices.append(f"本地缺少 v{version} 的已发布截图 {name}")
        elif data != blob:
            errors.append(f"官网与正式版 v{version} 的已审核截图不一致 {name}")
    return result


def inspect(base=None, after=None, fork=False, web=None, compare_files=False):
    items, diffs, notices = collect(base, after, fork)
    impact, errors = set(), []
    for item in items:
        for path in (item.path, item.old_path):
            if path:
                impact.update(classify(path))
    impact.update(content_hints(items, diffs))
    result = {
        "changes": [{"status": item.status, "path": item.path, "old_path": item.old_path} for item in items],
        "detected": sorted(impact), "automatic": [], "manual": [], "unknown": notices, "errors": errors,
    }
    if compare_files:
        result["comparison"] = compare(website(web), notices, errors)
        for name, asset in result["comparison"]["resources"].items():
            if asset["workspace"] != "same":
                impact.add("brand" if name == "icon.svg" else "preview")
    for key in sorted(impact):
        _, manual, automatic = SCOPES[key]
        result["manual"].append(manual)
        if automatic and automatic not in result["automatic"]:
            result["automatic"].append(automatic)
    result["no_sync"] = not (impact or errors or notices)
    return result


def display(report):
    lines = ["[官网同步检查]"]
    if report["detected"]:
        lines.append("可能涉及" + "、".join(SCOPES[k][0] for k in report["detected"]))
    if report["no_sync"]:
        lines.append("未发现需要同步的变化。" if report["changes"] else "没有改动。")
    for key, title in (("automatic", "可自动同步"), ("manual", "需要人工确认"),
                       ("unknown", "无法判断"), ("errors", "确定性问题")):
        if report[key]:
            lines.extend([title, *["- " + i for i in report[key]]])
    if "comparison" in report:
        info = report["comparison"]
        if info["stable"]:
            lines.append("官网正式版 " + "、".join(f"{k} {v}" for k, v in info["stable"].items()))
        for name, state in info["resources"].items():
            if state["workspace"] != "same":
                lines.append(f"- 工作区资源与官网有差异，需确认发布范围 {name}")
    return "\n".join(lines)


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    group = p.add_mutually_exclusive_group()
    group.add_argument("--base", help="Include BASE..HEAD and the working tree")
    group.add_argument("--range", help="Only compare LEFT..RIGHT or LEFT...RIGHT")
    group.add_argument("--before", help="CI previous commit, including a zero SHA for a new branch")
    p.add_argument("--after", help="CI new commit")
    p.add_argument("--web", help="Local ClashLite-web path")
    p.add_argument("--json", action="store_true")
    p.add_argument("--compare", action="store_true", help="Audit the website's public assets and update.json")
    p.add_argument("--strict", action="store_true", help="Compare and fail only for deterministic errors")
    args = p.parse_args(argv)
    if (args.before is None) != (args.after is None):
        p.error("--before and --after must be used together")
    base, after, fork = args.base, args.after, False
    if args.before is not None:
        base = args.before
    if args.range is not None:
        m = re.fullmatch(r"(.+?)(\.{2,3})(.+)", args.range)
        if not m or m[3].startswith("."):
            p.error("expected LEFT..RIGHT or LEFT...RIGHT")
        base, after, fork = m[1], m[3], m[2] == "..."
    try:
        report = inspect(base, after, fork, args.web, args.compare or args.strict or bool(args.web))
    except (OSError, ValueError, changes.ChangeError) as exc:
        if args.json:
            print(json.dumps({"errors": [str(exc)]}, ensure_ascii=False))
            return 2
        p.error(str(exc))
    print(json.dumps(report, ensure_ascii=True) if args.json else display(report))
    return int(args.strict and bool(report["errors"]))


if __name__ == "__main__":
    sys.exit(main())
