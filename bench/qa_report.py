"""Verify and aggregate numeric benchmark traces. No credentials, models or network."""

import csv
import statistics as st
from collections import Counter, defaultdict
from pathlib import Path

root = Path(__file__).parent / "qa"


def rows(name):
    with (root / (name + ".csv")).open(encoding="utf8") as f:
        return list(csv.DictReader(f))


def group(data, key, n):
    groups = defaultdict(dict)
    for r in data:
        i = int(r["case"])
        assert i not in groups[r[key]]
        groups[r[key]][i] = r
    for k in sorted(groups):
        assert set(groups[k]) == set(range(n)), (k, len(groups[k]))
        yield k, [groups[k][i] for i in range(n)]


def med(items, key):
    return round(st.median(float(x[key]) for x in items), 3)


def hits(items, k):
    return sum(0 < int(r["rank"]) <= k for r in items)


def report():
    for name in ["kq", "large"]:
        if not (root / (name + ".csv")).exists():
            continue
        print(name, "mode hit1 hit3 hit8 docs3 ms50 ms95 tokens3")
        by = dict(group(rows(name), "mode", 140))
        for k, b in by.items():
            assert all(0 <= int(r["rank"]) <= len(r["results"].split()) <= 8 for r in b)
            print(
                k,
                *[hits(b, n) for n in (1, 3, 8)],
                sum(len(r["results"].split()[:3]) for r in b),
                med(b, "ms"),
                sorted(float(r["ms"]) for r in b)[132],
                med(b, "tokens3"),
            )
        possible = ["bm25", "semantic", "hybrid"]
        for n in [1, 3]:
            ties = Counter(
                tuple(m for m in possible if 0 < int(by[m][i]["rank"]) <= n)
                for i in range(140)
            )
            print(
                "oracle",
                n,
                "recoverable",
                140 - ties[()],
                "unique route",
                sum(v for k, v in ties.items() if len(k) == 1),
                "all tied good",
                ties[tuple(possible)],
            )
        print(
            "exact/ann same first",
            sum(
                x["results"].split()[:1] == y["results"].split()[:1]
                for x, y in zip(by["exact"], by["semantic"])
            ),
        )
        for tag in ("route-old", "route-new"):
            if not (root / (tag + ".csv")).exists():
                continue
            plan = sorted(rows(tag), key=lambda x: int(x["case"]))
            assert [int(x["case"]) for x in plan] == list(range(140))
            chosen = [by[r["mode"]][i] for i, r in enumerate(plan)]
            print(
                tag,
                Counter(x["source"] for x in plan),
                Counter(x["mode"] for x in plan),
                hits(chosen, 1),
                hits(chosen, 3),
                med(plan, "ms"),
            )
        if name == "kq":
            if "bm25_jev" in by:
                print("judge", Counter(r["verdict"] for r in by["bm25_jev"]))
            if (root / "route-replay.csv").exists():
                fresh = rows("route-fresh")
                replay = rows("route-replay")
                assert len(fresh) == len(replay) == 140
                print(
                    "repeat",
                    Counter(x["source"] for x in replay),
                    med(fresh, "ms"),
                    med(replay, "ms"),
                    sum(
                        (a["case"], a["mode"], a["limit"])
                        == (b["case"], b["mode"], b["limit"])
                        for a, b in zip(fresh, replay)
                    ),
                )
            if (root / "answers.csv").exists():
                print("mode EM mean F1 tokens(sum) tokens50 gen50 gen_sum estimated50")
                for k, b in group(rows("answers"), "mode", 24):
                    for i, r in enumerate(b):
                        assert int(r["total"]) == sum(
                            int(r[c])
                            for c in ("input", "cache_read", "cache_write", "output")
                        )
                        assert int(r["gold_sent"]) == (
                            k != "closed" and 0 < int(by[k][i]["rank"]) <= 3
                        )
                        r["combined"] = float(r["seconds"]) + (
                            float(by[k][i]["ms"]) / 1000 if k != "closed" else 0
                        )
                    print(
                        k,
                        sum(int(x["em"]) for x in b),
                        round(st.mean(float(x["char_f1"]) for x in b), 3),
                        sum(int(x["total"]) for x in b),
                        med(b, "total"),
                        med(b, "seconds"),
                        round(sum(float(x["seconds"]) for x in b), 2),
                        med(b, "combined"),
                    )
    for d, b in group(rows("links"), "depth", 120):
        print(
            "depth",
            d,
            *[sum(int(x["found"]) >= n for x in b) for n in (1, 2)],
            sum(x["found"] == x["required"] for x in b),
            med(b, "tokens"),
            med(b, "ms"),
        )
    for k, b in group(rows("startup"), "mode", 10):
        print(k, b[0]["ms"], med(b, "ms"), med(b[1:], "ms"))


if __name__ == "__main__":
    report()
