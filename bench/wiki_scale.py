"""MuSiQue-Ans dev: compare first-stage retrieval on two nested wikis."""

import argparse
import csv
import hashlib
import json
import os
import random
import re
import sqlite3
import subprocess
import tempfile
from pathlib import Path
from time import perf_counter

from tokenizers import Tokenizer

parser = argparse.ArgumentParser()
parser.add_argument("dev", type=Path)
parser.add_argument("okctx", type=Path)
parser.add_argument("tokenizer", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument(
    "--passages",
    action="store_true",
    help="Run the paragraph retrieval baseline instead",
)
parser.add_argument(
    "--workflow",
    action="store_true",
    help="Measure search through first read or direct passage retrieval",
)
parser.add_argument(
    "--compare", type=Path, help="Pre-change executable for a paired warm BM25 run"
)
args = parser.parse_args()
if args.compare:
    args.compare = args.compare.resolve()
    if args.workflow or args.passages:
        parser.error("choose one mode")
if args.workflow and args.passages:
    parser.error("choose one mode")
exe = args.okctx.resolve()
tok = Tokenizer.from_file(str(args.tokenizer))
tok.no_truncation()
tok.no_padding()


def count(text):
    return len(tok.encode(text, add_special_tokens=False).ids)


raw = args.dev.read_bytes()
print(
    "dev",
    hashlib.sha256(raw).hexdigest(),
    "tokenizer",
    hashlib.sha256(args.tokenizer.read_bytes()).hexdigest(),
)
data = list(map(json.loads, raw.splitlines()))
rng = random.Random(3)
sample = []
for hops in (2, 3, 4):
    pool = [i for i, row in enumerate(data) if row["id"].startswith(f"{hops}hop")]
    rng.shuffle(pool)
    sample.extend(pool[:100])

pages = {}
for row in data:
    for p in row["paragraphs"]:
        pages.setdefault(p["title"].strip(), {})[p["paragraph_text"]] = None
titles = sorted(pages)
small = {p["title"].strip() for i in sample for p in data[i]["paragraphs"]}
assert (len(sample), len(small), len(titles)) == (300, 3593, 17629)
stop = set(
    "a an and are as at be by did do does for from had has have how in is it of on or that the this to was were what when where which who whose with".split()  # noqa: SIM905
)


def compact(rows):
    return json.dumps(rows, ensure_ascii=False, separators=(",", ":")) + "\n"


def query_terms(q):
    terms = [w for w in re.findall("[a-z0-9]+", q.lower()) if w not in stop]
    assert terms
    return terms


def fts_query(terms):
    return "(" + " OR ".join('"' + w + '"' for w in terms) + ")"


def passages(subset):
    db = sqlite3.connect(":memory:")
    db.execute("CREATE VIRTUAL TABLE chunks USING fts5(title,body)")
    db.executemany(
        "INSERT INTO chunks VALUES(?,?)",
        ((t, p) for t in titles if t in subset for p in pages[t]),
    )
    db.commit()
    for i in sample:
        gold = {p["title"].strip() for p in data[i]["paragraphs"] if p["is_supporting"]}
        expr = fts_query(query_terms(data[i]["question"]))
        start = perf_counter()
        rows = db.execute(
            "SELECT title,body FROM chunks WHERE chunks MATCH ? ORDER BY rank,rowid LIMIT 8",
            (expr,),
        ).fetchall()
        out = compact(rows)
        ms = (perf_counter() - start) * 1000
        found = gold.intersection(t for t, p in rows)
        first = bool(rows and rows[0][0] in gold)
        writer.writerow(
            [
                len(subset),
                i,
                "passages",
                len(gold),
                len(found),
                int(first),
                count(out),
                round(ms, 2),
            ]
        )
    db.close()


def keep_warm(cache):
    # Fixed private fixture only. Support both legacy and SQLite metadata caches.
    for file in cache.parent.glob("v4-*.json"):
        os.utime(file, None)
    if cache.exists():
        from contextlib import closing

        with closing(sqlite3.connect(cache)) as conn:
            if conn.execute(
                "SELECT 1 FROM sqlite_master WHERE name='bundles_v2'"
            ).fetchone():
                conn.execute(
                    "UPDATE bundles_v2 SET checked=unixepoch() WHERE checked<unixepoch()-30"
                )
                conn.commit()


def workflow(root, subset, env, db, index, search, cache):
    """Fixed tool policies. Gold labels are used only after retrieval."""
    db.execute("CREATE VIRTUAL TABLE chunks USING fts5(title,body)")
    db.executemany(
        "INSERT INTO chunks VALUES(?,?)",
        ((t, p) for t in titles if t in subset for p in pages[t]),
    )
    db.commit()
    order = random.Random(42)
    for n, i in enumerate(sample):
        q = data[i]["question"]
        terms = query_terms(q)
        expr = fts_query(terms)
        gold = {
            (p["title"].strip(), p["paragraph_text"])
            for p in data[i]["paragraphs"]
            if p["is_supporting"]
        }
        methods = ["rg", "okctx", "fts", "chunks1", "chunks8"]
        order.shuffle(methods)
        for method in methods:
            if method == "okctx":
                keep_warm(cache)
            start = perf_counter()
            payload = []
            opened = ""
            if method.startswith("chunks"):
                pairs = db.execute(
                    "SELECT title,body FROM chunks WHERE chunks MATCH ? ORDER BY rank,rowid LIMIT ?",
                    (expr, int(method[-1])),
                ).fetchall()
                payload.append(compact(pairs))
            else:
                if method == "okctx":
                    payload.append(search(q, "--cached"))
                    ranked = json.loads(payload[0])
                elif method == "rg":
                    cp = subprocess.run(
                        [
                            "rg",
                            "--no-config",
                            "-i",
                            "-w",
                            "-m",
                            "8",
                            "--",
                            "|".join(terms),
                            index,
                        ],
                        capture_output=True,
                        check=False,
                    )
                    if cp.returncode not in (0, 1):
                        raise RuntimeError(cp.stderr)
                    payload.append(cp.stdout.decode("utf8"))
                    ranked = [
                        line.split("\t", 1) for line in payload[0].split("\n") if line
                    ]
                else:
                    rows = db.execute(
                        "SELECT rowid,title FROM docs WHERE docs MATCH ? ORDER BY rank,rowid LIMIT 8",
                        (expr,),
                    ).fetchall()
                    payload.append(
                        compact([(f"project:p{j:05}.md", title) for j, title in rows])
                    )
                    ranked = json.loads(payload[0])
                if ranked:
                    key, opened = ranked[0]
                    payload.append(
                        subprocess.check_output(
                            [exe, "read", key], cwd=root, env=env
                        ).decode("utf8")
                    )
            ms = (perf_counter() - start) * 1000
            if method.startswith("chunks"):
                found = len(gold.intersection(pairs))
                opened = pairs[0][0] if pairs else ""
            else:
                found = (
                    sum(t == opened and p in payload[-1] for t, p in gold)
                    if opened
                    else 0
                )
            writer.writerow(
                [
                    len(subset),
                    i,
                    method,
                    len(gold),
                    found,
                    titles.index(opened) if opened else "",
                    len(payload),
                    sum(map(count, payload)),
                    round(ms, 2),
                ]
            )
        if n % 50 == 0:
            print("workflow", len(subset), n, flush=True)
            f.flush()


def run(root, subset):
    wiki = root / "wiki"
    wiki.mkdir()
    env = dict(
        os.environ,
        OKCTX_PROJECT=str(wiki),
        OKCTX_GLOBAL=str(root / "none"),
        OKCTX_CONFIG=str(root / "cfg"),
        OKCTX_CACHE=str(root / "cache"),
    )
    db = sqlite3.connect(":memory:")
    db.execute("CREATE VIRTUAL TABLE docs USING fts5(title,body)")
    catalog = []
    names = {}
    costs = {}
    for i, title in enumerate(titles):
        if title not in subset:
            continue
        name = f"p{i:05}.md"
        key = "project:" + name
        names[key] = title
        paras = list(pages[title])
        meta = {"type": "Topic", "title": title, "description": paras[0][:240]}
        text = (
            "---\n"
            + json.dumps(meta, ensure_ascii=False)
            + "\n---\n# "
            + title
            + "\n\n"
            + "\n\n".join(paras)
            + "\n"
        )
        (wiki / name).write_text(text, encoding="utf8", newline="\n")
        costs[key] = count(text)
        catalog.append(f"{key}\t{title}\n")
        db.execute(
            "INSERT INTO docs(rowid,title,body) VALUES(?,?,?)",
            (i, title, "\n\n".join(paras)),
        )
    db.commit()
    listing = "".join(catalog)
    index = root / "titles.tsv"
    index.write_text(listing, encoding="utf8", newline="\n")
    print("pages", len(subset), "catalog tokens", sum(map(count, catalog)), flush=True)

    def search(q, flag, binary=exe):
        cp = subprocess.run(
            [
                binary,
                "search",
                "--scope",
                "project",
                "--mode",
                "bm25",
                "--decision",
                "off",
                "--compact",
                "--limit",
                "8",
                flag,
                "--",
                q,
            ],
            cwd=root,
            env=env,
            capture_output=True,
            check=True,
        )
        if cp.stderr:
            raise RuntimeError(cp.stderr[:400])
        return cp.stdout.decode("utf8")

    start = perf_counter()
    search("example", "--refresh")
    cache = root / "cache" / "search.sqlite3"
    print("index seconds", round(perf_counter() - start, 2), flush=True)
    if args.compare:
        search("example", "--refresh", args.compare)
    from contextlib import closing

    legacy = list(cache.parent.glob("v4-*.json"))
    if legacy:
        assert len(json.loads(legacy[0].read_bytes())) == len(subset)
    if cache.exists():
        with closing(sqlite3.connect(cache)) as conn:
            if conn.execute(
                "SELECT 1 FROM sqlite_master WHERE name='docs_v2'"
            ).fetchone():
                assert conn.execute(
                    "SELECT count(*) FROM docs_v2 WHERE meta IS NOT NULL"
                ).fetchone()[0] == len(subset)
    if args.compare:
        order = random.Random(42)
        print(
            "postings bytes",
            sum(p.stat().st_size for p in cache.parent.glob("search.sqlite3*")),
            flush=True,
        )
        for i in sample:
            q = data[i]["question"]
            gold = {
                p["title"].strip() for p in data[i]["paragraphs"] if p["is_supporting"]
            }
            runs = [("old", args.compare), ("new", exe)]
            order.shuffle(runs)
            results = {}
            for label, binary in runs:
                keep_warm(cache)
                start = perf_counter()
                out = search(q, "--cached", binary)
                elapsed = round((perf_counter() - start) * 1000, 2)
                rows = json.loads(out)
                results[label] = rows
                writer.writerow(
                    [
                        len(subset),
                        i,
                        label,
                        elapsed,
                        count(out),
                        int(any(t in gold for k, t in rows[:1])),
                        len(gold.intersection(t for k, t in rows)),
                    ]
                )
            if results["old"] != results["new"]:
                print("rank change", len(subset), i, flush=True)
        db.close()
        return
    if args.workflow:
        workflow(root, subset, env, db, index, search, cache)
        db.close()
        return
    for n, i in enumerate(sample):
        q = data[i]["question"]
        gold = {p["title"].strip() for p in data[i]["paragraphs"] if p["is_supporting"]}
        terms = query_terms(q)
        # Fixed corpus: keep the disposable index within --cached's 60s TTL.
        keep_warm(cache)
        start = perf_counter()
        out = search(q, "--cached")
        elapsed = (perf_counter() - start) * 1000
        ranked = json.loads(out)

        def record(method, keys, tokens, ms, gold=gold, i=i):
            hits = [names[key] in gold for key in keys]
            writer.writerow(
                [
                    len(subset),
                    i,
                    method,
                    len(gold),
                    sum(hits),
                    int(any(hits[:1])),
                    tokens,
                    round(ms, 2) if ms != "" else "",
                ]
            )

        keys = [key for key, title in ranked]
        assert all(names[key] == title for key, title in ranked)
        budget = count(out)
        record("okctx", keys, budget, elapsed)
        record("okctx+first", keys[:1], budget + sum(costs[k] for k in keys[:1]), "")
        record("okctx+all", keys, budget + sum(costs[k] for k in keys), "")
        start = perf_counter()
        cp = subprocess.run(
            ["rg", "--no-config", "-i", "-w", "-m", "8", "--", "|".join(terms), index],
            check=False,
            capture_output=True,
        )
        if cp.returncode not in (0, 1):
            raise RuntimeError(cp.stderr)
        out = cp.stdout.decode("utf8")
        elapsed = (perf_counter() - start) * 1000
        record(
            "rg",
            [line.split("\t")[0] for line in out.split("\n") if line],
            count(out),
            elapsed,
        )
        for label, prefix in [("titles", "title : "), ("fulltext", "")]:
            expr = prefix + fts_query(terms)
            start = perf_counter()
            rows = db.execute(
                "SELECT rowid,title FROM docs WHERE docs MATCH ? ORDER BY rank,rowid LIMIT 8",
                (expr,),
            ).fetchall()
            ranked = [(f"project:p{j:05}.md", title) for j, title in rows]
            out = compact(ranked)
            elapsed = (perf_counter() - start) * 1000
            record(label, [k for k, t in ranked], count(out), elapsed)
        if n % 50 == 0:
            print(len(subset), n, flush=True)
            f.flush()
    db.close()


with args.output.open("w", encoding="utf8", newline="") as f:
    writer = csv.writer(f, lineterminator="\n")
    if args.compare:
        writer.writerow(
            ["pages", "question", "version", "ms", "tokens", "first", "found"]
        )
    elif args.workflow:
        writer.writerow(
            [
                "pages",
                "question",
                "method",
                "gold",
                "found",
                "page",
                "calls",
                "tokens",
                "ms",
            ]
        )
    else:
        writer.writerow(
            ["pages", "question", "method", "gold", "found", "first", "tokens", "ms"]
        )
    for subset in (small, set(titles)):
        if args.passages:
            passages(subset)
        else:
            with tempfile.TemporaryDirectory(dir=exe.parent) as tmp:
                run(Path(tmp), subset)
