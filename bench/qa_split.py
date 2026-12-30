"""Disjoint KorQuAD questions and gold paragraphs for evidence-policy evaluation."""

import argparse
import hashlib
import json
import random
from pathlib import Path


def split(source, previous, out):
    raw = source.read_bytes()
    if (
        hashlib.sha256(raw).hexdigest()
        != "25ffeb51e6c51ec02c071b60a10188e10005c144110f0d876b26079d80a35bdf"
    ):
        raise ValueError("Expected KorQuAD v1.0 development JSON")
    prior = json.loads(previous.read_text(encoding="utf8"))
    old_ids = {q["id"] for q in prior}
    old_docs = {q["gold"] for q in prior}
    used = {" ".join(q["query"].split()) for q in prior}
    rng = random.Random(20261228)
    examples = []
    pos = 0
    for article, data in enumerate(json.loads(raw)["data"]):
        groups = []
        for paragraph in data["paragraphs"]:
            key = f"project:p{pos:05}.md"
            pos += 1
            if key in old_docs:
                continue
            group = []
            for q in paragraph["qas"]:
                norm = " ".join(q["question"].split())
                if norm in used or q["id"] in old_ids or not q["answers"]:
                    continue
                used.add(norm)
                group.append(
                    {
                        "id": q["id"],
                        "article": article,
                        "gold": key,
                        "query": q["question"],
                        "answers": [a["text"] for a in q["answers"]],
                    }
                )
            if group:
                rng.shuffle(group)
                groups.append(group)
        if sum(map(len, groups)) < 4:
            continue
        rng.shuffle(groups)
        ordered = [g[i] for i in range(4) for g in groups if i < len(g)]
        examples.extend(ordered[:4])
    rng.shuffle(examples)
    assert len(examples) == len({q["id"] for q in examples}) == 460
    assert not {q["gold"] for q in examples} & old_docs
    out.parent.mkdir(exist_ok=True, parents=True)
    with out.open("x", encoding="utf8") as f:
        json.dump(examples, f, ensure_ascii=False)
    print(
        "questions",
        len(examples),
        "articles",
        len({q["article"] for q in examples}),
        "paragraphs",
        len({q["gold"] for q in examples}),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ["source", "previous", "out"]:
        parser.add_argument(arg, type=Path)
    a = parser.parse_args()
    split(a.source, a.previous, a.out)
