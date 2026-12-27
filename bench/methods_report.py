"""Offline quality breakdown and paired document bootstrap for methods.csv."""

import csv
import random
import sys
from pathlib import Path
from statistics import median, quantiles

path = (
    Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).with_name("methods.csv")
)
with path.open(encoding="utf8") as file:
    data = list(csv.DictReader(file))
rows = {(r["group"], int(r["id"]), r["mode"], r["policy"]): r for r in data}
groups = ["question", "short"]
modes = ["semantic", "hybrid", "bm25"]
assert len(rows) == len(data) == 320
for g in groups:
    for i in range(40):
        a = rows[g, i, "hybrid", "three"]
        b = rows[g, i, "hybrid", "progressive"]
        assert all(a[k] == b[k] for k in ["hit1", "hit3", "search_ms"])
        assert b["delivered"] == b["hit1"]
        for m in modes:
            r = rows[g, i, m, "three"]
            assert 0 <= int(r["hit1"]) <= int(r["hit3"]) <= 1
            assert r["delivered"] == r["hit3"]
for mode in modes:
    times = [
        float(rows[g, i, mode, "three"]["search_ms"]) for g in groups for i in range(40)
    ]
    print(mode, "p50/p95 (ms)", median(times), round(sorted(times)[75], 2))
    for group in groups:
        print(
            group,
            "ko/en hit@1",
            *[
                sum(int(rows[group, i, mode, "three"]["hit1"]) for i in lang)
                for lang in (range(20), range(20, 40))
            ],
        )
# Sample notes as clusters. Each draw retains both queries and both systems.
rng = random.Random(42)
for mode in ["hybrid", "bm25"]:
    diff = [
        sum(
            int(rows[g, i, "semantic", "three"]["hit1"])
            - int(rows[g, i, mode, "three"]["hit1"])
            for g in groups
        )
        for i in range(40)
    ]
    draws = [100 * sum(rng.choices(diff, k=40)) / 80 for _ in range(10000)]
    q = quantiles(draws, n=40, method="inclusive")
    print(
        "dense minus",
        mode,
        "Hit@1 pp",
        100 * sum(diff) / 80,
        "95% interval",
        q[0],
        q[-1],
    )
