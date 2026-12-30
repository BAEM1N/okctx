"""Repeat the original uncapped client against the same frozen vector store.

Equality against the prior binary on identical vectors is required. A fresh
provider run is a separate reference. Record any disagreement in full.
"""

from pathlib import Path
from contextlib import ExitStack
from collections import Counter
import csv
import argparse
import tempfile

from tokenizers import Tokenizer
from paired_candidates import (
    CAPS,
    clone,
    decode,
    env_for,
    report,
    request,
    start,
    topics,
    write,
)


def compare(a):
    with a.pairs.open(encoding="utf-8-sig") as f:
        rows = list(csv.DictReader(f))
    for r in rows:
        for k in (
            "cap",
            "position",
            "candidates",
            "cold_batch_upper",
            "raw_rank",
            "rank",
            "rows",
            "wire_tokens",
        ):
            r[k] = int(r[k])
        r["elapsed_ms"] = float(r["elapsed_ms"])
    base = {r["case"]: r for r in rows if r["cap"] == 32}
    labels = topics(a.labels)
    if set(labels) != set(base) or len(rows) != len(CAPS) * len(labels):
        raise ValueError("Missing comparison")
    with a.live.open(encoding="utf-8-sig") as f:
        ref = [r for r in csv.DictReader(f) if r["arm"] == "auto"]
    if Counter(r["case"] for r in ref) != Counter(base.keys()):
        raise ValueError("Fresh trials do not match")
    live = {r["case"]: r for r in ref}
    observed = []
    with tempfile.TemporaryDirectory(dir=a.out) as temp, ExitStack() as stack:
        tmp = Path(temp).resolve()
        cache = tmp / "cache"
        cache.mkdir()
        for name in ("remote.sqlite3", "search.sqlite3"):
            clone(a.cache / name, cache / name)
        stream = start(
            stack,
            tmp,
            a.previous.resolve(strict=True),
            env_for(tmp, a.wiki),
            None,
            a.budget,
            "auto",
        )
        tok = Tokenizer.from_file(str(a.tokenizer))
        tok.no_padding()
        tok.no_truncation()
        for i, current in base.items():
            query, gold = labels[i]
            resp = request(*stream, query)
            other = decode(*resp, 32, tok, gold, a.budget)
            keys = ["sha256", "candidates", "raw_rank", "rank", "rows", "wire_tokens"]
            same = all(current[k] == other[k] for k in keys)
            r = live[i]
            new = int(current["rank"])
            orig = int(r["rank"])
            observed.append(
                dict(
                    case=i,
                    same_previous=int(same),
                    same_live=int(current["sha256"] == r["sha256"]),
                    rank_changed=int(new != orig),
                    hit1_delta=int(new == 1) - int(orig == 1),
                    hit3_delta=int(bool(new)) - int(bool(orig)),
                    wire_delta=int(current["wire_tokens"]) - int(r["wire_tokens"]),
                    previous_sha=other["sha256"],
                    new_sha=current["sha256"],
                    fresh_sha=r["sha256"],
                )
            )
    write(a.out / "audit.csv", observed)
    if not all(x["same_previous"] for x in observed):
        raise ValueError("Changed output on the same stored vectors")
    record = dict(
        series=a.series,
        n=len(observed),
        **{
            k: sum(x[k] for x in observed)
            for k in [
                "same_previous",
                "same_live",
                "rank_changed",
                "hit1_delta",
                "hit3_delta",
                "wire_delta",
            ]
        },
    )
    print(record)
    write(a.out / "reference.csv", [record])
    write(a.out / "summary.csv", report(a, rows))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for k in (
        "previous",
        "wiki",
        "labels",
        "tokenizer",
        "cache",
        "pairs",
        "live",
        "out",
    ):
        p.add_argument(k, type=Path)
    p.add_argument("--series", choices=["qa", "xl"], required=True)
    p.add_argument("--budget", type=int, default=4096)
    p.set_defaults(policy="auto", check_auto=None)
    args = p.parse_args()
    args.out.mkdir(exist_ok=False, parents=True)
    compare(args)
