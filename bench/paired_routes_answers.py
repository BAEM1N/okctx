"""Audit route answer reuse, then compare every policy against the live router."""

import argparse
from decimal import Decimal
from pathlib import Path

from paired_matrix import price

from paired_answers import load
from paired_report import compare, summarize, verify, write
from paired_routes_report import ARMS


def paired_inputs(qa, live, memo, answers, model):
    specs = [
        f"{arm}={(memo if arm == 'memo' else live) / (arm + '.csv')}" for arm in ARMS
    ]
    jobs, mapping = load(qa, specs, model)
    arms, unique = verify(answers)
    if set(arms) != set(ARMS) or unique.keys() != jobs.keys():
        raise ValueError("Unexpected answer population")
    for i, label, h, rank, ms in mapping:
        r = arms[label][i]
        if (r["digest"], r["rank"], r["ms"], r["article"], r["model"]) != (
            h,
            rank,
            float(ms),
            jobs[h][1]["article"],
            "deepseek-v4.1-flash-eco",
        ):
            raise ValueError("Changed prompt, model, article or retrieval manifest")
        if label == "memo" and h != arms["live"][i]["digest"]:
            raise ValueError("Cache replay used different evidence")
    return arms, unique


def split(unique, source):
    prior = {} if source is None else verify(source)[1]
    new, old = [], []
    for h, v in unique.items():
        if h in prior:
            if prior[h] != v:
                raise ValueError("Previously scored prompt has changed")
            old.append(v)
        else:
            new.append(v)
    return [
        summarize(k, group) for k, group in (("reused", old), ("new", new)) if group
    ]


def account(record, rates, live_usd):
    if live_usd is not None and (not live_usd.is_finite() or live_usd < 0):
        raise ValueError("Expected a finite nonnegative router charge")
    generation = price(record, rates)
    router = live_usd if record["method"] == "live" else Decimal(0)
    return dict(
        generation_est_usd=generation,
        routing_usd="" if router is None else format(router, ".10f"),
        combined_est_usd=""
        if not generation or router is None
        else format(Decimal(generation) + router, ".10f"),
    )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("qa", "live", "memo", "answers", "out"):
        p.add_argument(name, type=Path)
    p.add_argument(
        "--model",
        required=True,
        help="Exact answer model argument used in paired_answers.py",
    )
    p.add_argument("--reuse-matching", type=Path)
    p.add_argument(
        "--rates",
        nargs=4,
        type=Decimal,
        help="USD per million input, cache-read, cache-write and output tokens",
    )
    p.add_argument(
        "--live-usd",
        type=Decimal,
        help="Measured USD charge for all live routing decisions on this sample",
    )
    a = p.parse_args()
    arms, unique = paired_inputs(a.qa, a.live, a.memo, a.answers, a.model)
    physical = split(unique, a.reuse_matching)
    values = [summarize(k, arms[k].values()) for k in ARMS]
    for record in physical:
        record["generation_est_usd"] = price(record, a.rates)
    for record in values:
        record.update(account(record, a.rates, a.live_usd))
        record["lookup_plus_generation_s"] = round(
            record["lookup_s"] + record["generation_s"], 3
        )
    a.out.mkdir(exist_ok=True, parents=True)
    write(a.out / "route-answers.csv", values)
    write(a.out / "route-calls.csv", physical)
    write(
        a.out / "route-answer-contrasts.csv",
        [compare("live", k, arms["live"], arms[k], 10000) for k in ARMS if k != "live"],
    )
    print(len(unique), "distinct responses")


if __name__ == "__main__":
    main()
