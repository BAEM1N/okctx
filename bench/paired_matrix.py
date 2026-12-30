"""Join resolved retrieval costs to scored answers, without making any model calls."""

import argparse
from decimal import Decimal
from pathlib import Path

from paired_answers import load
from paired_report import compare, summarize, verify
from paired_summary import rows, write


def price(record, rates):
    if rates is None:
        return ""
    if len(rates) != 4 or any(not r.is_finite() or r < 0 for r in rates):
        raise ValueError(
            "Expected four finite, nonnegative USD rates per million tokens"
        )
    fields = ("input", "cache_read", "cache_write", "output")
    usd = sum(record[field] * rate for field, rate in zip(fields, rates, strict=True))
    return format(usd / 1_000_000, ".10f")


def costs(items, records):
    def total(field):
        return sum(int(r[field]) for r in items)

    if len(items) != len(records):
        raise ValueError("Incomplete join")
    states = {"true", "false", "fallback", "cached", "skip", ""}
    for row in items:
        t = records[int(row["case"])]
        if (
            int(row["first_rank"]) not in range(4)
            or int(row["docs"]) != len(row["results"].split())
            or not 0 <= int(row["first_docs"]) <= int(row["docs"]) <= 3
            or not 0 < int(row["first_wire"]) <= int(row["wire_tokens"])
            or not 0 <= int(row["first_tokens"]) <= int(row["tokens"])
            or not 0 <= float(row["first_ms"]) <= t["ms"] + 0.001
            or row["judge"] not in states
            or int(row["reads"]) < 0
            or not int(row["reads"])
            and row["first_rank"] != row["rank"]
        ):
            raise ValueError("Invalid retrieval accounting")
    return dict(
        wire_tokens=total("wire_tokens"),
        first_wire=total("first_wire"),
        body_tokens=total("tokens"),
        docs=total("docs"),
        first_hit3=sum(int(i["first_rank"]) > 0 for i in items),
        reads=total("reads"),
        first_lookup_s=round(sum(float(i["first_ms"]) for i in items) / 1000, 4),
        calls=sum(i["judge"] in ("true", "false", "fallback") for i in items),
        failed=sum(i["judge"] == "fallback" for i in items),
    )


def matrix(fixture, answers, model, specs, rates=None):
    requests, manifest = load(fixture, specs, model)
    arms, unique = verify(answers)
    if requests.keys() != unique.keys() or len(arms) != len(specs):
        raise ValueError("Inputs do not match the scored comparison")
    for i, name, digest, rank, ms in manifest:
        paired = arms.get(name, {}).get(i)
        if (
            not paired
            or digest != paired["digest"]
            or int(rank) != paired["rank"]
            or float(ms) != paired["ms"]
            or requests[digest][1]["article"] != paired["article"]
            or paired["model"] != "deepseek-v4.1-flash-eco"
        ):
            raise ValueError("Retrieval order, article, model or lookup changed")
    methods = []
    for spec in specs:
        name, path = spec.split("=", 1)
        metrics = summarize(name, arms[name].values())
        source = name.split("_", 1)[0]
        methods.append(
            dict(
                **metrics,
                source=source if source in ("fresh", "memo") else "prior",
                **costs(rows(Path(path)), arms[name]),
                generation_est_usd=price(metrics, rates),
                serial_sum_s=round(metrics["generation_s"] + metrics["lookup_s"], 3),
            )
        )
    return arms, methods


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("fixture", type=Path)
    p.add_argument("answers", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument(
        "arms", nargs="+", help="same name=resolved.csv arguments as paired_answers.py"
    )
    p.add_argument("--model", required=True)
    p.add_argument(
        "--rates",
        type=Decimal,
        nargs=4,
        metavar=("INPUT", "CACHE_READ", "CACHE_WRITE", "OUTPUT"),
        help="Optional generator USD per million tokens, excludes embedding and decisions",
    )
    p.add_argument(
        "--compare", action="append", nargs=2, metavar=("LEFT", "RIGHT"), default=[]
    )
    a = p.parse_args()
    arms, metrics = matrix(a.fixture, a.answers, a.model, a.arms, a.rates)
    contrasts = [
        compare(left, right, arms[left], arms[right], 10000)
        for left, right in a.compare
    ]
    a.out.mkdir(exist_ok=False, parents=True)
    write(a.out / "qa-methods.csv", metrics)
    if contrasts:
        write(a.out / "qa-contrasts.csv", contrasts)


if __name__ == "__main__":
    main()
