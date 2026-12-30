"""Verify paired live decisions and report lookup cost independently of generation."""

import argparse
from collections import defaultdict
from decimal import Decimal
from math import isfinite
from pathlib import Path
import random
import re
from statistics import median
from paired_routes_answers import paired_inputs
from paired_routes_report import ARMS, verify
from paired_summary import rows, quantile, write

POLICIES = ("serial", "overlap")


def audit(records, reference, answers, n=460):
    seen = {k: {} for k in POLICIES}
    order = list(range(n))
    random.Random(20261229).shuffle(order)
    for row in records:
        r = dict(row)
        for field in (
            "case",
            "order",
            "position",
            "rank",
            "docs",
            "followups",
            "encoded",
            "reused",
            "router_ms",
            "wire_tokens",
            "query_ms",
        ):
            r[field] = int(r[field])
            if r[field] < 0:
                raise ValueError("Negative count")
        i = r["case"]
        arm = r["arm"]
        if (
            arm not in seen
            or i in seen[arm]
            or not 1 <= r["order"] <= n
            or order[r["order"] - 1] != i
        ):
            raise ValueError("Bad pairing")
        expected = 1 + (POLICIES.index(arm) + r["order"] - 1) % 2
        if r["position"] != expected or r["source"] != "live":
            raise ValueError("Bad order or decision source")
        for k in ("ms", "lookup_ms", "follow_ms"):
            r[k] = float(r[k])
            if r[k] < 0 or not isfinite(r[k]):
                raise ValueError("Bad elapsed time")
        if abs(r["ms"] - r["lookup_ms"] - r["follow_ms"]) > 0.0003:
            raise ValueError("Incomplete timing")
        mode = r["mode"]
        if mode not in ("bm25", "hybrid", "semantic") or not re.fullmatch(
            "[a-f0-9]{64}", r["response"]
        ):
            raise ValueError("Bad route or response")
        fixed = reference[mode][i]
        if any(
            r[k] != fixed[k]
            for k in ("results", "response", "rank", "docs", "wire_tokens", "followups")
        ):
            raise ValueError("Response does not match the corresponding fixed mode")
        if r["encoded"] != int(mode != "bm25"):
            raise ValueError("Expected warm documents and a new query")
        status = r["overlap"]
        if status not in ("used", "discarded", "none") or (
            (arm == "serial" or r["order"] == 1) and status != "none"
        ):
            raise ValueError("Unexpected speculation")
        if status == "used" and not r["encoded"] or status == "none" and r["query_ms"]:
            raise ValueError("Inconsistent query encoder count")
        r["same_original"] = int(r["response"] == reference["live"][i]["response"])
        score = answers[mode][i]
        r.update(
            article=score["article"], em=score["em"], generation_tokens=score["total"]
        )
        seen[arm][i] = r
    if any(set(d) != set(order) for d in seen.values()):
        raise ValueError("Missing pair")
    return seen


def summarize(seen):
    for arm in POLICIES:
        group = sorted(seen[arm].values(), key=lambda x: x["order"])
        times = [r["ms"] for r in group]
        yield dict(
            arm=arm,
            queries=len(group),
            live=len(group),
            first_ms=times[0],
            p50_ms=round(median(times), 4),
            p95_ms=round(quantile(times, 0.95), 4),
            sum_s=round(sum(times) / 1000, 5),
            hit1=sum(r["rank"] == 1 for r in group),
            hit3=sum(r["rank"] > 0 for r in group),
            **{
                k: sum(r[k] for r in group)
                for k in (
                    "em",
                    "generation_tokens",
                    "wire_tokens",
                    "encoded",
                    "same_original",
                )
            },
            **{
                k: sum(r["overlap"] == k for r in group)
                for k in ("used", "discarded", "none")
            },
            wasted_ms=sum(r["query_ms"] for r in group if r["overlap"] == "discarded"),
        )


def compare(seen, usd):
    pairs = [(r, seen["overlap"][i]) for i, r in seen["serial"].items()]
    if not usd.is_finite() or usd < 0:
        raise ValueError("Expected a valid combined charge")
    by = defaultdict(list)
    for a, b in pairs:
        by[a["article"]].append(a["ms"] - b["ms"])
    clusters = list(by.values())
    rng = random.Random(20261230)
    draws = []
    for _ in range(10000):
        values = [d for v in rng.choices(clusters, k=len(clusters)) for d in v]
        draws.append(sum(values) / len(values))
    return dict(
        n=len(pairs),
        articles=len(by),
        matches=sum(a["response"] == b["response"] for a, b in pairs),
        same_mode=sum(a["mode"] == b["mode"] for a, b in pairs),
        faster=sum(a["ms"] > b["ms"] for a, b in pairs),
        mean_saved_ms=round(sum(a["ms"] - b["ms"] for a, b in pairs) / len(pairs), 4),
        median_saved_ms=round(median(a["ms"] - b["ms"] for a, b in pairs), 4),
        lo=round(quantile(draws, 0.025), 4),
        hi=round(quantile(draws, 0.975), 4),
        draws=len(draws),
        live_usd_both=format(usd, ".10f"),
    )


def audit_replay(serial, observations):
    if len(serial) != len(observations):
        raise ValueError("Incomplete frozen replay")
    used = 0
    for step, row in enumerate(observations, 1):
        ref = serial[int(row["case"])]
        if (
            ref["order"] != step
            or int(row["order"]) != step
            or any(str(ref[k]) != row[k] for k in ("mode", "response", "encoded"))
        ):
            raise ValueError("Replay does not match the serial stream")
        if row["overlap"] not in ("used", "discarded", "none") or (
            step == 1 and row["overlap"] != "none"
        ):
            raise ValueError("Unexpected speculative work in replay")
        used += row["overlap"] == "used"
    return {"replay_matches": len(observations), "replay_used": used}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for n in ("qa", "live", "memo", "answers", "paired", "out"):
        p.add_argument(n, type=Path)
    p.add_argument("--model", required=True)
    p.add_argument(
        "--live-usd",
        type=Decimal,
        required=True,
        help="Combined routing charge for both arms",
    )
    p.add_argument(
        "--replay",
        type=Path,
        required=True,
        help="CSV from replaying the serial route decisions",
    )
    a = p.parse_args()
    answers, _ = paired_inputs(a.qa, a.live, a.memo, a.answers, a.model)
    reference = verify(
        {k: rows((a.memo if k == "memo" else a.live) / (k + ".csv")) for k in ARMS}, 460
    )
    seen = audit(rows(a.paired), reference, answers)
    contrast = compare(seen, a.live_usd)
    contrast.update(audit_replay(seen["serial"], rows(a.replay)))
    out = list(summarize(seen))
    if contrast["articles"] != 115:
        raise ValueError("Inconsistent article count")
    a.out.mkdir(parents=True, exist_ok=True)
    write(a.out / "overlap.csv", out)
    write(a.out / "overlap-change.csv", [contrast])
    data = [
        {k: v for k, v in z.items() if k not in ("results", "article")}
        for arm in POLICIES
        for z in seen[arm].values()
    ]
    write(a.out / "overlap-queries.csv", data)
    print("verified", len(data), "requests")


if __name__ == "__main__":
    main()
