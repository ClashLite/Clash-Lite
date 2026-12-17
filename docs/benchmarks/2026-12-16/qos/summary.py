"""Summarize the four alternating QoS samples without accessing live processes."""
import json
from pathlib import Path
from statistics import median

runs = json.loads(Path(__file__).with_name("samples.json").read_bytes())
assert [r["high"] for r in runs] == [0, 1, 1, 0]
for mode, name in enumerate(("Default", "HighQoS")):
    rows = [r for r in runs if r["high"] == mode]
    speeds = [x for r in rows for x in r["MiBps"]]
    times = [x for r in rows for x in r["ms"]]
    memory = [r[k] / 2**20 for r in rows for k in ("pre", "post")]
    assert len(speeds) == 10 and len(times) == 300
    print(f"{name}: {median(speeds):.2f} MiB/s, P50 {median(times):.2f} ms, "
          f"P95 {sorted(times)[284]:.2f} ms, median USS {median(memory):.2f} MiB")
