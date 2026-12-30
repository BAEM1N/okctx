"""Pair retrieval arms by question and evidence. Share identical DeepSeek prompts."""

import argparse
import csv
import hashlib
import json
import random
import re
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from paired_report import verify
from qa_answer import generate, score

COLUMNS = [
    "digest",
    "case",
    "article",
    "model",
    "em",
    "char_f1",
    "seconds",
    "input",
    "cache_read",
    "cache_write",
    "output",
    "total",
]


def load(root, arms, model):
    cases = json.loads((root / "questions.json").read_text(encoding="utf8"))
    wiki = (root / "wiki").resolve(strict=True)
    jobs = {}
    manifest = []
    names = set()
    for spec in arms:
        name, f = spec.split("=", 1)
        if not re.fullmatch("[a-z][a-z0-9_]*", name) or name in names:
            raise ValueError("Duplicate or unsafe arm name")
        names.add(name)
        with Path(f).open(encoding="utf8") as stream:
            rows = list(csv.DictReader(stream))
        if sorted(int(r["case"]) for r in rows) != list(range(len(cases))):
            raise ValueError(f"Missing or duplicate case in {name}")
        for row in rows:
            i = int(row["case"])
            case = cases[i]
            if int(row.get("placeholder", 0)):
                raise ValueError(
                    "An oversized row must be read before generating answers"
                )
            keys = row["results"].split()
            if len(keys) > 3 or len(set(keys)) != len(keys):
                raise ValueError("Expected at most three unique documents")
            docs = []
            for key in keys:
                if not re.fullmatch(r"p[0-9]{5}\.md", key):
                    raise ValueError("Expected KorQuAD fixture ID")
                path = wiki / key
                if path.is_symlink() or path.resolve().parent != wiki:
                    raise ValueError("Outside the fixture")
                docs.append(path.read_text(encoding="utf8").split("\n---\n", 1)[1])
            gold = case["gold"].split(":")[1]
            rank = keys.index(gold) + 1 if gold in keys else 0
            if rank != int(row["rank"]):
                raise ValueError(f"Gold mismatch in {name}, case {i}")
            digest = hashlib.sha256(
                json.dumps([model, case, docs], sort_keys=True).encode()
            ).hexdigest()
            jobs[digest] = i, case, docs
            manifest.append([i, name, digest, rank, row["ms"]])
    return jobs, manifest


def evaluate(item, model):
    digest, (i, case, docs) = item
    for attempt in range(3):
        try:
            text, actual, seconds, usage = generate(
                case["query"], docs, model_name=model
            )
            if actual != "deepseek-v4.1-flash-eco" or sum(usage[:-1]) != usage[-1]:
                raise ValueError("Unexpected response model or accounting")
            em, f1 = max(score(text, g) for g in case["answers"])
            return [
                digest,
                i,
                case["article"],
                actual,
                em,
                round(f1, 5),
                seconds,
                *usage,
            ]
        except (RuntimeError, AssertionError, subprocess.TimeoutExpired) as exc:
            print("retry", i, attempt, type(exc).__name__, flush=True)
            if attempt == 2:
                return None
            time.sleep(3 * (attempt + 1))


def reuse(source, dest, jobs, *, matching=False):
    """Seed additional arms with completed, identical responses from the same experiment."""
    _, results = verify(source)
    if matching:
        results = {h: r for h, r in results.items() if h in jobs}
        if not results:
            raise ValueError(
                "No identical prompts to reuse. Check the fixture and model."
            )
    if not results.keys() <= jobs.keys():
        raise ValueError("Include all original methods with the same fixture and model")
    for h, r in results.items():
        i, case, _ = jobs[h]
        if (
            i != r["case"]
            or case["article"] != r["article"]
            or r["model"] != "deepseek-v4.1-flash-eco"
        ):
            raise ValueError("Inconsistent prior response")
    if dest.exists():
        with dest.open(encoding="utf8", newline="") as f:
            prior = {row["digest"]: row for row in csv.DictReader(f)}
        if any(
            h not in prior or any(str(v) != prior[h][k] for k, v in r.items())
            for h, r in results.items()
        ):
            raise ValueError("Existing checkpoint lacks matching prior responses")
        return
    with dest.open("x", encoding="utf8", newline="") as f:
        writer = csv.DictWriter(f, COLUMNS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(results.values())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("arms", nargs="+", metavar="NAME=CSV")
    parser.add_argument(
        "--model", required=True, help="omp model for DeepSeek V4.1 Flash Eco"
    )
    parser.add_argument("--workers", type=int, choices=[1, 2, 3], default=1)
    parser.add_argument(
        "--live", action="store_true", help="Run paid generation on this public fixture"
    )
    seeds = parser.add_mutually_exclusive_group()
    seeds.add_argument(
        "--reuse-matching",
        type=Path,
        help="Keep only identical model, fixture and evidence keys from a verified run using the same answer prompt.",
    )
    seeds.add_argument(
        "--reuse",
        type=Path,
        help="Completed paired run on the same fixture, prompt and model. Include its original arms.",
    )
    a = parser.parse_args()
    jobs, mapping = load(a.root, a.arms, a.model)
    print(f"{len(mapping)} evaluations, {len(jobs)} unique requests", flush=True)
    if not a.live:
        return
    a.out.mkdir(exist_ok=True, parents=True)
    Path("target").mkdir(exist_ok=True)
    manifest = a.out / "pairing.csv"
    headers = ["case", "method", "digest", "rank", "ms"]
    if manifest.exists():
        with manifest.open(encoding="utf8") as f:
            if list(csv.reader(f)) != [headers] + [
                list(map(str, row)) for row in mapping
            ]:
                raise ValueError("Retrieval manifest changed. Use a fresh directory.")
    else:
        with manifest.open("x", encoding="utf8", newline="") as f:
            w = csv.writer(f)
            w.writerow(headers)
            w.writerows(mapping)
    dest = a.out / "unique.csv"
    if a.reuse:
        reuse(a.reuse, dest, jobs)
    elif a.reuse_matching:
        reuse(a.reuse_matching, dest, jobs, matching=True)
    done = set()
    if dest.exists():
        with dest.open(encoding="utf8") as f:
            for row in csv.DictReader(f):
                if (
                    row["digest"] in done
                    or row["digest"] not in jobs
                    or not row["total"]
                    or row["model"] != "deepseek-v4.1-flash-eco"
                    or int(row["case"]) != jobs[row["digest"]][0]
                    or int(row["article"]) != jobs[row["digest"]][1]["article"]
                    or int(row["total"])
                    != sum(
                        int(row[k])
                        for k in ("input", "cache_read", "cache_write", "output")
                    )
                ):
                    raise ValueError("Invalid result checkpoint")
                done.add(row["digest"])
    todo = [item for item in jobs.items() if item[0] not in done]
    print("reused or resumed", len(done), "pending", len(todo), flush=True)
    random.Random(20261228).shuffle(todo)
    with (
        dest.open("a", encoding="utf8", newline="") as f,
        ThreadPoolExecutor(max_workers=a.workers) as pool,
    ):
        w = csv.writer(f)
        if not f.tell():
            w.writerow(COLUMNS)
        for start in range(0, len(todo), a.workers * 8):
            for result in pool.map(
                lambda job: evaluate(job, a.model), todo[start : start + a.workers * 8]
            ):
                if result is not None:
                    w.writerow(result)
                    f.flush()
                    done.add(result[0])
            print(len(done), "/", len(jobs), flush=True)
            if start == 0 and todo and len(done) == len(jobs) - len(todo):
                raise RuntimeError("No successful calls")
    if len(done) != len(jobs):
        raise RuntimeError("Some calls failed. Run again to resume.")


if __name__ == "__main__":
    main()
