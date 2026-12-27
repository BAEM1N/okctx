"""Measure unique semantic queries with document vectors precomputed."""

import argparse
import csv
import json
import re
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

from qa_run import env_for

p = argparse.ArgumentParser()
for key in ("root", "old", "new", "out"):
    p.add_argument(key, type=Path)
p.add_argument("--n", type=int, default=10)
a = p.parse_args()
queries = json.loads((a.root / "questions.json").read_text(encoding="utf8"))[: a.n]
answers = {}
with a.out.open("w", encoding="utf8", newline="") as f:
    w = csv.writer(f, lineterminator="\n")
    w.writerow(["mode", "case", "ms", "load_ms", "session_reused"])
    for mode, binary in [("old", a.old), ("new", a.new), ("stream", a.new)]:
        with tempfile.TemporaryDirectory(dir="target") as folder:
            root = Path(folder).resolve()
            (root / "wiki").mkdir()
            for name in ("search.md", "release.md"):
                shutil.copy(Path("okf") / name, root / "wiki")
            env = env_for(root)
            subprocess.run(
                [binary.resolve(), "config", "--model", "gemma", "--threads", "4"],
                env=env,
                cwd=root,
                check=True,
                capture_output=True,
            )

            def cmd(q, binary=binary):
                return [
                    str(binary.resolve()),
                    "context",
                    q,
                    "--mode",
                    "semantic",
                    "--decision",
                    "off",
                    "--scope",
                    "project",
                    "--explain",
                ]

            run = subprocess.run(
                cmd("warmup"), env=env, cwd=root, capture_output=True, check=True
            )
            assert b"encoded=" in run.stderr, run.stderr
            timings = []
            log = root / "err"
            with log.open("wb") as err:
                for i, case in enumerate(queries):
                    q = case["query"]
                    start = time.perf_counter()
                    if mode == "stream":
                        if i == 0:
                            proc = subprocess.Popen(
                                [*cmd("-"), "--stream"],
                                cwd=root,
                                env=env,
                                stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE,
                                stderr=err,
                            )
                        proc.stdin.write(
                            (json.dumps(q, ensure_ascii=False) + "\n").encode()
                        )
                        proc.stdin.flush()
                        data = proc.stdout.readline()
                    else:
                        data = subprocess.run(
                            cmd(q),
                            env=env,
                            cwd=root,
                            stderr=err,
                            stdout=subprocess.PIPE,
                            check=True,
                        ).stdout
                    timings.append(round((time.perf_counter() - start) * 1000, 3))
                    rows = json.loads(data)["rows"]
                    assert rows and answers.setdefault(i, rows) == rows
                if mode == "stream":
                    proc.stdin.close()
                    assert proc.wait() == 0
            raw = log.read_text(encoding="utf8")
            assert raw.count("encoded=1 ") == len(queries), raw[:500]
            assert raw.count("session=reused") == (
                len(queries) - 1 if mode == "stream" else 0
            )
            loads = re.findall(r"load_ms=(\d+)", raw)
            for i, t in enumerate(timings):
                w.writerow(
                    [
                        mode,
                        i,
                        t,
                        loads[i] if i < len(loads) else "",
                        int(mode == "stream" and i > 0),
                    ]
                )
            f.flush()
            print(mode, timings, flush=True)
