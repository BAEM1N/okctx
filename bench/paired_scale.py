"""Run paired retrieval policies on the same questions. Source and index live in distinct paths."""

import argparse
import csv
import json
import os
import re
import subprocess as sp
import time
from pathlib import Path

from tokenizers import Tokenizer

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("wiki", type=Path)
p.add_argument(
    "labels",
    type=Path,
    help="Folder with topics.tsv and qrels.tsv, or a KorQuAD questions.json",
)
p.add_argument("tokenizer", type=Path)
p.add_argument("out", type=Path)
p.add_argument("--exe", type=Path, default=Path("target/release/okctx"))
p.add_argument("--arms", nargs="+", default=["bm25_all"])
p.add_argument(
    "--allow-network",
    action="store_true",
    help="Allow remote embeddings and/or Jev for public data",
)
p.add_argument("--stable-index", action="store_true", help="Immutable fixtures only")
p.add_argument("--pause", type=float, default=2.15)
p.add_argument(
    "--budget",
    type=int,
    help="Set a smaller JSON budget and record oversized rows explicitly",
)
p.add_argument(
    "--exact-budget",
    action="store_true",
    help="Use the supplied tokenizer to enforce the budget",
)
p.add_argument(
    "--judge-min-savings",
    type=int,
    help="Minimum saved bytes or tokens for Jev or gated arms",
)
a = p.parse_args()
if a.judge_min_savings is not None and (
    not 1 <= a.judge_min_savings <= 1000000
    or not any(k.endswith(("_jev", "_gated")) for k in a.arms)
):
    p.error("use --judge-min-savings 1..1000000 with a jev or gated arm")
if a.exact_budget and a.budget is None:
    p.error("--exact-budget requires --budget")
qa = a.labels.is_file()
base = a.labels.resolve()
root = a.out.resolve()
name = root.name
wiki = a.wiki.resolve(strict=True)
exe = str(a.exe.resolve(strict=True))
env = dict(
    os.environ,
    OKCTX_CONFIG=str(root / "cfg"),
    OKCTX_PROJECT=str(wiki),
    OKCTX_CACHE=str(root / "cache"),
    OKCTX_GLOBAL=str(root / "none"),
)
tok = Tokenizer.from_file(str(a.tokenizer))
tok.no_padding()
tok.no_truncation()
if qa:
    labels = json.loads(base.read_text(encoding="utf8"))
    topics = {str(i): x["query"] for i, x in enumerate(labels)}
    gold = {str(i): {x["gold"].split(":")[1]} for i, x in enumerate(labels)}
else:
    topics = dict(
        line.rstrip().split("\t", 1)
        for line in (base / "topics.tsv").read_text(encoding="utf8").splitlines()
    )
    gold = {}
    for line in (base / "qrels.tsv").read_text(encoding="utf8").splitlines():
        i, _, k, val = line.split()
        if int(val):
            gold.setdefault(i, set()).add(k.replace("#", "_") + ".md")
assert topics.keys() == gold.keys()
out = root / "results"
out.mkdir(parents=True, exist_ok=True)
arms = {
    "bm25_all": ("bm25", "all"),
    "bm25_first": ("bm25", "first"),
    "bm25_jev": ("bm25", "jev"),
    "remote_all": ("remote", "all"),
    "remote_auto": ("remote", "auto"),
    "remote_cautious": ("remote", "cautious"),
    "remote_jev": ("remote", "jev"),
    "remote_gated": ("remote", "gated"),
}
for policy in ("all", "auto", "cautious", "gated"):
    arms["staged_" + policy] = ("staged", policy)
if any(k not in arms for k in a.arms):
    p.error("available arms: " + ", ".join(arms))
if (
    any(arms[k][0] == "remote" or arms[k][1] in ("jev", "gated") for k in a.arms)
    and not a.allow_network
):
    p.error("remote arms require --allow-network")
last = 0
for arm in a.arms:
    mode, policy = arms[arm]
    dst = out / (arm + ".csv")
    if dst.exists():
        raise FileExistsError(dst)
    cmd = [
        exe,
        "context",
        "-",
        "--stream",
        "--scope",
        "project",
        "--mode",
        mode,
        "--evidence",
        policy,
        "--limit",
        "3",
        "--budget",
        str(a.budget if a.budget is not None else 65536),
        "--decision",
        "off",
        "--explain",
    ]
    if a.judge_min_savings is not None and policy in ("gated", "jev"):
        cmd.extend(["--judge-min-savings", str(a.judge_min_savings)])
    if a.exact_budget:
        cmd.extend(["--tokenizer", str(a.tokenizer.resolve(strict=True))])
    if a.stable_index:
        cmd.append("--stable-index")
    log = out / (arm + ".log")
    with (
        log.open("wb", buffering=0) as err,
        log.open("rb") as logs,
        dst.open("w", newline="") as f,
    ):
        w = csv.writer(f)
        w.writerow(
            [
                "case",
                "mode",
                "rank",
                "ms",
                "results",
                "tokens",
                "docs",
                "wire_tokens",
                "judge",
                "judge_ms",
                "cache_miss",
                "placeholder",
                "judge_budget_skip",
                "token_skip",
                "minimum_skip",
                "potential",
                "oversize_id",
            ]
        )
        p = sp.Popen(cmd, env=env, stdin=sp.PIPE, stdout=sp.PIPE, stderr=err)
        try:
            for i, (id, q) in enumerate(topics.items()):
                if policy in ["jev", "gated"] or mode == "remote":
                    time.sleep(max(0, last + a.pause - time.monotonic()))
                last = time.monotonic()
                p.stdin.write((json.dumps(q, ensure_ascii=False) + "\n").encode())
                p.stdin.flush()
                raw = p.stdout.readline()
                ms = 1000 * (time.monotonic() - last)
                detail = logs.read().decode()
                if not raw:
                    raise RuntimeError((arm, id, "see private run log"))
                x = json.loads(raw)
                if x.get("kind") != "evidence":
                    raise RuntimeError((id, "expected evidence"))
                oversized = sum(b is None for _, b in x["rows"])
                if oversized and a.budget is None:
                    raise RuntimeError((id, "incomplete page at full budget"))
                wire = len(tok.encode(raw.decode(), add_special_tokens=False).ids)
                if (
                    a.budget is not None
                    and (wire if a.exact_budget else len(raw)) > a.budget
                ):
                    raise ValueError("Output budget exceeded")
                hits = [
                    Path(k.split(":", 1)[1]).name for k, b in x["rows"] if b is not None
                ]
                ranks = [j + 1 for j, key in enumerate(hits) if key in gold[id]]
                tokens = sum(
                    len(tok.encode(b, add_special_tokens=False).ids)
                    for _, b in x["rows"]
                    if b is not None
                )
                judge = re.search(
                    r"jev sufficient=(\w+) confidence=[\d.]+ ms=(\d+)", detail
                )
                potential = re.search(r"judge .*potential=(\d+)", detail)
                miss = re.search("remote model=.* misses=(\\d+)", detail)
                if mode == "remote" and hits:
                    assert miss, detail[-120:]
                verdict = (
                    "cached"
                    if "reused=true" in detail
                    else judge[1]
                    if judge
                    else "fallback"
                    if "fallback" in detail.lower()
                    else "skip"
                )
                w.writerow(
                    [
                        id,
                        arm,
                        min(ranks, default=0),
                        round(ms, 3),
                        " ".join(hits),
                        tokens,
                        len(hits),
                        wire,
                        verdict,
                        judge[2] if judge else "",
                        miss[1] if miss else "",
                        oversized,
                        int("judge skipped=byte_budget" in detail),
                        int("judge skipped=token_budget" in detail),
                        int("judge skipped=min_savings" in detail),
                        potential[1] if potential else "",
                        next((key for key, body in x["rows"] if body is None), ""),
                    ]
                )
                f.flush()
        finally:
            p.stdin.close()
            p.wait()
        assert p.returncode == 0
    print(name, arm, "done", flush=True)
