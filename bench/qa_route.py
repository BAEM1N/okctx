"""Opt-in Jev routing. Do not store queries or remote response text."""

import argparse
import csv
import json
import subprocess
import tempfile
from pathlib import Path

from qa_run import env_for

p = argparse.ArgumentParser()
for key in ("root", "exe", "out"):
    p.add_argument(key, type=Path)
p.add_argument("--live", action="store_true", required=True)
p.add_argument("--replay", type=Path)
a = p.parse_args()
qs = json.loads((a.root / "questions.json").read_text(encoding="utf8"))
with tempfile.TemporaryDirectory(dir="target") as tmp:
    env = env_for(Path(tmp).resolve())
    for output in (a.out, a.replay):
        if not output:
            continue
        with output.open("w", encoding="utf8", newline="") as f:
            w = csv.writer(f, lineterminator="\n")
            w.writerow(
                [
                    "case",
                    "mode",
                    "limit",
                    "ms",
                    "source",
                    "route",
                    "confidence",
                    "depth",
                    "depth_confidence",
                ]
            )
            for i, q in enumerate(qs):
                proc = subprocess.run(
                    [a.exe.resolve(), "decide", q["query"], "--decision", "jev"],
                    env=env,
                    cwd=tmp,
                    capture_output=True,
                    check=True,
                )
                plan = json.loads(proc.stdout)
                raw = plan.get("answer", {})
                w.writerow(
                    [
                        i,
                        plan["mode"],
                        plan["limit"],
                        plan["elapsed_ms"],
                        plan["source"],
                        raw.get("route", ""),
                        raw.get("probability", ""),
                        raw.get("depth", ""),
                        raw.get("depth_probability", ""),
                    ]
                )
                f.flush()
                if i % 50 == 0:
                    print(i, plan["source"], flush=True)
