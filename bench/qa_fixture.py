"""Convert KorQuAD v1.0 dev to a blind Markdown corpus. Labels stay outside the wiki."""

import argparse
import hashlib
import json
import random
from pathlib import Path


def build(source, root, extra=None):
    raw = source.read_bytes()
    assert (
        hashlib.sha256(raw).hexdigest()
        == "25ffeb51e6c51ec02c071b60a10188e10005c144110f0d876b26079d80a35bdf"
    )
    wiki = root / "wiki"
    wiki.mkdir(parents=True, exist_ok=False)
    items = []
    queries = []
    rng = random.Random(42)
    for article in json.loads(raw)["data"]:
        pool = []
        for p in article["paragraphs"]:
            key = f"p{len(items):05}.md"
            items.append((key, article["title"], p["context"]))
            for q in p["qas"]:
                pool.append(
                    {
                        "id": q["id"],
                        "query": q["question"],
                        "answers": [a["text"] for a in q["answers"]],
                        "gold": "project:" + key,
                    }
                )
        queries.append(rng.choice(pool))
    rng.shuffle(queries)
    if extra:
        for line in extra.read_text(encoding="utf8").splitlines():
            x = json.loads(line)
            items.append((f"x{len(items):05}.md", x["title"], x["text"]))
    for key, title, text in items:
        m = json.dumps(
            {"type": "Reference", "title": title, "description": text[:160]},
            ensure_ascii=False,
        )
        (wiki / key).write_bytes(f"---\n{m}\n---\n# {title}\n\n{text}\n".encode())
    (root / "questions.json").write_text(
        json.dumps(queries, ensure_ascii=False), encoding="utf8"
    )
    print(len(items), len(queries))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("source", type=Path)
    p.add_argument("root", type=Path)
    p.add_argument("--extra", type=Path)
    args = p.parse_args()
    build(args.source, args.root, args.extra)
