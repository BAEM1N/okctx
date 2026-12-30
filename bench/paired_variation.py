"""Analyze independent repeats grouped by source article, retaining each complete pair."""

from argparse import ArgumentParser
from collections import defaultdict
from statistics import median
from pathlib import Path
from random import Random
import math
import re

from paired_regenerate import validate
from paired_summary import rows, write, quantile


def analyze(records, draws=10000):
    if not records or draws < 1:
        raise ValueError("Positive sample and draw counts required")
    groups = defaultdict(dict)
    cases = {}
    pairs = defaultdict(dict)
    histories = defaultdict(set)
    reps = set()
    for r in records:
        i = int(r["case"])
        g = r["sample"]
        rep = int(r["rep"])
        k = r["arm"]
        d = r["digest"]
        vi = cases.setdefault(i, (g, int(r["article"])))
        if (
            vi != (g, int(r["article"]))
            or rep < 0
            or g not in ("change", "control")
            or k not in ("left", "right")
        ):
            raise ValueError("Invalid sample")
        if (
            not re.fullmatch(r"[0-9a-f]{64}", d)
            or not 0 < float(r["seconds"]) < math.inf
        ):
            raise ValueError("Invalid request")
        validate(r, (rep, g, i, k, int(r["position"]), d))
        if k in pairs[i, rep] or groups[i].setdefault(k, d) != d:
            raise ValueError("Duplicate trial or changed condition")
        pairs[i, rep][k] = r
        histories[i, k].add(int(r["em"]))
        reps.add(rep)
    if sorted(reps) != list(range(len(reps))) or len(pairs) != len(reps) * len(cases):
        raise ValueError("Incomplete series")
    for (i, rep), pair in pairs.items():
        if set(pair) != {"left", "right"} or {r["position"] for r in pair.values()} != {
            "0",
            "1",
        }:
            raise ValueError("Incomplete pair")
        if (pair["left"]["digest"] == pair["right"]["digest"]) != (
            cases[i][0] == "control"
        ):
            raise ValueError("Mislabeled pair")
        if rep and pairs[i, rep - 1]["left"]["position"] == pair["left"]["position"]:
            raise ValueError("Order must alternate")
    report = []
    for sample in ("change", "control"):
        selected = [(i, p) for (i, rep), p in pairs.items() if cases[i][0] == sample]
        if not selected:
            continue
        ids = set(i for i, p in selected)
        by_article = defaultdict(list)
        differences = []
        for i, p in selected:
            a, b = p["left"], p["right"]
            d = [
                float(b[field]) - float(a[field])
                for field in ("em", "char_f1", "total", "seconds")
            ]
            by_article[cases[i][1]].append(d)
            differences.append(d)
        blocks = [(len(x), *map(sum, zip(*x))) for x in by_article.values()]
        rng = Random(20261229)
        metrics = ["em_pp", "char_f1", "tokens", "seconds"]

        def delta(blocks):
            n, e, f, t, s = map(sum, zip(*blocks))
            return (e * 100 / n, f / n, t / n, s / n)

        dist = [delta(rng.choices(blocks, k=len(blocks))) for _ in range(draws)]
        record = dict(
            sample=sample,
            questions=len(ids),
            articles=len(blocks),
            rounds=len(reps),
            pairs=len(selected),
            right_wins=sum(x[0] > 0 for x in differences),
            left_wins=sum(x[0] < 0 for x in differences),
            left_unstable=sum(len(histories[i, "left"]) > 1 for i in ids),
            right_unstable=sum(len(histories[i, "right"]) > 1 for i in ids),
            either_outcome=sum(
                len(histories[i, "left"] | histories[i, "right"]) > 1 for i in ids
            ),
            draws=draws,
        )
        for name, point, vs in zip(metrics, delta(blocks), zip(*dist), strict=True):
            record[name] = round(point, 5)
            record[name + "_lo"] = round(quantile(vs, 0.025), 5)
            record[name + "_hi"] = round(quantile(vs, 0.975), 5)
        for k in ("left", "right"):
            times = [float(p[k]["seconds"]) for i, p in selected]
            record[k + "_p50_s"] = round(median(times), 4)
            record[k + "_p95_s"] = quantile(times)
        report.append(record)
    return report


if __name__ == "__main__":
    p = ArgumentParser(description=__doc__)
    p.add_argument("input", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--draws", type=int, default=10000)
    a = p.parse_args()
    write(a.out, analyze(rows(a.input), a.draws))
