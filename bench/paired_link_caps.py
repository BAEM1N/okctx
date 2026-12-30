"""Compare caps on the same source pairs and keep label checks grouped by cohort."""

import argparse
from pathlib import Path
from paired_links import exact_p
from paired_summary import rows, write


def compute(original, limited):
    methods = {
        "bm25": lambda i: original / f"{i}-plain.csv",
        "links": lambda i: original / f"{i}-reuse.csv",
        "one": lambda i: limited / f"{i}-n1.csv",
        "two": lambda i: limited / f"{i}-n2.csv",
    }
    table = []
    raw = {k: [rows(get(i)) for i in range(10)] for k, get in methods.items()}
    for label, idx in [("dev", [0]), ("cohort9", [9]), ("pooled", range(1, 10))]:
        for h in (0, 2, 3, 4):
            data = {}
            for k, v in raw.items():
                vals = []
                for i in idx:
                    assert len(v[i]) == 120
                    for num, row in enumerate(v[i]):
                        assert [
                            int(row[t])
                            for t in ["case", "depth", "hops", "required", "sent"]
                        ] == [num, int(k != "bm25"), 2 + num // 40, 2 + num // 40, 5]
                        assert len(set(row["results"].split())) == 5
                        if h and int(row["hops"]) != h:
                            continue
                        vals.append(row)
                data[k] = vals
            for method, vals in data.items():
                prior = data["bm25"]

                def complete(x):
                    return int(x["found"]) == int(x["required"])

                gained = lost = 0
                for a, b in zip(prior, vals, strict=True):
                    assert a["results"].split()[:2] == b["results"].split()[:2]
                    if complete(a) != complete(b):
                        if complete(a):
                            lost += 1
                        else:
                            gained += 1
                table.append(
                    dict(
                        split=label,
                        hops=h or "all",
                        arm=method,
                        n=len(vals),
                        complete=sum(complete(r) for r in vals),
                        any_support=sum(int(r["found"]) > 0 for r in vals),
                        slots_found=sum(int(r["found"]) for r in vals),
                        slots_required=sum(int(r["required"]) for r in vals),
                        wire_tokens=sum(int(r["tokens"]) for r in vals),
                        gained=gained,
                        lost=lost,
                        exact_p=format(exact_p(gained, lost), ".7g"),
                    )
                )
    return table


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for k in ["original", "limited", "out"]:
        p.add_argument(k, type=Path)
    a = p.parse_args()
    write(a.out, compute(a.original, a.limited))
