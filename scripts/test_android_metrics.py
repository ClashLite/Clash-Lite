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

    def test_frame_percentiles_include_long_tail_and_drop_counts(self):
        rows = [dict(frame=i, end_ns=i * 8_333_333, jank="None", present="On-time Present")
                for i in range(100)]
        rows[-1]["end_ns"] += 22_000_000
        rows += [dict(frame=101, end_ns=None, jank="None", present="Dropped Frame")] * 2
        result = m.frame_summary(rows)
        self.assertEqual(result["p50_interval_ms"], 8.333333)
        self.assertEqual(result["p99_interval_ms"], 30.333333)
        self.assertEqual(result["max_interval_ms"], 30.333333)
        self.assertEqual(result["dropped_tokens"], 1)

    def test_longest_interval_time_counts_presentations_not_drops_or_duplicate_layers(self):
        rows = [dict(frame=i, end_ns=4_000_000_000 + ms * 1_000_000,
                     jank="Non Animating", present="Unspecified Present")
                for i, ms in enumerate((0, 50, 182, 198, 250, 382))]
        rows.extend([rows[2], dict(frame=100, end_ns=None, jank="None", present="Dropped Frame")])
        result = m.frame_summary(reversed(rows))
        self.assertEqual(result["max_interval_ms"], 132)
        self.assertEqual(result["max_interval_end_ms"], 182)
        self.assertEqual(result["intervals_over_50_ms"], 3)
        self.assertEqual(result["dropped_tokens"], 1)
        self.assertEqual(result["janky_tokens"], 0)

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

    def test_only_dev_uid_is_attributed_and_no_raw_names_leave_the_sample(self):
        table = f"""UID PID NAME
10064 120 {m.APP}
10064 122 {m.APP}:vpn
10064 125 /data/app/example/lib/arm64/libconcord.so
10064 128 /tmp/other-name
10065 140 app.clashlite
"""
        self.assertEqual(m.process_roles(table, 10064), {120: "ui", 122: "vpn", 125: "core", 128: "other"})
        self.assertEqual(m.process_roles("", 10064), {})
        self.assertEqual(m.process_roles("10064 121", 10064), {121: "unknown"})

    def test_temperature_charge_counter_and_process_replacement(self):
        self.assertEqual(m.battery_info("temperature: 354")["temperature_c"], 35.4)
        self.assertIsNone(m.battery_info("USB powered: true")["temperature_c"])
        base = {"battery": m.battery_info("USB powered: false\\nCharge counter: 1500"),
                "processes": {"22": {"start": 9, "ticks": 15}}, "t": 1, "wakeups": 1}
        end = {**base, "battery": m.battery_info("USB powered: false\\nCharge counter: 1599"), "t": 2}
        self.assertIsNone(m.summary(base, end, 100)["device_charge_used_uah"])
        rows = [{"processes": {"22": {"role": "ui", "start": 1, "pss_kib": 12288},
                                "24": {"role": "vpn", "start": 1, "pss_kib": 20480}}},
                {"processes": {"24": {"role": "vpn", "start": 2, "pss_kib": 10240}}}]
        stats = m.memory_summary(rows)
        self.assertEqual(stats["peak_observed_pss_kib"], 32768)
        self.assertEqual(stats["end_by_role_kib"], {"vpn": 10240})
        self.assertTrue(stats["process_changed"])
        with self.assertRaises(ValueError):
            m.memory_summary([])

    def test_pss_by_role_includes_missing_processes_and_independent_peaks(self):
        def sample(ui, vpn):
            return {"processes": {name: {"role": name, "pss_kib": pss, "start": 1}
                                  for name, pss in (("ui", ui), ("vpn", vpn)) if pss}}
        stats = m.memory_summary([sample(70, 20), sample(50, 45), sample(0, 40)])
        self.assertEqual(stats["peak_observed_pss_kib"], 95)
        self.assertEqual(stats["median_pss_kib"], 90)
        self.assertEqual(stats["median_by_role_kib"], {"ui": 50, "vpn": 40})
        self.assertTrue(stats["process_changed"])

    def test_repeated_capture_catches_intermediate_usb_and_process_changes(self):
        dev = m.Device("synthetic")
        def point(t):
            return {"t": t, "wakeups": 0, "battery": {"powered": t == 2, "charge_uah": 30000 - t},
                    "processes": {"11": {"role": "ui", "start": 1, "ticks": t, "pss_kib": t * 100}}}
        rows = [point(t) for t in range(5)]
        rows[1]["processes"]["45"] = {"role": "worker", "start": 3, "ticks": 2, "pss_kib": 900}
        with patch.object(dev, "identity", return_value=(1, 5, "a" * 64)), \
             patch.object(dev, "shell", return_value="100"), \
             patch.object(dev, "sample", side_effect=rows), patch.object(m.time, "sleep"):
            result = dev.record(8, None, None, samples=5)
        self.assertEqual(result["intermediate"], rows[1:-1])
        self.assertEqual(result["memory"]["median_pss_kib"], 300)
        self.assertIsNone(result["summary"]["device_charge_used_uah"])
        self.assertIsNone(result["summary"]["cpu_one_core_pct"])
        for trace, samples in ((Path("frame.trace"), 3), (None, 1), (None, 10)):
            with self.assertRaises(ValueError):
                dev.record(8, trace, None, samples=samples)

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
