"""Pool mirrored shortlist measurements. Each pair of directories has one policy and two opposite launch orders."""

import argparse
import csv
import math
from itertools import groupby
from pathlib import Path
from statistics import median

from paired_summary import quantile, write


def load(path):
    with (path / "pairs.csv").open(encoding="utf8", newline="") as f:
        return list(csv.DictReader(f))


def require(test, message):
    if not test:
        raise ValueError(message)


def contrast(streams, rounds=3, count=213):
    require(len(streams) == 2 and count > 0 and rounds > 0, "Expected mirrored orders")
    seen = set()
    cohorts = []
    for stream in streams:
        require(len(stream) == rounds * count * 2, "Incomplete sample")
        ids = set()
        for a, b in zip(stream[::2], stream[1::2]):
            tag = (a["repeat"], a["case"])
            require(
                tag not in ids and 1 <= int(tag[0]) <= rounds,
                "Duplicate pair or unexpected round",
            )
            ids.add(tag)
            require(
                all(
                    a[k] == b[k]
                    for k in (
                        "policy",
                        "limit",
                        "repeat",
                        "case",
                        "signature",
                        "size",
                        "scored",
                    )
                )
                and a["signature"]
                and int(a["size"]) > 0,
                "Unequal page or shortlist",
            )
            require(
                {a["group"], b["group"]} == {"before", "after"}
                and (a["position"], b["position"]) == ("1", "2"),
                "Broken control",
            )
            for r in (a, b):
                require(
                    math.isfinite(float(r["ms"]))
                    and float(r["ms"]) >= 0
                    and int(r["peak_rss_kib"]) > 0
                    and 0 <= int(r["scored"]) <= int(r["limit"]),
                    "Invalid measurement",
                )
            seen.add((a["policy"], a["limit"], a["size"]))
        cohorts.append(ids)
        require(len({k for _, k in ids}) == count, "Missing question")
    require(len(seen) == 1 and cohorts[0] == cohorts[1], "Changed cohort")
    require(
        all(
            (a["repeat"], a["case"]) == (b["repeat"], b["case"])
            and a["group"] != b["group"]
            for a, b in zip(*streams)
        ),
        "Unbalanced order",
    )
    policy, limit, size = seen.pop()
    rows = []
    for flipped, stream in enumerate(streams):
        for r in stream:
            rows.append(dict(after_first=flipped, **r))
    out = []
    for group in ("before", "after"):
        section = [r for r in rows if r["group"] == group]
        vals = [float(r["ms"]) for r in section]
        peaks = [
            max(int(r["peak_rss_kib"]) for r in g)
            for _, g in groupby(section, key=lambda r: r["after_first"])
        ]
        out.append(
            dict(
                policy=policy,
                limit=limit,
                size=size,
                group=group,
                queries=count,
                rounds=rounds,
                orders=len(peaks),
                n=len(vals),
                p50_ms=round(median(vals), 4),
                p95_ms=round(quantile(vals), 4),
                sum_ms=round(sum(vals), 4),
                touched=sum(int(r["touched"]) for r in section),
                min_peak_kib=min(peaks),
                max_peak_kib=max(peaks),
            )
        )
    return rows, out


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("out", type=Path)
    p.add_argument(
        "--pair",
        type=Path,
        nargs=2,
        metavar=("DEFAULT", "AFTER_FIRST"),
        action="append",
        required=True,
    )
    p.add_argument("--rounds", type=int, default=3)
    p.add_argument("--count", type=int, default=213)
    args = p.parse_args()
    rows = []
    summaries = []
    policies = set()
    for dirs in args.pair:
        pair, result = contrast([load(d) for d in dirs], args.rounds, args.count)
        key = (result[0]["policy"], result[0]["limit"])
        require(key not in policies, "Repeated condition")
        policies.add(key)
        rows.extend(pair)
        summaries.extend(result)
    write(args.out / "postings.csv", rows)
    write(args.out / "postings-contrasts.csv", summaries)


if __name__ == "__main__":
    main()
