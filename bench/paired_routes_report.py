"""Audit paired route choices independently of the optional answer model."""

import argparse
from collections import defaultdict
import json
import math
from pathlib import Path
import random
import re
from statistics import median

from paired_summary import rows, quantile, write

ARMS = ("bm25", "adaptive", "semantic", "hybrid", "live", "memo")


def verify(tables, n):
    expected = set(range(n))
    if set(tables) != set(ARMS):
        raise ValueError("Expected all six routes")
    by = {}
    for label, records in tables.items():
        case = {}
        for entry in records:
            r = dict(entry)
            for k in (
                "case",
                "order",
                "position",
                "rank",
                "docs",
                "wire_tokens",
                "router_ms",
                "encoded",
                "reused",
                "followups",
            ):
                r[k] = int(r[k])
                if r[k] < 0:
                    raise ValueError("Negative count")
            i = r["case"]
            ids = r["results"].split()
            if (
                i in case
                or r["arm"] != label
                or not 0 <= r["rank"] <= r["docs"] <= 3
                or len(ids) != r["docs"]
                or len(set(ids)) != len(ids)
                or r["mode"] not in ("bm25", "semantic", "hybrid")
                or r["followups"] > r["docs"]
                or not r["wire_tokens"]
                or not re.fullmatch(r"[0-9a-f]{64}", r["response"])
            ):
                raise ValueError("Invalid observation")
            r["ms"] = float(r["ms"])
            if (
                not math.isfinite(r["ms"])
                or r["ms"] < 0
                or any(
                    not 0 <= float(r[k]) < math.inf for k in ("lookup_ms", "follow_ms")
                )
                or abs(r["ms"] - float(r["lookup_ms"]) - float(r["follow_ms"])) > 0.0003
            ):
                raise ValueError("Invalid timing")
            if r["source"] not in (
                {"cache", "local", "fixed"}
                if label == "memo"
                else {"live", "local", "fixed"}
                if label == "live"
                else {"fixed"}
            ):
                raise ValueError("Unexpected route provider")
            if r["source"] in ("live", "cache"):
                if r["depth"] not in ("single", "multi"):
                    raise ValueError("Unexpected depth")
                if not 0 <= float(r["route_score"]) <= 1 or r["proposed"] not in (
                    "bm25",
                    "semantic",
                    "hybrid",
                ):
                    raise ValueError("Invalid route score")
            case[i] = r
        if set(case) != expected or {r["order"] for r in case.values()} != set(
            range(1, n + 1)
        ):
            raise ValueError("Missing question or position")
        by[label] = case
    for i in expected:
        if len({by[k][i]["order"] for k in ARMS}) != 1 or {
            by[k][i]["position"] for k in ARMS[:-1]
        } != set(range(1, 6)):
            raise ValueError("Unpaired launch order")
        a, b = by["live"][i], by["memo"][i]
        if b["source"] != ("cache" if a["source"] == "live" else a["source"]):
            raise ValueError("Replay was not a cache hit")
        for k in (
            "rank",
            "results",
            "response",
            "wire_tokens",
            "mode",
            "depth",
            "proposed",
            "route_score",
        ):
            if a[k] != b[k]:
                raise ValueError("Mismatch on replay: " + k)
    return by


def summarize(label, records):
    group = list(records.values())
    ms = [r["ms"] for r in group]

    def total(k):
        return sum(r[k] for r in group)

    return dict(
        arm=label,
        n=len(group),
        hit1=sum(r["rank"] == 1 for r in group),
        hit3=sum(r["rank"] > 0 for r in group),
        docs=total("docs"),
        wire_tokens=total("wire_tokens"),
        p50_ms=round(median(ms), 4),
        p95_ms=round(quantile(ms), 4),
        total_s=round(sum(ms) / 1000, 5),
        followups=total("followups"),
        judge_calls=sum(r["source"] == "live" for r in group),
        cache_hits=sum(r["source"] == "cache" for r in group),
        decision_s=round(total("router_ms") / 1000, 3),
        encoded=total("encoded"),
        **{
            m: sum(r["mode"] == m for r in group)
            for m in ("bm25", "semantic", "hybrid")
        },
    )


def effects(a, b, cases, draws):
    groups = defaultdict(list)
    same = won = lost = 0
    for i, x in sorted(a.items()):
        y = b[i]
        same += x["response"] == y["response"]
        hit = int(x["rank"] > 0) - int(y["rank"] > 0)
        won += hit > 0
        lost += hit < 0
        groups[cases[i]["article"]].append(hit)
    blocks = [(len(g), sum(g)) for g in groups.values()]
    rng = random.Random(20261229)
    samples = []
    for _ in range(draws):
        n, s = map(sum, zip(*rng.choices(blocks, k=len(blocks))))
        samples.append(100 * s / n)
    return dict(
        n=len(cases),
        articles=len(groups),
        same_response=same,
        hit3_wins=won,
        hit3_losses=lost,
        delta_pp=round((won - lost) * 100 / len(cases), 3),
        lower=round(quantile(samples, 0.025), 3),
        upper=round(quantile(samples, 0.975), 3),
        draws=draws,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("live", "memo", "questions", "out"):
        parser.add_argument(name, type=Path)
    a = parser.parse_args()
    cases = json.loads(a.questions.read_text(encoding="utf8"))
    if len(cases) != 460 or len({v["article"] for v in cases}) != 115:
        raise ValueError("Expected 115 articles and 460 questions")
    tables = {
        arm: rows((a.memo if arm == "memo" else a.live) / (arm + ".csv"))
        for arm in ARMS
    }
    by = verify(tables, len(cases))
    for table in by.values():
        for i, r in table.items():
            ids = r["results"].split()
            key = cases[i]["gold"].removeprefix("project:")
            if (ids.index(key) + 1 if key in ids else 0) != r["rank"]:
                raise ValueError("Inconsistent gold rank")
    write(a.out / "routes.csv", [summarize(k, by[k]) for k in ARMS])
    write(
        a.out / "route-contrasts.csv",
        [
            dict(left="live", right=k, **effects(by["live"], by[k], cases, 10000))
            for k in ARMS
            if k != "live"
        ],
    )
    write(
        a.out / "route-observations.csv",
        [
            {key: v for key, v in row.items() if key != "results"}
            for k in ARMS
            for _, row in sorted(by[k].items())
        ],
    )


if __name__ == "__main__":
    main()
