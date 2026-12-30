"""Offline tests for the fixture verifier. These never require an ADB connection."""
import json
import unittest

from route_fixture import node_matrix

from verify_device import foreground, parse, run, scope, verify

ENTRY = ("NetworkAgentInfo{network{12} ni{VPN CONNECTED extra: VPN:app.clashlite.android} "
         "Uids: <{11001-11002, 21001-21002}> OwnerUid: 11000 AdminUids: [11000]}")


def report(*observations):
    return "".join("INSTRUMENTATION_STATUS: observation=app.clashlite.qa." + line + "\n"
                   for line in observations) + "INSTRUMENTATION_CODE: -1\n"


class DeviceVerifier(unittest.TestCase):
    def test_node_matrix_is_bounded_and_keeps_the_actual_exit_in_the_second_group(self):
        for total in (12, 120, 1200):
            lines = node_matrix(total).decode().splitlines()
            nodes, groups = [json.loads(line.split(": ", 1)[1]) for line in lines
                             if line.startswith(("proxies: ", "proxy-groups: "))]
            self.assertEqual(len({n["name"] for n in nodes}), total)
            self.assertTrue(all(n["server"] == "127.0.0.1" and n["port"] in (19280, 19281, 19282) for n in nodes))
            self.assertEqual(groups[0]["type"], "load-balance")
            self.assertEqual(groups[1]["proxies"][0], "WebExit")
            self.assertEqual(len(groups[1]["proxies"]), total)
            if total == 1200:
                self.assertEqual(groups[1]["proxies"][3], "🇯🇵 日本 QA-0004")
                self.assertEqual(nodes[3]["name"], groups[1]["proxies"][3])
            self.assertIn("  - MATCH,REJECT", lines)
        with self.assertRaises(ValueError):
            node_matrix(1000000)

    def test_traffic_needs_complete_bidirectional_transfer(self):
        expected = parse("traffic", "bulk")
        good = report("alpha one.test sent=2097152 received=2097152")
        self.assertEqual(verify("alpha", expected, good), ["one.test=bulk"])
        for bad in (good.replace("sent=2097152", "sent=0"), good.replace("received=2097152", "received=0")):
            with self.assertRaises(ValueError):
                verify("alpha", expected, bad)
        with self.assertRaises(ValueError):
            parse("traffic", "90")

    def test_only_exact_test_scope(self):
        self.assertEqual(scope(ENTRY, 11000, [11001, 11002]), "12")
        one = ENTRY.replace("11001-11002, 21001-21002", "11001")
        self.assertEqual(scope(one, 11000, [11001]), "12")
        for bad in ("", ENTRY + "\n" + ENTRY, ENTRY.replace(".android}", "}"),
                    ENTRY.replace("21001-21002", "11009"), ENTRY.replace("11000", "11003"),
                    ENTRY.replace("11001-11002", "10000-19999"), one):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                scope(bad, 11000, [11001, 11002])

    def test_missing_mismatched_or_old_results_never_pass(self):
        expected = parse("first", "90")
        good = report("alpha one.test reply=90")
        self.assertEqual(verify("alpha", expected, good), ["one.test=90"])
        for bad in ("", good.replace("alpha", "beta"), good.replace("one.", "two."),
                    good + good, good.replace("reply=90", "reply=92"),
                    good.replace("STATUS:", "RESULT:"), good.replace("-1", "0")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                verify("alpha", expected, bad)

    def test_fault_distinct_from_bypass_dns_or_network_change(self):
        expected = parse("first", "closed")
        verify("alpha", expected, report("alpha one.test closed"))
        verify("alpha", expected, report("alpha one.test reply SocketException same VPN"))
        verify("beta", parse("routes", "bypass"), report("beta bypass"))
        for response in ("bypass", "one.test dns UnknownHostException same VPN",
                         "one.test reply SocketTimeoutException same VPN",
                         "one.test connect SocketException VPN changed", "one.test reply=92"):
            with self.subTest(response=response), self.assertRaises(ValueError):
                verify("alpha", expected, report("alpha " + response))

    def test_dns_both_families(self):
        both = report("beta resolver.home.arpa A=true AAAA=true")
        verify("beta", parse("resolver", "dual"), both)
        with self.assertRaises(ValueError):
            verify("beta", parse("resolver", "v4"), both)
        with self.assertRaises(ValueError):
            parse("dual", "90,91,92")

    def test_foreground_is_scoped_to_fresh_pid_and_timestamp(self):
        def response(command):
            if command == "date +%s.%3N":
                return "1767225600.123"
            if command.startswith("am start"):
                self.assertIn("-S -W", command)
                self.assertIn("app.clashlite.qa.alpha/", command)
                return "Status: ok"
            if command.startswith("pidof"):
                return "9876"
            self.assertIn("--pid=9876", command)
            self.assertIn("-T 1767225600.123", command)
            return "app.clashlite.qa.alpha one.test reply=90"
        expect = parse("first", "90")
        self.assertEqual(foreground(response, "alpha", "routes", expect), ["one.test=90"])

    def test_foreground_rejects_incomplete_or_stale_output(self):
        for response in ("", "app.clashlite.qa.beta one.test reply=90",
                         "app.clashlite.qa.alpha one.test dns UnknownHostException same VPN"):
            replies = iter(["1767225600.123", "Status: ok", "123", response])
            with self.assertRaises(ValueError):
                foreground(lambda _:next(replies), "alpha", "routes", parse("first", "90"), timeout=0)
        with self.assertRaises(ValueError):
            foreground(lambda _: "1", "alpha", "routes", {})
        with self.assertRaises(ValueError):
            foreground(lambda _: "", "alpha", "smart", {})

    def test_shared_uid_is_an_explicit_separate_pair_with_no_unexpected_members(self):
        members = "package:app.clashlite.qa.twinone\npackage:app.clashlite.qa.twintwo"
        ids = {"android": 11000, "twinone": 11001, "twintwo": 11001}
        single = ENTRY.replace("11001-11002, 21001-21002", "11001, 21001")

        def shell(command):
            if "--uid " in command:
                return members
            if command.startswith("pm list"):
                pkg = command.split()[-1]
                return f"package:{pkg} uid:{ids[pkg.split('.')[-1]]}\n"
            if command.startswith("dumpsys"):
                return single
            for name in ("twinone", "twintwo"):
                if name in command:
                    return report(f"{name} one.test reply=90")
            raise AssertionError(command)

        result = run(shell, "first", ["90", "90"], shared_uid=True)
        self.assertIn("network=12", result[0])
        self.assertEqual(len(result), 3)
        plain = members
        members = "\n".join(row + " uid:11001" for row in plain.splitlines())
        self.assertEqual(result, run(shell, "first", ["90", "90"], shared_uid=True))
        for malformed in (members.replace("11001", "11002"), members + "\n" + members):
            members = malformed
            with self.assertRaises(ValueError):
                run(shell, "first", ["90", "90"], shared_uid=True)
        members = plain
        for wrong in (["90", "bypass"], ["90"], ["90", "91"]):
            with self.assertRaises(ValueError):
                run(shell, "first", wrong, shared_uid=True)
        ids["twintwo"] = 11002
        with self.assertRaises(ValueError):
            run(shell, "first", ["90", "90"], shared_uid=True)
        ids["twintwo"] = 11001
        members += "\npackage:qa.extra"
        with self.assertRaises(ValueError):
            run(shell, "first", ["90", "90"], shared_uid=True)

    def test_run_rechecks_owner_before_accepting(self):
        networks = iter([ENTRY, ENTRY, ENTRY, ENTRY, ENTRY.replace("network{12}", "network{13}")])
        ids = {"android": 11000, "alpha": 11001, "beta": 11002}

        def shell(command):
            if command.startswith("pm list"):
                pkg = command.split()[-1]
                return f"package:{pkg} uid:{ids[pkg.split('.')[-1]]}\n"
            if command.startswith("dumpsys"):
                return next(networks)
            name = "alpha" if "alpha/" in command else "beta"
            return report(f"{name} one.test reply=91")

        self.assertEqual(run(shell, "first", ["91", "91"])[0], "PASS first network=12")
        with self.assertRaisesRegex(ValueError, "changed"):
            run(shell, "first", ["91", "91"])


if __name__ == "__main__":
    unittest.main()
