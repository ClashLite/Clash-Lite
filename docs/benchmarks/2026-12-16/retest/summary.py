"""Recompute medians from the three rotated rounds and the separate panel test."""
import csv
import json
from math import ceil
from pathlib import Path
from statistics import median, mean

root = Path(__file__).resolve().parent
print("core,MiB/s,P50_ms,P95_ms,USS_MiB,CPU_seconds_total,round_medians")
for name in ("Lite", "Fl", "Verge"):
    rows = [json.loads((root / f"{i}-{name}.json").read_bytes()) for i in range(3)]
    for row in rows:
        assert len(row["ms"]) == 150 and len(row["MiBps"]) == 5
        assert row["policy"] == ([1, 0] if name == "Lite" else [0, 0])
    ms = sorted(x for r in rows for x in r["ms"])
    speed = median(x for r in rows for x in r["MiBps"])
    uss = median(x for r in rows for x in r["uss"]) / 2**20
    cpu = sum(r["cpu_s"] for r in rows)
    stats = [speed, median(ms), ms[ceil(.95 * len(ms)) - 1], uss, cpu]
    print(name, *(f"{x:.2f}" for x in stats), *(f"{median(r['MiBps']):.2f}" for r in rows), sep=",")

for path in sorted(root.glob("Lite-*.csv")):
    with path.open(encoding="utf-8-sig") as stream:
        rows = list(csv.DictReader(stream))
    groups = [[r for r in rows if int(r["sample"]) == i] for i in range(12)]
    assert all(any(r["process"] == "concord" for r in g) for g in groups)
    memory = mean(sum(int(r["privateWS"]) for r in g) for g in groups) / 2**20
    cpu = mean(sum(float(r["cpu"]) for r in g) for g in groups[1:])
    print(f"{path.stem}: {memory:.2f} MiB, CPU {cpu:.3f}%")
