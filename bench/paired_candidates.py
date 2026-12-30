"""Compare remote candidate budgets on cached vectors, without service calls.

Requires a complete metadata and embedding cache. An endpoint URL selects
the original digest namespace, but we never pass credentials to okctx. Any
missing vector, unexpected call, comparison mismatch or extra page fails.
"""

import argparse
import csv
import hashlib
import json
import math
import os
from contextlib import ExitStack
from pathlib import Path
import random
import re
from statistics import median
import subprocess
import tempfile

from tokenizers import Tokenizer

from paired_fresh import clone, request, topics
from paired_summary import quantile, write

CAPS = (3, 8, 15, 16, 31, 32)


def env_for(folder, wiki, remote=True):
    env = {
        k: v for k, v in os.environ.items() if not k.startswith(("OKCTX_", "LITELLM_"))
    }
    env.update(
        OKCTX_PROJECT=str(wiki.resolve(strict=True)),
        OKCTX_CACHE=str(folder / "cache"),
        OKCTX_CONFIG=str(folder / "none"),
        OKCTX_GLOBAL=str(folder / "none"),
        OKCTX_EMBEDDING_MODEL="embeddinggemma-2",
    )
    if remote:
        env["OKCTX_EMBEDDING_URL"] = os.environ["OKCTX_EMBEDDING_URL"]
    return env


def stop(p):
    try:
        p.stdin.close()
    finally:
        p.stdout.close()
        if p.wait():
            raise RuntimeError("Candidate stream failed")


def start(stack, folder, exe, env, cap, budget, policy):
    path = folder / f"run-{cap}.log"
    sink = stack.enter_context(path.open("wb", buffering=0))
    log = stack.enter_context(path.open("rb", buffering=0))
    cmd = [
        exe,
        "context",
        "-",
        "--stream",
        "--stable-index",
        "--scope",
        "project",
        "--mode",
        "remote",
        *(["--remote-candidates", str(cap)] if cap is not None else []),
        "--evidence",
        policy,
        "--limit",
        "3",
        "--budget",
        str(budget),
        "--decision",
        "off",
        "--explain",
    ]
    proc = subprocess.Popen(
        cmd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=sink
    )
    stack.callback(stop, proc)
    if request(proc, log, "okctxfreshwarmup9037nohits")[0]["rows"]:
        raise ValueError("Bad warmup")
    return proc, log


def decode(answer, raw, ms, detail, cap, tok, gold, budget):
    m = re.search(r"remote model=\S+ misses=(\d+) hits=(\d+) shared=(\d+)", detail)
    if (
        not m
        or int(m[1])
        or int(m[3])
        or len(raw) > budget
        or "fallback" in detail.lower()
    ):
        raise ValueError("Missing vector, unexpected request or page overflow")
    candidates = int(m[2]) - 1
    ids = [
        Path(k.split(":", 1)[1]).name
        for k in re.findall(r"(?m)^candidate=(.+)$", detail)
    ]
    delivered = [
        Path(k.split(":", 1)[1]).name for k, v in answer["rows"] if v is not None
    ]
    if (
        not 1 <= candidates <= cap
        or len(ids) != min(3, candidates)
        or delivered != ids[: len(delivered)]
    ):
        raise ValueError("Invalid candidate count or disclosure order")

    def rank(keys):
        return next((i for i, k in enumerate(keys, 1) if k in gold), 0)

    return dict(
        candidates=candidates,
        cold_batch_upper=math.ceil((candidates + 1) / 16),
        raw_rank=rank(ids),
        rank=rank(delivered),
        rows=len(delivered),
        wire_tokens=len(tok.encode(raw.decode(), add_special_tokens=False).ids),
        elapsed_ms=round(ms, 4),
        sha256=hashlib.sha256(raw).hexdigest(),
    )


def run(a, scratch):
    labels = topics(a.labels)
    ids = list(labels)
    random.Random(20261229).shuffle(ids)
    groups = (
        {
            str(i): r["article"]
            for i, r in enumerate(json.loads(a.labels.read_text(encoding="utf8")))
        }
        if a.labels.is_file()
        else {k: k for k in ids}
    )
    tok = Tokenizer.from_file(str(a.tokenizer))
    tok.no_padding()
    tok.no_truncation()
    env = env_for(scratch, a.wiki)
    cache = scratch / "cache"
    cache.mkdir()
    for name in ("remote.sqlite3", "search.sqlite3"):
        clone(a.cache / name, cache / name)
    print("cloned", len(ids), flush=True)
    with ExitStack() as stack:
        workers = {
            cap: start(
                stack, scratch, a.exe.resolve(strict=True), env, cap, a.budget, a.policy
            )
            for cap in CAPS
        }
        rows = []
        for j, i in enumerate(ids):
            q, gold = labels[i]
            rotate = j % len(CAPS)
            order = CAPS[rotate:] + CAPS[:rotate]
            if j // len(CAPS) % 2:
                order = order[::-1]
            for pos, cap in enumerate(order, 1):
                parts = request(*workers[cap], q)
                data = decode(*parts, cap, tok, gold, a.budget)
                rows.append(
                    dict(case=i, cluster=groups[i], cap=cap, position=pos, **data)
                )
        return rows


def contrast(base, trial):
    diff = {}
    for key, r in trial.items():
        v = diff.setdefault(r["cluster"], [0, 0])
        v[0] += int(bool(r["rank"])) - int(bool(base[key]["rank"]))
        v[1] += 1
    pairs = list(diff.values())
    rng = random.Random(20261229)
    scores = []
    for i in range(5000):
        sample = rng.choices(pairs, k=len(pairs))
        scores.append(100 * sum(x for x, n in sample) / sum(n for x, n in sample))
    return dict(
        clusters=len(pairs),
        hit3_delta_pp=round(100 * sum(x for x, n in pairs) / len(trial), 3),
        lower95=round(quantile(scores, 0.025), 3),
        upper95=round(quantile(scores, 0.975), 3),
    )


def report(a, rows):
    grouped = {c: {r["case"]: r for r in rows if r["cap"] == c} for c in CAPS}
    base = grouped[32]
    if len(rows) != len(CAPS) * len(base) or any(
        set(t) != set(base) for t in grouped.values()
    ):
        raise ValueError("Missing or duplicate arm")
    if a.check_auto:
        if a.policy != "auto":
            raise ValueError("Live reference must use auto")
        with a.check_auto.open(encoding="utf-8-sig") as f:
            ref = {r["case"]: r for r in csv.DictReader(f) if r["arm"] == "auto"}
        if set(ref) != set(base) or any(
            base[k]["sha256"] != v["sha256"] for k, v in ref.items()
        ):
            raise ValueError("Output differs from independent 32-candidate reference")
    result = []
    for c, z in grouped.items():
        vs = list(z.values())
        ms = [v["elapsed_ms"] for v in vs]
        wins = sum(bool(r["rank"]) and not base[i]["rank"] for i, r in z.items())
        losses = sum(bool(base[i]["rank"]) and not r["rank"] for i, r in z.items())
        result.append(
            dict(
                series=a.series,
                policy=a.policy,
                cap=c,
                n=len(vs),
                inputs_upper=sum(v["candidates"] + 1 for v in vs),
                batches_upper=sum(v["cold_batch_upper"] for v in vs),
                top1=sum(v["raw_rank"] == 1 for v in vs),
                top3=sum(v["raw_rank"] > 0 for v in vs),
                hit1=sum(v["rank"] == 1 for v in vs),
                hit3=sum(v["rank"] > 0 for v in vs),
                gains=wins,
                losses=losses,
                changed=sum(r["sha256"] != base[i]["sha256"] for i, r in z.items()),
                wire_tokens=sum(v["wire_tokens"] for v in vs),
                p50_ms=round(median(ms), 4),
                p95_ms=round(quantile(ms), 4),
                total_ms=round(sum(ms), 4),
                **contrast(base, z),
            )
        )
    return result


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for arg in ("exe", "wiki", "labels", "tokenizer", "cache", "out"):
        p.add_argument(arg, type=Path)
    p.add_argument("--budget", type=int, default=4096)
    p.add_argument("--policy", choices=["auto", "cautious", "all"], default="auto")
    p.add_argument("--series", choices=["qa", "xl"], required=True)
    p.add_argument("--check-auto", type=Path)
    args = p.parse_args()
    args.out.mkdir(exist_ok=False, parents=True)
    with tempfile.TemporaryDirectory(dir=args.out) as workspace:
        rows = run(args, Path(workspace).resolve())
    write(args.out / "pairs.csv", rows)
    write(args.out / "summary.csv", report(args, rows))
    print("checked", len(rows), flush=True)
