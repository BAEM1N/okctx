"""Isolate Jev's *route* choice with fixed reading depth, while keeping document embeddings local.

Use only authorized, public KorQuAD fixtures. No live calls unless --live is
explicit. A cache-only replay drops the API key and never sends a decision.
"""

import argparse
import csv
from contextlib import ExitStack, closing
import hashlib
import json
import os
from pathlib import Path
import random
import re
import sqlite3
import subprocess
import time

from tokenizers import Tokenizer

from paired_candidates import stop
from paired_fresh import clone, request


def local_env(fixture, folder):
    env = {
        k: v
        for k, v in os.environ.items()
        if k
        in {
            "PATH",
            "HOME",
            "LANG",
            "LD_LIBRARY_PATH",
            "OKCTX_MODELS",
            "RAYON_NUM_THREADS",
            "OMP_NUM_THREADS",
            "SYSTEMROOT",
            "WINDIR",
            "TMP",
            "TEMP",
        }
    }
    env.update(
        OKCTX_CONFIG=str(folder / "settings.json"),
        OKCTX_CACHE=str(folder / "cache"),
        OKCTX_PROJECT=str((fixture / "wiki").resolve(strict=True)),
        OKCTX_GLOBAL=str(folder / "global-none"),
    )
    return env


def prepare(root, source, keep_decisions=False):
    root.mkdir(parents=True, exist_ok=False)
    dest = root / "cache/search.sqlite3"
    dest.parent.mkdir()
    clone(source, dest, clear=not keep_decisions)
    with closing(sqlite3.connect(dest)) as conn, conn:
        conn.execute("DELETE FROM vectors_v1 WHERE slot GLOB 'q-*'")
        if conn.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='query_order_v1'"
        ).fetchone():
            conn.execute("DELETE FROM query_order_v1")
    (root / "settings.json").write_text(
        json.dumps(dict(mode="adaptive", model="gemma", threads=2)), encoding="utf8"
    )


def open_stream(a, stack, arm, source, *, reopen=False, timed=False, overlap=False):
    root = a.out / arm
    if reopen:
        if arm != "memo" or not (root / "cache/search.sqlite3").is_file():
            raise ValueError("Only reopen an existing local replay")
    else:
        prepare(root, source, arm == "memo")
    env = local_env(a.fixture, root)
    flags = [
        "--via",
        "search",
        "--scope",
        "project",
        "--limit",
        "3",
        "--budget",
        "4096",
        "--explain",
        "--evidence",
        "auto",
    ]
    if arm in ("live", "memo"):
        flags += ["--decision", "jev", "--decision-threshold", "0.75"]
        env["LITELLM_BASE_URL"] = os.environ["LITELLM_BASE_URL"]
        if arm == "memo":
            flags += ["--decision-cache-only"]
        else:
            if not a.live:
                raise ValueError("--live required")
            env["LITELLM_API_KEY"] = os.environ["LITELLM_API_KEY"]
    else:
        flags += ["--decision", "off", "--mode", arm]
    if overlap:
        if arm != "live":
            raise ValueError("Overlap requires a live route")
        flags.append("--overlap-routing")
    path = root / ("repeat.log" if reopen else "trace.log")
    log = stack.enter_context(path.open("xb"))
    reader = stack.enter_context(path.open("rb"))
    cmd = [
        a.exe,
        "--no-model-timeout",
        "context",
        "-",
        "--stream",
        "--stable-index",
        *flags,
    ]
    begin = time.perf_counter_ns()
    p = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=log,
        cwd=root,
        env=env,
    )
    launch = round((time.perf_counter_ns() - begin) / 1e6, 4)
    stack.callback(stop, p)
    if timed:
        return p, reader, launch
    return p, reader


def route(info, arm):
    if "unavailable" in info.lower() or "fallback" in info.lower():
        raise ValueError("Unexpected fallback")
    plan = next(
        (json.loads(x) for x in info.splitlines() if x.startswith('{"provider":')), None
    )
    observed = re.search(r"adaptive mode=(\w+)", info)
    choice = "bm25" if "local exact metadata match" in info else arm
    source = "fixed"
    ms = 0
    depth = score = proposed = ""
    if plan is not None:
        choice = plan["mode"]
        source = plan["source"]
        ms = int(plan["elapsed_ms"])
        answer = plan.get("answer", {})
        depth = answer.get("depth", "")
        score = answer.get("probability", "")
        proposed = answer.get("route", "")
    if arm in ("live", "memo") and "local exact metadata match" not in info:
        valid = {"local", "live"} if arm == "live" else {"local", "cache"}
        if source not in valid:
            raise ValueError("Expected " + arm + " path, got " + source)
    if observed:
        choice = observed[1].lower()
    if choice not in ("bm25", "semantic", "hybrid"):
        raise ValueError("No effective mode")
    enc = re.search(r"gemma encoded=(\d+) reused=(\d+)", info)
    if bool(enc) != (choice != "bm25"):
        raise ValueError("Unexpected CPU embedding use")
    return dict(
        source=source,
        mode=choice,
        proposed=proposed,
        route_score=score,
        depth=depth,
        router_ms=ms,
        encoded=int(enc[1]) if enc else 0,
        reused=int(enc[2]) if enc else 0,
    )


def measure(a, p, reader, arm, item, tk, *, inspect=None):
    page, raw, ms, info = request(p, reader, item["query"])
    routing = route(info, arm)
    if inspect is not None:
        routing.update(inspect(info))

    def tokens(data):
        return len(tk.encode(data.decode(), add_special_tokens=False).ids)

    output = tokens(raw)
    if len(page["rows"]) > 3 or len(raw) > 4096:
        raise ValueError("Budget exceeded")
    ids = []
    extra = 0
    follow = 0
    for path, body in page["rows"]:
        if not re.fullmatch(r"project:p[0-9]{5}\.md", path) or path in ids:
            raise ValueError("Unexpected ID")
        ids.append(path)
        if body is None:
            t = time.perf_counter_ns()
            read = subprocess.check_output(
                [
                    a.exe,
                    "context",
                    path,
                    "--scope",
                    "project",
                    "--full",
                    "--budget",
                    "65536",
                    "--decision",
                    "off",
                ],
                env=local_env(a.fixture, a.out / arm),
            )
            follow += (time.perf_counter_ns() - t) / 1e6
            obj = json.loads(read)
            if obj.get("kind") != "full" or "next" in obj:
                raise ValueError("Incomplete follow-up")
            body = obj["text"]
            output += tokens(read)
            extra += 1
        doc = (a.fixture / "wiki" / path[8:]).read_text(encoding="utf8")
        if body != doc.split("\n---\n", 1)[1]:
            raise ValueError("Incomplete evidence")
    pos = ids.index(item["gold"]) + 1 if item["gold"] in ids else 0
    return dict(
        rank=pos,
        results=" ".join(x[8:] for x in ids),
        docs=len(ids),
        ms=round(ms + follow, 4),
        lookup_ms=round(ms, 4),
        follow_ms=round(follow, 4),
        followups=extra,
        wire_tokens=output,
        response=hashlib.sha256(raw).hexdigest(),
        **routing,
    )


def run(a):
    data = (a.fixture / "questions.json").read_bytes()
    if hashlib.sha256(data).hexdigest() != a.sha256:
        raise ValueError("Fixture changed")
    cases = json.loads(data.decode("utf8"))
    if len(cases) != 460 or len({x["query"] for x in cases}) != 460:
        raise ValueError("Expected 460 distinct approved questions")
    tk = Tokenizer.from_file(str(a.tokenizer))
    tk.no_padding()
    tk.no_truncation()
    order = list(range(len(cases)))
    random.Random(20261229).shuffle(order)
    a.out.mkdir(parents=True, exist_ok=False)
    seed = a.out / "seed"
    prepare(seed, a.source)
    init = subprocess.run(
        [
            a.exe,
            "context",
            cases[order[0]]["query"],
            "--mode",
            "semantic",
            "--via",
            "search",
            "--exact",
            "--limit",
            "3",
            "--scope",
            "project",
            "--explain",
            "--decision",
            "off",
        ],
        env=local_env(a.fixture, seed),
        capture_output=True,
        check=True,
    )
    if b"gemma encoded=" not in init.stderr:
        raise ValueError("Expected local Gemma document vectors")
    src = seed / "cache/search.sqlite3"
    if a.replay:
        src = a.replay
    arms = (
        ["memo"]
        if a.replay
        else ["bm25", "adaptive", "semantic", "hybrid"] + (["live"] if a.live else [])
    )
    pace = 0
    with ExitStack() as stack:
        clients = {k: open_stream(a, stack, k, src) for k in arms}
        writers = {}
        for arm in arms:
            writers[arm] = stack.enter_context(
                (a.out / (arm + ".csv")).open(
                    "x", newline="", encoding="utf8", buffering=1
                )
            )
        for i, key in enumerate(order[: a.count]):
            for pos, arm in enumerate(arms[i % len(arms) :] + arms[: i % len(arms)], 1):
                if arm == "live":
                    delay = pace - time.monotonic()
                    if delay > 0:
                        time.sleep(delay)
                    pace = time.monotonic() + 0.55
                p, reader = clients[arm]
                row = dict(
                    case=key,
                    arm=arm,
                    order=i + 1,
                    position=pos,
                    **measure(a, p, reader, arm, cases[key], tk),
                )
                if i == 0:
                    writers[arm] = csv.DictWriter(
                        writers[arm], fieldnames=list(row), lineterminator="\n"
                    )
                    writers[arm].writeheader()
                writers[arm].writerow(row)
            if i == 0 or (i + 1) % 20 == 0:
                print("completed", i + 1, "of", a.count, flush=True)
    print("OK", len(arms) * a.count)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for n in ["exe", "fixture", "tokenizer", "source", "out"]:
        parser.add_argument(n, type=lambda s: Path(s).resolve())
    parser.add_argument(
        "--count", type=int, default=460, choices=range(1, 461), metavar="N"
    )
    parser.add_argument(
        "--sha256", required=True, help="SHA-256 of the approved questions.json"
    )
    group = parser.add_mutually_exclusive_group()
    group.add_argument(
        "--live",
        action="store_true",
        help="Paid. Send public query strings to the configured Jev gateway.",
    )
    group.add_argument(
        "--replay",
        type=Path,
        help="Read a live search.sqlite3 with unexpired verdicts. No API key supplied.",
    )
    a = parser.parse_args()
    if a.live and not (os.getenv("LITELLM_API_KEY") and os.getenv("LITELLM_BASE_URL")):
        parser.error("Missing decision gateway credentials")
    if a.replay and not os.getenv("LITELLM_BASE_URL"):
        parser.error("Use the original LITELLM_BASE_URL for the cache namespace")
    run(a)


if __name__ == "__main__":
    main()
