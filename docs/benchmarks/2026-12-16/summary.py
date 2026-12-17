"""Recalculate client totals from the adjacent sanitized samples."""
import csv
import json
import statistics
from pathlib import Path

folder = Path(__file__).resolve().parent
print("case,privateWS_MiB,peak_sample_MiB,commit_MiB,cpu_pct,threads,handles,processes")
for path in sorted(folder.glob("*.csv")):
    with path.open(encoding="utf-8-sig") as source:
        rows = list(csv.DictReader(source))
    groups = [[row for row in rows if int(row["sample"]) == i] for i in range(12)]
    assert all(groups)

    def totals(key):
        return [sum(float(row[key] or 0) for row in group) for group in groups]

    memory = totals("privateWS")
    print(path.stem, round(statistics.mean(memory) / 2**20, 2),
          round(max(memory) / 2**20, 2),
          round(statistics.mean(totals("commit")) / 2**20, 2),
          round(statistics.mean(totals("cpu")[1:]), 4),
          round(statistics.mean(totals("threads")), 1),
          round(statistics.mean(totals("handles")), 1), len(groups[-1]), sep=",")

print("case,median_ms,p95_ms,median_MiBps")
for path in sorted(folder.glob("*.json")):
    data = json.loads(path.read_text(encoding="utf-8-sig"))
    assert len(data["ms"]) == 150 and len(data["MiBps"]) == 5
    print(path.stem, round(statistics.median(data["ms"]), 2),
          round(sorted(data["ms"])[142], 2),
          round(statistics.median(data["MiBps"]), 2), sep=",")

print("control,median_MiBps")
for case in ("direct-*-Fl", "direct-*-Lite", "process-*-Lite", "repeat-Lite"):
    rates = []
    for path in sorted((folder / "control").glob(case + ".json")):
        rates.extend(json.loads(path.read_text(encoding="utf-8-sig"))["MiBps"])
    assert len(rates) == (5 if case == "repeat-Lite" else 10)
    print(case, round(statistics.median(rates), 2), sep=",")
