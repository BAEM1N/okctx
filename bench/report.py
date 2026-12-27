"""Check coverage and print Hit@1 / Hit@3 counts for benchmark CSV files."""

import csv
import sys
from collections import defaultdict
from pathlib import Path

groups = defaultdict(dict)
for path in sys.argv[1:]:
    with Path(path).open(encoding="utf8", newline="") as f:
        rows = csv.reader(f)
        assert next(rows) == [
            "tool",
            "lang",
            "group",
            "expected",
            "first",
            "second",
            "third",
        ]
        for tool, lang, group, expected, first, second, third in rows:
            key = (tool, group)
            assert expected not in groups[key], (key, expected)
            results = [doc for doc in [first, second, third] if doc]
            assert len(results) == len(set(results))
            groups[key][expected] = (lang, first == expected, expected in results)

labels = {}
for lang, source in [("ko", "cases.txt"), ("en", "cases.en.txt")]:
    for line in (
        Path(__file__).with_name(source).read_text(encoding="utf8").splitlines()
    ):
        labels[f"doc{len(labels):02d}"] = lang

print("tool group ko@1/3 en@1/3 all@1/3")
for (tool, group), rows in groups.items():
    assert {doc: row[0] for doc, row in rows.items()} == labels, (tool, group)
    counts = []
    for language in ("ko", "en", "all"):
        subset = [row for row in rows.values() if language in (row[0], "all")]
        counts.append("/".join(str(sum(row[k] for row in subset)) for k in (1, 2)))
    print(tool, group, *counts)
