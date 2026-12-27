"""Validate documented commands without executing any text from Markdown."""
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
DOCS = ("AGENTS.md", "CONTRIBUTING.md", "docs/GUIDE.md", "docs/AGENT_TASKS.md")
LIB = re.compile(r"cargo test --locked --lib -- --ignored --exact (?:--test-threads=1 )?([\w:]+)")
WINDOWS = "cargo test --locked --bin clashlite -- --ignored --exact ui::pages::probes::live_windows_diagnostic"


def inventory(target):
    result = subprocess.run(
        ["cargo", "test", "--locked", *target, "--", "--ignored", "--list"],
        cwd=ROOT, text=True, stdout=subprocess.PIPE, check=True,
    )
    return {line[:-6] for line in result.stdout.splitlines() if line.endswith(": test")}


def errors(root, library, windows=None):
    for doc in DOCS:
        lines = (root / doc).read_text(encoding="utf-8").splitlines()
        for number, line in enumerate(lines, 1):
            location = f"{doc}:{number}"
            for script in re.findall(r"\bpython3? (scripts/[\w./-]+\.py)\b", line):
                if ".." in Path(script).parts or not (root / script).is_file():
                    yield f"{location}: missing script {script}"
            for cmd in re.findall(r"\bcargo (?:test|run)\b[^`]*", line):
                cmd = cmd.strip()
                if cmd.startswith("cargo run ") and "--bin clashlite" not in cmd:
                    yield f"{location}: specify --bin clashlite"
                if not cmd.startswith("cargo test ") or "--ignored" not in cmd:
                    continue
                if cmd == WINDOWS:
                    if windows is not None and cmd.split()[-1] not in windows:
                        yield f"{location}: missing Windows diagnostic"
                    continue
                match = LIB.fullmatch(cmd)
                if not match or match[1] not in library:
                    yield f"{location}: expected one exact ignored library test: {cmd}"


def main():
    library = inventory(["--lib"])
    windows = inventory(["--bin", "clashlite"]) if sys.platform == "win32" else None
    problems = list(errors(ROOT, library, windows))
    for problem in problems:
        print(problem, file=sys.stderr)
    return int(bool(problems))


if __name__ == "__main__":
    sys.exit(main())
