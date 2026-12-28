"""Paired public fixture replay. Print aggregate numbers and save timings only."""

import argparse
import csv
import json
import os
import random
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

p = argparse.ArgumentParser()
for name in ("fixture", "before", "after", "out"):
    p.add_argument(name, type=Path)
p.add_argument("--rounds", type=int, default=2)
p.add_argument("--n", type=int, default=140)
a = p.parse_args()
fixture = a.fixture.resolve()
qs = json.loads((fixture / "questions.json").read_text(encoding="utf8"))[: a.n]
needles = [
    "한국",
    "서울",
    "이순신",
    "월드컵",
    "대한민국",
    "Korea",
    "한국어",
    "never_present_kq_3729",
]


def elapsed(start):
    return round((time.perf_counter() - start) * 1000, 3)


with (
    tempfile.TemporaryDirectory(dir=fixture) as tmp,
    a.out.open("w", encoding="utf8", newline="") as f,
):

    def env(arm):
        return dict(
            os.environ,
            OKCTX_CONFIG=str(Path(tmp) / "cfg"),
            OKCTX_CACHE=str(Path(tmp) / arm),
            OKCTX_GLOBAL=str(Path(tmp) / "empty"),
            OKCTX_PROJECT=str(fixture / "wiki"),
        )

    def exe(arm):
        return str((a.before if arm == "before" else a.after).resolve())

    writer = csv.writer(f, lineterminator="\n")
    writer.writerow(["backend", "case", "round", "ms", "hits"])
    streams = {}
    try:
        for arm in ["before", "after"]:
            proc = subprocess.Popen(
                [
                    exe(arm),
                    "context",
                    "-",
                    "--stream",
                    "--mode",
                    "bm25",
                    "--decision",
                    "off",
                    "--scope",
                    "project",
                    "--limit",
                    "8",
                    "--budget",
                    "8192",
                ],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                env=env(arm),
            )
            streams[arm] = proc

            def request(proc, q):
                proc.stdin.write((json.dumps(q) + "\n").encode())
                proc.stdin.flush()
                row = json.loads(proc.stdout.readline())
                assert row["kind"] == "search" and "next" not in row
                return row["rows"]

            request(proc, "준비")
        for i, q in enumerate(qs):
            pair = []
            for arm in ["before", "after"] if i % 2 else ["after", "before"]:
                start = time.perf_counter()
                hits = request(streams[arm], q["query"])
                writer.writerow(["bm25_" + arm, i, 0, elapsed(start), len(hits)])
                pair.append(hits)
            assert pair[0] == pair[1], i
        f.flush()
        print("BM25 paired", len(qs), flush=True)
    finally:
        for proc in streams.values():
            proc.stdin.close()
            proc.wait()

    def grep(backend, q):
        cmd = [exe(backend), "grep", q, "--scope", "project", "--limit", "5"]
        if backend != "before":
            cmd += ["--engine", backend]
        start = time.perf_counter()
        hits = json.loads(
            subprocess.check_output(
                cmd, env=env("before" if backend == "before" else "after")
            )
        )
        return hits, elapsed(start)

    results = {}
    hits, ms = grep("indexed", needles[-1])
    assert not hits
    writer.writerow(["filter_build", len(needles) - 1, 0, ms, 0])
    print("filter build", ms, flush=True)
    runs = [
        (b, i, j)
        for b in ["before", "auto", "indexed"]
        for i in range(len(needles))
        for j in range(a.rounds)
    ]
    random.Random(42).shuffle(runs)
    for b, i, j in runs:
        hits, ms = grep(b, needles[i])
        assert results.setdefault(i, hits) == hits, (b, i)
        writer.writerow(["grep_" + b, i, j, ms, len(hits)])
        f.flush()
with a.out.open(encoding="utf8") as f:
    rows = list(csv.DictReader(f))
for key in sorted({r["backend"] for r in rows}):
    t = sorted(float(r["ms"]) for r in rows if r["backend"] == key)
    print(key, len(t), statistics.median(t), max(t))
