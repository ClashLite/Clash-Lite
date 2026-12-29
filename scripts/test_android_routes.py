"""Keep the on-device verifiers' offline contracts in the regular gate."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "android" / "tests"))
import test_verify_device
import test_verify_smart


def load_tests(loader, tests, pattern):
    # Explicit allowlist. Never discover or run the ADB or executable drivers.
    for module in (test_verify_device, test_verify_smart):
        cases = loader.loadTestsFromModule(module)
        if not cases.countTestCases():
            raise ValueError(f"No offline tests in {module.__name__}")
        tests.addTests(cases)
    return tests


if __name__ == "__main__":
    unittest.main()
