"""MuSiQue pooled paragraphs. Infer links from title mentions without consulting labels."""

import argparse
import csv
import json
import random
import re
import subprocess
import tempfile
import time
from collections import defaultdict
from pathlib import Path

from qa_run import env_for
from tokenizers import Tokenizer

p = argparse.ArgumentParser()
for key in ("source", "exe", "tokenizer", "out"):
    p.add_argument(key, type=Path)
p.add_argument("--per-hop", type=int, default=40)
a = p.parse_args()
tok = Tokenizer.from_file(str(a.tokenizer))
pool = defaultdict(list)
for line in a.source.read_text(encoding="utf8").splitlines():
    q = json.loads(line)
    if q["answerable"]:
        pool[len(q["question_decomposition"])].append(q)
rng = random.Random(42)
questions = [q for n in [2, 3, 4] for q in rng.sample(pool[n], a.per_hop)]


def key(p):
    return p["title"].strip(), p["paragraph_text"].strip()


pages = sorted({key(row) for q in questions for row in q["paragraphs"]})
ids = {k: f"p{i:05}.md" for i, k in enumerate(pages)}
titles = defaultdict(list)
for (title, body), page in ids.items():
    if len(title) >= 5:
        titles[title.lower()].append(page)
words = defaultdict(list)
for t in titles:
    words[t.split()[0]].append(t)


def links(title, body):
    text = body.lower()
    candidates = {
        t for w in re.findall(r"[\w'-]+", text) for t in words[w] if t != title.lower()
    }
    refs = []
    for t in candidates:
        match = re.search(r"(?<!\w)" + re.escape(t) + r"(?!\w)", text)
        if match:
            refs.extend((match.start(), page) for page in titles[t])
    return " ".join(f"[ref]({page})" for _, page in sorted(refs)[:8])


with (
    tempfile.TemporaryDirectory(dir="target") as tmp,
    a.out.open("w", encoding="utf8", newline="") as f,
):
    root = Path(tmp).resolve()
    wiki = root / "wiki"
    wiki.mkdir()
    edges = 0
    for (title, body), page in ids.items():
        meta = json.dumps(
            {"type": "Reference", "title": title, "description": body[:160]},
            ensure_ascii=False,
        )
        related = links(title, body)
        edges += related.count("[ref]")
        (wiki / page).write_bytes(
            f"---\n{meta}\n---\n# {title}\n\n{body}\n\n{related}\n".encode()
        )
    print(len(ids), edges, flush=True)
    w = csv.writer(f, lineterminator="\n")
    w.writerow(
        [
            "case",
            "depth",
            "hops",
            "required",
            "found",
            "sent",
            "tokens",
            "ms",
            "results",
        ]
    )
    for depth in (0, 1, 2):
        cmd = [
            a.exe.resolve(),
            "context",
            "-",
            "--stream",
            "--via",
            "search",
            "--mode",
            "bm25",
            "--decision",
            "off",
            "--scope",
            "project",
            "--evidence",
            "all",
            "--budget",
            "65536",
            "--limit",
            "5",
        ]
        if depth:
            cmd += ["--follow-links", str(depth)]
        proc = subprocess.Popen(
            cmd,
            cwd=root,
            env=env_for(root),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )

        def read(query, proc=proc):
            proc.stdin.write((json.dumps(query) + "\n").encode())
            proc.stdin.flush()
            return proc.stdout.readline().decode().strip()

        read("warmup")
        for i, q in enumerate(questions):
            gold = {ids[key(row)] for row in q["paragraphs"] if row["is_supporting"]}
            start = time.perf_counter()
            raw = read(q["question"])
            ms = round((time.perf_counter() - start) * 1000, 3)
            data = json.loads(raw)
            assert data["kind"] == "evidence" and "next" not in data
            got = [k.split(":")[1] for k, v in data["rows"] if v is not None]
            tokens = len(tok.encode(raw, add_special_tokens=False).ids)
            w.writerow(
                [
                    i,
                    depth,
                    len(q["question_decomposition"]),
                    len(gold),
                    len(gold.intersection(got)),
                    len(got),
                    tokens,
                    ms,
                    " ".join(got),
                ]
            )
            f.flush()
        proc.stdin.close()
        assert proc.wait() == 0
        print(depth, "done", flush=True)
