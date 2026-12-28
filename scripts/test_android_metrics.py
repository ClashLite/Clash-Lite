import sqlite3
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import android_metrics as m


class MetricsTests(unittest.TestCase):
    def test_frame_timeline_uses_display_finish_and_deduplicates_layers(self):
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        db.row_factory = sqlite3.Row
        db.executescript("""
          CREATE TABLE process(upid, name);
          CREATE TABLE actual_frame_timeline_slice(upid, ts, dur, display_frame_token, jank_type, present_type, layer_name, surface_frame_token);
          INSERT INTO process VALUES (1, 'app.clashlite.android'),(2,'/system/bin/surfaceflinger'),(3,'app.clashlite');
        """)
        for n in range(1, 102):
            for pid in [1, 1, 2, 3]:
                db.execute("INSERT INTO actual_frame_timeline_slice VALUES (?,?,?,?,?,?,NULL,NULL)",
                           (pid, n * 10000000, 40 if pid == 2 else n, n,
                            "Late" if n == 4 or pid == 3 else "None", "On-time Present"))
        stats = m.frame_summary(db.execute(m.QUERY))
        self.assertEqual(stats["fps"], 100)
        self.assertEqual(stats["p95_interval_ms"], 10)
        self.assertEqual(stats["janky_tokens"], 1)
        self.assertEqual(stats["frames"], 101)
        with self.assertRaises(ValueError):
            m.frame_summary([])

    def test_fixture_sizes(self):
        for size in (120, 1200):
            data = m.fixture(size)
            names = [p["name"] for p in data["proxies"]]
            self.assertEqual(len(set(names)), size)
            self.assertEqual(data["proxy-groups"][0]["proxies"], names)
            self.assertTrue(all(p["server"] == "127.0.0.1" for p in data["proxies"]))

    def test_totals_and_uid_scope(self):
        self.assertEqual(m.pss_kib("TOTAL PSS: 12,456 TOTAL RSS: 99888"), 12456)
        self.assertEqual(m.pss_kib("  TOTAL   145  22"), 145)
        with self.assertRaises(ValueError):
            m.pss_kib("Permission denied")
        self.assertEqual(m.process_ids("UID PID\n1001 44\n10010 12\n1001 222", 1001), [44, 222])
        self.assertEqual(m.cpu_stat("33 (x) y) " + " ".join(map(str, range(3, 23)))), (22, 29))
        self.assertEqual(m.cpu_stat(""), (None, None))

    def test_power_and_restarted_process(self):
        row = f"9,12001,l,apk,6,{m.APP},svc\n"
        self.assertEqual(m.wakeups(row + row, 12001), 6)
        self.assertIsNone(m.wakeups(row, 22))
        def sample(t):
            battery = m.battery_info(f"USB powered: false\n level: 81\nCharge counter: {30000 - t}")
            return {"t": t, "processes": {"22": {"start": 2, "ticks": t * 5}},
                    "battery": battery, "wakeups": t}
        a, b = sample(10), sample(30)
        stats = m.summary(a, b, 100)
        self.assertEqual(stats["device_charge_used_uah"], 20)
        self.assertEqual(stats["cpu_one_core_pct"], 5)
        self.assertEqual(stats["wakeups_delta"], 20)
        b["processes"]["22"]["start"] = 3
        b["battery"]["powered"] = True
        b["wakeups"] = 0
        self.assertTrue(all(v is None for k, v in m.summary(a, b, 100).items() if k != "elapsed_s"))

    def test_exact_dev_identity_only(self):
        dev = m.Device("synthetic")
        with patch.object(dev, "shell", side_effect=["package:app.clashlite uid:1234", "versionCode=1"]):
            with self.assertRaises(RuntimeError):
                dev.identity()
        with patch.object(dev, "shell", side_effect=[f"package:{m.APP} uid:1234", "versionCode=4",
                                                    "package:/data/app/~~ABC/a==/base.apk", "a" * 64]):
            self.assertEqual(dev.identity(), (1234, 4, "a" * 64))


if __name__ == "__main__":
    unittest.main()
