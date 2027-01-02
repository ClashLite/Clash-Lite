"""Offline regressions for developer tools. Never launch a client."""
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS / "bench"))
import screenshots


class ScreenshotTests(unittest.TestCase):
    def test_prepare_keeps_preview_data_without_business_injection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fake_nsh = root / "nsh"
            win_crate = fake_nsh / "crates/nsh-platform-windows"
            (win_crate / "src").mkdir(parents=True)
            (win_crate / "Cargo.toml").write_text('[package]\nname = "nsh-platform-windows"\n',
                                                  encoding="utf-8")
            (win_crate / "src/app_window.rs").write_text(
                "    crate::window::show(window.hwnd);\n"
                "                    SHOW_TIMER => first_show(surface, window),\n"
                "    let scale = crate::window::dpi(window.hwnd) as f32 / 96.0;\n"
                "    window.pixels.set(pixels);\n",
                encoding="utf-8",
            )
            tree = root / "tree"
            tree.mkdir()
            marker = screenshots.prepare(tree, nsh_checkout=fake_nsh)
            main = (tree / "src/main.rs").read_text(encoding="utf-8")
            # The preview branch (synthetic data in preview.rs) must survive
            # the isolated copy; no service/FIXTURE replacement may remain.
            self.assertIn('OsStr::new("--preview")', main)
            self.assertIn("ui::preview::run()", main)
            self.assertNotIn("SHOT_THEME", main)
            self.assertIn(marker, main)  # isolate() still scopes instance ids
            preview = (tree / "src/ui/preview.rs").read_text(encoding="utf-8")
            self.assertIn("203.0.113.4", preview)
            self.assertIn('"server":"127.0.0.1"', preview)
            dashboard = (tree / "src/ui/dashboard.rs").read_text(encoding="utf-8")
            self.assertIn("fetch: clashlite::ipinfo::lookup", dashboard)
            staged = tree.resolve().parent / f"{tree.resolve().name}-nsh"
            window = (staged / "crates/nsh-platform-windows/src/app_window.rs").read_text(
                encoding="utf-8")
            self.assertIn("0x7210", window)  # capture hook only, no data
            manifest = (tree / "Cargo.toml").read_text(encoding="utf-8")
            self.assertIn('[patch."https://github.com/longbridge/nsh.git"]', manifest)
            self.assertIn(
                f'nsh-platform-windows = {{ path = "{(staged / "crates/nsh-platform-windows").as_posix()}" }}',
                manifest,
            )
            lock = (tree / "Cargo.lock").read_text(encoding="utf-8")
            self.assertNotIn("git+https://github.com/longbridge/nsh.git", lock)

    def test_preview_args_are_the_only_screenshot_inputs(self):
        self.assertEqual(
            screenshots.preview_args("Proxy", 860, "dark", "en"),
            ["--preview", "--page", "Proxy", "--width", "860", "--theme", "dark",
             "--language", "en", "--duration-ms", "30000"])
        source = Path(screenshots.__file__).read_text(encoding="utf-8")
        self.assertNotIn("service::start(", source.split("def capture_windows")[0])
        self.assertNotIn("demo.yaml", source)  # fixture lives in preview.rs
        self.assertIn('f"-l{window_id}"', source)  # macOS: this window only

    def test_png_dimension_check_rejects_wrong_size(self):
        import struct as _struct
        with tempfile.TemporaryDirectory() as tmp:
            png = Path(tmp) / "x.png"
            png.write_bytes(b"\x89PNG\r\n\x1a\n" + b"\0" * 8
                            + _struct.pack(">II", 10, 10) + b"\0" * 8)
            screenshots.check_png(png, 10, 10)
            with self.assertRaises(ValueError):
                screenshots.check_png(png, 20, 10)


class CommandTests(unittest.TestCase):
    def test_broken_targets_and_missing_script_are_reported_by_line(self):
        from scripts import check_docs

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for doc in check_docs.DOCS:
                (root / doc).parent.mkdir(parents=True, exist_ok=True)
                (root / doc).touch()
            (root / "CONTRIBUTING.md").write_text(
                "cargo test --locked --lib -- --ignored --exact core::tests::live\n"
                "cargo test --locked --bin clashlite -- --ignored --exact core::tests::live\n"
                "cargo test --locked --lib -- --ignored --exact core::tests::removed\n"
                "cargo run --locked\n"
                "`python3 scripts/gone.py`\n"
                f"`{check_docs.WINDOWS}`\n", encoding="utf-8",
            )
            issues = list(check_docs.errors(root, {"core::tests::live"}, set()))
            self.assertEqual([issue.split(":")[1] for issue in issues], list("23456"))


class DoctorTests(unittest.TestCase):
    def test_probe_does_not_create_or_overwrite_lock(self):
        from scripts import doctor

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "watch.lock"
            self.assertEqual(doctor.watcher(path), "absent")
            self.assertFalse(path.exists())
            path.write_bytes(b"keep")
            self.assertEqual(doctor.watcher(path), "idle")
            with path.open("r+b") as held:
                if sys.platform == "win32":
                    import msvcrt
                    msvcrt.locking(held.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl
                    fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
                self.assertEqual(doctor.watcher(path), "busy")
            self.assertEqual(path.read_bytes(), b"keep")

    def test_missing_tools_block_without_disclosing_paths(self):
        from scripts import doctor
        from unittest.mock import patch

        with patch.object(doctor.shutil, "which", return_value=None), \
             patch.object(doctor, "probe", return_value="/private/example"), \
             patch.object(doctor, "watcher", return_value="unknown"):
            report = doctor.diagnose()
        self.assertEqual(report["result"], "BLOCKED")
        self.assertFalse(report["git"]["clean"])
        self.assertNotIn("/private/example", str(report))
        self.assertEqual(report["development"]["watch_lock"], "unknown")


class SkillTests(unittest.TestCase):
    def test_pinned_blobs_are_repeatable_and_preserve_local_edits(self):
        import subprocess
        from scripts import install_nsh_skills as skills

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "dest"
            def git(*args):
                return subprocess.check_output(["git", "-C", tmp, *args]).decode().strip()

            git("init", "-q")
            for name in skills.NAMES:
                path = root / "skills" / name / "SKILL.md"
                path.parent.mkdir(parents=True)
                path.write_bytes(b"pinned")
            git("add", "skills")
            git("-c", "user.name=test", "-c", "user.email=test@example.org",
                "-c", "commit.gpgsign=false", "commit", "-qm", "fixture")
            rev = git("rev-parse", "HEAD")
            path.write_bytes(b"uncommitted")
            for _ in range(2):
                skills.install(root, rev, dest)
            local = dest / "nsh" / "SKILL.md"
            self.assertEqual(local.read_bytes(), b"pinned")
            local.write_bytes(b"mine")
            with self.assertRaises(ValueError):
                skills.install(root, rev, dest)
            self.assertEqual(local.read_bytes(), b"mine")
