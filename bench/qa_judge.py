"""Opt-in live Jev sufficiency trial on public KorQuAD fixtures only."""

import argparse
import csv
import json
import re
import subprocess
import time
from pathlib import Path

from qa_run import env_for

p = argparse.ArgumentParser()
p.add_argument("root", type=Path)
p.add_argument("exe", type=Path)
p.add_argument("out", type=Path)
p.add_argument("--n", type=int, default=140)
p.add_argument("--send-public-passages", required=True, action="store_true")
a = p.parse_args()
root = a.root.resolve()
qs = json.loads((root / "questions.json").read_text(encoding="utf8"))
with a.out.open("w", encoding="utf8", newline="") as f:
    w = csv.writer(f, lineterminator="\n")
    w.writerow(
        ["case", "mode", "rank", "ms", "results", "verdict", "judge_ms", "confidence"]
    )
    for i, q in enumerate(qs[: a.n]):
        cmd = [
            a.exe.resolve(),
            "context",
            q["query"],
            "--mode",
            "bm25",
            "--decision",
            "off",
            "--evidence",
            "jev",
            "--explain",
            "--scope",
            "project",
            "--budget",
            "65536",
            "--limit",
            "3",
        ]
        start = time.perf_counter()
        run = subprocess.run(
            cmd, cwd=root, env=env_for(root), capture_output=True, check=True
        )
        ms = round((time.perf_counter() - start) * 1000, 3)
        log = run.stderr.decode("utf8")
        result = json.loads(run.stdout)
        ids = [key.split(":")[1] for key, body in result["rows"] if body is not None]
        match = re.search(r"jev sufficient=(\w+) confidence=([\d.]+) ms=(\d+)", log)
        assert "fallback" not in log or not match
        label, prob, t = (
            match.groups()
            if match
            else ("fallback" if "fallback" in log else "skip", "", "")
        )
        gold = q["gold"].split(":")[1]
        w.writerow(
            [
                i,
                "bm25_jev",
                ids.index(gold) + 1 if gold in ids else 0,
                ms,
                " ".join(ids),
                label,
                t,
                prob,
            ]
        )
        f.flush()
        if i % 25 == 0:
            print(i, label, flush=True)
