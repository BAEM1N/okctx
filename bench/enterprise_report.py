"""Recompute the EnterpriseRAG-Bench tables from enterprise.csv. Python 3.10+, no network."""
import csv
import random
import statistics as st
from pathlib import Path

rows = list(csv.DictReader(Path(__file__).with_name("enterprise.csv").open(encoding="utf8")))
data = {}
for r in rows:
    tokens = sum(int(r[k]) for k in ("input_tokens", "cached_tokens", "output_tokens"))
    data.setdefault(r["method"], {})[r["question"]] = (int(r["correct"]), tokens, float(r["seconds"]))

print("method,questions,correct_pct,mean_tokens,median_tokens,median_seconds")
for name, x in data.items():
    v = list(x.values())
    print(name, len(v), f"{100 * st.mean(a[0] for a in v):.1f}", round(st.mean(a[1] for a in v)),
          round(st.median(a[1] for a in v)), round(st.median(a[2] for a in v), 1), sep=",")


def paired(a, b):
    """Differences on shared questions with 95% bootstrap intervals."""
    d = [(data[a][q], data[b][q]) for q in sorted(data[a].keys() & data[b].keys())]
    diff = lambda s: 100 * st.mean(x[0] - y[0] for x, y in s)
    saving = lambda s: 100 * (1 - sum(x[1] for x, _ in s) / sum(y[1] for _, y in s))
    rng = random.Random(1)
    samples = [rng.choices(d, k=len(d)) for _ in range(5000)]
    low_high = lambda f: "[{:.1f}, {:.1f}]".format(*(sorted(map(f, samples))[i] for i in (125, 4874)))
    print(f"{a} vs {b}: n={len(d)} accuracy {diff(d):+.1f}pp {low_high(diff)}, "
          f"tokens saved {saving(d):.1f}% {low_high(saving)}")


print()
for other in ("grep_agent", "qmd_agent", "okctx_before_agent"):
    paired("okctx_agent", other)
for other in ("fts5_top3", "okctx_before_top3"):
    paired("okctx_top3", other)
