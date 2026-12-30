"""Create nested MIRACL Korean fixtures from local corpus shards, dev topics and qrels."""

import argparse
import gzip
import json
import random
import re
import shutil
from pathlib import Path

SIZES = (1000, 10000, 100000, 500000, 1486752)


def build(corpus, topics, qrels, root, sizes):
    questions = dict(
        line.split("\t", 1) for line in topics.read_text(encoding="utf-8").splitlines()
    )
    relevant = set()
    for line in qrels.read_text(encoding="utf-8").splitlines():
        q, _, doc, grade = line.split()
        if q in questions and int(grade) > 0:
            relevant.add(doc)
    if len(questions) != 213 or len(relevant) != 503:
        raise ValueError("Expected MIRACL Korean development labels")
    root.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(topics, root / "topics.tsv")
    shutil.copyfile(qrels, root / "qrels.tsv")
    order = random.Random(42).sample(range(SIZES[-1]), SIZES[-2] + len(relevant))
    positions = {k: i for i, k in enumerate(order)}
    index = 0
    counts = dict.fromkeys(sizes, 0)
    negatives = dict.fromkeys(sizes, 0)
    # Match the evaluated fixtures. Among the first N random draws retain
    # the first N - 503 non-positives in corpus order, plus all positives.
    seen = set()
    for n in range(3):
        with gzip.open(corpus / f"docs-{n}.jsonl.gz") as stream:
            for line in stream:
                x = json.loads(line)
                key = x["docid"]
                if not re.fullmatch(r"[0-9]+#[0-9]+", key):
                    raise ValueError("Invalid document ID")
                positive = key in relevant
                if positive:
                    seen.add(key)
                targets = [
                    size
                    for size in counts
                    if size == SIZES[-1]
                    or positive
                    or (
                        positions.get(index, SIZES[-1]) < size
                        and negatives[size] < size - len(relevant)
                    )
                ]
                if targets:
                    title = x["title"]
                    body = x["text"]
                    meta = json.dumps(
                        {
                            "type": "Reference",
                            "title": title,
                            "description": body[:160],
                        },
                        ensure_ascii=False,
                    )
                    meta = re.sub(r"[\x7f-\x9f]", lambda m: f"\\u{ord(m[0]):04x}", meta)
                    content = f"---\n{meta}\n---\n# {title}\n\n{body}\n"
                    for size in targets:
                        folder = root / str(size) / "wiki" / str(index // 1000)
                        folder.mkdir(parents=True, exist_ok=True)
                        with (folder / (key.replace("#", "_") + ".md")).open(
                            "x", encoding="utf-8", newline="\n"
                        ) as f:
                            f.write(content)
                        counts[size] += 1
                        negatives[size] += int(not positive)
                index += 1
    if seen != relevant or index != SIZES[-1] or any(k != v for k, v in counts.items()):
        raise ValueError("Incomplete fixture")
    print(counts)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for arg in ["corpus", "topics", "qrels", "root"]:
        p.add_argument(arg, type=Path)
    p.add_argument("--sizes", nargs="+", type=int, choices=SIZES, default=[1000])
    a = p.parse_args()
    build(a.corpus, a.topics, a.qrels, a.root, a.sizes)
