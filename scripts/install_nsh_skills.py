"""Install the two NSH skills from the exact Git revision in Cargo.lock."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
NAMES = ("nsh", "nsh-design-guides")


def revision():
    sources = re.findall(
        r'git\+https://github\.com/longbridge/nsh\.git\?rev=[0-9a-f]+#([0-9a-f]{40})',
        (ROOT / "Cargo.lock").read_text(encoding="utf-8"),
    )
    if len(set(sources)) != 1:
        raise ValueError("Expected one pinned NSH commit in Cargo.lock")
    return sources[0]


def checkout(rev):
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for repo in (home / "git/checkouts").glob(f"nsh-*/{rev[:7]}*"):
        if (repo / ".git").exists():
            return repo
    raise ValueError("NSH checkout missing. Run cargo fetch --locked first")


def install(repo, rev, dest):
    # Read committed blobs only, even when the Cargo checkout has local edits.
    def git(*args):
        return subprocess.check_output(["git", "-C", str(repo), *args])

    files = git("ls-tree", "-rz", "--name-only", rev, "--",
                *(f"skills/{name}" for name in NAMES)).decode().split("\0")
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        for item in filter(None, files):
            path = Path(item).relative_to("skills")
            if path.parts[0] not in NAMES or ".." in path.parts:
                raise ValueError("Unexpected skill path")
            output = Path(tmp) / path
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_bytes(git("show", f"{rev}:{item}"))
        pending = []
        for name in NAMES:
            source, target = Path(tmp) / name, dest / name
            if not (source / "SKILL.md").is_file():
                raise ValueError(f"Missing {name}/SKILL.md at {rev}")
            if target.is_symlink():
                raise ValueError(f"Refusing symlink: {name}")
            if not target.exists():
                pending.append(name)
                continue
            for file in source.rglob("*"):
                if file.is_file():
                    existing = target / file.relative_to(source)
                    if not existing.is_file() or existing.read_bytes() != file.read_bytes():
                        raise ValueError(f"Local {name} differs. Choose another --dest")
        for name in pending:
            (Path(tmp) / name).rename(dest / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dest", type=Path, default=ROOT / ".agents/skills")
    args = parser.parse_args()
    try:
        pin = revision()
        install(checkout(pin), pin, args.dest)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"NSH skills ready at {pin}")
