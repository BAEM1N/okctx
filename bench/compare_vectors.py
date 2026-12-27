"""Rank the same 40 documents using the reference CPU encoders."""

import csv
import sys
from pathlib import Path

import numpy as np

from encoder import Encoder

data = []
for lang, source in [("ko", "cases.txt"), ("en", "cases.en.txt")]:
    for line in (
        Path(__file__).with_name(source).read_text(encoding="utf8").splitlines()
    ):
        title, desc, question, short = line.split("|")
        data.append((title, desc, question, lang))

writer = csv.writer(sys.stdout, lineterminator="\n")
writer.writerow(["tool", "lang", "group", "expected", "first", "second", "third"])
for model in ("gemma", "qwen"):
    enc = Encoder(sys.argv[1], model)
    docs = np.stack([enc.encode(desc, title) for title, desc, *_ in data])
    for i, (_, _, question, lang) in enumerate(data):
        scores = docs @ enc.encode(question)
        top = np.argsort(-scores, kind="stable")[:3]
        writer.writerow(
            [model, lang, "question", f"doc{i:02d}", *[f"doc{j:02d}" for j in top]]
        )
    del enc
