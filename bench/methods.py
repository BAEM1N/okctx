"""Compare retrieval and disclosure policies on the same bilingual one-passage notes."""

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

from tokenizers import Tokenizer

parser = argparse.ArgumentParser()
parser.add_argument("binary", type=Path)
parser.add_argument("tokenizer", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()
exe = args.binary.resolve()
tok = Tokenizer.from_file(str(args.tokenizer))
tok.no_padding()
tok.no_truncation()
bench = Path(__file__).parent
cases = [
    line.split("|")
    for name in ("cases.txt", "cases.en.txt")
    for line in (bench / name).read_text(encoding="utf8").splitlines()
]
rng = random.Random(42)
records = []
with tempfile.TemporaryDirectory(dir=exe.parent) as tmp:
    root = Path(tmp).resolve()
    wiki = root / "wiki"
    wiki.mkdir()
    env = dict(
        os.environ,
        OKCTX_PROJECT=str(wiki),
        OKCTX_GLOBAL=str(root / "none"),
        OKCTX_CONFIG=str(root / "config"),
        OKCTX_CACHE=str(root / "cache"),
    )
    passages = {}
    for i, (title, desc, _, _) in enumerate(cases):
        name = f"doc{i:02d}.md"
        meta = {"type": "Topic", "title": title, "description": desc}
        body = f"# {title}\n\n{desc}\n"
        (wiki / name).write_text(
            "---\n" + json.dumps(meta, ensure_ascii=False) + "\n---\n" + body,
            encoding="utf8",
        )
        passages["project:" + name] = body

    def run(q, mode):
        cmd = [
            exe,
            "search",
            q,
            "--mode",
            mode,
            "--decision",
            "off",
            "--scope",
            "project",
            "--limit",
            "3",
            "--compact",
            "--cached",
            "--explain",
        ]
        if mode != "bm25":
            cmd.extend(["--model", "gemma", "--exact"])
        t = time.perf_counter()
        p = subprocess.run(cmd, cwd=root, env=env, capture_output=True, check=True)
        ms = round(1000 * (time.perf_counter() - t), 2)
        return json.loads(p.stdout), ms, p.stderr

    for group, col in (("question", 2), ("short", 3)):
        for i, case in enumerate(cases):
            q = case[col]
            run(q, "semantic")
            modes = ["semantic", "bm25", "hybrid"]
            rng.shuffle(modes)
            for mode in modes:
                rows, ms, log = run(q, mode)
                if mode != "bm25":
                    assert b"encoded=0" in log and b"vector exact=40" in log
                ids = [key for key, _ in rows]
                gold = f"project:doc{i:02d}.md"
                for policy in (
                    ["three", "progressive"] if mode == "hybrid" else ["three"]
                ):
                    opened = ids if policy == "three" else ids[:1]
                    payload = [passages[key] for key in opened]
                    if policy == "progressive":
                        payload.insert(0, rows)
                    text = json.dumps(
                        payload, ensure_ascii=False, separators=(",", ":")
                    )
                    tokens = len(tok.encode(text, add_special_tokens=False).ids)
                    records.append(
                        [
                            group,
                            i,
                            mode,
                            policy,
                            int(gold in ids[:1]),
                            int(gold in ids),
                            int(gold in opened),
                            tokens,
                            ms,
                        ]
                    )
with args.output.open("w", encoding="utf8", newline="") as f:
    writer = csv.writer(f, lineterminator="\n")
    writer.writerow(
        [
            "group",
            "id",
            "mode",
            "policy",
            "hit1",
            "hit3",
            "delivered",
            "tokens",
            "search_ms",
        ]
    )
    writer.writerows(records)
for mode, policy in sorted({tuple(r[2:4]) for r in records}):
    rows = [r for r in records if r[2:4] == [mode, policy]]
    print(
        mode,
        policy,
        len(rows),
        *[sum(r[i] for r in rows) for i in (4, 5, 6)],
        *[statistics.median(r[i] for r in rows) for i in (7, 8)],
    )
