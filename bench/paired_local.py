"""Alternate two local Gemma streams with cold document vectors on Linux."""

import argparse
import csv
import hashlib
import json
import os
import re
import sqlite3
import subprocess as sp
import time
from contextlib import ExitStack, closing
from pathlib import Path

from paired_stream import peak


def prepare(cache, source):
    cache.mkdir(parents=True)
    src = source.resolve(strict=True) / "search.sqlite3"
    with (
        closing(sqlite3.connect(src.as_uri() + "?mode=ro", uri=True)) as old,
        closing(sqlite3.connect(cache / "search.sqlite3")) as db,
    ):
        old.backup(db)
        with db:
            db.execute("delete from vectors_v1")
            db.execute("delete from graphs_v1")


def ask(trace, line, gold):
    p, scan = trace
    t = time.perf_counter_ns()
    p.stdin.write(line)
    p.stdin.flush()
    raw = p.stdout.readline()
    elapsed = (time.perf_counter_ns() - t) / 1e6
    info = scan.read()
    data = json.loads(raw)
    work = re.search(rb"gemma encoded=(\d+) reused=(\d+)", info)
    if (
        not work
        or data.get("kind") != "evidence"
        or b"fallback" in info.lower()
        or any(body is None for _, body in data["rows"])
    ):
        raise RuntimeError("Missing Gemma evidence or incomplete response")
    ids = [key for key, _ in data["rows"]]
    return [
        round(elapsed, 4),
        int(work[1]),
        int(work[2]),
        peak(p.pid),
        ids.index(gold) + 1 if gold in ids else 0,
        len(ids),
        hashlib.sha256(raw).hexdigest(),
    ]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "wiki", "questions", "source_cache", "out"):
        p.add_argument(name, type=Path)
    a = p.parse_args()
    root = a.out.resolve()
    root.mkdir(parents=True, exist_ok=False)
    cases = json.loads(a.questions.read_text(encoding="utf8"))
    with ExitStack() as stack:
        streams = []
        for name, binary in [("before", a.before), ("after", a.after)]:
            cache = root / name
            prepare(cache, a.source_cache)
            log = root / (name + ".log")
            err = stack.enter_context(log.open("xb", buffering=0))
            scan = stack.enter_context(log.open("rb", buffering=0))
            cmd = [
                str(binary.resolve(strict=True)),
                "context",
                "-",
                "--stream",
                "--stable-index",
                "--mode",
                "staged",
                "--evidence",
                "auto",
                "--scope",
                "project",
                "--decision",
                "off",
                "--limit",
                "3",
                "--budget",
                "65536",
                "--explain",
            ]
            env = dict(
                os.environ,
                OKCTX_PROJECT=str(a.wiki.resolve(strict=True)),
                OKCTX_CONFIG=str(root / "cfg"),
                OKCTX_CACHE=str(cache),
                OKCTX_GLOBAL=str(root / "none"),
            )
            proc = stack.enter_context(
                sp.Popen(cmd, stdin=sp.PIPE, stdout=sp.PIPE, stderr=err, env=env)
            )
            streams.append((proc, scan))
        with (root / "stream.csv").open("x", newline="", encoding="utf8") as f:
            w = csv.writer(f, lineterminator="\n")
            w.writerow(
                [
                    "case",
                    "first",
                    *(
                        key + "_" + name
                        for key in ("before", "after")
                        for name in (
                            "ms",
                            "encoded",
                            "reused",
                            "peak_kib",
                            "rank",
                            "docs",
                            "sha256",
                        )
                    ),
                ]
            )
            for i, c in enumerate(cases):
                query = (json.dumps(c["query"], ensure_ascii=False) + "\n").encode()
                responses = {
                    j: ask(streams[j], query, c["gold"]) for j in [i % 2, 1 - i % 2]
                }
                w.writerow([i, i % 2, *responses[0], *responses[1]])
                f.flush()
                if i % 50 == 0:
                    print(i, len(cases), flush=True)
    if any(child.returncode for child, _ in streams):
        raise RuntimeError("CLI exited unsuccessfully")
    print("DONE")


if __name__ == "__main__":
    main()
