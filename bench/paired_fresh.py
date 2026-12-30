"""Fresh public query embeddings and opt-in Jev, with a rotated request order.

The input catalog must contain all document vectors for these fixtures. Only
copies in a newly created scratch directory will receive deletes and inserts.
"""

import argparse
import csv
from contextlib import ExitStack, closing
import hashlib
from itertools import permutations
import json
import os
from pathlib import Path
import random
import re
import sqlite3
import subprocess
import tempfile
import time

from blake3 import blake3
from tokenizers import Tokenizer


def topics(path):
    if path.is_file():
        data = json.loads(path.read_text(encoding="utf8"))
        return {
            str(i): (v["query"], {v["gold"].split(":")[1]}) for i, v in enumerate(data)
        }
    sets = {}
    for row in (path / "qrels.tsv").read_text(encoding="utf8").splitlines():
        i, _, k, val = row.split()
        if int(val) > 0:
            sets.setdefault(i, set()).add(k.replace("#", "_") + ".md")
    pairs = [
        row.split("\t", 1)
        for row in (path / "topics.tsv").read_text(encoding="utf8").splitlines()
    ]
    return {k: (q, sets[k]) for k, q in pairs}


def clone(source, dest, clear=False):
    with closing(
        sqlite3.connect(source.resolve(strict=True).as_uri() + "?mode=ro", uri=True)
    ) as db:
        with closing(sqlite3.connect(dest)) as out:
            db.backup(out, pages=2048)
            if clear:
                with out:
                    out.execute("DELETE FROM decisions_v2")


def request(process, log, q):
    data = (json.dumps(q, ensure_ascii=False) + "\n").encode()
    start = time.perf_counter_ns()
    process.stdin.write(data)
    process.stdin.flush()
    raw = process.stdout.readline()
    ms = (time.perf_counter_ns() - start) / 1e6
    detail = log.read().decode(errors="replace")
    if not raw:
        raise RuntimeError("CLI stream closed")
    answer = json.loads(raw)
    if answer.get("kind") != "evidence":
        raise ValueError("Expected evidence page")
    return answer, raw, ms, detail


def summarize(case, arm, pos, attempt, answer, raw, elapsed, detail, tok, gold, budget):
    miss = re.search(r"remote model=\S+ misses=(\d+)", detail)
    verdict = re.search(r"jev sufficient=(\w+) confidence=[\d.]+ ms=(\d+)", detail)
    state = (
        "fallback"
        if "fallback" in detail.lower()
        else (verdict[1] if verdict else "skip")
    )
    if "reused=true" in detail:
        raise ValueError("Unexpected cached decision")
    if not miss or int(miss[1]) != 1:
        raise ValueError("Expected exactly one query-vector miss")
    if len(raw) > budget:
        raise ValueError("page exceeds byte budget")
    sent = [
        (Path(k.split(":", 1)[1]).name, v) for k, v in answer["rows"] if v is not None
    ]
    ranks = [i + 1 for i, (k, v) in enumerate(sent) if k in gold]
    return dict(
        case=case,
        arm=arm,
        position=pos,
        attempt=attempt,
        rank=min(ranks, default=0),
        ms=round(elapsed, 4),
        results=" ".join(k for k, _ in sent),
        docs=len(sent),
        placeholder=len(answer["rows"]) - len(sent),
        oversize_id=next((k for k, v in answer["rows"] if v is None), ""),
        tokens=sum(
            len(tok.encode(body, add_special_tokens=False).ids) for _, body in sent
        ),
        wire_tokens=len(tok.encode(raw.decode(), add_special_tokens=False).ids),
        judge=state,
        judge_ms=int(verdict[2]) if verdict else 0,
        vector_misses=int(miss[1]),
        budget_skip=int("judge skipped=byte_budget" in detail),
        minimum_skip=int("judge skipped=min_savings" in detail),
        sha256=hashlib.sha256(raw).hexdigest(),
    )


def run(args, *, on_result=None, completed=frozenset()):
    queries = topics(args.labels)
    ids = list(queries)
    random.Random(args.seed).shuffle(ids)
    tk = Tokenizer.from_file(str(args.tokenizer))
    tk.no_padding()
    tk.no_truncation()
    base = os.environ["OKCTX_EMBEDDING_URL"].rstrip("/").removesuffix("/v1")
    alias = "embeddinggemma-2"
    endpoint = base + "/v1/embeddings"
    env = dict(
        os.environ,
        OKCTX_EMBEDDING_MODEL=alias,
        OKCTX_NO_MODEL_TIMEOUT="1",
        OKCTX_PROJECT=str(args.wiki.resolve(strict=True)),
    )
    arms = ("auto", "gated", "minimum")
    rotations = list(permutations(arms))
    output = args.out.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with (
        tempfile.TemporaryDirectory(dir=output.parent) as scratch,
        ExitStack() as stack,
    ):
        tmp = Path(scratch)
        dst = tmp / "cache"
        dst.mkdir()
        env.update(
            OKCTX_GLOBAL=str(tmp / "none"),
            OKCTX_CONFIG=str(tmp / "no-config"),
            OKCTX_CACHE=str(dst),
        )
        for name in ["search.sqlite3", "remote.sqlite3"]:
            clone(args.catalog / name, dst / name, name.startswith("search"))
        catalog = stack.enter_context(
            closing(sqlite3.connect(dst / "search.sqlite3", timeout=30))
        )
        vectors = stack.enter_context(
            closing(sqlite3.connect(dst / "remote.sqlite3", timeout=30))
        )
        processes = {}
        handles = {}
        out = stack.enter_context(output.open("x", encoding="utf8", newline=""))

        def stop(p):
            if p.poll() is None:
                p.stdin.close()
                p.wait()
            p.stdout.close()

        def start(arm):
            if arm in processes:
                stop(processes[arm])
            policy = "auto" if arm == "auto" else "gated"
            cmd = [
                args.exe.resolve(strict=True),
                "context",
                "-",
                "--stream",
                "--stable-index",
                "--scope",
                "project",
                "--mode",
                "remote",
                "--evidence",
                policy,
                "--limit",
                "3",
                "--budget",
                str(args.budget),
                "--decision",
                "off",
                "--explain",
            ]
            if arm == "minimum":
                cmd += ["--judge-min-savings", str(args.minimum)]
            name = tmp / (arm + ".log")
            sink = stack.enter_context(name.open("wb", buffering=0))
            handles[arm] = stack.enter_context(name.open("rb", buffering=0))
            p = subprocess.Popen(
                cmd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=sink
            )
            stack.callback(stop, p)
            processes[arm] = p
            warm, _, _, _ = request(p, handles[arm], "okctxfreshwarmup9037nohits")
            if warm["rows"]:
                raise ValueError("warmup must be an empty lookup")

        for arm in arms:
            start(arm)
        writer = None
        last = 0
        retry = []
        for j, i in enumerate(ids):
            q, gold = queries[i]
            h = blake3(
                (
                    endpoint
                    + "\0"
                    + alias
                    + "\0task: search result | query: "
                    + q.strip()
                ).encode()
            ).digest()
            for pos, arm in enumerate(rotations[j % len(rotations)]):
                if (str(i), arm) in completed:
                    continue
                for att in range(1, 4):
                    with vectors:
                        vectors.execute("DELETE FROM vectors WHERE digest=?", (h,))
                    with catalog:
                        catalog.execute("DELETE FROM decisions_v2")
                    time.sleep(max(0, last + args.pause - time.monotonic()))
                    last = time.monotonic()
                    try:
                        answer, raw, elapsed, detail = request(
                            processes[arm], handles[arm], q
                        )
                    except (OSError, RuntimeError, ValueError) as ex:
                        retry.append((j, arm, att, type(ex).__name__))
                        print("retry", *retry[-1], flush=True)
                        if att == 3:
                            raise
                        time.sleep(3 * att)
                        start(arm)
                        continue
                    row = summarize(
                        i,
                        arm,
                        pos,
                        att,
                        answer,
                        raw,
                        elapsed,
                        detail,
                        tk,
                        gold,
                        args.budget,
                    )
                    if on_result is not None:
                        on_result(row, answer, tk, last)
                    if writer is None:
                        writer = csv.DictWriter(out, list(row), lineterminator="\n")
                        writer.writeheader()
                    writer.writerow(row)
                    out.flush()
                    break
            if j % 20 == 0 or j == len(ids) - 1:
                print(j + 1, "of", len(ids), "retries", len(retry), flush=True)
        for process in processes.values():
            stop(process)
            if process.returncode:
                raise RuntimeError("CLI process did not exit cleanly")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for k in ("exe", "wiki", "labels", "tokenizer", "catalog", "out"):
        parser.add_argument(k, type=Path)
    parser.add_argument(
        "--allow-network",
        action="store_true",
        help="Send public queries and first passages for inference",
    )
    parser.add_argument("--seed", type=int, default=20261229)
    parser.add_argument("--pause", type=float, default=2.2)
    parser.add_argument("--minimum", type=int, default=2048)
    parser.add_argument("--budget", type=int, default=4096)
    args = parser.parse_args()
    if not args.allow_network:
        parser.error("live measurement requires --allow-network and public inputs")
    if (
        args.pause < 0
        or not 1 <= args.minimum <= 1000000
        or not 256 <= args.budget <= 1000000
    ):
        parser.error("invalid pause, minimum or budget")
    if args.out.exists():
        parser.error("new output path required")
    run(args)
