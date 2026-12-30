"""Measure returned JSON at each disclosure level on an immutable MIRACL fixture."""

import argparse
import csv
import json
import os
import subprocess
import time
from pathlib import Path

from tokenizers import Tokenizer

p = argparse.ArgumentParser(description=__doc__)
for key in ("exe", "wiki", "topics", "tokenizer", "out"):
    p.add_argument(key, type=Path)
a = p.parse_args()
a.out.mkdir(parents=True, exist_ok=True)
tok = Tokenizer.from_file(str(a.tokenizer))
tok.no_padding()
tok.no_truncation()
questions = dict(
    line.split("\t", 1) for line in a.topics.read_text(encoding="utf8").splitlines()
)
env = dict(
    os.environ,
    OKCTX_CONFIG=str(a.out.resolve() / "cfg"),
    OKCTX_CACHE=str(a.out.resolve() / "cache"),
    OKCTX_GLOBAL=str(a.out.resolve() / "none"),
    OKCTX_PROJECT=str(a.wiki.resolve(strict=True)),
)
base = [
    str(a.exe.resolve(strict=True)),
    "context",
    "-",
    "--stream",
    "--stable-index",
    "--scope",
    "project",
    "--budget",
    "65536",
    "--decision",
    "off",
    "--limit",
    "3",
]
arms = {
    "titles": [],
    "summary": ["--summary"],
    "first": ["--evidence", "first"],
    "all": ["--evidence", "all"],
    "open": ["--full"],
}


def call(proc, query):
    line = (json.dumps(query) + "\n").encode()
    start = time.perf_counter()
    proc.stdin.write(line)
    proc.stdin.flush()
    raw = proc.stdout.readline()
    ms = 1000 * (time.perf_counter() - start)
    data = json.loads(raw)
    return (
        data,
        round(ms, 3),
        len(tok.encode(raw.decode(), add_special_tokens=False).ids),
    )


procs = {}
try:
    for name, flags in arms.items():
        mode = [] if name == "open" else ["--mode", "bm25"]
        procs[name] = subprocess.Popen(
            base + mode + flags, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        data, _, _ = call(
            procs[name], key if name == "open" else next(iter(questions.values()))
        )
        if name == "titles":
            key = data["rows"][0][0]
    with (a.out / "levels.csv").open("x", newline="", encoding="utf8") as f:
        w = csv.writer(f)
        w.writerow(["case", "arm", "ms", "json_tokens", "ids"])
        names = list(arms)[:-1]
        for i, (case, q) in enumerate(questions.items()):
            order = names[i % len(names) :] + names[: i % len(names)]
            results = {k: call(procs[k], q) for k in order}
            ids = [row[0] for row in results["titles"][0]["rows"]]
            opened, ms, tokens = call(procs["open"], ids[0])
            assert opened["text"] == results["first"][0]["rows"][0][1]
            for k, (response, elapsed, count) in results.items():
                got = [row[0] for row in response["rows"] if row[1] is not None]
                assert got == (ids[:1] if k == "first" else ids)
                w.writerow([case, k, elapsed, count, " ".join(got)])
            _, elapsed, count = results["titles"]
            w.writerow(
                [case, "titles_open", round(elapsed + ms, 3), count + tokens, ids[0]]
            )
            f.flush()
finally:
    for proc in procs.values():
        proc.stdin.close()
    codes = [proc.wait() for proc in procs.values()]
    if any(codes):
        raise RuntimeError(codes)
