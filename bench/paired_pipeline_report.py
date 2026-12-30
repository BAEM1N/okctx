"""Score the complete live pipeline, counting every independently generated answer."""

from argparse import ArgumentParser
from collections import defaultdict
from decimal import Decimal
from itertools import permutations
import json
from pathlib import Path
import random
from statistics import median

from paired_answers import COLUMNS
from paired_matrix import price
from paired_pipeline import completed, digest, files
from paired_report import compare, summarize
from paired_summary import quantile, rows, write


def load(root, fixture):
    config = json.loads((root / "protocol.json").read_text(encoding="utf8"))
    cases = json.loads((fixture / "questions.json").read_text(encoding="utf8"))
    docs = files(fixture)
    if config["version"] != 1:
        raise ValueError("Unsupported pipeline format")
    if config["questions"] != digest(
        (fixture / "questions.json").read_bytes()
    ) or config["paragraphs"] != digest(json.dumps(docs, sort_keys=True).encode()):
        raise ValueError("Fixture has changed")
    if len(completed(root, cases)) != len(cases) * 3 or not cases:
        raise ValueError("Three independent conditions are required for every question")
    arms = ("auto", "gated", "minimum")
    orders = list(permutations(arms))
    indices = list(range(len(cases)))
    random.Random(config["seed"]).shuffle(indices)
    order = {i: orders[j % len(orders)] for j, i in enumerate(indices)}
    groups = {a: {} for a in arms}
    for path in sorted(root.glob("part-*.csv")):
        for r in rows(path):
            arm = r["arm"]
            i = int(r["case"])
            case = cases[i]
            names = ["project:" + k for k in r["results"].split()]
            if r["oversize_id"]:
                names.append(r["oversize_id"])
            bodies = [docs[k] for k in names]
            h = digest(
                json.dumps([config["model"], case, bodies], sort_keys=True).encode()
            )
            gold = case["gold"]
            if (
                h != r["digest"]
                or order[i][int(r["position"])] != arm
                or len(names) != int(r["delivered"])
                or len(set(names)) != len(names)
                or int(r["rank"]) != (names.index(gold) + 1 if gold in names else 0)
                or int(r["reads"]) < 0
                or bool(int(r["reads"])) != bool(r["oversize_id"])
                or not 0 < int(r["wire_tokens"]) <= config["budget"]
                or arm == "auto"
                and r["judge"] != "skip"
                or not 1 <= int(r["attempt"]) <= 3
                or not 1 <= int(r["generation_attempts"]) <= 3
            ):
                raise ValueError("Prompt, hit, order or accounting mismatch")
            values = {
                k: int(r[k])
                for k in [
                    *COLUMNS[7:],
                    "em",
                    "case",
                    "article",
                    "rank",
                    "wire",
                    "reads",
                    "position",
                ]
            }
            groups[arm][i] = dict(
                r,
                **values,
                seconds=float(r["generation_s"]),
                ms=float(r["lookup_ms"]),
                char_f1=float(r["char_f1"]),
                wall=float(r["wall_s"]),
            )
    return groups


def time_contrast(a, b, draws):
    grouped = defaultdict(list)
    for i, x in sorted(a.items()):
        grouped[x["article"]].append(x["wall"] - b[i]["wall"])
    blocks = [(len(t), sum(t)) for t in grouped.values()]
    rand = random.Random(20261228)
    samples = []
    for _ in range(draws):
        n, total = map(sum, zip(*rand.choices(blocks, k=len(blocks))))
        samples.append(total / n)
    return dict(
        wall_s_per_question=round(sum(s for _, s in blocks) / len(a), 4),
        wall_s_per_question_lo=round(quantile(samples, 0.025), 4),
        wall_s_per_question_hi=round(quantile(samples, 0.975), 4),
    )


def report(groups, rates=None, draws=10000):
    if draws <= 0:
        raise ValueError("Positive draw count required")
    metrics = []
    for name, group in groups.items():
        items = list(group.values())
        data = summarize(name, items)
        elapsed = [r["wall"] for r in items]
        data.update(
            wall_s=round(sum(elapsed), 4),
            wall_p50_s=round(median(elapsed), 4),
            wall_p95_s=round(quantile(elapsed, 0.95), 4),
            wall_p99_s=round(quantile(elapsed, 0.99), 4),
            wall_max_s=round(max(elapsed), 4),
            wall_over_30s=sum(s > 30 for s in elapsed),
            wall_over_60s=sum(s > 60 for s in elapsed),
            wall_s_in_over_60s=round(sum(s for s in elapsed if s > 60), 4),
            generation_over_60s=sum(r["seconds"] > 60 for r in items),
            wire_tokens=sum(r["wire"] for r in items),
            reads=sum(r["reads"] for r in items),
            judge_calls=sum(r["judge"] != "skip" for r in items),
            failed_judgments=sum(r["judge"] == "fallback" for r in items),
            positions_first=sum(r["position"] == 0 for r in items),
            positions_second=sum(r["position"] == 1 for r in items),
            positions_third=sum(r["position"] == 2 for r in items),
            lookup_retries=sum(int(r["attempt"]) - 1 for r in items),
            generation_retries=sum(int(r["generation_attempts"]) - 1 for r in items),
            generation_est_usd=price(data, rates),
        )
        metrics.append(data)
    contrasts = []
    for left, right in [("gated", "auto"), ("minimum", "gated"), ("minimum", "auto")]:
        a, b = groups[left], groups[right]
        c = compare(left, right, a, b, draws)
        c.update(time_contrast(a, b, draws))
        c["same_input_different_em"] = sum(
            x["em"] != b[i]["em"] and x["digest"] == b[i]["digest"]
            for i, x in a.items()
        )
        c["changed_input_left_wins"] = sum(
            x["em"] > b[i]["em"] and x["digest"] != b[i]["digest"] for i, x in a.items()
        )
        c["changed_input_left_losses"] = sum(
            x["em"] < b[i]["em"] and x["digest"] != b[i]["digest"] for i, x in a.items()
        )
        contrasts.append(c)
    return metrics, contrasts


if __name__ == "__main__":
    p = ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("fixture", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument(
        "--rates",
        type=Decimal,
        nargs=4,
        metavar=("INPUT", "CACHE_READ", "CACHE_WRITE", "OUTPUT"),
    )
    a = p.parse_args()
    summary, pairs = report(load(a.root, a.fixture), a.rates)
    a.out.mkdir(exist_ok=False, parents=True)
    write(a.out / "pipeline.csv", summary)
    write(a.out / "pipeline-contrasts.csv", pairs)
