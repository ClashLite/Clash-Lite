"""Offline unit tests for scripts/check.py."""
from pathlib import Path
import sys
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import check


class CheckScriptTests(unittest.TestCase):
    def test_build_steps_includes_all_required_precommit_gates(self):
        steps = dict(check.build_steps())
        self.assertIn("fmt", steps)
        self.assertIn("clippy", steps)
        self.assertIn("cargo-test", steps)
        self.assertIn("changelog-check", steps)
        self.assertIn("changelog-preview", steps)
        self.assertIn("changelog-stable", steps)
        self.assertIn("diff-check", steps)
        self.assertIn("script:test_changelog.py", steps)
        self.assertNotIn("script:test_linux_egress.py", steps)
        self.assertNotIn("script:test_linux_recovery.py", steps)

    def test_skip_flags_remove_only_requested_steps(self):
        steps = dict(check.build_steps(skip_clippy=True, skip_tests=True, skip_scripts=True))
        self.assertNotIn("clippy", steps)
        self.assertNotIn("cargo-test", steps)
        self.assertFalse(any(k.startswith("script:") for k in steps))
        self.assertIn("fmt", steps)
        self.assertIn("diff-check", steps)


if __name__ == "__main__":
    unittest.main()
