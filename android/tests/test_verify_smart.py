"""Offline guards for the mixed-port fixture. No device or network required."""
import unittest
from unittest.mock import patch

from verify_smart import check, check_tun, validate

ROWS = """mixed-port: 7890
  nameserver:
    - tcp://127.0.0.1:19284
  fallback: null
  nameserver-policy: null
    server: 127.0.0.1
    port: 19281
    server: 127.0.0.1
    port: 19282
  - DOMAIN,qa-cn.bilibili.com,WebExit
  - DOMAIN,qa-global.google.com,WebExit
"""
PATH = "files/run-test/accepted/123abc.body"
MAPPINGS = "\n".join(f"dev tcp:{p} tcp:{p}" for p in range(19281, 19285))


def fixture(cmd, duplicate=False):
    if cmd.startswith("pidof"):
        return "222"
    if "stat -c" in cmd:
        return f"10\n9:{PATH}\n11:{PATH}" + (f"\n12:{PATH}" if duplicate else "")
    return ROWS


class SmartVerifier(unittest.TestCase):
    @patch("verify_smart.network_reader")
    def test_tun_requires_fresh_replies_from_both_apps(self, network):
        calls = []

        def call(*args):
            if args[0] == "reverse":
                return MAPPINGS
            cmd = args[1]
            if not cmd.startswith("am instrument"):
                return fixture(cmd)
            calls.append(cmd)
            name = "alpha" if ".alpha/" in cmd else "beta"
            pair = (92, 90) if name == "alpha" else (91, 91)
            lines = [f"INSTRUMENTATION_STATUS: observation=app.clashlite.qa.{name} {host} reply={mark}"
                     for host, mark in zip(("qa-cn.bilibili.com", "qa-global.google.com"), pair)]
            return "\n".join(lines + ["INSTRUMENTATION_CODE: -1"])

        network.return_value.return_value = "12"
        expected = {"alpha": (92, 90), "beta": (91, 91)}
        self.assertIn("beta=91,91", check_tun(call, expected))
        self.assertEqual(len(calls), 2)
        with self.assertRaisesRegex(ValueError, "received"):
            check_tun(call, {"alpha": (91, 91)})
        network.return_value.side_effect = ["12", "12", "15"]
        with self.assertRaisesRegex(ValueError, "changed"):
            check_tun(call, expected)
        for invalid in ({}, {"wrong": (90, 91)}, {"alpha": (99, 91)}, {"alpha": (92,)}):
            with self.assertRaises(ValueError):
                check_tun(call, invalid)

    def test_explicit_loopback_only(self):
        validate(ROWS)
        for bad in (ROWS + "  qa-cn.bilibili.com: 127.0.0.1",
                    ROWS.replace("19284", "19284\n    - 192.0.2.1"),
                    ROWS.replace("null", "[]"), ROWS.replace("19281", "80"),
                    ROWS.replace("127.0.0.1", "192.0.2.2", 1),
                    ROWS.replace("WebExit", "DIRECT"),
                    ROWS.replace("server: 127", "server: 192"), ROWS + ROWS):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate(bad)

    @patch("verify_smart.network_reader")
    @patch("verify_smart.probe")
    def test_bound_to_one_runtime_and_cleanup_on_change(self, probe, network):
        calls = []

        def call(*args):
            calls.append(args)
            if args[0] == "shell":
                return fixture(args[1])
            return MAPPINGS if args[0] == "reverse" else "19111"

        network.return_value.side_effect = ["12"] * 4 + ["12", "12", "13"]
        probe.side_effect = [90, 92, 90]
        self.assertIn("cn=90 global=92", check(call, ("alpha",), (90, 92)))
        with self.assertRaisesRegex(ValueError, "changed"):
            check(call, ("alpha",), (90, 92))
        self.assertEqual(probe.call_count, 3)
        self.assertEqual(calls.count(("forward", "--remove", "tcp:19111")), 2)

    @patch("verify_smart.network_reader")
    @patch("verify_smart.probe")
    def test_refuse_ambiguous_file_and_missing_mapping(self, probe, network):
        network.return_value.return_value = "11"
        with self.assertRaisesRegex(ValueError, "unique"):
            check(lambda *args: fixture(args[1], True), ("alpha",), (91, 91))

        def call(*args):
            if args[0] == "shell":
                return fixture(args[1])
            return MAPPINGS.replace("19284", "11111")

        with self.assertRaisesRegex(ValueError, "reverse"):
            check(call, ("alpha",), (91, 91))
        probe.assert_not_called()


if __name__ == "__main__":
    unittest.main()
