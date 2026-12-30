"""Validate and combine paired per-stream and per-question measurements."""

import argparse
from collections import defaultdict
from math import isfinite
from pathlib import Path
from statistics import median

from paired_summary import quantile, rows, write


def audit(label, streams, requests):
    pairs = {}
    data = defaultdict(list)
    for rec in streams:
        key = int(rec["run"]), int(rec["window"]), rec["arm"]
        n = int(rec["queries"])
        if (
            key in pairs
            or key[0] < 0
            or key[1] not in range(4)
            or key[2] not in ("before", "after")
        ):
            raise ValueError("Duplicate or invalid stream")
        if (
            n != (76 if key[1] == 3 else 128)
            or n != int(rec["matches"])
            or int(rec["position"]) != (key[0] + key[1] + int(key[2] == "after")) % 2
        ):
            raise ValueError("Unexpected stream size or order")
        pairs[key] = rec
    for r in requests:
        key = int(r["run"]), int(r["window"]), r["arm"]
        i = int(r["case"])
        ms = float(r["request_ms"])
        if (
            key not in pairs
            or not isfinite(ms)
            or ms <= 0
            or r["position"] != pairs[key]["position"]
        ):
            raise ValueError("Orphan row, order mismatch or invalid timing")
        first = not data[key]
        if int(r["first"]) != first or int(r["stream"]) != (
            not first and key[2] == "after"
        ):
            raise ValueError("Unexpected reuse")
        data[key].append((i, ms))
    runs = sorted({k[0] for k in pairs})
    if not runs or runs != list(range(len(runs))) or len(pairs) != 8 * len(runs):
        raise ValueError("Incomplete paired run")
    for rep in runs:
        for arm in ("before", "after"):
            keys = [(rep, w, arm) for w in range(4)]
            if sorted(i for key in keys for i, _ in data[key]) != list(range(460)):
                raise ValueError("Unpaired sample")
            for key in keys:
                times = [ms for _, ms in data[key]]
                n = len(times)
                idx = [i for i, _ in data[key]]
                rec = pairs[key]
                if (
                    idx != [i for i, _ in data[0, key[1], "before"]]
                    or n != int(rec["queries"])
                    or abs(sum(times) - float(rec["sum_ms"])) > 0.0001
                    or float(rec["first_ms"]) != times[0]
                    or int(rec["peak_kib"]) <= 0
                    or int(rec["pages_reused"]) != (n - 1 if arm == "after" else 0)
                ):
                    raise ValueError("Inconsistent timing or reuse totals")
    return [dict(batch=label, **r) for r in streams], [
        dict(batch=label, **r) for r in requests
    ]


def summarize(label, streams, requests):
    results = []
    for arm in ("before", "after"):
        g = [r for r in streams if r["arm"] == arm]
        ms = [float(v["request_ms"]) for v in requests if v["arm"] == arm]
        results.append(
            dict(
                batch=label,
                arm=arm,
                streams=len(g),
                queries=len(ms),
                matches=sum(int(r["matches"]) for r in g),
                pages_reused=sum(int(r["pages_reused"]) for r in g),
                p50_ms=round(median(ms), 4),
                p95_ms=quantile(ms),
                first_p50_ms=round(median(float(r["first_ms"]) for r in g), 4),
                total_s=round(sum(ms) / 1000, 5),
                peak_kib_p50=median(int(r["peak_kib"]) for r in g),
            )
        )
    return results


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("out", type=Path)
    p.add_argument("batches", nargs="+", type=Path)
    a = p.parse_args()
    totals = []
    samples = []
    streams = []
    for i, folder in enumerate(a.batches, 1):
        g, t = audit(
            str(i),
            rows(folder / "graph-pages.csv"),
            rows(folder / "graph-requests.csv"),
        )
        totals.extend(summarize(str(i), g, t))
        streams.extend(g)
        samples.extend(t)
    totals.extend(summarize("combined", streams, samples))
    write(a.out / "graph-batches.csv", streams)
    write(a.out / "graph-timings.csv", samples)
    write(a.out / "graph-summary.csv", totals)


if __name__ == "__main__":
    main()
