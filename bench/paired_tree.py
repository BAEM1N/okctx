"""Compare one level of the same catalog. Use a scratch copy of an existing SQLite cache, with an immutable wiki root."""

import argparse
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import time
from statistics import median

from paired_candidates import env_for, stop
from paired_embeddings import high_water
from paired_summary import quantile, write


def page(raw):
    result = json.loads(raw)
    if result.get("kind") != "tree" or not isinstance(result.get("rows"), list):
        raise ValueError("Expected a tree page")
    return result


def stream(exe, env, flags, q, rounds, check):
    cmd = [exe, "context", "-", "--stream", "--stable-index", *flags]
    data = []
    with subprocess.Popen(
        cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env
    ) as p:
        try:
            for i in range(rounds + 1):
                for label, key in q.items():
                    wire = (json.dumps(key, ensure_ascii=False) + "\n").encode()
                    tick = time.perf_counter_ns()
                    p.stdin.write(wire)
                    p.stdin.flush()
                    raw = p.stdout.readline()
                    ms = round((time.perf_counter_ns() - tick) / 1e6, 4)
                    result = page(raw)
                    if raw != check[label]:
                        raise ValueError(f"Tree page changed: {key}")
                    data.append(
                        dict(
                            topic=label,
                            repeat=i,
                            ms=ms,
                            byte_count=len(raw),
                            entries=len(result["rows"]),
                            next=result.get("next", ""),
                            digest=hashlib.sha256(raw).hexdigest(),
                            peak_rss_kib=high_water(p.pid),
                        )
                    )
        finally:
            stop(p)
    return data


def run(a):
    env = env_for(a.workspace, a.wiki, False)
    flags = ["--scope", "project", "--budget", "512", "--limit", "8", "--via", "tree"]

    def single(key):
        raw = subprocess.check_output([a.after, "context", key, *flags], env=env)
        page(raw)
        return raw

    check = {"root": single("project:")}
    root = page(check["root"])
    key = next((k for k, _ in root["rows"] if k.endswith("/")), None)
    if not key:
        raise ValueError("Use a wiki with folders and at least one visible folder")
    q = {"root": "project:", "child": key, "absent": "project:okctx-empty-5c1198/"}
    for label in ("child", "absent"):
        check[label] = single(q[label])
    if not page(check["child"])["rows"] or page(check["absent"])["rows"]:
        raise ValueError("Missing child or conflicting negative control")
    with sqlite3.connect(
        (a.workspace / "cache/search.sqlite3").resolve().as_uri() + "?mode=ro", uri=True
    ) as db:
        inputs = db.execute(
            "SELECT count(*) FROM docs_v2 d JOIN bundles_v2 b ON d.bundle=b.id WHERE b.root=? AND d.meta IS NOT NULL",
            (bytes(a.wiki.resolve()),),
        ).fetchone()[0]
    if inputs < 1:
        raise ValueError("Missing catalog")
    rows = []
    # Separate processes prevent two large materialized trees coexisting.
    # Precheck a zero-result folder outside each timed stream. The first
    # page inside the stream is retained, excluded from warm statistics.
    for trial in range(1, a.orders + 1):
        arms = [("before", a.before), ("after", a.after)]
        if trial % 2 == 0:
            arms.reverse()
        for pos, (arm, exe) in enumerate(arms, 1):
            if single(q["absent"]) != check["absent"]:
                raise ValueError("Index changed")
            readings = stream(exe, env, flags, q, a.rounds, check)
            rows.extend(
                dict(documents=inputs, trial=trial, arm=arm, position=pos, **r)
                for r in readings
            )
            print(
                inputs,
                trial,
                arm,
                readings[0]["ms"],
                readings[-1]["peak_rss_kib"],
                flush=True,
            )
    write(a.out / "tree.csv", rows)
    write(a.out / "tree-summary.csv", summarize(rows))


def summarize(rows):
    result = []
    for n in sorted({int(r["documents"]) for r in rows}):
        for topic in ("root", "child", "absent"):
            for arm in ("before", "after"):
                g = [
                    r
                    for r in rows
                    if r["topic"] == topic
                    and int(r["documents"]) == n
                    and r["arm"] == arm
                ]
                vals = [float(r["ms"]) for r in g if int(r["repeat"])]
                peaks = [int(r["peak_rss_kib"]) for r in g if r["peak_rss_kib"]]
                result.append(
                    dict(
                        documents=n,
                        topic=topic,
                        arm=arm,
                        n=len(vals),
                        byte_count=g[0]["byte_count"],
                        entries=g[0]["entries"],
                        first_ms=round(
                            median(float(r["ms"]) for r in g if int(r["repeat"]) == 0),
                            4,
                        ),
                        p50_ms=round(median(vals), 4),
                        p95_ms=round(quantile(vals), 4),
                        max_peak_kib=max(peaks, default=""),
                    )
                )
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "wiki", "workspace", "out"):
        p.add_argument(name, type=lambda s: Path(s).resolve())
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--orders", type=int, default=2)
    a = p.parse_args()
    if (
        a.rounds < 1
        or a.orders < 2
        or a.orders % 2
        or not (a.workspace / "cache/search.sqlite3").is_file()
    ):
        p.error(
            "Use a scratch cache, at least one round and a positive, even number of orders."
        )
    a.out.mkdir(parents=True, exist_ok=False)
    run(a)


if __name__ == "__main__":
    main()
