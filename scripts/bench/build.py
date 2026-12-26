"""Measure Clash Lite builds in an isolated ``git archive HEAD`` copy.

Cold dev, empty, UI/backend/locale increments (3 runs each, median kept),
targeted region tests, and release. Every Cargo run uses ``--frozen
--timings`` with a fresh, independent ``CARGO_TARGET_DIR``; the shared
Cargo registry/git cache is left in place, so ``--frozen`` never downloads.
Raw seconds, commands, toolchain versions, and cache conditions are written
to the required ``--out`` directory (JSON plus per-run ``timings`` HTML and
logs). "Saved to window usable" timing is measured separately; this script
never launches the client.
"""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
from datetime import datetime, timezone

ROOT = Path(__file__).resolve().parents[2]
RUNS = 3


def mutate_const(path, marker, value):
    text = path.read_text(encoding="utf-8")
    line = f'const _: &str = "{value}";'
    if marker in text:
        text, sep, _ = text.rpartition(f'const _: &str = "{marker}-')
        if not sep:
            raise RuntimeError("Unexpected benchmark marker")
    path.write_text(text.rstrip() + "\n" + line + "\n", encoding="utf-8")


def mutate_locale(path, value):
    data = json.loads(path.read_text(encoding="utf-8"))
    data["language"]["name"] = value
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


class Bench:
    def __init__(self, out, keep):
        self.out = out
        self.timings_dir = out / "timings"
        self.logs_dir = out / "logs"
        self.work = Path(tempfile.mkdtemp(prefix="clashlite-build-"))
        self.keep = keep
        self.src = self.work / "src"
        self.target = self.work / "target"
        self.scenarios = []
        self.failed = False
        self.head = subprocess.check_output(
            ["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True
        ).strip()
        dirty = subprocess.check_output(
            ["git", "-C", str(ROOT), "status", "--porcelain"], text=True
        ).strip()
        cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
        cargo_toml = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
        pkg_version = cargo_toml["package"]["version"]
        if isinstance(pkg_version, dict) and pkg_version.get("workspace"):
            pkg_version = cargo_toml["workspace"]["package"]["version"]
        self.meta = {
            "git_head": self.head,
            "worktree_dirty_ignored": bool(dirty),
            "crate_version": pkg_version,
            "platform": platform.platform(),
            "machine": platform.machine(),
            "python": sys.version.split()[0],
            "cargo": self._version(["cargo", "--version", "--verbose"]),
            "rustc": self._version(["rustc", "--version", "--verbose"]),
            "cache_condition": {
                "registry_cache_present": (cargo_home / "registry" / "cache").is_dir(),
                "git_db_present": (cargo_home / "git" / "db").is_dir(),
                "rustc_wrapper": bool(os.environ.get("RUSTC_WRAPPER")),
                "sccache": bool(shutil.which("sccache")),
                "cargo_incremental_env": os.environ.get("CARGO_INCREMENTAL"),
                "note": "shared CARGO_HOME cache read with --frozen (no downloads); "
                "CARGO_TARGET_DIR is a fresh directory created by this script",
            },
            "window_timing": "measured separately, not included here",
        }

    @staticmethod
    def _version(cmd):
        return subprocess.check_output(cmd, text=True, stderr=subprocess.STDOUT).strip()

    def extract(self):
        self.src.mkdir(parents=True, exist_ok=True)
        proc = subprocess.Popen(
            ["git", "-C", str(ROOT), "archive", self.head], stdout=subprocess.PIPE
        )
        assert proc.stdout is not None
        with tarfile.open(fileobj=proc.stdout, mode="r|") as tar:
            tar.extractall(self.src, filter="data")
        if proc.wait() != 0:
            raise RuntimeError("git archive HEAD failed")

    def save(self):
        payload = {
            "schema": 1,
            "generated_at": datetime.now(timezone.utc).isoformat(),
            **self.meta,
            "failed": self.failed,
            "scenarios": self.scenarios,
        }
        (self.out / "results.json").write_text(
            json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )

    def cargo(self, scenario, index, args, env_extra=None):
        cmd = ["cargo", *args]
        env = {
            **os.environ,
            "CARGO_TARGET_DIR": str(self.target),
            "CARGO_TERM_COLOR": "never",
            **(env_extra or {}),
        }
        start = time.perf_counter()
        proc = subprocess.run(
            cmd, cwd=self.src, env=env, text=True, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
        seconds = time.perf_counter() - start
        stem = f"{scenario}-{index}"
        log = self.logs_dir / f"{stem}.log"
        log.write_text(proc.stdout, encoding="utf-8")
        record = {
            "index": index,
            "command": cmd,
            "command_line": shlex.join(cmd),
            "seconds": round(seconds, 3),
            "returncode": proc.returncode,
            "log": str(log.relative_to(self.out)),
            "timings": [],
        }
        for item in sorted(self.target.glob("cargo-timings/cargo-timing.html")):
            dest = self.timings_dir / f"{stem}{item.suffix}"
            shutil.copyfile(item, dest)
            record["timings"].append(str(dest.relative_to(self.out)))
        if proc.returncode != 0:
            self.failed = True
        return record, proc.stdout

    def scenario(self, name, runs):
        entry = {"name": name, "runs": runs}
        seconds = [r["seconds"] for r in runs]
        entry["median_seconds"] = round(statistics.median(seconds), 3) if seconds else None
        self.scenarios.append(entry)
        self.save()
        print(f"{name}: {entry['median_seconds']}s (n={len(seconds)})", flush=True)
        return entry

    def run_builds(self, name, count, before=None):
        runs = []
        for i in range(count):
            if before:
                before(i)
            record, _ = self.cargo(name, i, ["build", "--frozen", "--timings", "--bin", "clashlite"])
            runs.append(record)
            if record["returncode"] != 0:
                break
        return runs

    def main(self):
        self.out.mkdir(parents=True, exist_ok=True)
        self.timings_dir.mkdir(exist_ok=True)
        self.logs_dir.mkdir(exist_ok=True)
        try:
            self.extract()
            self.save()
            self.scenario("cold_dev", self.run_builds("cold_dev", 1))
            if self.failed:
                return 1
            self.scenario("empty", self.run_builds("empty", RUNS))
            if self.failed:
                return 1
            ui_path = self.src / "src/ui/pages/home.rs"
            self.scenario("increment_ui", self.run_builds(
                "increment_ui", RUNS, lambda i: mutate_const(ui_path, "bench-ui", f"bench-ui-{i}")
            ))
            if self.failed:
                return 1
            backend_path = self.src / "src/service.rs"
            self.scenario("increment_backend", self.run_builds(
                "increment_backend", RUNS,
                lambda i: mutate_const(backend_path, "bench-backend", f"bench-backend-{i}"),
            ))
            if self.failed:
                return 1
            locale_path = self.src / "locales/en.json"
            original = json.loads(locale_path.read_text(encoding="utf-8"))["language"]["name"]
            self.scenario("increment_translation", self.run_builds(
                "increment_translation", RUNS,
                lambda i: mutate_locale(locale_path, f"{original} bench{i}"),
            ))
            if self.failed:
                return 1
            record, output = self.cargo(
                "region_test", 0,
                ["test", "--frozen", "--timings", "--workspace", "--", "region"],
            )
            matches = re.findall(r"test result:\s*\w+\.\s*(\d+) passed;\s*(\d+) failed", output)
            passed = sum(int(m[0]) for m in matches)
            failed = sum(int(m[1]) for m in matches) if matches else -1
            record.update(tests_passed=passed, tests_failed=failed)
            if record["returncode"] != 0 or not matches or passed == 0 or failed != 0:
                self.failed = True
            self.scenario("region_test", [record])
            if self.failed:
                return 1
            self.extract()
            runs = []
            record, _ = self.cargo(
                "release", 0,
                ["build", "--frozen", "--timings", "--bin", "clashlite", "--release"],
            )
            runs.append(record)
            self.scenario("release", runs)
            return 1 if self.failed else 0
        except BaseException:
            self.failed = True
            raise
        finally:
            self.save()
            if self.keep:
                print(f"workdir kept: {self.work}")
            else:
                shutil.rmtree(self.work, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path, help="output directory for results.json, timings/, logs/")
    parser.add_argument("--keep-workdir", action="store_true", help="keep the temporary archive/target tree")
    args = parser.parse_args()
    sys.exit(Bench(args.out.resolve(), args.keep_workdir).main())


if __name__ == "__main__":
    main()
