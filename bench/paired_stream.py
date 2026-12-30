"""Compare two Linux release builds on identical immutable JSON-line streams."""

import argparse
import csv
import hashlib
import json
import os
import random
import sqlite3
import subprocess as sp
import time
from pathlib import Path


def peak(pid):
    with Path(f"/proc/{pid}/status").open() as f:
        return int(next(line for line in f if line.startswith("VmHWM:")).split()[1])


def ask(p, line, kind):
    start = time.perf_counter_ns()
    p.stdin.write(line)
    p.stdin.flush()
    raw = p.stdout.readline()
    ms = (time.perf_counter_ns() - start) / 1e6
    result = json.loads(raw)
    if result["kind"] != kind or any(v is None for _, v in result["rows"]):
        raise ValueError("Missing evidence")
    return round(ms, 4), raw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("before", "after", "wiki", "topics", "source_cache", "out"):
        parser.add_argument(key, type=Path)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument(
        "--limit",
        type=int,
        choices=(3, 32),
        default=3,
        help="Three bodies or 32 ranked titles",
    )
    parser.add_argument(
        "--explain",
        action="store_true",
        help="Include CLI diagnostics in both timed processes",
    )
    a = parser.parse_args()
    if a.rounds < 1:
        parser.error("need at least one round")
    out = a.out.resolve()
    cache = out / "cache"
    cache.mkdir(parents=True, exist_ok=True)
    dest = cache / "search.sqlite3"
    src = a.source_cache.resolve(strict=True) / "search.sqlite3"
    if dest.exists() or not src.is_file():
        raise ValueError("Expected existing source and new working database")
    with (
        sqlite3.connect(src.as_uri() + "?mode=ro", uri=True) as old,
        sqlite3.connect(dest) as db,
    ):
        old.backup(db, pages=1024)
        if db.execute("select count(*) from bundles_v2").fetchone()[0] != 1:
            raise ValueError("Need a project-only snapshot")
    old.close()
    questions = [
        line.split("\t", 1) for line in a.topics.read_text(encoding="utf8").splitlines()
    ]
    inputs = [
        (key, (json.dumps(text, ensure_ascii=False) + "\n").encode())
        for key, text in questions
    ]
    env = dict(
        os.environ,
        OKCTX_CACHE=str(cache),
        OKCTX_PROJECT=str(a.wiki.resolve(strict=True)),
        OKCTX_GLOBAL=str(out / "none"),
        OKCTX_CONFIG=str(out / "cfg"),
    )
    flags = [
        "context",
        "-",
        "--stream",
        "--stable-index",
        "--mode",
        "bm25",
        "--scope",
        "project",
        "--limit",
        str(a.limit),
        "--decision",
        "off",
        "--budget",
        "100000",
    ]
    kind = "evidence" if a.limit == 3 else "search"
    if a.limit == 3:
        flags += ["--evidence", "all"]
    if a.explain:
        flags.append("--explain")
    bins = [str(a.before.resolve(strict=True)), str(a.after.resolve(strict=True))]

    def run(i):
        return sp.Popen(
            [bins[i], *flags], env=env, stdin=sp.PIPE, stdout=sp.PIPE, stderr=log
        )

    with (
        (out / "paired.log").open("xb") as log,
        (out / "paired.csv").open("x", newline="", encoding="utf8") as f,
        (out / "usage.csv").open("x", newline="", encoding="utf8") as h,
    ):
        w = csv.writer(f)
        w.writerow(["round", "case", "first", "before_ms", "after_ms", "sha256"])
        r = csv.writer(h)
        r.writerow(["stage", "round", "binary", "start_ms", "peak_kib"])
        ref = None
        for i in [0, 1]:
            with db:
                db.execute("update bundles_v2 set checked=unixepoch()-120")
            with run(i) as p:
                ms, raw = ask(p, inputs[0][1], kind)
                r.writerow(["expired", 0, i, ms, peak(p.pid)])
                h.flush()
                if ref is not None and raw != ref:
                    raise ValueError("Expired response changed")
                ref = raw
            if p.returncode:
                raise RuntimeError("CLI failed")
        db.close()
        for repeat in range(a.rounds):
            order = inputs.copy()
            random.Random(42 + repeat).shuffle(order)
            with run(0) as before, run(1) as after:
                procs = [before, after]
                start = {}
                warm_ref = None
                for i in [repeat % 2, 1 - repeat % 2]:
                    ms, raw = ask(procs[i], order[0][1], kind)
                    start[i] = ms
                    if warm_ref is None:
                        warm_ref = raw
                    if raw != warm_ref:
                        raise ValueError("Unexpected warmup")
                for j, (case, line) in enumerate(order):
                    first = (repeat + j) % 2
                    pair = {i: ask(procs[i], line, kind) for i in [first, 1 - first]}
                    if pair[0][1] != pair[1][1]:
                        raise ValueError(f"Mismatch in {repeat}, {case}")
                    w.writerow(
                        [
                            repeat,
                            case,
                            first,
                            pair[0][0],
                            pair[1][0],
                            hashlib.sha256(pair[0][1]).hexdigest(),
                        ]
                    )
                    f.flush()
                for i, proc in enumerate(procs):
                    r.writerow(["stream", repeat, i, start[i], peak(proc.pid)])
                    h.flush()
            if before.returncode or after.returncode:
                raise RuntimeError("CLI failed")
            print("paired", repeat, len(order), flush=True)


if __name__ == "__main__":
    main()
