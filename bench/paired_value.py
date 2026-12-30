"""Estimate whether reduced generation spend can pay for the judge, offline.

The input is one checked matrix (same documents and questions for every arm).
Only use a meter delta covering exactly the selected policies. Do not assign
a pooled meter charge to individual policies in proportion to request counts.
"""

from argparse import ArgumentParser
from decimal import Decimal
from pathlib import Path

from paired_matrix import price
from paired_summary import rows, write

FIELDS = ("input", "cache_read", "cache_write", "output")


def estimate(metrics, baseline, policies, rates, calls, judge_usd):
    chosen = [baseline, *policies]
    by_method = {r["method"]: r for r in metrics}
    if (
        not policies
        or len(set(chosen)) != len(chosen)
        or len(metrics) != len(by_method)
        or not set(chosen) <= by_method.keys()
    ):
        raise ValueError("Provide distinct names from one method matrix")
    if not judge_usd.is_finite() or judge_usd < 0 or calls <= 0:
        raise ValueError(
            "Expected a finite nonnegative charge and a positive call count"
        )

    def settings(name):
        r = by_method[name]
        usage = {k: int(r[k]) for k in FIELDS}
        n = int(r["n"])
        count = int(r["calls"])
        if (
            min(usage.values()) < 0
            or sum(usage.values()) != int(r["total"])
            or n <= 0
            or not 0 <= count <= n
            or int(r["failed"])
            or not 0 <= int(r["em"]) <= n
            or not 0 <= int(r["hit3"]) <= n
            or not 0 < int(r["articles"]) <= n
        ):
            raise ValueError(f"Incomplete or inconsistent measurements for {name}")
        if rates is None:
            raise ValueError("Supply answer generation rates")
        return Decimal(price(usage, rates))

    base = by_method[baseline]
    fee = {name: settings(name) for name in chosen}
    if int(base["calls"]) or any(
        int(by_method[name][field]) != int(base[field])
        for name in policies
        for field in ("articles", "n")
    ):
        raise ValueError("Use a judge-free reference on the same fixture")
    if (
        any(int(by_method[p]["calls"]) <= 0 for p in policies)
        or sum(int(by_method[p]["calls"]) for p in policies) != calls
    ):
        raise ValueError("Meter count does not match successful decisions")

    def compare(group, label):
        k = len(group)

        def total(field):
            return sum(int(by_method[name][field]) for name in group)

        def delta(field):
            return total(field) - k * int(base[field])

        count = total("calls")
        reference = k * fee[baseline]
        generation = sum(fee[name] for name in group)
        saved = reference - generation
        # No split across methods. The comparison repeats the same reference
        # once per method. These are equivalent-use estimates, not extra bills.
        measured = count == calls
        return dict(
            method=label,
            reference=baseline,
            conditions=k,
            questions_per_condition=int(base["n"]),
            judge_calls=count,
            em_delta=delta("em"),
            hit3_delta=delta("hit3"),
            generation_tokens_delta=delta("total"),
            reference_generation_usd=f"{reference:.10f}",
            generation_usd=f"{generation:.10f}",
            generation_saved_usd=f"{saved:.10f}",
            break_even_usd_per_call=f"{saved / count:.12f}" if saved >= 0 else "",
            judge_meter_usd=f"{judge_usd:.10f}" if measured else "",
            net_saved_usd=f"{saved - judge_usd:.10f}" if measured else "",
        )

    result = [compare([name], name) for name in policies]
    if len(policies) > 1:
        result.append(compare(policies, "pooled"))
    return result


def main():
    p = ArgumentParser(description=__doc__)
    p.add_argument("methods", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--reference", required=True)
    p.add_argument("--policies", nargs="+", required=True)
    p.add_argument(
        "--rates",
        type=Decimal,
        nargs=4,
        required=True,
        help="Generation USD per million input, cache read, cache write and output tokens",
    )
    p.add_argument("--judge-calls", type=int, required=True)
    p.add_argument("--judge-usd", type=Decimal, required=True)
    args = p.parse_args()
    write(
        args.out,
        estimate(
            rows(args.methods),
            args.reference,
            args.policies,
            args.rates,
            args.judge_calls,
            args.judge_usd,
        ),
    )


if __name__ == "__main__":
    main()
