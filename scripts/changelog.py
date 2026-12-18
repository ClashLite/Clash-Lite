"""Preview, audit and collect pending Clash Lite release notes."""
import argparse
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
PENDING = "docs/releases/pending"
VERSION = r"v[0-9]+\.[0-9]+\.[0-9]+"


def git(*args):
    return subprocess.check_output(
        ["git", *args], cwd=ROOT, encoding="utf-8"
    ).strip()


def entries():
    folder = ROOT / PENDING
    if folder.is_symlink():
        raise ValueError("待发布目录不能是符号链接")
    result = {}
    for path in sorted(folder.glob("*.md")):
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"无效记录：{path.name}")
        line = path.read_text(encoding="utf-8").strip()
        match = re.fullmatch(r"\*\*([^*\n]+)\*\*：(.+)", line)
        if not match or not match[1].strip():
            raise ValueError(f"{path.name} 需要单行 **标题**：说明")
        if line in result:
            raise ValueError(f"{path.name} 与 {result[line].name} 重复")
        result[line] = path
    return result


def preview(notes):
    if not notes:
        print("暂无待发布更新")
    for i, (line, path) in enumerate(notes.items(), 1):
        name = path.relative_to(ROOT).as_posix()
        author = git("log", "-1", "--format=%an", "--", name) or "未提交"
        print(f"{i}. [{author} · {path.name}] {line}")


def check():
    tags = git("tag", "--merged", "HEAD", "--sort=-version:refname").splitlines()
    base = next((tag for tag in tags if re.fullmatch(VERSION, tag)), None)
    if not base or git("rev-parse", "--is-shallow-repository") == "true":
        raise ValueError("需要完整 Git 历史和可达的版本标签才能查漏")
    print(f"自 {base} 以来的非合并提交（请人工核对未随附记录的改动）")
    for commit in git("rev-list", "--no-merges", f"{base}..HEAD").splitlines():
        files = git("show", "--format=", "--name-only", commit, "--", PENDING)
        label = "随附记录" if files else "请核对"
        print(f"[{label}]", git("show", "-s", "--format=%h %an %s", commit))


def release(tag, notes):
    if not re.fullmatch(VERSION, tag):
        raise ValueError("版本格式应为 vX.Y.Z")
    if not notes:
        raise ValueError("暂无待发布更新")
    if git("status", "--porcelain", "--untracked-files=all", "--", PENDING):
        raise ValueError("请先提交待发布记录的改动")
    for path in notes.values():
        git("ls-files", "--error-unmatch", "--", path.relative_to(ROOT).as_posix())
    target = ROOT / "docs/releases" / f"{tag}.md"
    with target.open("x", encoding="utf-8") as output:
        for i, line in enumerate(notes, 1):
            output.write(f"{i}. {line}\n")
    # Only remove committed inputs after the complete output has been closed.
    for path in notes.values():
        path.unlink()
    print(f"已生成 {target.name}，请审核新增文件和待发布记录的删除差异。")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("preview")
    commands.add_parser("check")
    commands.add_parser("release").add_argument("tag")
    args = parser.parse_args()
    try:
        notes = entries()
        if args.command == "release":
            release(args.tag, notes)
        else:
            preview(notes)
            if args.command == "check":
                check()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
