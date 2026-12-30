"""Replay the same QA wiki against two releases, including process startup."""

import argparse
import csv
import json
import os
import sqlite3
import statistics
import subprocess as sp
import tempfile
import time
from pathlib import Path

try:
    import psutil
except ImportError:
    psutil = None

p = argparse.ArgumentParser()
for name in ["fixture", "before", "after", "out"]:
    p.add_argument(name, type=Path)
p.add_argument(
    "--seed", type=Path, help="Existing indexed search.sqlite3 for this exact fixture"
)
p.add_argument("--full", action="store_true", help="Also compare full Rust scans")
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
arms = ["before", "after"]
with (
    tempfile.TemporaryDirectory(dir=wiki.parent) as tmp,
    a.out.open("w", encoding="utf8", newline="") as f,
):
    root = Path(tmp)
    writer = csv.writer(f, lineterminator="\n")
    writer.writerow(["mode", "arm", "case", "round", "ms"])
    times = {}
    env = {}
    exe = {}
    for arm in arms:
        exe[arm] = str(getattr(a, arm).resolve())
        cache = root / arm
        cache.mkdir()
        env[arm] = dict(
            os.environ,
            OKCTX_CACHE=str(cache),
            OKCTX_CONFIG=str(root / (arm + ".json")),
            OKCTX_PROJECT=str(wiki),
        )
        if a.seed:
            with (
                sqlite3.connect(
                    a.seed.resolve().as_uri() + "?mode=ro", uri=True
                ) as src,
                sqlite3.connect(cache / "search.sqlite3") as dst,
            ):
                src.backup(dst)
            src.close()
            dst.close()
        sp.check_output(
            [
                exe[arm],
                "setup",
                "--yes",
                "--embedding",
                "off",
                "--decision",
                "off",
                "--grep-index",
                "on",
            ],
            env=env[arm],
        )
        sp.check_output(
            [exe[arm], "grep", queries[-1], "--scope", "project"], env=env[arm]
        )

    def record(mode, arm, i, j, start):
        ms = round((time.perf_counter() - start) * 1000, 4)
        writer.writerow([mode, arm, i, j, ms])
        times.setdefault((mode, arm), []).append(ms)

    def request(proc, q):
        proc.stdin.write((json.dumps(q) + "\n").encode())
        proc.stdin.flush()
        reply = json.loads(proc.stdout.readline())
        if reply["kind"] == "error":
            raise ValueError(reply)
        return reply

    def usage(pid):
        if psutil is None:
            return (0, 0)
        obj = psutil.Process(pid)
        cpu = obj.cpu_times()
        return (cpu.user + cpu.system, obj.memory_info().rss)

    for via in ["search", "grep"]:
        flags = [
            "--via",
            via,
            "--mode",
            "bm25",
            "--decision",
            "off",
            "--scope",
            "project",
            "--limit",
            "5",
        ]
        expected = {}
        for sample in range(5 * len(queries)):
            j, i = divmod(sample, len(queries))
            q = queries[i]
            for arm in arms[:: 1 if (i + j) % 2 else -1]:
                start = time.perf_counter()
                out = json.loads(
                    sp.check_output([exe[arm], "context", q, *flags], env=env[arm])
                )
                record(via + "_cli", arm, i, j, start)
                if out["kind"] != via or expected.setdefault(i, out) != out:
                    raise ValueError((via, i, arm))
        streams = {}
        initial = {}
        try:
            for arm in arms:
                proc = sp.Popen(
                    [exe[arm], "context", "-", "--stream", *flags],
                    stdin=sp.PIPE,
                    stdout=sp.PIPE,
                    env=env[arm],
                )
                streams[arm] = proc
                for q in queries:
                    request(proc, q)
                initial[arm] = usage(proc.pid)
            for j in range(10):
                for i, q in enumerate(queries):
                    for arm in arms[:: 1 if (i + j) % 2 else -1]:
                        start = time.perf_counter()
                        out = request(streams[arm], q)
                        record(via + "_stream", arm, i, j, start)
                        if out != expected[i]:
                            raise ValueError((via, i, j, arm))
            if psutil:
                for arm, proc in streams.items():
                    cpu, rss = usage(proc.pid)
                    print(
                        via,
                        arm,
                        "CPU ms",
                        round(1000 * (cpu - initial[arm][0]), 1),
                        "end RSS MiB",
                        round(rss / 1048576, 1),
                        flush=True,
                    )
        finally:
            for proc in streams.values():
                proc.stdin.close()
                proc.wait()
        f.flush()
    if a.full:
        for j in range(5):
            for i, q in enumerate(queries[:2]):
                pair = []
                for arm in arms[:: 1 if (i + j) % 2 else -1]:
                    start = time.perf_counter()
                    out = json.loads(
                        sp.check_output(
                            [
                                exe[arm],
                                "grep",
                                q,
                                "--engine",
                                "rust",
                                "--scope",
                                "project",
                                "--limit",
                                "5",
                            ],
                            env=env[arm],
                        )
                    )
                    record("rust_first", arm, i, j, start)
                    pair.append(out)
                if pair[0] != pair[1]:
                    raise ValueError(i)
        for i, q in enumerate(queries[:4]):
            pair = []
            for arm in arms[:: 1 if i % 2 else -1]:
                start = time.perf_counter()
                out = json.loads(
                    sp.check_output(
                        [
                            exe[arm],
                            "grep",
                            q,
                            "--engine",
                            "rust",
                            "--scope",
                            "project",
                            "--limit",
                            "10215",
                        ],
                        env=env[arm],
                    )
                )
                record("rust_all", arm, i, 0, start)
                pair.append(out)
                f.flush()
            if pair[0] != pair[1]:
                raise ValueError(i)
    for key, t in sorted(times.items()):
        print(
            *key,
            len(t),
            round(statistics.median(t), 4),
            round(sorted(t)[(95 * len(t) - 1) // 100], 4),
        )
