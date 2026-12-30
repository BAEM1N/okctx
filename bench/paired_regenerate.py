"""Refresh differing omp requests and a random same-input control, in both orders.

Input files must come from paired retrieval over the same public QA fixture.
Only numeric scores, timings and request identifiers are saved.
"""

from argparse import ArgumentParser
from pathlib import Path
import csv
import math
import random
from collections import defaultdict
from statistics import mean

from paired_answers import COLUMNS, evaluate, load


def schedule(root, left, right, model, seed, rounds, controls):
    jobs, manifest = load(root, ["left=" + str(left), "right=" + str(right)], model)
    by = defaultdict(dict)
    for i, k, d, *_ in manifest:
        by[i][k] = d
    changed = [i for i in sorted(by) if by[i]["left"] != by[i]["right"]]
    same = [i for i in sorted(by) if by[i]["left"] == by[i]["right"]]
    if not changed:
        raise ValueError("These conditions have identical prompts")
    rng = random.Random(seed)
    peers = rng.sample(
        same, min(len(same), controls if controls is not None else len(changed))
    )
    tasks = []
    # Alternate the first arm between participants and again between repeats.
    # Use identical inputs twice in the controls. Do not reuse earlier responses.
    for rep in range(rounds):
        pairs = []
        for label, ids in [("change", changed), ("control", peers)]:
            for j, i in enumerate(ids):
                arms = ["left", "right"]
                if (j + rep) % 2:
                    arms.reverse()
                pairs.append(
                    [(rep, label, i, k, n, by[i][k]) for n, k in enumerate(arms)]
                )
        rng.shuffle(pairs)
        tasks.extend(t for pair in pairs for t in pair)
    return jobs, tasks


def validate(r, t):
    rep, group, i, arm, pos, digest = t
    if [r[k] for k in ["rep", "sample", "arm", "position", "digest", "case"]] != [
        str(rep),
        group,
        arm,
        str(pos),
        digest,
        str(i),
    ]:
        raise ValueError("Different checkpoint input or order")
    if (
        r["model"] != "deepseek-v4.1-flash-eco"
        or not math.isfinite(float(r["seconds"]))
        or float(r["seconds"]) < 0
        or any(int(r[k]) < 0 for k in ("input", "cache_read", "cache_write", "output"))
        or r["em"] not in ("0", "1")
        or not 0 <= float(r["char_f1"]) <= 1
    ):
        raise ValueError("Invalid model or score")
    if sum(int(r[k]) for k in ("input", "cache_read", "cache_write", "output")) != int(
        r["total"]
    ):
        raise ValueError("usage mismatch")


def summarize(output, data):
    table = []
    for group in ["change", "control"]:
        subset = [r for r in data if r["sample"] == group]
        if not subset:
            continue
        pairs = defaultdict(dict)
        for r in subset:
            pair = pairs[r["case"], r["rep"]]
            if r["arm"] in pair:
                raise ValueError("Duplicate arm in response pair")
            pair[r["arm"]] = r
        for pair in pairs.values():
            if set(pair) != {"left", "right"} or {
                x["position"] for x in pair.values()
            } != {"0", "1"}:
                raise ValueError("Incomplete response pair")
            identical = pair["left"]["digest"] == pair["right"]["digest"]
            if identical != (group == "control"):
                raise ValueError("Mislabeled response pair")
        for arm in ["left", "right"]:
            peer = "left" if arm == "right" else "right"
            selected = [s[arm] for s in pairs.values()]

            def total(key):
                return sum(int(v[key]) for v in selected)

            table.append(
                dict(
                    sample=group,
                    arm=arm,
                    unique=len({v["case"] for v in selected}),
                    n=len(selected),
                    em=total("em"),
                    char_f1=round(mean(float(v["char_f1"]) for v in selected), 6),
                    correct_only_here=sum(
                        int(i[arm]["em"]) > int(i[peer]["em"]) for i in pairs.values()
                    ),
                    tokens=total("total"),
                    input=total("input"),
                    output=total("output"),
                    cache_read=total("cache_read"),
                    cache_write=total("cache_write"),
                    seconds=round(sum(float(v["seconds"]) for v in selected), 4),
                )
            )
    with output.open("w", encoding="utf8", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(table[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(table)


def main():
    p = ArgumentParser(description=__doc__)
    for k in ["root", "left", "right", "out"]:
        p.add_argument(k, type=Path)
    p.add_argument("--model", required=True)
    p.add_argument(
        "--live",
        action="store_true",
        help="Send public questions and passages through omp",
    )
    p.add_argument("--seed", type=int, default=485121)
    p.add_argument("--rounds", type=int, default=3)
    p.add_argument("--controls", type=int)
    a = p.parse_args()
    if a.rounds < 1 or (a.controls is not None and a.controls < 0):
        p.error("invalid count")
    jobs, tasks = schedule(
        a.root, a.left, a.right, a.model, a.seed, a.rounds, a.controls
    )
    f = a.out / "responses.csv"
    data = []
    if f.exists():
        with f.open(encoding="utf8", newline="") as stream:
            data = list(csv.DictReader(stream))
    if len(data) > len(tasks):
        raise ValueError("checkpoint too long")
    for i, v in enumerate(data):
        validate(v, tasks[i])
    print("requests", len(tasks), "available", len(data), flush=True)
    if a.live and len(data) < len(tasks):
        a.out.mkdir(exist_ok=True, parents=True)
        Path("target").mkdir(exist_ok=True)
        fields = ["rep", "sample", "arm", "position", *COLUMNS]
        with f.open("a", encoding="utf8", newline="") as fp:
            w = csv.DictWriter(fp, fieldnames=fields, lineterminator="\n")
            if fp.tell() == 0:
                w.writeheader()
            for t in tasks[len(data) :]:
                rep, group, case, arm, pos, digest = t
                obs = evaluate((digest, jobs[digest]), a.model)
                if not obs:
                    raise RuntimeError("No response, resume the same command")
                row = dict(
                    zip(fields, map(str, [rep, group, arm, pos, *obs]), strict=True)
                )
                validate(row, t)
                w.writerow(row)
                fp.flush()
                data.append(row)
                if len(data) % 20 == 0:
                    print(len(data), "of", len(tasks), flush=True)
    if len(data) == len(tasks):
        summarize(a.out / "summary.csv", data)


if __name__ == "__main__":
    main()
