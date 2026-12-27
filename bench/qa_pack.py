"""Add Qwen passage counts to anonymized, per-question retrieval traces."""

import argparse
import csv
import json
from functools import lru_cache
from pathlib import Path

from tokenizers import Tokenizer

p = argparse.ArgumentParser()
p.add_argument("root", type=Path)
p.add_argument("tokenizer", type=Path)
p.add_argument("out", type=Path)
p.add_argument("files", nargs="+", type=Path)
a = p.parse_args()
tok = Tokenizer.from_file(str(a.tokenizer))


@lru_cache(maxsize=2048)
def count(doc):
    assert Path(doc).name == doc and doc.endswith(".md")
    body = (a.root / "wiki" / doc).read_text(encoding="utf8").split("\n---\n", 1)[1]
    return len(tok.encode(body, add_special_tokens=False).ids)


qs = json.loads((a.root / "questions.json").read_text(encoding="utf8"))
with a.out.open("w", newline="", encoding="utf8") as f:
    w = csv.DictWriter(
        f,
        fieldnames=[
            "case",
            "mode",
            "rank",
            "ms",
            "results",
            "tokens3",
            "verdict",
            "judge_ms",
            "confidence",
        ],
        lineterminator="\n",
    )
    w.writeheader()
    for file in a.files:
        with file.open(encoding="utf8") as src:
            for row in csv.DictReader(src):
                hits = row["results"].split()
                gold = qs[int(row["case"])]["gold"].split(":")[1]
                assert int(row["rank"]) == (hits.index(gold) + 1 if gold in hits else 0)
                row["tokens3"] = sum(count(k) for k in hits[:3])
                w.writerow(row)
