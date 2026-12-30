"""Alternate cold local CLI calls on Linux using a private copy of a warm lexical index."""

import argparse
import csv
import hashlib
import json
import os
import random
import re
import sqlite3
import subprocess as sp
import tempfile
import time
from contextlib import closing
from pathlib import Path


def probe(exe, query, env, db, model, mode, warm=False, require_offsets=False):
    # This database is a disposable backup. Keep the lexical tables intact.
    with db:
        db.execute(
            "delete from vectors_v1" + (" where slot glob 'q-*'" if warm else "")
        )
        if db.execute(
            "select 1 from sqlite_schema where name='query_order_v1'"
        ).fetchone():
            db.execute("delete from query_order_v1")
        db.execute("delete from graphs_v1")
        db.execute("update bundles_v2 set checked=unixepoch()")
    args = [
        exe,
        "context",
        query,
        "--decision",
        "off",
        "--scope",
        "project",
        "--mode",
        mode,
        "--limit",
        "3",
        "--explain",
        "--budget",
        "65536",
    ]
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        t = time.perf_counter_ns()
        proc = sp.Popen(args, env=env, stdout=out, stderr=err)
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        ms = round((time.perf_counter_ns() - t) / 1e6, 3)
        out.seek(0)
        err.seek(0)
        raw = out.read()
        log = err.read().decode()
    match = re.search(model + r" load_ms=(\d+)", log)
    encoded = re.search(model + r" encoded=(\d+) reused=(\d+)\b", log)
    if (
        proc.returncode
        or not match
        or not encoded
        or (bool(int(encoded[2])) != warm)
        or (warm and encoded[1] != "1")
        or (require_offsets and "source=offsets" not in log)
        or json.loads(raw)["kind"] != "search"
    ):
        raise RuntimeError("Expected successful cold inference")
    vectors = dict(
        db.execute(
            "select digest,vector from vectors_v1"
            + (" where slot glob 'q-*'" if warm else "")
        )
    )
    if len(vectors) != int(encoded[1]):
        raise ValueError("Missing cold vectors")
    return ms, int(match[1]), usage.ru_maxrss, raw, vectors


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for arg in ("before", "after", "wiki", "questions", "source_cache", "out"):
        p.add_argument(arg, type=Path)
    p.add_argument("--model", choices=["gemma", "qwen"], default="gemma")
    p.add_argument("--mode", choices=["staged", "cascade"], default="staged")
    p.add_argument("--n", type=int, default=12)
    p.add_argument(
        "--warm-docs",
        action="store_true",
        help="Precompute each query's documents in an untimed process before testing both binaries with just the query vector missing",
    )
    p.add_argument(
        "--require-offsets",
        action="store_true",
        help="Require the second binary to use the Qwen offset loader on each cold start",
    )
    p.add_argument("--seed", type=int, default=42)
    a = p.parse_args()
    cases = json.loads(a.questions.read_text(encoding="utf8"))
    if not 1 <= a.n <= len(cases):
        p.error("invalid question count")
    order = list(range(len(cases)))
    random.Random(a.seed).shuffle(order)
    exes = [str(f.resolve(strict=True)) for f in (a.before, a.after)]
    a.out.parent.mkdir(parents=True, exist_ok=True)
    with (
        tempfile.TemporaryDirectory(dir=a.out.parent) as folder,
        closing(sqlite3.connect(Path(folder) / "search.sqlite3")) as db,
    ):
        src = a.source_cache.resolve(strict=True) / "search.sqlite3"
        with closing(sqlite3.connect(src.as_uri() + "?mode=ro", uri=True)) as old:
            old.backup(db)
        env = dict(
            os.environ,
            OKCTX_PROJECT=str(a.wiki.resolve(strict=True)),
            OKCTX_CONFIG=str(Path(folder) / "cfg.json"),
            OKCTX_CACHE=folder,
            OKCTX_GLOBAL=str(Path(folder) / "none"),
        )
        sp.run(
            [
                exes[1],
                "config",
                "--model",
                a.model,
                "--threads",
                "2",
                "--decision",
                "off",
            ],
            env=env,
            stdout=sp.DEVNULL,
            check=True,
        )
        with a.out.open("x", encoding="utf8", newline="") as f:
            w = csv.writer(f, lineterminator="\n")
            w.writerow(
                [
                    "case",
                    "mode",
                    "order",
                    "before_ms",
                    "after_ms",
                    "before_load",
                    "after_load",
                    "before_peak_kib",
                    "after_peak_kib",
                    "inputs",
                    "min_cosine",
                    "same_bytes",
                    "gold_before",
                    "gold_after",
                    "same_vectors",
                    "sha256",
                ]
            )
            for j, i in enumerate(order[: a.n]):
                case = cases[i]
                if a.warm_docs:
                    probe(
                        exes[1],
                        case["query"],
                        env,
                        db,
                        a.model,
                        a.mode,
                        False,
                        a.require_offsets,
                    )
                pair = {
                    k: probe(
                        exes[k],
                        case["query"],
                        env,
                        db,
                        a.model,
                        a.mode,
                        a.warm_docs,
                        k == 1 and a.require_offsets,
                    )
                    for k in [j % 2, 1 - j % 2]
                }
                left, right = pair[0], pair[1]
                u, v = left[4], right[4]
                if u.keys() != v.keys():
                    raise ValueError("Vector inputs differ")

                def hit(response, gold=case["gold"]):
                    return int(
                        gold in [key for key, _ in json.loads(response[3])["rows"]]
                    )

                cos = min(
                    sum(
                        x * y
                        for x, y in zip(
                            memoryview(u[k]).cast("f"),
                            memoryview(v[k]).cast("f"),
                            strict=True,
                        )
                    )
                    for k in u
                )
                w.writerow(
                    [
                        i,
                        a.mode,
                        j % 2,
                        left[0],
                        right[0],
                        left[1],
                        right[1],
                        left[2],
                        right[2],
                        len(u),
                        round(cos, 8),
                        int(left[3] == right[3]),
                        hit(left),
                        hit(right),
                        int(u == v),
                        hashlib.sha256(right[3]).hexdigest(),
                    ]
                )
                f.flush()
                print(
                    a.model,
                    j,
                    left[0],
                    right[0],
                    round(cos, 6),
                    left[3] == right[3],
                    flush=True,
                )


if __name__ == "__main__":
    main()
