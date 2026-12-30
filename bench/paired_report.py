"""Validate paired QA scores and compute article-clustered differences offline."""

import argparse
import csv
import math
import random
import re
from collections import defaultdict
from pathlib import Path
from statistics import median

USAGE = ("input", "cache_read", "cache_write", "output", "total")
# Each contrast is left minus right. Keep these fixed before reading answer scores.
CONTRASTS = (
    ("bm25_first", "bm25_all"),
    ("staged_auto", "bm25_all"),
    ("gemma_auto", "bm25_all"),
    ("gemma_all", "bm25_all"),
    ("gemma_all", "qwen_all"),
    ("gemma_auto", "qwen_auto"),
    ("gemma_auto", "gemma_all"),
    ("gemma_jev", "gemma_all"),
    ("gated_v2", "gated_v1"),
    ("gated_v2", "gemma_jev"),
    ("gated_v2", "gemma_auto"),
    ("gated_v2", "gemma_cautious"),
    ("gated_v2", "gemma_all"),
    ("qwen_gated", "qwen_cautious"),
    ("qwen_gated", "qwen_auto"),
    ("staged_gated", "staged_cautious"),
    ("staged_gated", "staged_auto"),
    ("staged_auto", "staged_all"),
)


def rows(path):
    with path.open(encoding="utf8", newline="") as f:
        yield from csv.DictReader(f)


def write(path, records):
    with path.open("w", encoding="utf8", newline="") as f:
        w = csv.DictWriter(f, list(records[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(records)


def quantile(values, frac):
    return sorted(values)[math.ceil(frac * len(values)) - 1]


def verify(root):
    unique = {}
    articles = {}
    models = set()
    for r in rows(root / "unique.csv"):
        h = r["digest"]
        if not re.fullmatch(r"[0-9a-f]{64}", h) or h in unique:
            raise ValueError("Duplicate or invalid response digest")
        for field in ("case", "article", "em", *USAGE):
            r[field] = int(r[field])
            if r[field] < 0:
                raise ValueError("Negative count")
        r["char_f1"] = float(r["char_f1"])
        r["seconds"] = float(r["seconds"])
        if not (
            r["em"] in (0, 1)
            and r["em"] <= r["char_f1"] <= 1
            and 0 < r["seconds"] < math.inf
            and 0 < r["total"] == sum(r[k] for k in USAGE[:-1])
        ):
            raise ValueError("Invalid score or usage identity")
        if articles.setdefault(r["case"], r["article"]) != r["article"]:
            raise ValueError("Article mismatch within a question")
        models.add(r["model"])
        unique[h] = r
    if len(models) != 1 or "" in models:
        raise ValueError("Require one answer model")
    arms = defaultdict(dict)
    used = set()
    for r in rows(root / "pairing.csv"):
        h = r["digest"]
        i, name, rank, ms = int(r["case"]), r["method"], int(r["rank"]), float(r["ms"])
        if (
            not re.fullmatch("[a-z][a-z0-9_]*", name)
            or i in arms[name]
            or h not in unique
            or unique[h]["case"] != i
            or rank not in range(4)
            or not 0 <= ms < math.inf
        ):
            raise ValueError("Invalid or unmatched retrieval row")
        used.add(h)
        arms[name][i] = dict(unique[h], rank=rank, ms=ms)
    if used != unique.keys():
        raise ValueError("Orphan response")
    cases = set(range(len(articles)))
    if any(a.keys() != cases for a in arms.values()):
        raise ValueError("Unpaired methods or non-contiguous case numbers")
    return arms, unique


def summarize(name, results):
    a = list(results)
    ms = [r["ms"] for r in a] if "ms" in a[0] else []
    seconds = [r["seconds"] for r in a]
    record = {"method": name, "n": len(a), "articles": len({r["article"] for r in a})}
    if ms:
        record.update(
            hit1=sum(r["rank"] == 1 for r in a),
            hit3=sum(bool(r["rank"]) for r in a),
            em=sum(r["em"] for r in a),
            char_f1=round(sum(r["char_f1"] for r in a) / len(a), 5),
            lookup_s=round(sum(ms) / 1000, 3),
            lookup_p50_ms=round(median(ms), 3),
            lookup_p95_ms=quantile(ms, 0.95),
        )
    record.update(
        generation_s=round(sum(seconds), 3),
        generation_p50_s=round(median(seconds), 3),
        generation_p95_s=quantile(seconds, 0.95),
    )
    record.update({k: sum(r[k] for r in a) for k in USAGE})
    return record


def compare(left, right, a, b, draws):
    by_article = defaultdict(list)
    wins = losses = shared = 0
    for i in sorted(a):
        x, y = a[i], b[i]
        wins += x["em"] > y["em"]
        losses += x["em"] < y["em"]
        shared += x["digest"] == y["digest"]
        by_article[x["article"]].append(
            (
                x["em"] - y["em"],
                int(bool(x["rank"])) - int(bool(y["rank"])),
                x["total"] - y["total"],
            )
        )
    blocks = [
        (len(group), *(sum(v) for v in zip(*group))) for group in by_article.values()
    ]
    rng = random.Random(20261228)
    em, hit, tokens = [], [], []
    for _ in range(draws):
        n, e, h, t = map(sum, zip(*rng.choices(blocks, k=len(blocks))))
        em.append(100 * e / n)
        hit.append(100 * h / n)
        tokens.append(t / n)
    n, e, h, t = map(sum, zip(*blocks))
    out = {
        "left": left,
        "right": right,
        "n": n,
        "articles": len(blocks),
        "same_input": shared,
        "em_wins": wins,
        "em_losses": losses,
        "draws": draws,
    }
    for label, values, point in (
        ("em_pp", em, 100 * e / n),
        ("hit3_pp", hit, 100 * h / n),
        ("tokens_per_question", tokens, t / n),
    ):
        out[label] = round(point, 3)
        out[label + "_lo"] = round(quantile(values, 0.025), 3)
        out[label + "_hi"] = round(quantile(values, 0.975), 3)
    return out


def report(root, out, draws=10000):
    if draws < 1:
        raise ValueError("Require positive bootstrap draw count")
    arms, unique = verify(root)
    summaries = [summarize(k, v.values()) for k, v in arms.items()]
    comparisons = [
        compare(x, y, arms[x], arms[y], draws)
        for x, y in CONTRASTS
        if x in arms and y in arms
    ]
    physical = summarize("unique_responses", unique.values())
    physical.update(
        model=next(iter(unique.values()))["model"],
        evaluations=sum(len(a) for a in arms.values()),
    )
    out.mkdir(exist_ok=True, parents=True)
    write(out / "answers.csv", summaries)
    write(out / "calls.csv", [physical])
    if comparisons:
        write(out / "contrasts.csv", comparisons)
    elif (out / "contrasts.csv").exists():
        raise ValueError("Use a clean output directory to avoid stale contrasts")
    print(physical)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--draws", type=int, default=10000)
    args = p.parse_args()
    report(args.root, args.out, args.draws)
