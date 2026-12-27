"""Summarize the paired retrieval and context-cost measurements."""

import csv
import sys
from collections import defaultdict
from statistics import median

groups = defaultdict(dict)
for filename in sys.argv[1:]:
    with open(filename, encoding="utf8", newline="") as f:
        for row in csv.DictReader(f):
            key = (int(row["pages"]), row["method"])
            q = row["question"]
            assert q not in groups[key]
            groups[key][q] = row

print("pages method any@1 any_returned all_returned median_tokens median_ms")
for (size, method), records in sorted(groups.items()):
    rows = list(records.values())
    first = sum(int(r["first"]) for r in rows)
    any_hit = sum(int(r["found"]) > 0 for r in rows)
    all_hit = sum(r["found"] == r["gold"] for r in rows)
    tokens = median(int(r["tokens"]) for r in rows)
    latency = [float(r["ms"]) for r in rows if r["ms"]]
    print(
        size,
        method,
        first,
        any_hit,
        all_hit,
        tokens,
        round(median(latency), 2) if latency else "-",
    )

methods = {"passages", "rg", "titles", "fulltext", "okctx", "okctx+first", "okctx+all"}
assert set(groups) == {(s, m) for s in (3593, 17629) for m in methods}
reference = groups[3593, "okctx"]
assert len(reference) == 300
for (size, method), records in groups.items():
    assert records.keys() == reference.keys()
    for q, row in records.items():
        assert row["gold"] == reference[q]["gold"]
        base = groups[size, "okctx"][q]
        if method == "okctx+all":
            assert row["found"] == base["found"]
        if method == "okctx+first":
            assert row["found"] == base["first"]

small = groups[3593, "okctx"]
large = groups[17629, "okctx"]
for size, records in [(3593, small), (17629, large)]:
    print(
        size,
        "okctx p95 tokens",
        sorted(int(r["tokens"]) for r in records.values())[284],
    )
    for q, row in records.items():
        assert 0 <= int(row["first"]) <= int(row["found"]) <= int(row["gold"])
        assert (
            int(row["tokens"])
            <= int(groups[size, "okctx+first"][q]["tokens"])
            <= int(groups[size, "okctx+all"][q]["tokens"])
        )
for a, b in [(True, True), (True, False), (False, True), (False, False)]:
    print(
        "any@8 small",
        a,
        "large",
        b,
        sum(
            (int(small[q]["found"]) > 0) == a and (int(large[q]["found"]) > 0) == b
            for q in small
        ),
    )
