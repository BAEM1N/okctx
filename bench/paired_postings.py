"""Paired shortlist benchmark. The input is a disposable copy of a complete cache.

Reads no API key, sends no requests. Compare raw JSON and the entire scored
lexical shortlist, including order. Store timing and count data only.
"""

import argparse
from contextlib import ExitStack
import hashlib
import json
from pathlib import Path
import random
import re
from statistics import median
import subprocess
import tempfile
import time

from paired_candidates import env_for, stop, topics, write
from paired_summary import quantile
from paired_embeddings import high_water


def times(proc, log, q, remote):
    wire = (json.dumps(q, ensure_ascii=False) + "\n").encode()
    tick = time.perf_counter_ns()
    proc.stdin.write(wire)
    proc.stdin.flush()
    raw = proc.stdout.readline()
    ms = (time.perf_counter_ns() - tick) / 1e6
    detail = log.read().decode()
    kind = "evidence" if remote else "search"
    if json.loads(raw)["kind"] != kind or "fallback" in detail.lower():
        raise ValueError("Bad page")
    if remote and json.loads(raw)["rows"] and "misses=0" not in detail:
        raise ValueError("Missing cached vectors")
    items = [s for s in detail.splitlines() if " bm25=" in s]
    digest = hashlib.sha256(raw + ("\n".join(items)).encode()).hexdigest()

    def total(k):
        return sum(map(int, re.findall(r"\b" + k + r"=(\d+)", detail)))

    return dict(
        ms=round(ms, 4),
        size=total("packed"),
        touched=total("touched"),
        deferred=total("deferred"),
        retained=total("retained"),
        scored=len(items),
        signature=digest,
    )


def compare(a, folder):
    remote = a.policy == "remote"
    env = env_for(a.workspace.resolve(strict=True), a.wiki, remote=remote)
    labels = topics(a.labels)
    # A stale cache can charge the first stream for a full file check and
    # permanently inflate only that process's peak RSS. Validate separately.
    init = subprocess.run(
        [
            a.after.resolve(strict=True),
            "context",
            "okctxfreshwarmup9037nohits",
            "--scope",
            "project",
            "--via",
            "search",
            "--mode",
            "bm25",
            "--decision",
            "off",
        ],
        env=env,
        check=True,
        capture_output=True,
    )
    if json.loads(init.stdout)["rows"]:
        raise ValueError("Control search must have no results")
    rows = []
    with ExitStack() as stack:
        streams = {}
        clients = [("before", a.before), ("after", a.after)]
        if a.after_first:
            clients.reverse()
        for group, exe in clients:
            args = [
                exe.resolve(strict=True),
                "context",
                "-",
                "--stream",
                "--stable-index",
                "--scope",
                "project",
                "--mode",
                a.policy,
                "--via",
                "search",
                "--decision",
                "off",
                "--explain",
                "--budget",
                "4096",
                "--limit",
                str(a.limit if not remote else 3),
            ]
            if remote:
                args += ["--remote-candidates", str(a.limit), "--evidence", "auto"]
            name = folder / (group + ".log")
            sink = stack.enter_context(name.open("wb", buffering=0))
            log = stack.enter_context(name.open("rb", buffering=0))
            proc = subprocess.Popen(
                args,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                env=env,
                stderr=sink,
            )
            stack.callback(stop, proc)
            streams[group] = (proc, log)
            times(proc, log, "okctxfreshwarmup9037nohits", remote)
        for n in range(a.rounds):
            order = list(labels)
            random.Random(20261229 + n).shuffle(order)
            for j, key in enumerate(order):
                q, _ = labels[key]
                reference = None
                groups = (
                    ("before", "after")
                    if (j + n + a.after_first) % 2 == 0
                    else ("after", "before")
                )
                for pos, group in enumerate(groups, 1):
                    sample = times(*streams[group], q, remote)
                    if not sample["size"] or sample["scored"] > a.limit:
                        raise ValueError("Expected packed SQLite shortlist")
                    if reference is not None and sample["signature"] != reference:
                        raise ValueError(f"Changed shortlist for {key}")
                    reference = sample["signature"]
                    rows.append(
                        dict(
                            policy=a.policy,
                            limit=a.limit,
                            repeat=n + 1,
                            case=key,
                            group=group,
                            position=pos,
                            **sample,
                        )
                    )
            peaks = {k: high_water(stream[0].pid) for k, stream in streams.items()}
            for r in rows[-2 * len(order) :]:
                r["peak_rss_kib"] = peaks[r["group"]]
            print(n + 1, len(order), flush=True)
    return rows


def result(rows):
    groups = sorted({(r["policy"], r["limit"], r["repeat"]) for r in rows})
    out = []
    for policy, limit, n in groups:
        subset = [
            r
            for r in rows
            if (r["policy"], r["limit"], r["repeat"]) == (policy, limit, n)
        ]
        for k in ["before", "after"]:
            g = [r for r in subset if r["group"] == k]
            vals = [v["ms"] for v in g]
            out.append(
                dict(
                    policy=policy,
                    limit=limit,
                    repeat=n,
                    group=k,
                    n=len(vals),
                    mean_ms=round(sum(vals) / len(vals), 4),
                    p50_ms=round(median(vals), 4),
                    p95_ms=round(quantile(vals), 4),
                    sum_ms=round(sum(vals), 4),
                    deferred=sum(v["deferred"] for v in g),
                    retained=sum(v["retained"] for v in g),
                    touched=sum(v["touched"] for v in g),
                    peak_rss_kib=g[0]["peak_rss_kib"],
                )
            )
    return out


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "wiki", "labels", "workspace", "out"):
        p.add_argument(name, type=Path)
    p.add_argument("--policy", choices=["bm25", "remote"], default="bm25")
    p.add_argument("--rounds", type=int, default=3)
    p.add_argument("--limit", type=int, default=32)
    p.add_argument(
        "--after-first",
        action="store_true",
        help="Initialize the optimized binary first and reverse the arm order within each query",
    )
    a = p.parse_args()
    if (
        not (a.workspace / "cache/search.sqlite3").is_file()
        or a.rounds < 1
        or not 1 <= a.limit <= 32
    ):
        p.error(
            "Expected a scratch workspace with cache/search.sqlite3 and a valid size"
        )
    a.out.mkdir(exist_ok=False, parents=True)
    with tempfile.TemporaryDirectory(dir=a.out) as tmp:
        rows = compare(a, Path(tmp))
    write(a.out / "pairs.csv", rows)
    stats = result(rows)
    write(a.out / "summary.csv", stats)
    for item in stats:
        print(item)
