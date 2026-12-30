"""A/B repeated Jev and query-vector hits on immutable local catalog windows.

Linux only. Run after paired_route_blocks.py while the decisions are valid.
Subprocesses have no API key. Measure the two executables in alternating order.
"""

import argparse
import hashlib
import json
import re
import tempfile
from contextlib import ExitStack
from pathlib import Path
from statistics import median

from paired_fresh import clone, request
from paired_routes import open_stream, route
from paired_summary import quantile, rows, write


def test_batch(a, idx, batch, exe, name, position, cases):
    a.exe = exe
    expected = a.windows / str(idx) / "memo"
    with tempfile.TemporaryDirectory(dir=a.output) as tmp, ExitStack() as stack:
        a.out = Path(tmp)
        folder = a.out / "memo"
        (folder / "cache").mkdir(parents=True)
        db = folder / "cache/search.sqlite3"
        clone(expected / "cache/search.sqlite3", db)
        # Never load settings from a previous run as executable instructions.
        (folder / "settings.json").write_text(
            json.dumps(dict(mode="adaptive", model="gemma", threads=2))
        )
        p, reader, launch = open_stream(a, stack, "memo", db, reopen=True, timed=True)
        values = []
        for j, item in enumerate(batch):
            i = int(item["case"])
            _, raw, ms, log = request(p, reader, cases[i]["query"])
            decision = route(log, "memo")
            if (
                decision["source"] != "cache"
                or decision["encoded"]
                or decision["mode"] != item["mode"]
            ):
                raise ValueError("Require warm route and query hits")
            if (
                hashlib.sha256(raw).hexdigest() != item["response"]
                or "hnsw: hit candidates=" not in log
            ):
                raise ValueError("Unexpected graph path or response")
            hit = int("source=stream" in log)
            if hit != int(j > 0 and name == "after"):
                raise ValueError("Unexpected graph reuse")
            values.append(
                dict(case=i, request_ms=round(ms, 5), stream=hit, first=int(j == 0))
            )
        status = Path(f"/proc/{p.pid}/status").read_text()
        peak = int(re.search(r"^VmHWM:\s+(\d+)", status, re.M)[1])
        return dict(
            window=idx,
            arm=name,
            position=position,
            queries=len(values),
            matches=len(values),
            pages_reused=sum(v["stream"] for v in values),
            launch_ms=launch,
            first_ms=values[0]["request_ms"],
            p50_ms=round(median(v["request_ms"] for v in values), 4),
            p95_ms=quantile([v["request_ms"] for v in values]),
            sum_ms=round(sum(v["request_ms"] for v in values), 4),
            peak_kib=peak,
        ), values


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "fixture", "windows", "output"):
        p.add_argument(name, type=lambda s: Path(s).resolve())
    p.add_argument("--rounds", type=int, default=3)
    a = p.parse_args()
    if not 1 <= a.rounds <= 20:
        p.error("choose 1..20 rounds")
    cases = json.loads((a.fixture / "questions.json").read_text(encoding="utf8"))
    records = [
        r
        for r in rows(a.windows / "windows.csv")
        if r["phase"] == "decision_and_vector"
    ]
    if len(records) != 460 or sorted(int(v["case"]) for v in records) != list(
        range(len(cases))
    ):
        raise ValueError("Expected 460 questions")
    a.output.mkdir(parents=True, exist_ok=False)
    times = []
    reports = []
    for r in range(a.rounds):
        for w in range(4):
            batch = [x for x in records if int(x["window"]) == w]
            if len(batch) != min(128, 460 - w * 128):
                raise ValueError("Unexpected window size")
            both = [(a.before, "before"), (a.after, "after")]
            if (r + w) % 2:
                both.reverse()
            for pos, (exe, label) in enumerate(both):
                record, values = test_batch(a, w, batch, exe, label, pos, cases)
                reports.append(dict(run=r, **record))
                times.extend(
                    [
                        dict(run=r, window=w, arm=label, position=pos, **v)
                        for v in values
                    ]
                )
            print(r, w, *(x["sum_ms"] for x in reports[-2:]), flush=True)
    write(a.output / "graph-pages.csv", reports)
    write(a.output / "graph-requests.csv", times)
    agg = []
    for name in ("before", "after"):
        g = [v for v in reports if v["arm"] == name]
        t = [v["request_ms"] for v in times if v["arm"] == name]
        agg.append(
            dict(
                arm=name,
                streams=len(g),
                queries=len(t),
                matches=sum(v["matches"] for v in g),
                pages_reused=sum(v["pages_reused"] for v in g),
                first_p50_ms=round(median(v["first_ms"] for v in g), 4),
                p50_ms=round(median(t), 4),
                p95_ms=quantile(t),
                sum_s=round(sum(t) / 1000, 5),
                median_peak_kib=median(v["peak_kib"] for v in g),
                max_peak_kib=max(v["peak_kib"] for v in g),
            )
        )
    write(a.output / "graph-page-summary.csv", agg)


if __name__ == "__main__":
    main()
