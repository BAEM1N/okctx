"""Counterfactual Jev route thresholds. This is a diagnostic on an existing paired run.

The reading policy and depth must be fixed. Reuse actual ordered-evidence
answers. Do not impute latency from runs made with different policies.
"""

import argparse
from pathlib import Path
from paired_routes_answers import paired_inputs
from paired_routes_report import ARMS, verify
from paired_summary import rows, write

THRESHOLDS = (0.50, 0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90, 0.95, 1.0)


def replay(tables, arms, threshold):
    chosen = []
    scores = []
    used = 0
    for i, x in sorted(tables["live"].items()):
        if x["source"] != "live" or x["proposed"] not in ("bm25", "semantic", "hybrid"):
            raise ValueError("Require explicit paired routing decisions")
        label = x["proposed"] if float(x["route_score"]) >= threshold else "adaptive"
        used += int(label != "adaptive")
        r = tables[label][i]
        s = arms[label][i]
        if threshold == 0.75 and (
            any(
                x[k] != r[k]
                for k in ("results", "rank", "response", "wire_tokens", "mode")
            )
            or arms["live"][i]["digest"] != s["digest"]
        ):
            raise ValueError(
                "The measured route does not reproduce at the anchor threshold"
            )
        chosen.append(r)
        scores.append(s)
    n = len(chosen)
    return dict(
        threshold=f"{threshold:.2f}",
        n=n,
        accepted=used,
        defaulted=n - used,
        **{
            k: sum(v["mode"] == k for v in chosen)
            for k in ("bm25", "semantic", "hybrid")
        },
        hit1=sum(r["rank"] == 1 for r in chosen),
        hit3=sum(r["rank"] > 0 for r in chosen),
        em=sum(s["em"] for s in scores),
        char_f1=round(sum(s["char_f1"] for s in scores) / n, 5),
        wire_tokens=sum(r["wire_tokens"] for r in chosen),
        generation_tokens=sum(s["total"] for s in scores),
    )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("qa", "live", "memo", "answers", "out"):
        p.add_argument(name, type=Path)
    p.add_argument("--model", required=True)
    a = p.parse_args()
    arms, _ = paired_inputs(a.qa, a.live, a.memo, a.answers, a.model)
    tables = verify(
        {k: rows((a.memo if k == "memo" else a.live) / (k + ".csv")) for k in ARMS}, 460
    )
    report = [replay(tables, arms, t) for t in THRESHOLDS]
    write(a.out, report)


if __name__ == "__main__":
    main()
