"""Paired warm Qwen3 HNSW vs exact search on 512 MuSiQue titles."""

import argparse
import json
import os
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("dev", type=Path)
parser.add_argument("okctx", type=Path)
args = parser.parse_args()
exe = args.okctx.resolve()
titles = {}
questions = []
with args.dev.open(encoding="utf8") as dataset:
    for line in dataset:
        row = json.loads(line)
        questions.append(row["question"])
        for p in row["paragraphs"]:
            titles.setdefault(p["title"].strip(), p["paragraph_text"][:80])
        if len(titles) >= 512:
            break


def run(question, exact=False, mode="semantic", cached=True):
    cmd = [
        exe,
        "search",
        question,
        "--mode",
        mode,
        "--model",
        "qwen",
        "--limit",
        "8",
        "--scope",
        "project",
        "--explain",
        "--compact",
    ]
    if cached:
        cmd.append("--cached")
    if exact:
        cmd.append("--exact")
    start = time.perf_counter()
    p = subprocess.run(cmd, env=env, cwd=root, capture_output=True, check=False)
    ms = (time.perf_counter() - start) * 1000
    log = p.stderr.decode("utf8", "replace")
    if p.returncode or ("vector exact=" if exact else "vector candidates=") not in log:
        raise RuntimeError(log[:800])
    return [doc for doc, title in json.loads(p.stdout)], ms, log


with tempfile.TemporaryDirectory(dir=exe.parent) as folder:
    root = Path(folder)
    docs = root / "wiki"
    docs.mkdir()
    env = dict(
        os.environ,
        OKCTX_PROJECT=str(docs),
        OKCTX_GLOBAL=str(root / "none"),
        OKCTX_CACHE=str(root / "cache"),
        OKCTX_CONFIG=str(root / "config"),
    )
    for i, (title, description) in enumerate(list(titles.items())[:512]):
        meta = {"title": title, "description": description, "type": "Topic"}
        (docs / f"d{i:03}.md").write_text(
            "---\n" + json.dumps(meta, ensure_ascii=False) + "\n---\n# " + title + "\n",
            encoding="utf8",
        )
    times = {True: [], False: []}
    hits = 0
    for i, question in enumerate(questions[:16]):
        _, cold, log = run(question)
        if i == 0:
            print("build_ms", round(cold), log.splitlines()[:4], flush=True)
        results = {}
        for exact in (bool(i % 2), not bool(i % 2)):
            ids, ms, log = run(question, exact)
            assert len(ids) == 8 and "encoded=0" in log
            results[exact] = set(ids)
            times[exact].append(ms)
        hits += len(results[True] & results[False])
        print("case", i, "overlap", len(results[True] & results[False]), flush=True)
    print(
        "recall@8",
        hits,
        "/",
        8 * len(times[True]),
        "exact_ms",
        statistics.median(times[True]),
        "hnsw_ms",
        statistics.median(times[False]),
        flush=True,
    )
    (docs / "d000.md").write_text(
        "---\ntype: Topic\ntitle: Flight schedules\ndescription: Flight schedule by airport\n---\n# Flight schedules\n",
        encoding="utf8",
    )
    _, _, log = run("Flight schedules", mode="hybrid", cached=False)
    assert "added=1 removed=1" in log, log[:500]
    print("incremental hybrid", log.splitlines()[:6], flush=True)
