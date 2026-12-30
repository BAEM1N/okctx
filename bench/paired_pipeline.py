"""Measure fresh KorQuAD retrieval and one independent omp process per answer.

The fixture, binary and configuration are fingerprinted before the first paid
request. Recovery reuses only completed trials of this exact experiment.
"""

import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import time
import tempfile

from paired_fresh import run
from paired_resolve import resolve
from qa_answer import generate, score


def digest(data):
    return hashlib.sha256(data).hexdigest()


def files(root):
    wiki = (root / "wiki").resolve(strict=True)
    data = {}
    for path in sorted(wiki.rglob("*")):
        if (
            path.is_symlink()
            or not path.is_file()
            or path.parent != wiki
            or not re.fullmatch(r"p\d{5}\.md", path.name)
        ):
            raise ValueError("Use a dedicated KorQuAD paragraph directory")
        front, body = path.read_text(encoding="utf8").split("\n---\n", 1)
        if not body or not front.startswith("---\n"):
            raise ValueError("Invalid paragraph")
        data["project:" + path.name] = body
    if not data:
        raise ValueError("Empty wiki")
    return data


def derive(cases, docs, row, answer, follow):
    """Verify the text actually seen, including any oversized first document."""
    case = cases[int(row["case"])]
    contents = []
    ids = []
    wire = 0
    reads = 0
    extra_ms = 0
    for key, body in answer["rows"]:
        if key not in docs or key in ids or len(ids) == 3:
            raise ValueError("Unknown or duplicate source")
        if body is None:
            if ids or len(answer["rows"]) != 1:
                raise ValueError("Only the first paragraph can exceed the budget")
            reads, wire, extra_ms, _ = follow(key)
            body = docs[key]
        if body != docs[key]:
            raise ValueError("Returned body differs from the frozen corpus")
        ids.append(key)
        contents.append(body)
    gold = case["gold"]
    row.update(
        first_rank=row["rank"],
        first_ms=row["ms"],
        first_wire=row["wire_tokens"],
        reads=reads,
        delivered=len(ids),
        rank=ids.index(gold) + 1 if gold in ids else 0,
        lookup_ms=round(row["ms"] + extra_ms, 4),
        wire=row["wire_tokens"] + wire,
    )
    return case, contents


def valid(r):
    values = [
        int(r[k]) for k in ("input", "cache_read", "cache_write", "output", "total")
    ]
    return (
        all(v >= 0 for v in values)
        and 0 < values[-1] == sum(values[:-1])
        and int(r["em"]) in (0, 1)
        and int(r["em"]) <= float(r["char_f1"]) <= 1
        and 0 < float(r["generation_s"]) <= float(r["wall_s"]) + 0.001 < math.inf
        and float(r["wall_s"]) + 0.001
        >= float(r["generation_s"]) + float(r["lookup_ms"]) / 1000
        and 0 <= int(r["rank"]) <= int(r["delivered"]) <= 3
        and r["model"] == "deepseek-v4.1-flash-eco"
        and 0 <= int(r["position"]) <= 2
        and int(r["vector_misses"]) == 1
        and int(r["wire"]) >= int(r["wire_tokens"]) > 0
        and r["judge"] in ("skip", "true", "false", "fallback")
        and bool(re.fullmatch(r"[0-9a-f]{64}", r["digest"]))
    )


def completed(root, cases):
    done = set()
    for path in sorted(root.glob("part-*.csv")):
        with path.open(encoding="utf8") as f:
            for row in csv.DictReader(f):
                identity = (row["case"], row["arm"])
                if (
                    identity in done
                    or row["arm"] not in ("auto", "gated", "minimum")
                    or not 0 <= int(row["case"]) < len(cases)
                    or int(row["article"]) != int(cases[int(row["case"])]["article"])
                    or not valid(row)
                ):
                    raise ValueError("Invalid partial run")
                done.add(identity)
    return done


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for k in ("exe", "root", "tokenizer", "catalog", "out"):
        p.add_argument(k, type=Path)
    p.add_argument("--model", required=True)
    p.add_argument("--seed", type=int, default=1229460)
    p.add_argument("--pause", type=float, default=2.18)
    p.add_argument("--budget", type=int, default=4096)
    p.add_argument("--minimum", type=int, default=2048)
    p.add_argument(
        "--live",
        action="store_true",
        help="Authorize paid embedding, Jev and omp generation on a public fixture",
    )
    p.add_argument(
        "--resume",
        action="store_true",
        help="Continue the same checkpoint with no concurrent writers",
    )
    a = p.parse_args()
    if (
        not 0 <= a.pause < math.inf
        or not 256 <= a.budget <= 1_000_000
        or not 1 <= a.minimum <= 1_000_000
    ):
        p.error("Invalid timing or budget")
    dst = a.out.resolve()
    a.wiki = (a.root / "wiki").resolve(strict=True)
    a.labels = a.root / "questions.json"
    cases = json.loads(a.labels.read_text(encoding="utf8"))
    docs = files(a.root)
    if not cases or any(
        r["gold"] not in docs or not r["answers"] or not r["query"] for r in cases
    ):
        p.error("Check the fixture")
    if dst == a.wiki or dst.is_relative_to(a.wiki):
        p.error("Choose an output location outside the wiki")
    protocol = dict(
        version=1,
        model=a.model,
        questions=digest(a.labels.read_bytes()),
        paragraphs=digest(json.dumps(docs, sort_keys=True).encode()),
        exe=digest(a.exe.read_bytes()),
        tokenizer=digest(a.tokenizer.read_bytes()),
        seed=a.seed,
        budget=a.budget,
        minimum=a.minimum,
        pause=a.pause,
    )
    done = set()
    if a.resume:
        if json.loads((dst / "protocol.json").read_text(encoding="utf8")) != protocol:
            p.error("Changed model, inputs, binary or schedule")
        done = completed(dst, cases)
    print(
        len(cases),
        "questions,",
        len(done),
        "completed,",
        3 * len(cases) - len(done),
        "new answers",
        flush=True,
    )
    if not a.live or len(done) == 3 * len(cases):
        return
    # Preserve the omp profile's ordinary authentication, with optional
    # independent credentials for the generator. The CLI gets its own key.
    alt = os.environ.pop("OKCTX_BENCH_OMP_KEY", None)
    env = {k: v for k, v in os.environ.items() if k != "OKCTX_EMBEDDING_KEY"}
    if alt:
        env["LITELLM_API_KEY"] = alt
    if not a.resume:
        dst.mkdir(parents=True, exist_ok=False)
        (dst / "protocol.json").write_text(
            json.dumps(protocol, sort_keys=True), encoding="utf8"
        )
    a.out = dst / f"part-{len(list(dst.glob('part-*.csv'))):04d}.csv"
    Path("target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dst) as cache:

        def observe(row, answer, tokenizer, started):
            def follow(key):
                return resolve(
                    a.root, a.exe, tokenizer, key, a.budget, None, Path(cache)
                )

            case, passages = derive(cases, docs, row, answer, follow)
            ident = digest(
                json.dumps([a.model, case, passages], sort_keys=True).encode()
            )
            trials = 0
            while True:
                trials += 1
                try:
                    text, model, seconds, usage = generate(
                        case["query"], passages, model_name=a.model, env=env
                    )
                    break
                except (RuntimeError, AssertionError, subprocess.TimeoutExpired) as ex:
                    print(
                        "generation failure",
                        row["case"],
                        row["arm"],
                        trials,
                        type(ex).__name__,
                        flush=True,
                    )
                    if trials >= 3:
                        raise
                    time.sleep(3 * trials)
            wall = time.monotonic() - started
            em, f1 = max(score(text, s) for s in case["answers"])
            row.update(
                article=case["article"],
                digest=ident,
                model=model,
                em=em,
                char_f1=round(f1, 5),
                generation_s=seconds,
                wall_s=round(wall, 6),
                generation_attempts=trials,
                input=usage[0],
                cache_read=usage[1],
                cache_write=usage[2],
                output=usage[3],
                total=usage[-1],
            )
            if not valid(row):
                raise ValueError("Unexpected model, timing or usage")

        run(a, on_result=observe, completed=done)
    if len(completed(dst, cases)) != len(cases) * 3:
        raise ValueError("Incomplete run")


if __name__ == "__main__":
    main()
