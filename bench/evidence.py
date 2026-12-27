"""Measure actual CLI evidence responses. Requires an installed Gemma model."""

import argparse
import csv
import json
import os
import random
import re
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
            newline="\n",
        )
        passages["project:" + name] = body

    def run(q, mode, policy):
        cmd = [
            exe,
            "context",
            q,
            "--mode",
            mode,
            "--decision",
            "off",
            "--scope",
            "project",
            "--limit",
            "3",
            "--evidence",
            policy,
            "--budget",
            "4096",
            "--explain",
        ]
        start = time.perf_counter()
        p = subprocess.run(cmd, cwd=root, env=env, capture_output=True, check=True)
        ms = round((time.perf_counter() - start) * 1000, 2)
        out = json.loads(p.stdout)
        log = p.stderr.decode("utf8")
        ids = re.findall(r"^candidate=(.*)$", log, re.MULTILINE)
        assert out["kind"] == "evidence"
        assert all(passages[k] == body for k, body in out["rows"])
        sent = [k for k, _ in out["rows"]]
        assert sent == ids[: len(sent)]
        assert len(sent) == len(ids) or out["next"] == len(sent)
        return (
            ids,
            sent,
            len(tok.encode(p.stdout.decode("utf8"), add_special_tokens=False).ids),
            ms,
            log,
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
                "opened",
                "tokens",
                "ms",
                "route",
            ]
        )
        for group, col in (("question", 2), ("short", 3)):
            for i, case in enumerate(cases):
                q = case[col]
                run(q, "semantic", "all")
                pairs = [
                    ("semantic", "all"),
                    ("bm25", "all"),
                    ("hybrid", "all"),
                    ("adaptive", "first"),
                    ("adaptive", "auto"),
                    ("adaptive", "all"),
                ]
                rng.shuffle(pairs)
                gold = f"project:doc{i:02d}.md"
                for mode, policy in pairs:
                    ids, sent, tokens, ms, log = run(q, mode, policy)
                    routed = re.search(r"adaptive mode=(\w+)", log)
                    route = routed[1].lower() if routed else mode
                    if route != "bm25":
                        assert "gemma encoded=0" in log and "vector exact=40" in log, (
                            log
                        )
                    record = [
                        group,
                        i,
                        mode,
                        policy,
                        int(gold in ids[:1]),
                        int(gold in ids),
                        int(gold in sent),
                        len(sent),
                        tokens,
                        ms,
                        route,
                    ]
                    records.append(record)
                    writer.writerow(record)
                f.flush()
                if (i + 1) % 10 == 0:
                    print(group, i + 1, flush=True)
for mode, policy in sorted({tuple(r[2:4]) for r in records}):
    rows = [r for r in records if r[2:4] == [mode, policy]]
    print(
        mode,
        policy,
        len(rows),
        *[sum(r[i] for r in rows) for i in (4, 5, 6)],
        *[statistics.median(r[i] for r in rows) for i in (8, 9)],
    )
