"""Compare indexed grep on the 10,215-page QA fixture with commit 5e9b8e4."""

import argparse
import csv
import json
import os
import random
import sqlite3
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

p = argparse.ArgumentParser()
for name in ("fixture", "before", "after", "out"):
    p.add_argument(name, type=Path)
p.add_argument(
    "--seed",
    type=Path,
    help="Optional metadata-only search.sqlite3 for this exact fixture path",
)
a = p.parse_args()
wiki = a.fixture.resolve() / "wiki"
queries = [
    "한국",
    "서울",
    "이순신",
    "월드컵",
    "대한민국",
    "Korea",
    "한국어",
    "never_present_kq_3729",
]
with (
    tempfile.TemporaryDirectory(dir=wiki.parent) as tmp,
    a.out.open("w", encoding="utf8", newline="") as f,
):
    root = Path(tmp)
    writer = csv.writer(f, lineterminator="\n")
    writer.writerow(["arm", "case", "round", "ms", "hits"])

    def run(arm, q, engine):
        env = dict(
            os.environ,
            OKCTX_CACHE=str(root / arm),
            OKCTX_CONFIG=str(root / "cfg"),
            OKCTX_PROJECT=str(wiki),
        )
        cmd = [
            str(getattr(a, arm).resolve()),
            "grep",
            q,
            "--scope",
            "project",
            "--engine",
            engine,
            "--explain",
        ]
        start = time.perf_counter()
        res = subprocess.run(cmd, env=env, check=True, capture_output=True)
        ms = round((time.perf_counter() - start) * 1000, 3)
        if b"unavailable" in res.stderr or b"cache:" in res.stderr:
            raise ValueError(res.stderr)
        return json.loads(res.stdout), ms, res.stderr

    for arm in ["before", "after"]:
        if a.seed:
            (root / arm).mkdir()
            with (
                sqlite3.connect(
                    a.seed.resolve().as_uri() + "?mode=ro", uri=True
                ) as src,
                sqlite3.connect(root / arm / "search.sqlite3") as dst,
            ):
                src.backup(dst)
            src.close()
            dst.close()
        run(arm, queries[0], "rust")
        hits, ms, log = run(arm, queries[-1], "indexed")
        if hits or b"indexed=10215" not in log:
            raise ValueError(log)
        writer.writerow([arm, "build", 0, ms, 0])
        with sqlite3.connect(root / arm / "search.sqlite3") as db:
            print(
                arm,
                ms,
                db.execute("PRAGMA page_count").fetchone()[0]
                * db.execute("PRAGMA page_size").fetchone()[0],
                flush=True,
            )
        db.close()
    times = {"before": [], "after": []}
    rng = random.Random(42)
    for rep in range(5):
        order = list(range(len(queries)))
        rng.shuffle(order)
        for i in order:
            pair = []
            for arm in ["before", "after"] if (rep + i) % 2 else ["after", "before"]:
                hits, ms, log = run(arm, queries[i], "indexed")
                if b"indexed=0 " not in log:
                    raise ValueError(log)
                if arm == "after" and (
                    b"trigram_segments=" not in log or b"trigram_segments=0 " in log
                ):
                    raise ValueError(log)
                writer.writerow([arm, i, rep, ms, len(hits)])
                pair.append(hits)
                times[arm].append(ms)
            if pair[0] != pair[1]:
                raise ValueError((i, "results differ"))
    for arm, t in times.items():
        print(arm, statistics.median(t), sorted(t)[37], max(t))
