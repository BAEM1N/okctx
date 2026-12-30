"""Compare three matched retrieval arms without mixing development and held-out queries."""

import csv
import sys
import argparse
import subprocess
import hashlib
import math
from pathlib import Path
from statistics import median


def rows(path):
    with path.open(encoding="utf8") as f:
        return list(csv.DictReader(f))


def exact_p(wins, losses):
    n = wins + losses
    return min(
        1.0, 2 * sum(math.comb(n, j) for j in range(min(wins, losses) + 1)) / 2**n
    )


def write(path, table):
    with path.open("w", newline="", encoding="utf8") as f:
        wr = csv.DictWriter(f, fieldnames=table[0], lineterminator="\n")
        wr.writeheader()
        wr.writerows(table)


def aggregate(d, output, third):
    output.mkdir(exist_ok=True, parents=True)
    metrics = []
    changes = []
    for split, indices in [
        ("dev", [0]),
        ("repeat", range(1, 9)),
        ("fresh", [9]),
        ("all_held", range(1, 10)),
    ]:
        base = {}
        for arm in ("plain", "pair", third):
            part = []
            for i in indices:
                section = rows(d / f"{i}-{arm}.csv")
                if [int(v["case"]) for v in section] != list(range(120)):
                    raise ValueError(i)
                for j, v in enumerate(section):
                    if (
                        int(v["hops"]) != j // 40 + 2
                        or int(v["required"]) != int(v["hops"])
                        or int(v["depth"]) != int(arm != "plain")
                        or int(v["sent"]) != 5
                        or len(set(v["results"].split())) != 5
                    ):
                        raise ValueError("invalid cohort or result set")
                part.extend(section)
            for h in [0, 2, 3, 4]:
                data = [r for r in part if not h or int(r["hops"]) == h]
                base[arm, h] = data

                def total(k):
                    return sum(int(row[k]) for row in data)

                latency = sorted(float(r["ms"]) for r in data)

                def covered(r):
                    return int(r["required"]) == int(r["found"])

                metrics.append(
                    dict(
                        split=split,
                        arm=arm,
                        hops=h or "all",
                        n=len(data),
                        complete=sum(covered(v) for v in data),
                        any_support=sum(int(v["found"]) > 0 for v in data),
                        found=total("found"),
                        required=total("required"),
                        wire_tokens=total("tokens"),
                        p50_ms=round(median(latency), 4),
                        p95_ms=latency[math.ceil(0.95 * len(data)) - 1],
                    )
                )
                for prior in ("plain", "pair"):
                    if prior == arm or (prior, h) not in base:
                        continue
                    matched = list(zip(base[prior, h], data, strict=True))
                    assert all(x["case"] == y["case"] for x, y in matched)
                    if prior == "pair" and arm == "reuse":
                        for x, y in matched:
                            for key in [
                                "case",
                                "hops",
                                "found",
                                "required",
                                "sent",
                                "tokens",
                                "results",
                            ]:
                                if x[key] != y[key]:
                                    raise ValueError(
                                        f"{arm} changed {key} in case {x['case']}"
                                    )
                    won = sum(covered(y) and not covered(x) for x, y in matched)
                    lost = sum(covered(x) and not covered(y) for x, y in matched)
                    changes.append(
                        dict(
                            split=split,
                            hops=h or "all",
                            before=prior,
                            after=arm,
                            n=len(data),
                            gained=won,
                            lost=lost,
                            net=won - lost,
                            changed_order=sum(
                                x["results"] != y["results"] for x, y in matched
                            ),
                            exact_p=format(exact_p(won, lost), ".7g"),
                            delta_tokens=sum(
                                int(y["tokens"]) - int(x["tokens"]) for x, y in matched
                            ),
                        )
                    )
    write(output / "links.csv", metrics)
    write(output / "link_pairs.csv", changes)


def run(a):
    entry = Path(__file__).resolve().with_name("qa_links.py")
    a.input.mkdir(parents=True, exist_ok=False)
    Path("target").mkdir(exist_ok=True)
    bins = [p.resolve() for p in (a.before, a.after)]
    files = [*bins, a.source, a.tokenizer, entry]
    with (a.input / "inputs.sha256").open("x") as f:
        for file in files:
            f.write(
                hashlib.sha256(file.read_bytes()).hexdigest() + "  " + file.name + "\n"
            )
    for i in range(10):
        arms = ["plain", "pair", "reuse"]
        offset = (i + a.rotate) % 3
        for arm in arms[offset:] + arms[:offset]:
            selected = bins[arm == "reuse"]
            flags = (
                ["--depth", "0"]
                if arm == "plain"
                else ["--depth", "1", "--link-seeds", "2"]
            )
            print(i, arm, flush=True)
            subprocess.run(
                [
                    sys.executable,
                    entry,
                    a.source,
                    selected,
                    a.tokenizer,
                    a.input / f"{i}-{arm}.csv",
                    "--cohort",
                    str(i),
                    *flags,
                ],
                check=True,
            )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("input", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument(
        "--run",
        action="store_true",
        help="Run all 10 cohorts and require identical paired results.",
    )
    for k in ["before", "after", "source", "tokenizer"]:
        p.add_argument("--" + k, type=Path)
    p.add_argument(
        "--third",
        choices=("reuse", "cover"),
        default="reuse",
        help="Use cover only to inspect an archived experiment.",
    )
    p.add_argument("--rotate", type=int, default=0)
    a = p.parse_args()
    if a.run:
        if a.third != "reuse" or not all((a.before, a.after, a.source, a.tokenizer)):
            p.error(
                "--run requires --before --after --source --tokenizer and the reuse arm"
            )
        run(a)
    aggregate(a.input, a.out, a.third)
