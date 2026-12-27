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
args = parser.parse_args()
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

    def search(q, flag):
        cp = subprocess.run(
            [
                exe,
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
    (cache,) = (root / "cache").glob("v4-*.json")
    assert len(json.loads(cache.read_bytes())) == len(subset)
    print("index seconds", round(perf_counter() - start, 2), flush=True)
    for n, i in enumerate(sample):
        q = data[i]["question"]
        gold = {p["title"].strip() for p in data[i]["paragraphs"] if p["is_supporting"]}
        terms = query_terms(q)
        # Fixed corpus: keep the disposable index within --cached's 60s TTL.
        os.utime(cache, None)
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
    writer.writerow(
        ["pages", "question", "method", "gold", "found", "first", "tokens", "ms"]
    )
    for subset in (small, set(titles)):
        if args.passages:
            passages(subset)
        else:
            with tempfile.TemporaryDirectory(dir=exe.parent) as tmp:
                run(Path(tmp), subset)
