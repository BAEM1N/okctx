"""Reproduce the README tables without a model, network access, or a Rust build."""

import csv
import math
import sys
from pathlib import Path
from statistics import median

source = (
    Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).with_name("evidence.csv")
)
with source.open(encoding="utf8") as f:
    data = list(csv.DictReader(f))
groups = ("question", "short")
cases = [(group, i) for group in groups for i in range(40)]
methods = [
    ("semantic", "all"),
    ("bm25", "all"),
    ("hybrid", "all"),
    ("adaptive", "first"),
    ("adaptive", "auto"),
    ("adaptive", "all"),
]
rows = {(r["group"], int(r["id"]), r["mode"], r["policy"]): r for r in data}
assert len(rows) == len(data) == len(cases) * len(methods)
for case in cases:
    for method in methods:
        row = rows[case + method]
        assert (
            int(row["tokens"]) > 0
            and math.isfinite(float(row["ms"]))
            and float(row["ms"]) > 0
        )
        assert 0 <= int(row["hit1"]) <= int(row["delivered"]) <= int(row["hit3"]) <= 1
        assert 0 <= int(row["opened"]) <= 3
        if method[1] == "all":
            assert row["delivered"] == row["hit3"]
    first, auto, full = [rows[case + ("adaptive", p)] for p in ("first", "auto", "all")]
    for k in ["hit1", "hit3", "route"]:
        assert first[k] == auto[k] == full[k]
    assert first["delivered"] == first["hit1"]
    assert int(first["opened"]) <= int(auto["opened"]) <= int(full["opened"])
    if auto["route"] == "semantic":
        dense = rows[case + ("semantic", "all")]
        assert all(dense[k] == full[k] for k in ("hit1", "hit3", "tokens", "delivered"))


def report(subset):
    print(
        "| Mode / evidence | Hit@1 | Hit@3 | Evidence | Tokens p50 | ms p50 | ms p95 |"
    )
    print("|---|---:|---:|---:|---:|---:|---:|")
    for method in methods:
        samples = [rows[c + method] for c in subset]
        a, b, sent = (
            sum(int(r[k]) for r in samples) for k in ("hit1", "hit3", "delivered")
        )
        tokens = median(int(r["tokens"]) for r in samples)
        ms = sorted(float(r["ms"]) for r in samples)
        p95 = ms[math.ceil(0.95 * len(ms)) - 1]
        print(
            f"| {' / '.join(method)} | {a} | {b} | {sent} | {tokens:g} | {median(ms):.2f} | {p95:.2f} |"
        )


report(cases)
for group in groups:
    print(group)
    report([c for c in cases if c[0] == group])
for method in methods:
    samples = [rows[c + method] for c in cases]
    totals = [sum(float(r[k]) for r in samples) for k in ("opened", "tokens", "ms")]
    print(*method, "pages, total tokens, total ms:", *[round(n, 2) for n in totals])
