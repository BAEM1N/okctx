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
p.add_argument(
    "--gated-live",
    action="store_true",
    help="Send public questions and first excerpts to Jev",
)
p.add_argument("--depth", type=int, choices=[0, 1, 2])
p.add_argument(
    "--cohort",
    type=int,
    choices=range(10),
    default=0,
    help="0 uses the original sample. Positive IDs select disjoint 120-question samples.",
)
p.add_argument("--link-seeds", type=int, choices=[1, 2, 3], default=1)
p.add_argument("--link-limit", type=int, choices=range(1,6))
a = p.parse_args()
if a.link_limit is not None and not a.depth:
    p.error("--link-limit needs --depth 1 or 2")
if a.cohort and a.per_hop != 40:
    p.error("Use 40 examples per hop for disjoint cohorts")
tok = Tokenizer.from_file(str(a.tokenizer))
pool = defaultdict(list)
for line in a.source.read_text(encoding="utf8").splitlines():
    q = json.loads(line)
    if q["answerable"]:
        pool[len(q["question_decomposition"])].append(q)
rng = random.Random(42)
seen = set()
for _ in range(a.cohort + 1):
    questions = [q for n in [2, 3, 4] for q in rng.sample(pool[n], a.per_hop)]
    seen.update(q["question"].strip().casefold() for q in questions)
    for n in [2, 3, 4]:
        pool[n] = [q for q in pool[n] if q["question"].strip().casefold() not in seen]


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
    for depth in [a.depth] if a.depth is not None else (0, 1, 2):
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
            "gated" if a.gated_live else "all",
            "--budget",
            "65536",
            "--limit",
            "5",
        ]
        if depth:
            cmd += ["--follow-links", str(depth)]
            if a.link_limit:
                cmd += ["--link-limit", str(a.link_limit)]
            if a.link_seeds != 1:
                cmd += ["--link-seeds", str(a.link_seeds)]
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
            if a.gated_live:
                time.sleep(1.1)
            start = time.perf_counter()
            raw = read(q["question"])
            ms = round((time.perf_counter() - start) * 1000, 3)
            data = json.loads(raw)
            assert data["kind"] == "evidence" and (a.gated_live or "next" not in data)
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
