"""Offline tests for scripts/file_ownership.py (temp state files only)."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import file_ownership


class OwnershipTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="ownership-test-")
        self.addCleanup(self._tmp.cleanup)
        self.state = Path(self._tmp.name) / "state" / "ownership.json"

    def test_claim_and_idempotent_reclaim(self):
        self.assertEqual(
            file_ownership.claim("task-a", ["src/ui.rs", "src/ui.rs"], self.state),
            ["src/ui.rs"],
        )
        file_ownership.claim("task-a", ["src/ui.rs"], self.state)
        self.assertEqual(file_ownership.list_claims(self.state), {"task-a": ["src/ui.rs"]})

    def test_exact_and_directory_conflicts(self):
        file_ownership.claim("task-a", ["src/ui"], self.state)
        for pattern in ("src/ui", "src/ui/button.rs"):
            with self.subTest(pattern=pattern):
                with self.assertRaises(file_ownership.OwnershipConflict):
                    file_ownership.claim("task-b", [pattern], self.state)
        self.assertEqual(
            file_ownership.conflicts_for("task-b", ["src/ui/button.rs"], self.state)[0]["owner"],
            "task-a",
        )
        # 冲突不写入
        self.assertNotIn("task-b", file_ownership.list_claims(self.state))

    def test_glob_conflict_and_non_conflict(self):
        file_ownership.claim("task-a", ["scripts/*.py"], self.state)
        with self.assertRaises(file_ownership.OwnershipConflict):
            file_ownership.claim("task-b", ["scripts/check.py"], self.state)
        file_ownership.claim("task-b", ["src/*.py"], self.state)
        self.assertIn("task-b", file_ownership.list_claims(self.state))

    def test_force_takes_over_conflicting_pattern_only(self):
        file_ownership.claim("task-a", ["src/ui", "src/main.rs"], self.state)
        file_ownership.claim("task-b", ["src/ui"], self.state, force=True)
        claims = file_ownership.list_claims(self.state)
        self.assertEqual(claims["task-a"], ["src/main.rs"])
        self.assertEqual(claims["task-b"], ["src/ui"])

    def test_overlapping_globs_and_multiple_claims_on_same_directory(self):
        self.assertTrue(file_ownership.patterns_conflict("*.rs", "src/ui*"))
        self.assertFalse(file_ownership.patterns_conflict("scripts/*.py", "scripts/tools.md"))
        file_ownership.claim("first", ["src"], self.state)
        file_ownership.claim("next", ["src/ui", "src/main.rs"], self.state, force=True)
        self.assertNotIn("first", file_ownership.list_claims(self.state))

    def test_release_own_partial_and_all(self):
        file_ownership.claim("task-a", ["a.txt", "b.txt"], self.state)
        self.assertEqual(file_ownership.release("task-a", ["a.txt"], self.state), ["a.txt"])
        self.assertEqual(file_ownership.release("task-a", state_path=self.state), ["b.txt"])
        self.assertEqual(file_ownership.list_claims(self.state), {})

    def test_release_others_or_missing_rejected(self):
        file_ownership.claim("task-a", ["a.txt"], self.state)
        with self.assertRaises(file_ownership.OwnershipError):
            file_ownership.release("task-b", ["a.txt"], self.state)
        with self.assertRaises(file_ownership.OwnershipError):
            file_ownership.release("task-a", ["nope.txt"], self.state)
        self.assertEqual(file_ownership.list_claims(self.state), {"task-a": ["a.txt"]})

    def test_invalid_owner_and_patterns(self):
        for owner, pattern in [("../evil", "a.txt"), ("task-a", "../a.txt"), ("task-a", "/abs.txt"), ("task-a", "")]:
            with self.subTest(owner=owner, pattern=pattern):
                with self.assertRaises(file_ownership.OwnershipError):
                    file_ownership.claim(owner, [pattern], self.state)
        self.assertFalse(self.state.exists())

    def test_corrupt_state_rejected_not_overwritten(self):
        self.state.parent.mkdir(parents=True)
        self.state.write_text("not json", encoding="utf-8")
        with self.assertRaises(file_ownership.OwnershipError):
            file_ownership.list_claims(self.state)
        self.assertEqual(self.state.read_text(encoding="utf-8"), "not json")
        self.state.write_text(json.dumps({"version": 9, "claims": {}}), encoding="utf-8")
        with self.assertRaises(file_ownership.OwnershipError):
            file_ownership.claim("task-a", ["a.txt"], self.state)


if __name__ == "__main__":
    unittest.main()
