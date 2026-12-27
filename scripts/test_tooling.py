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
