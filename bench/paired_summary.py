"""Validate paired retrieval measurements and write portable aggregate CSVs."""

import argparse
import csv
from collections import defaultdict
from pathlib import Path
import math
from statistics import median
import re


def rows(path):
    with path.open(encoding="utf8", newline="") as f:
        return list(csv.DictReader(f))


def write(path, values):
    path.parent.mkdir(exist_ok=True, parents=True)
    with path.open("x", newline="", encoding="utf8") as f:
        w = csv.DictWriter(f, fieldnames=list(values[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(values)


def quantile(vals, p=0.95):
    return sorted(vals)[math.ceil(p * len(vals)) - 1]


def reuse(path):
    groups = defaultdict(list)
    data = rows(path)
    model = data[0]["model"]
    for r in data:
        assert r["model"] == model and 0 < int(r["occupied"]) <= 128
        assert int(r["encoded"]) + int(r["reused"]) > 0 and float(r["ms"]) >= 0
        assert re.fullmatch("[0-9a-f]{64}", r["sha256"])
        rep, phase, arm = [int(r[k]) for k in ["round", "phase", "arm"]]
        assert int(r["position"]) == (rep + phase + arm) % 2
        groups[rep, phase, arm].append(r)
    runs = max(key[0] for key in groups) + 1
    count = len(groups[0, 0, 0])
    assert count > 0 and len(groups) == runs * 4
    for rep in range(runs):
        for phase in (0, 1):
            a, b = [groups[rep, phase, arm] for arm in (0, 1)]
            assert len(a) == len(b) == len({r["case"] for r in a}) == count
            assert [i["case"] for i in a] == [i["case"] for i in groups[rep, 0, 0]]
            assert all(
                x["sha256"] == y["sha256"] and x["case"] == y["case"]
                for x, y in zip(a, b, strict=True)
            )
            if phase:
                assert all(int(x["encoded"]) <= 1 for x in a + b)
    metrics = []
    for phase in [0, 1]:
        for arm in [0, 1]:
            streams = [groups[rep, phase, arm] for rep in range(runs)]
            sample = [v for stream in streams for v in stream]
            ms = [float(x["ms"]) for x in sample]
            metrics.append(
                dict(
                    model=model,
                    phase=["initial", "repeat"][phase],
                    arm=["before", "after"][arm],
                    runs=runs,
                    queries_per_run=count,
                    n=len(sample),
                    identical=len(sample),
                    encoded=sum(int(v["encoded"]) for v in sample),
                    reused=sum(int(v["reused"]) for v in sample),
                    max_slots=max(int(x["occupied"]) for x in sample),
                    first_p50_ms=round(median(float(s[0]["ms"]) for s in streams), 4),
                    p50_ms=round(median(ms), 4),
                    p95_ms=quantile(ms),
                    sum_s=round(sum(ms) / 1000, 6),
                )
            )
    return metrics


def startup(path):
    """Compare separate processes and verify JSON and every regenerated vector."""
    data = rows(path)
    assert data and len({r["case"] for r in data}) == len(data)
    for j, r in enumerate(data):
        assert int(r["order"]) == j % 2
        assert r["same_bytes"] == r["same_vectors"] == "1"
        assert r["gold_before"] == r["gold_after"] and int(r["inputs"]) > 0
        assert re.fullmatch("[0-9a-f]{64}", r["sha256"])
        assert r["mode"] == data[0]["mode"]
    output = []
    for side, peer in [("before", "after"), ("after", "before")]:
        ms = [float(r[side + "_ms"]) for r in data]
        load = [float(r[side + "_load"]) for r in data]
        rss = [float(r[side + "_peak_kib"]) / 1024 for r in data]
        assert all(math.isfinite(v) and v > 0 for v in ms + load + rss)
        output.append(
            dict(
                arm=side,
                mode=data[0]["mode"],
                n=len(data),
                inputs=sum(int(r["inputs"]) for r in data),
                same_bytes=len(data),
                same_vectors=len(data),
                load_p50_ms=round(median(load), 3),
                load_p95_ms=quantile(load),
                p50_ms=round(median(ms), 4),
                p95_ms=quantile(ms),
                sum_s=round(sum(ms) / 1000, 5),
                peak_p50_mib=round(median(rss), 3),
                peak_max_mib=round(max(rss), 3),
                faster=sum(
                    v < float(r[peer + "_ms"]) for r, v in zip(data, ms, strict=True)
                ),
                median_delta_ms=round(
                    median(
                        v - float(r[peer + "_ms"])
                        for r, v in zip(data, ms, strict=True)
                    ),
                    3,
                ),
            )
        )
    return output


def fresh(path):
    data = rows(path)
    assert data, "empty input"
    by = defaultdict(dict)
    arms = ["auto", "gated", "minimum"]
    for r in data:
        key = r["case"]
        arm = r["arm"]
        assert arm in arms and arm not in by[key]
        assert (
            r["vector_misses"] == "1"
            and math.isfinite(float(r["ms"]))
            and float(r["ms"]) >= 0
            and 1 <= int(r["attempt"]) <= 3
            and int(r["judge_ms"]) >= 0
            and int(r["placeholder"]) >= 0
            and r["judge"] in ["true", "false", "skip", "fallback"]
        )
        assert (
            int(r["docs"]) == len(r["results"].split())
            and 0 <= int(r["rank"]) <= int(r["docs"]) <= 3
        )
        assert r["judge"] == "skip" or arm != "auto"
        by[key][arm] = r
    for x in by.values():
        assert set(x) == set(arms)
        assert sorted(int(r["position"]) for r in x.values()) == [0, 1, 2]
    details = []
    for arm in arms:
        sample = [v[arm] for v in by.values()]
        m = [float(r["ms"]) for r in sample]

        def total(key):
            return sum(int(r[key]) for r in sample)

        def first(r):
            return r["results"].split()[:1]

        details.append(
            dict(
                arm=arm,
                n=len(sample),
                misses=total("vector_misses"),
                retries=total("attempt") - len(sample),
                called=sum(r["judge"] != "skip" for r in sample),
                fail=sum(r["judge"] == "fallback" for r in sample),
                positive=sum(r["judge"] == "true" for r in sample),
                hit1=sum(int(r["rank"]) == 1 for r in sample),
                hit3=sum(int(r["rank"]) > 0 for r in sample),
                empty=total("placeholder"),
                first_changed=sum(
                    first(v[arm]) != first(v["auto"]) for v in by.values()
                ),
                wire_tokens=total("wire_tokens"),
                p50_ms=round(median(m), 4),
                p95_ms=quantile(m),
                sum_s=round(sum(m) / 1000, 6),
                judge_s=round(total("judge_ms") / 1e3, 6),
            )
        )
    return details


def links(paths):
    # Keep timing replications separate from unique labels.
    result = []
    reference = None
    for i, path in enumerate(paths):
        values = rows(path / "links.csv")
        quality = [
            {k: v for k, v in r.items() if not k.endswith("_ms")} for r in values
        ]
        if not i:
            reference = quality
        elif reference != quality:
            raise ValueError("Different quality across repeated runs")
        for r in values:
            if r["split"] in ["all_held", "fresh"]:
                result.append(dict(round=i, **r))
    return result


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("kind", choices=("fresh", "reuse", "links", "startup"))
    p.add_argument("out", type=Path)
    p.add_argument("inputs", nargs="+", type=Path)
    a = p.parse_args()
    if not __debug__:
        p.error("Enable all validation assertions")
    if a.kind == "links":
        output = links(a.inputs)
    else:
        if len({f.stem for f in a.inputs}) != len(a.inputs):
            p.error("CSV file stems identify series and must be unique")
        fn = {"fresh": fresh, "reuse": reuse, "startup": startup}[a.kind]
        output = [
            dict(series=file.stem, **item) for file in a.inputs for item in fn(file)
        ]
    write(a.out, output)
