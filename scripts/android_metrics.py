"""Collect local Dev-only Android PSS / battery samples and Perfetto frame intervals.

See docs/ANDROID.md#性能复测 for the measurement protocol. No reset, app launch,
VPN action, screen gesture, device setting change or upload is performed.
"""
import argparse
import csv
from collections import Counter
import io
import json
import math
from pathlib import Path
import re
from statistics import median
import subprocess
import time
import uuid

APP = "app.clashlite.android"
QUERY = f"""
WITH display AS (
  SELECT display_frame_token, MAX(ts + dur) AS presented
  FROM actual_frame_timeline_slice JOIN process USING (upid)
  WHERE (process.name = '/system/bin/surfaceflinger' OR (process.name IS NULL AND layer_name IS NULL
         AND COALESCE(surface_frame_token,0) = 0)) AND dur > 0
  GROUP BY display_frame_token
)
SELECT a.display_frame_token AS frame, d.presented AS end_ns,
       a.jank_type AS jank, a.present_type AS present
FROM actual_frame_timeline_slice a JOIN process p USING (upid)
LEFT JOIN display d USING (display_frame_token)
WHERE (p.name = '{APP}' OR (p.name IS NULL AND instr(a.layer_name, '{APP}/') > 0))
  AND (d.presented IS NOT NULL OR a.present_type LIKE '%Dropped%') AND a.dur > 0 AND a.display_frame_token > 0
ORDER BY end_ns
"""


def frame_summary(rows):
    """Count one presentation per display token, including only app-associated frames."""
    frames, jank, drops, late = {}, set(), set(), set()
    reasons = {}
    for row in rows:
        token = int(row["frame"])
        if "dropped" in row["present"].lower():
            drops.add(token)
            continue
        frames[token] = max(frames.get(token, 0), int(row["end_ns"]))
        if "late" in row["present"].lower():
            late.add(token)
        for name in row["jank"].split(", "):
            if name not in ("None", "", "[NULL]"):
                reasons.setdefault(token, set()).add(name)
                if name != "Non Animating":
                    jank.add(token)
    times = sorted(set(frames.values()))
    if len(times) < 2:
        raise ValueError("Not enough Dev frames. Check FrameTimeline support and scroll throughout capture.")
    intervals = [b - a for a, b in zip(times, times[1:])]
    gaps = sorted(intervals)
    # Locate the first longest interval relative to this app's first presentation.
    # A pause between gestures can also leave a gap, independently of dropped frames.
    longest_end = times[1 + intervals.index(gaps[-1])] - times[0]
    return {"frames": len(times), "janky_tokens": len(jank), "dropped_tokens": len(drops),
            "late_tokens": len(late),
            "flags": dict(sorted(Counter(x for labels in reasons.values() for x in labels).items())),
            "span_ms": (times[-1] - times[0]) / 1e6,
            "fps": round(len(gaps) * 1e9 / (times[-1] - times[0]), 2),
            "p50_interval_ms": gaps[math.ceil(len(gaps) * .50) - 1] / 1e6,
            "p95_interval_ms": gaps[math.ceil(len(gaps) * .95) - 1] / 1e6,
            "p99_interval_ms": gaps[math.ceil(len(gaps) * .99) - 1] / 1e6,
            "max_interval_ms": gaps[-1] / 1e6, "max_interval_end_ms": longest_end / 1e6,
            "intervals_over_50_ms": sum(gap > 50_000_000 for gap in gaps)}


def fixture(count):
    """Only loopback nodes; no provider, credentials or test URLs."""
    if count not in (120, 1200):
        raise ValueError("Use a standard fixture size")
    proxies = [{"name": f"QA-{i:04d} · {('东京', '香港', 'Singapore', 'Los Angeles')[i % 4]} · Local benchmark",
                "type": "http", "server": "127.0.0.1", "port": 20000 + i}
               for i in range(1, count + 1)]
    return {"proxies": proxies, "proxy-groups": [{"name": "QA", "type": "select",
             "proxies": [item["name"] for item in proxies]}], "rules": ["MATCH,REJECT"]}


def pss_kib(meminfo):
    match = re.search(r"\bTOTAL PSS:\s*([\d,]+)", meminfo) or re.search(r"(?m)^\s*TOTAL\s+([\d,]+)", meminfo)
    if not match:
        raise ValueError("No PSS sample; process exited or device denied meminfo")
    return int(match[1].replace(",", ""))


def process_roles(table, uid):
    """Do not retain cmdlines, raw process names or APK paths."""
    names = {APP: "ui", APP + ":vpn": "vpn", "libconcord.so": "core", "libenhance.so": "worker"}
    roles = {}
    for row in table.splitlines():
        parts = row.split(maxsplit=2)
        if len(parts) < 2 or parts[0] != str(uid) or not parts[1].isdigit():
            continue
        role = names.get(parts[2].rsplit("/", 1)[-1], "other") if len(parts) == 3 else "unknown"
        roles[int(parts[1])] = role
    return roles


def process_ids(table, uid):
    return sorted(process_roles(table, uid))


def memory_summary(samples):
    if not samples or not all(sample["processes"] for sample in samples):
        raise ValueError("No Dev PSS sample")
    totals = []
    identities = set()
    for sample in samples:
        by_role = Counter()
        for proc in sample["processes"].values():
            by_role[proc["role"]] += proc["pss_kib"]
        totals.append(dict(by_role))
        identities.add(tuple(sorted((pid, proc["start"]) for pid, proc in sample["processes"].items())))
    # Sum by UID at each instant first. Peaks in different processes need not overlap.
    pss = [sum(roles.values()) for roles in totals]
    roles = sorted(set().union(*totals))
    return {"peak_observed_pss_kib": max(pss), "median_pss_kib": median(pss),
            "median_by_role_kib": {r: median(row.get(r, 0) for row in totals) for r in roles},
            "start_by_role_kib": totals[0], "end_by_role_kib": totals[-1],
            "process_changed": len(identities) != 1}


def cpu_stat(line):
    # Fields 14, 15 and 22: user, system and start time. comm may contain spaces or ')'.
    rest = line.rpartition(") ")[2].split()
    if len(rest) < 20:
        return None, None
    return int(rest[19]), int(rest[11]) + int(rest[12])


def wakeups(checkin, uid):
    # Android checkin apk rows repeat the same package count for individual services.
    values = {int(row[4]) for row in csv.reader(checkin.splitlines())
              if len(row) > 5 and row[1:4] == [str(uid), "l", "apk"]
              and row[5] == APP and row[4].isdigit()}
    return values.pop() if len(values) == 1 else None


def battery_info(text):
    def number(label):
        found = re.search(rf"(?im)^\s*{label}:\s*(-?\d+)", text)
        return int(found[1]) if found else None
    plugged = re.findall(r"(?im)^\s*\w+ powered:\s*(true|false)", text)
    temperature = number("temperature")
    return {"level": number("level"), "charge_uah": number("Charge counter"),
            "temperature_c": temperature / 10 if temperature is not None else None,
            "powered": any(v.lower() == "true" for v in plugged) if plugged else None}


def summary(start, end, hz):
    elapsed = end["t"] - start["t"]
    if elapsed <= 0:
        raise ValueError("Non-positive sampling time")
    before, after = start["processes"], end["processes"]
    compatible = before.keys() == after.keys() and bool(before) and all(
        before[p]["start"] is not None and before[p]["start"] == after[p]["start"] and
        before[p]["ticks"] <= after[p]["ticks"] for p in before)
    ticks = sum(after[p]["ticks"] - before[p]["ticks"] for p in before) if compatible else None
    first, last = start["wakeups"], end["wakeups"]
    wake = last - first if None not in (last, first) and last >= first else None
    a, b = start["battery"], end["battery"]
    unplugged = a["powered"] is False and b["powered"] is False
    valid = unplugged and all(x["charge_uah"] and x["charge_uah"] > 0 for x in (a, b))
    if valid and b["charge_uah"] > a["charge_uah"]:
        valid = False
    return {"elapsed_s": round(elapsed, 2), "wakeups_delta": wake,
            "cpu_one_core_pct": round(ticks * 100 / hz / elapsed, 3) if ticks is not None and hz else None,
            "device_charge_used_uah": a["charge_uah"] - b["charge_uah"] if valid else None}


class Device:
    def __init__(self, serial):
        self.prefix = ["adb", "-s", serial]

    def shell(self, command, data=None, timeout=30):
        return subprocess.check_output(self.prefix + ["shell", "-T", command], input=data,
                                       text=True, encoding="utf-8", errors="replace", timeout=timeout)

    def identity(self):
        apps = self.shell(f"cmd package list packages -U {APP}")
        found = re.search(rf"(?m)^package:{re.escape(APP)}\s+uid:(\d+)\s*$", apps)
        version = re.search(r"\bversionCode=(\d+)", self.shell(f"dumpsys package {APP} | grep versionCode"))
        if not found or not version:
            raise RuntimeError("No Dev package in the current profile")
        path = self.shell(f"pm path {APP}").splitlines()
        if len(path) != 1 or not re.fullmatch(r"package:/[A-Za-z0-9._=~/+\-]+/base\.apk", path[0]):
            raise RuntimeError("Expected a single installed Dev APK")
        digest = self.shell("sha256sum " + path[0][8:]).split()[0]
        if not re.fullmatch("[0-9a-f]{64}", digest):
            raise RuntimeError("Unable to identify installed APK")
        return int(found[1]), int(version[1]), digest

    def sample(self, uid):
        table = self.shell(f"ps -A -o UID,PID,NAME | awk '$1 == {uid}'")
        processes = {}
        for pid, role in process_roles(table, uid).items():
            start, ticks = cpu_stat(self.shell(f"cat /proc/{pid}/stat 2>/dev/null || true"))
            pss = pss_kib(self.shell(f"dumpsys meminfo {pid}"))
            processes[str(pid)] = {"role": role, "start": start, "ticks": ticks, "pss_kib": pss}
        if not processes:
            raise RuntimeError("No Dev process visible; start the Dev app before capture")
        return {"t": time.monotonic(), "processes": processes,
                "total_pss_kib": sum(p["pss_kib"] for p in processes.values()),
                "battery": battery_info(self.shell("dumpsys battery")),
                "wakeups": wakeups(self.shell(f"dumpsys batterystats --checkin {APP}"), uid)}

    def record(self, seconds, trace, processor, samples=2):
        if not 2 <= samples <= seconds + 1:
            raise ValueError("Use at least two PSS samples, at least one second apart")
        if trace and samples != 2:
            raise ValueError("Do not run meminfo during a frame trace")
        uid, version, digest = self.identity()
        tick = self.shell("getconf CLK_TCK 2>/dev/null || true").strip()
        start = self.sample(uid)
        snapshots = [start]
        if trace:
            if trace.exists():
                raise FileExistsError(trace)
            name = "/data/misc/perfetto-traces/clashlite-" + uuid.uuid4().hex
            config = ('buffers { size_kb: 16384 fill_policy: RING_BUFFER }\n'
                      'data_sources { config { name: "android.surfaceflinger.frametimeline" } }\n'
                      f'duration_ms: {seconds * 1000}\n')
            try:
                self.shell(f"perfetto --txt -c - -o {name}", data=config, timeout=seconds + 30)
                snapshots.append(self.sample(uid))
                subprocess.run(self.prefix + ["pull", name, str(trace)], check=True, timeout=40)
            finally:
                self.shell(f"rm -f {name}")
        else:
            origin = time.monotonic()
            for index in range(1, samples):
                deadline = origin + seconds * index / (samples - 1)
                time.sleep(max(0, deadline - time.monotonic()))
                snapshots.append(self.sample(uid))
        end = snapshots[-1]
        if self.identity() != (uid, version, digest):
            raise RuntimeError("Package changed during capture")
        result = {"app": APP, "version_code": version, "sha256": digest, "start": start, "end": end,
                  "summary": summary(start, end, int(tick) if tick.isdigit() else None)}
        result["memory"] = memory_summary(snapshots)
        if samples > 2:
            result["intermediate"] = snapshots[1:-1]
            if result["memory"]["process_changed"]:
                result["summary"]["cpu_one_core_pct"] = None
            # Reconnecting USB for one reading also invalidates the charge delta.
            if any(s["battery"]["powered"] is not False for s in snapshots):
                result["summary"]["device_charge_used_uah"] = None
        if trace and processor:
            result["frames"] = analyze(processor, trace)
        return result


def analyze(processor, trace):
    rows = subprocess.check_output([processor, "-Q", QUERY, str(trace)], text=True, timeout=120)
    return frame_summary(csv.DictReader(io.StringIO(rows)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    gen = actions.add_parser("fixture")
    gen.add_argument("count", type=int, choices=(120, 1200))
    capture = actions.add_parser("capture")
    capture.add_argument("--serial", required=True)
    capture.add_argument("--seconds", type=int, default=20)
    capture.add_argument("--samples", type=int, default=2, help="PSS readings including start and end")
    capture.add_argument("--trace", type=Path)
    capture.add_argument("--processor")
    frames = actions.add_parser("frames")
    frames.add_argument("trace", type=Path)
    frames.add_argument("--processor", required=True)
    args = parser.parse_args()
    if args.action == "fixture":
        result = fixture(args.count)
    elif args.action == "frames":
        result = analyze(args.processor, args.trace)
    else:
        if not 2 <= args.seconds <= (60 if args.trace else 7200):
            parser.error("Use 2–60 seconds for traces or 2–7200 for power samples")
        if not 2 <= args.samples <= args.seconds + 1 or (args.trace and args.samples != 2):
            parser.error("Use two samples for a trace or 2 to seconds + 1 for a standalone capture")
        result = Device(args.serial).record(args.seconds, args.trace, args.processor, args.samples)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
