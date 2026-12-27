"""Validate paired tool traces and summarize evidence, payload and wall time."""

import csv
import sys
from collections import defaultdict
from math import ceil
from statistics import median

SIZES = (3593, 17629)
METHODS = ("rg", "fts", "okctx", "chunks1", "chunks8")


def load(path):
    groups = defaultdict(dict)
    with open(path, encoding="utf8", newline="") as f:
        for row in csv.DictReader(f):
            method = row.pop("method")
            size = int(row.pop("pages"))
            q = int(row.pop("question"))
            group = groups[size, method]
            assert q not in group, (size, method, q)
            item = {k: int(v) if v else None for k, v in row.items() if k != "ms"}
            item["ms"] = float(row["ms"])
            assert 0 <= item["found"] <= item["gold"]
            assert item["tokens"] >= 0 and item["ms"] > 0
            assert item["calls"] == (
                1 if method.startswith("chunks") or item["page"] is None else 2
            )
            group[q] = item
    assert set(groups) == {(size, m) for size in SIZES for m in METHODS}
    reference = groups[SIZES[0], "okctx"]
    assert len(reference) == 300
    for group in groups.values():
        assert group.keys() == reference.keys()
        assert all(group[q]["gold"] == reference[q]["gold"] for q in reference)
    for size in SIZES:
        for q in reference:
            one = groups[size, "chunks1"][q]
            eight = groups[size, "chunks8"][q]
            assert one["page"] == eight["page"]
            assert one["found"] <= eight["found"]
            reads = {}
            for m in METHODS[:3]:
                row = groups[size, m][q]
                assert reads.setdefault(row["page"], row["found"]) == row["found"]
    return groups


def summary(rows):
    rows = list(rows)
    result = [
        len(rows),
        sum(r["found"] > 0 for r in rows),
        sum(r["found"] == r["gold"] for r in rows),
    ]
    for key in ("tokens", "ms"):
        values = sorted(r[key] for r in rows)
        result.extend([round(median(values), 2), values[ceil(len(values) * 0.95) - 1]])
    return result


def paired(groups, size, other, same_page=False):
    left, right = groups[size, "okctx"], groups[size, other]
    ids = [
        q
        for q in left
        if left[q]["found"]
        and right[q]["found"]
        and (not same_page or left[q]["page"] == right[q]["page"])
    ]
    return [summary(group[q] for q in ids) for group in (left, right)] if ids else []


if __name__ == "__main__":
    data = load(sys.argv[1])
    print("pages method n any all tokens_p50 tokens_p95 ms_p50 ms_p95")
    for size in SIZES:
        for method in METHODS:
            print(size, method, *summary(data[size, method].values()))
        for method in METHODS:
            if method != "okctx":
                print(size, "both hit: okctx vs", method, paired(data, size, method))
        print(size, "both hit same page: okctx vs fts", paired(data, size, "fts", True))
