"""Check repeat lookups across fresh CLI sessions with local, unexpired Jev decisions.

Split an existing public route test into disjoint windows that fit the 128-key
query cache. No credentials are used. Work only on copies of the catalog.
"""

import argparse
from contextlib import ExitStack
from pathlib import Path
from statistics import median
import csv
import hashlib
import json
import random
import time

from tokenizers import Tokenizer

from paired_routes import measure, open_stream
from paired_summary import quantile, rows, write


def check(item, original, warm):
    for k in (
        "rank",
        "results",
        "mode",
        "proposed",
        "depth",
        "route_score",
        "response",
        "wire_tokens",
        "followups",
    ):
        if str(item[k]) != str(original[k]):
            raise ValueError("Changed on replay: " + k)
    if item["source"] != (
        "cache" if original["source"] == "live" else original["source"]
    ):
        raise ValueError("Unexpected decision path")
    if item["encoded"] != int(not warm and item["mode"] != "bm25"):
        raise ValueError("Unexpected embedding work")


def summary(items, label):
    def total(k):
        return sum(r[k] for r in items)

    times = [r["ms"] for r in items]
    first = [r["ms"] + r["launch_ms"] for r in items if r["first"]]
    return dict(
        phase=label,
        n=len(items),
        windows=len(first),
        matches=len(items),
        hit1=sum(r["rank"] == 1 for r in items),
        hit3=sum(bool(r["rank"]) for r in items),
        cached_decisions=sum(r["source"] == "cache" for r in items),
        encoded=total("encoded"),
        wire_tokens=total("wire_tokens"),
        p50_ms=round(median(times), 4),
        p95_ms=round(quantile(times, 0.95), 4),
        first_with_launch_ms=round(median(first), 4),
        launch_ms=round(total("launch_ms"), 4),
        request_s=round(total("ms") / 1000, 5),
        with_launch_s=round((total("ms") + total("launch_ms")) / 1000, 5),
    )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("exe", "fixture", "tokenizer", "live", "output"):
        p.add_argument(name, type=lambda s: Path(s).resolve())
    p.add_argument("--sha256", required=True)
    a = p.parse_args()
    a.exe = a.exe.resolve(strict=True)
    raw = (a.fixture / "questions.json").read_bytes()
    if hashlib.sha256(raw).hexdigest() != a.sha256:
        raise ValueError("Fixture changed")
    cases = json.loads(raw)
    source = rows(a.live / "live.csv")
    if len(source) != 460 or sorted(int(r["case"]) for r in source) != list(
        range(len(cases))
    ):
        raise ValueError("Expected the complete live run")
    orig = {int(r["case"]): r for r in source}
    order = list(range(len(cases)))
    random.Random(20261229).shuffle(order)
    if any(int(orig[k]["order"]) != i + 1 for i, k in enumerate(order)):
        raise ValueError("Live question order changed")
    db = a.live / "live/cache/search.sqlite3"
    tk = Tokenizer.from_file(str(a.tokenizer))
    tk.no_padding()
    tk.no_truncation()
    phases = ("decision_only", "decision_and_vector")
    a.output.mkdir(parents=True, exist_ok=False)
    records = {name: [] for name in phases}
    with (a.output / "windows.csv").open(
        "x", newline="", encoding="utf8", buffering=1
    ) as f:
        writer = None
        for idx, start in enumerate(range(0, len(cases), 128)):
            a.out = a.output / str(idx)
            for warm, phase in enumerate(phases):
                with ExitStack() as stack:
                    p, reader, launch = open_stream(
                        a, stack, "memo", db, reopen=bool(warm), timed=True
                    )
                    begin = time.perf_counter()
                    for i, k in enumerate(order[start : start + 128]):
                        item = measure(a, p, reader, "memo", cases[k], tk)
                        check(item, orig[k], warm)
                        item.pop("results")
                        rec = dict(
                            window=idx,
                            case=k,
                            phase=phase,
                            first=int(i == 0),
                            launch_ms=launch if i == 0 else 0,
                            **item,
                        )
                        records[phase].append(rec)
                        if writer is None:
                            writer = csv.DictWriter(f, list(rec), lineterminator="\n")
                            writer.writeheader()
                        writer.writerow(rec)
                    print(idx, phase, round(time.perf_counter() - begin, 3), flush=True)
    write(a.output / "route-windows.csv", [summary(records[k], k) for k in phases])


if __name__ == "__main__":
    main()
