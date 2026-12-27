"""Closed-corpus retrieval. Save IDs and timings only. See QA.md."""

import argparse
import csv
import json
import os
import re
import sqlite3
import subprocess
import tempfile
import time
from pathlib import Path


def parse():
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--exe", type=Path)
    p.add_argument(
        "--modes", nargs="+", default=["bm25", "semantic", "hybrid", "rrf", "adaptive"]
    )
    p.add_argument("--n", type=int, default=140)
    return p.parse_args()


def corpus(root):
    return {
        p.name: json.loads(p.read_text(encoding="utf8").splitlines()[1])
        for p in sorted((root / "wiki").glob("*.md"))
    }


def env_for(root):
    return dict(
        os.environ,
        OKCTX_CONFIG=str(root / "cfg"),
        OKCTX_PROJECT=str(root / "wiki"),
        OKCTX_GLOBAL=str(root / "none"),
        OKCTX_CACHE=str(root / "cache"),
    )


def external(root):
    from kiwipiepy import Kiwi
    from rank_bm25 import BM25Okapi

    kiwi = Kiwi(num_workers=1)

    def ko(s):
        return [
            t.form.lower()
            for t in kiwi.tokenize(s)
            if t.tag.startswith(("N", "V", "SL", "SN", "XR"))
        ]

    def ws(s):
        return re.findall(r"\w+", s.lower())

    docs = corpus(root)
    ids = list(docs)
    texts = [v["title"] + " " + v["description"] for v in docs.values()]

    def bm(fn):
        index = BM25Okapi([fn(t) for t in texts])

        def find(q):
            scores = index.get_scores(fn(q))
            return [
                ids[i] for i in (-scores).argsort(kind="stable")[:8] if scores[i] > 0
            ]

        return find

    sql = sqlite3.connect(":memory:")
    sql.execute(
        "create virtual table pages using fts5(id UNINDEXED,body,tokenize='trigram')"
    )
    sql.executemany("insert into pages values(?,?)", zip(ids, texts))

    def fts(q):
        parts = list(
            dict.fromkeys(
                '"' + w[i : i + 3] + '"' for w in ws(q) for i in range(len(w) - 2)
            )
        )
        if not parts:
            return []
        return [
            r[0]
            for r in sql.execute(
                "select id from pages where pages match ? order by rank,id limit 8",
                (" OR ".join(parts),),
            )
        ]

    return {"bm25_ws": bm(ws), "bm25_kiwi": bm(ko), "fts5_tri": fts}


def trial_cache(root, temp):
    # Snapshot the fixture, then evict query slots only from our private copy.
    db = root / "cache" / "search.sqlite3"
    if db.exists():
        src = sqlite3.connect(db)
        dest = sqlite3.connect(Path(temp) / db.name)
        try:
            src.backup(dest)
            if dest.execute(
                "select 1 from sqlite_master where name='vectors_v1'"
            ).fetchone():
                dest.execute("delete from vectors_v1 where slot like 'q-%'")
                dest.commit()
        finally:
            src.close()
            dest.close()


def main():
    a = parse()
    root = a.root.resolve()
    questions = json.loads((root / "questions.json").read_text(encoding="utf8"))[: a.n]
    modes = a.modes if a.exe else external(root)
    env = env_for(root)
    with a.out.open("w", encoding="utf8", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["case", "mode", "rank", "ms", "results"])
        for mode in modes:
            if a.exe:
                tmp = tempfile.TemporaryDirectory(dir=root)
                trial_cache(root, tmp.name)
                env["OKCTX_CACHE"] = tmp.name
                base_mode = {
                    "rrf": "hybrid",
                    "exact": "semantic",
                    "adaptive_auto": "adaptive",
                }.get(mode, mode)
                evidence = mode == "adaptive_auto"
                cmd = [
                    str(a.exe.resolve()),
                    "context",
                    "-",
                    "--stream",
                    "--mode",
                    base_mode,
                    "--limit",
                    "3" if evidence else "8",
                    "--scope",
                    "project",
                    "--budget",
                    "65536" if evidence else "8192",
                    "--decision",
                    "off",
                    "--explain",
                ]
                if mode == "rrf":
                    cmd.append("--rrf")
                if mode == "exact":
                    cmd.append("--exact")
                if evidence:
                    cmd += ["--evidence", "auto"]
                log = a.out.with_suffix("." + mode + ".log")
                with log.open("wb") as err:
                    proc = subprocess.Popen(
                        cmd,
                        cwd=root,
                        env=env,
                        stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE,
                        stderr=err,
                    )

                def find(q, proc=proc, evidence=evidence):
                    proc.stdin.write(
                        (json.dumps(q, ensure_ascii=False) + "\n").encode()
                    )
                    proc.stdin.flush()
                    row = json.loads(proc.stdout.readline())
                    if evidence:
                        assert row["kind"] == "evidence"
                        return [
                            k.split(":", 1)[1] for k, v in row["rows"] if v is not None
                        ]
                    assert row["kind"] == "search" and "next" not in row, row.get(
                        "kind"
                    )
                    return [k.split(":", 1)[1] for k, t in row["rows"]]
            else:
                find = modes[mode]
            find("검색 준비")
            try:
                for i, q in enumerate(questions):
                    start = time.perf_counter()
                    hits = find(q["query"])
                    ms = (time.perf_counter() - start) * 1000
                    gold = q["gold"].split(":")[1]
                    w.writerow(
                        [
                            i,
                            mode,
                            hits.index(gold) + 1 if gold in hits else 0,
                            round(ms, 3),
                            " ".join(hits),
                        ]
                    )
                    f.flush()
            finally:
                if a.exe:
                    proc.stdin.close()
                    assert proc.wait() == 0
                    tmp.cleanup()
                    assert "Embedding unavailable" not in log.read_text(
                        encoding="utf8", errors="replace"
                    )
            print(mode, "done", flush=True)


if __name__ == "__main__":
    main()
