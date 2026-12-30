"""Measure local query-vector reuse across fresh foreground streams.

Linux CPU only. Supply a prepared catalog for the same canonical wiki path.
The source is opened read-only. Never copy a private cache into a public repo.
"""

import argparse
import csv
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import random
import re
import sqlite3
import subprocess
import tempfile
import time


def clone(src, dest, empty):
    with closing(
        sqlite3.connect(src.resolve(strict=True).as_uri() + "?mode=ro", uri=True)
    ) as db:
        with closing(sqlite3.connect(dest)) as out, out:
            db.backup(out)
            out.execute("DELETE FROM vectors_v1 WHERE slot GLOB 'q-*'")
            if out.execute(
                "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='query_order_v1'"
            ).fetchone():
                out.execute("DELETE FROM query_order_v1")
            if empty:
                out.execute("DELETE FROM vectors_v1")
            out.execute("DELETE FROM graphs_v1")


def trial(exe, wiki, directory, queries, args):
    env = dict(
        os.environ,
        OKCTX_PROJECT=str(wiki.resolve()),
        OKCTX_CONFIG=str(directory / "settings.json"),
        OKCTX_GLOBAL=str(directory / "unused"),
        OKCTX_CACHE=str(directory),
    )
    argv = [
        exe.resolve(),
        "context",
        "-",
        "--stream",
        "--stable-index",
        "--mode",
        "staged",
        "--via",
        "search",
        "--evidence",
        "auto",
        "--budget",
        "4096",
        "--scope",
        "project",
        "--limit",
        "3",
        "--decision",
        "off",
        "--explain",
    ]
    started = time.perf_counter_ns()
    with (
        tempfile.TemporaryFile(dir=directory) as log,
        subprocess.Popen(
            argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, env=env
        ) as p,
    ):
        rows = []
        for idx, q in queries:
            p.stdin.write((json.dumps(q, ensure_ascii=False) + "\n").encode())
            p.stdin.flush()
            raw = p.stdout.readline()
            now = time.perf_counter_ns()
            if not raw or json.loads(raw)["kind"] != "evidence":
                raise RuntimeError("missing evidence for query " + str(idx))
            rows.append(
                [idx, round((now - started) / 1e6, 3), hashlib.sha256(raw).hexdigest()]
            )
            started = time.perf_counter_ns()
        p.stdin.close()
        if p.wait():
            raise RuntimeError("bad child exit")
        log.seek(0)
        diagnostics = log.read().decode()
    counts = re.findall(args.model + r" encoded=(\d+) reused=(\d+)", diagnostics)
    if len(counts) != len(queries):
        raise ValueError("expected a model diagnostic for each case")
    with closing(sqlite3.connect(directory / "search.sqlite3")) as db:
        n = db.execute(
            "SELECT count(*) FROM vectors_v1 WHERE model=? AND slot GLOB 'q-*'",
            (args.model,),
        ).fetchone()[0]
        if n > 128:
            raise ValueError("query cache bound exceeded")
    return [row + [int(m), int(h)] for row, (m, h) in zip(rows, counts, strict=True)], n


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "wiki", "questions", "catalog", "out"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--model", choices=["gemma", "qwen"], default="gemma")
    parser.add_argument("--count", type=int, default=64)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--seed", type=int, default=20261229)
    parser.add_argument(
        "--cold-docs",
        action="store_true",
        help="Remove precomputed document vectors in each arm",
    )
    parser.add_argument(
        "--prefill",
        type=int,
        default=0,
        help="Prime the cache using this many distinct, disjoint queries before timing either round.",
    )
    a = parser.parse_args()
    topics = json.loads(a.questions.read_text(encoding="utf8"))
    if not 1 <= a.count <= len(topics) or a.rounds < 1:
        parser.error("need at least one round and a valid query count")
    if (
        a.prefill < 0
        or a.prefill + a.count > len(topics)
        or (a.prefill and a.cold_docs)
    ):
        parser.error(
            "choose disjoint prefill and test cases with a warm document catalog"
        )
    a.out.parent.mkdir(parents=True, exist_ok=True)
    with a.out.open("x", encoding="utf8", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(
            "round phase model arm position case ms sha256 encoded reused occupied".split()
        )
        for rep in range(a.rounds):
            rng = random.Random(a.seed + rep)
            sample = rng.sample(range(len(topics)), a.count)
            queries = [(i, topics[i]["query"]) for i in sample]
            reserved = {q for _, q in queries}
            others = {
                x["query"]: i
                for i, x in enumerate(topics)
                if x["query"] not in reserved
            }
            prefix = [(others[q], q) for q in rng.sample(list(others), a.prefill)]
            with tempfile.TemporaryDirectory(dir=a.out.parent) as tmp:
                dirs = [Path(tmp).resolve() / name for name in ("before", "after")]
                for folder in dirs:
                    folder.mkdir()
                    (folder / "settings.json").write_text(
                        json.dumps({"mode": "staged", "model": a.model, "threads": 2})
                    )
                    clone(a.catalog, folder / "search.sqlite3", a.cold_docs)
                if prefix:
                    hashes = []
                    for j in (rep % 2, 1 - rep % 2):
                        prior, n = trial(
                            [a.before, a.after][j], a.wiki, dirs[j], prefix, a
                        )
                        hashes.append([r[2] for r in prior])
                        print(
                            "prefill",
                            rep,
                            j,
                            len(prior),
                            n,
                            round(sum(r[1] for r in prior), 2),
                            flush=True,
                        )
                    if hashes[0] != hashes[1]:
                        raise RuntimeError("prefill response mismatch")
                for phase in (0, 1):
                    data = {}
                    first = (phase + rep) % 2
                    for pos, j in enumerate((first, 1 - first)):
                        rows, n = trial(
                            [a.before, a.after][j], a.wiki, dirs[j], queries, a
                        )
                        for row in rows:
                            w.writerow([rep, phase, a.model, j, pos, *row, n])
                        f.flush()
                        data[j] = [row[2] for row in rows]
                        print(
                            rep,
                            phase,
                            j,
                            n,
                            sum(r[3] for r in rows),
                            round(sum(r[1] for r in rows), 2),
                            flush=True,
                        )
                    if data[0] != data[1]:
                        raise RuntimeError("one or more responses changed")


if __name__ == "__main__":
    main()
