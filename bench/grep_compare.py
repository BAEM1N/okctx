"""Run from the repo with Python 3.10+, rg on PATH and the QA large fixture."""

import argparse
import csv
import json
import os
import random
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

p = argparse.ArgumentParser()
p.add_argument("fixture", type=Path)
p.add_argument("binary", type=Path)
p.add_argument("out", type=Path)
p.add_argument("--rounds", type=int, default=3)
p.add_argument(
    "--cache", type=Path, help="dedicated benchmark cache for the large fixture"
)
p.add_argument(
    "--before",
    type=Path,
    help="Compare native engines before and after a change instead of the rg adapter",
)
p.add_argument(
    "--nested",
    action="store_true",
    help="Group the large fixture into three directory levels",
)
a = p.parse_args()
wiki = a.fixture.resolve() / "wiki"
binary = str(a.binary.resolve())
print(subprocess.check_output(["rg", "--version"]).decode().splitlines()[0], flush=True)
queries = ["한국", "서울", "이순신", "never_present_kq_3729"]
with (
    tempfile.TemporaryDirectory(dir=wiki.parent) as d,
    a.out.open("w", encoding="utf8", newline="") as f,
):
    tmp = Path(d)
    small = tmp / "small"
    small.mkdir()
    for path in sorted(wiki.glob("*.md"))[:128]:
        shutil.copyfile(path, small / path.name)
    if a.nested:
        nested = tmp / "nested"
        for i, path in enumerate(sorted(wiki.glob("*.md"))):
            folder = (
                nested
                / f"topic{i // 1024:03}"
                / f"group{i // 256:03}"
                / f"part{i // 64:04}"
            )
            folder.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, folder / path.name)
        wiki = nested
    writer = csv.writer(f, lineterminator="\n")
    writer.writerow(["docs", "engine", "case", "round", "ms", "hits"])
    for root in [small, wiki]:
        n = len(list(root.rglob("*.md")))
        cache = a.cache.resolve() if root == wiki and a.cache else tmp / str(n)
        env = dict(
            os.environ,
            OKCTX_PROJECT=str(root),
            OKCTX_GLOBAL=str(tmp / "empty"),
            OKCTX_CONFIG=str(tmp / "cfg"),
            OKCTX_CACHE=str(cache),
        )

        def run(engine, q, root=root, env=env, n=n):
            if engine == "standalone":
                cmd = [
                    "rg",
                    "--no-config",
                    "--no-ignore",
                    "--color",
                    "never",
                    "--no-heading",
                    "-H",
                    "-n",
                    "-i",
                    "-F",
                    "-g",
                    "*.md",
                    "-e",
                    q,
                    ".",
                ]
            else:
                cmd = [
                    str(a.before.resolve()) if engine.startswith("before") else binary,
                    "grep",
                    q,
                    "--scope",
                    "project",
                    "--engine",
                    "rust" if engine.startswith("before") else engine.split("_")[0],
                    "--limit",
                    str(n if engine.endswith("_all") else 5),
                    "--explain",
                ]
            start = time.perf_counter()
            proc = subprocess.run(
                cmd, check=False, cwd=root, capture_output=True, env=env
            )
            ms = round((time.perf_counter() - start) * 1000, 3)
            if engine == "standalone":
                if proc.returncode not in (0, 1):
                    raise RuntimeError(proc.stderr)
                # QA fixture has exactly three frontmatter lines and ASCII file IDs.
                found = {}
                for line in proc.stdout.splitlines():
                    path, num, _ = line.split(b":", 2)
                    if int(num) > 3:
                        found.setdefault(
                            "project:" + Path(path.decode()).as_posix(), int(num)
                        )
                return sorted(found.items()), ms
            proc.check_returncode()
            if engine == "rg" and b"ripgrep=true" not in proc.stderr:
                raise RuntimeError(proc.stderr)
            if b"unavailable" in proc.stderr or b"rust_fallback=true" in proc.stderr:
                raise RuntimeError(proc.stderr)
            return json.loads(proc.stdout), ms

        run("indexed", queries[-1])
        engines = ["rust", "rg", "indexed", "rust_all", "standalone"]
        if a.before:
            engines.remove("rg")
            engines.extend(["before", "before_all"])
        times = {k: [] for k in engines}
        for rep in range(a.rounds):
            order = list(range(len(queries)))
            rng = random.Random(42 + rep)
            rng.shuffle(order)
            for case in order:
                rows = {}
                rng.shuffle(engines)
                for engine in engines:
                    hits, ms = run(engine, queries[case])
                    times[engine].append(ms)
                    writer.writerow([n, engine, case, rep, ms, len(hits)])
                    f.flush()
                    rows[engine] = hits
                if not (
                    rows["rust"]
                    == rows["before" if a.before else "rg"]
                    == rows["indexed"]
                    == rows["rust_all"][:5]
                ):
                    raise ValueError((n, case, "top five"))
                if a.before and rows["before_all"] != rows["rust_all"]:
                    raise ValueError((n, case, "all snippets"))
                if rows["standalone"] != [(r[0], r[1]) for r in rows["rust_all"]]:
                    raise ValueError((n, case, "full set"))
        for engine, t in times.items():
            print(n, engine, len(t), statistics.median(t), max(t), flush=True)
