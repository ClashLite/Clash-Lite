"""Offline regressions for developer tools. Never launch a client."""
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS / "bench"))
import screenshots


class ScreenshotTests(unittest.TestCase):
    def test_prepare_current_checkout_without_starting_service(self):
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp)
            marker = screenshots.prepare(tree)
            desktop = (tree / "src/main.rs").read_text(encoding="utf-8").split(
                "fn run_agent_process(", 1
            )[0]
            self.assertIn(marker, desktop)
            self.assertNotIn("service::start(", desktop)
            self.assertIn('read_profile(&dir.join("demo.yaml"), false)', desktop)
            dashboard = (tree / "src/ui/dashboard.rs").read_text(encoding="utf-8")
            self.assertNotIn("fetch: clashlite::ipinfo::lookup", dashboard)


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
