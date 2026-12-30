#!/usr/bin/env python3
"""Measure optional watch --once --warm against plain watch --once on one CLI.

Requires paired_context.py, paired_paths.py, Linux, Python 3.11+, a C compiler
and SQLite headers. No external packages or model calls. Run one copy at a time.

  nice -n 15 python3 paired_warm.py --binary ./okctx --out warm-run

Use an empty output directory. Allow about 800 MiB for synthetic documents,
private caches, a compiled timing helper, raw timings and reports at defaults.
Only a generated corpus in the new output directory is edited. --fixtures
optionally checks its initial contents against a previous paired_context.py run.
All results include process startup unless explicitly marked stream. "First"
means an empty application cache, with the OS page cache retained.
"""
import argparse
import json
import math
import os
import random
import statistics
import subprocess
import sys
from pathlib import Path

if __package__:
    from . import paired_context as c
    from . import paired_paths as paths
else:
    import paired_context as c
    import paired_paths as paths

CASES = ["bm25_common", "bm25_rare", "under_32", "under_half", "under_half_rare",
         "focus_hit", "focus_duplicate", "focus_in_folder"]
LABELS = c.LABELS
SEED = 2731


def standalone(probe, cli, root, label, args):
    cmd = [str(probe), "run", str(cli), *args]
    p = subprocess.run(cmd, cwd=root / label, env=c.env(root, label),
                       capture_output=True, stdin=subprocess.DEVNULL)
    if p.returncode:
        raise RuntimeError((args, p.returncode, p.stderr[:400]))
    ns, kib, us = map(int, p.stderr.split())
    return p.stdout, dict(ms=ns / 1e6, rss_kib=kib, cpu_ms=us / 1e3)


def snapshot(root, label):
    info = c.status(root, label)
    db = c.open_cache(root, label)
    try:
        info.update(titles=c.title_count(db), terms=0, posting_bytes=0, eligible=0)
        table = db.execute("SELECT 1 FROM sqlite_master WHERE name='prepared_terms_v1'").fetchone()
        if table:
            count, total, eligible = db.execute(
                "SELECT count(*),coalesce(sum(length(packed)),0),"
                "coalesce(sum(revision=?),0) FROM prepared_terms_v1", (info["revision"],)
            ).fetchone()
            c.require(count <= 128 and total <= 4 * 1024**2, "Preparation exceeded limits")
            info.update(terms=count, posting_bytes=total, eligible=eligible)
    finally:
        db.close()
    return info


def watch(probe, cli, root, label, n, warm):
    output, usage = standalone(probe, cli, root, label, ["watch", "--once"] + ["--warm"] * warm)
    info = snapshot(root, label)
    obj = json.loads(output)
    c.require(obj["kind"] == ("prepared" if warm else "checked"), "Unexpected watch output")
    c.require(obj["revision"] == info["revision"] and obj["scope"] == "project", "Revision mismatch")
    if warm:
        c.require(obj["documents"] == n and info["titles"] == n, "Incomplete title index")
        c.require(obj["terms"] == info["eligible"] == info["terms"], "Prepared revision mismatch")
        c.require(obj["posting_bytes"] == info["posting_bytes"], "Prepared bytes mismatch")
        c.require((obj["terms"] > 0) == (n >= 1024), "Unexpected posting cutoff for fixture")
    return {**info, **usage}


def process(probe, cli, root, label, case, n, index):
    opts, query = c.cases(n)[case]
    data, usage = standalone(probe, cli, root, label, ["context", query(index), *c.FLAGS, *opts])
    c.check(case, data, index, n)
    return dict(bytes=len(data), sha256=c.sha(data), **usage), data


def explain(cli, root, label, query, opts):
    p = subprocess.run([str(cli), "context", query, *c.FLAGS, *opts, "--explain"],
                       env=c.env(root, label), cwd=root / label, capture_output=True, check=True,
                       stdin=subprocess.DEVNULL)
    lines = [x for x in p.stderr.decode().splitlines() if x.startswith("sqlite ")]
    return p.stdout, {"diagnostics": lines, "prepared": lines.count("sqlite bm25: prepared posting")}


def verify_routes(cli, root, n, ready):
    checks = {}
    for case in CASES:
        opts, query = c.cases(n)[case]
        info, reference = {}, None
        for label in LABELS:
            data, diag = explain(cli, root, label, query(0), opts)
            c.check(case, data, 0, n)
            if reference is None:
                reference = data
            c.match(reference, data, case)
            loaded = ready and label == "new" and n >= 1024 and case == "bm25_common"
            c.require(bool(diag["prepared"]) == loaded, f"Unexpected prepared route for {label}/{case}")
            info[label] = diag
        checks[case] = info
    return checks


def setup(probe, cli, root, n, rounds, offset):
    trials = []
    for i in range(rounds):
        order = LABELS if (offset + i) % 2 == 0 else LABELS[::-1]
        keys = {label: label if i == rounds - 1 else f"trial{i}-{label}" for label in order}
        trial = {"order": order}
        for label in order:
            key = keys[label]
            (root / key).mkdir()
            trial[label] = {"watch": watch(probe, cli, root, key, n, label == "new")}
        # A rare query would not exercise the prepared postings. Issue one
        # common query, then a first focus query before steady-state sampling.
        for case, sequence in [("bm25_common", order[::-1]), ("focus_hit", order)]:
            raw = {}
            for label in sequence:
                key = keys[label]
                result, raw[label] = process(probe, cli, root, key, case, n, 0)
                trial[label][case] = {**result, **snapshot(root, key)}
            c.match(raw["base"], raw["new"], case)
        trials.append(trial)
        print(n, "setup", i + 1, *(round(trial[k]["watch"]["ms"], 1) for k in LABELS), flush=True)
    return trials


def run_cases(args, probe, root, n):
    records, pending, refreshes = [], {}, []
    rng = random.Random(SEED + n)
    order = {case: rng.randrange(2) for case in CASES}
    with (root / "timings.jsonl").open("x", encoding="utf-8") as f:
        for phase, count in [("process", args.rounds), ("stream", args.streams)]:
            for block in range(count):
                cases = list(CASES)
                rng.shuffle(cases)
                for case in cases:
                    sequence = LABELS if (order[case] + block) % 2 == 0 else LABELS[::-1]
                    for label in sequence:
                        prior = c.refresh_if_due(args.binary, root, label, refreshes, (phase, block, case))
                        if phase == "process":
                            one, raw = process(probe, args.binary, root, label, case, n, block)
                            rows = [({**one, "phase": phase, "index": block, "case": case}, raw)]
                        else:
                            indices = range(block * args.batch, (block + 1) * args.batch)
                            rows, usage = c.run(args.binary, c.env(root, label), case, n, phase, indices)
                            for row, data in rows:
                                row.update(usage)
                        c.require(prior == c.status(root, label), "Catalog refreshed during query")
                        for row, data in rows:
                            key = (row["phase"], case, block, row["index"])
                            if key in pending:
                                c.match(pending.pop(key), data, key)
                            else:
                                pending[key] = data
                            row.update(binary=label, block=block)
                            records.append(row)
                            print(json.dumps(row), file=f)
                    f.flush()
            print(n, phase, "finished", flush=True)
    expected = len(CASES) * (args.rounds + args.streams * (args.batch + 1))
    c.require(not pending and len(records) == 2 * expected, "Incomplete paired run")
    groups = c.summarize(records)
    for group in groups:
        for label in LABELS:
            samples = [r for r in records if r["binary"] == label and r["case"] == group["case"]
                       and r["phase"] == group["phase"]]
            if group["phase"] == "process":
                group[label]["rss_kib"] = c.metric([r["rss_kib"] for r in samples])
            group[label]["bytes"] = c.metric([r["bytes"] for r in samples])
    return {"pairs": expected, "comparisons": groups, "untimed_refreshes": refreshes,
            "bytes_per_arm": sum(r["bytes"] for r in records if r["binary"] == "base")}


def break_even(extra, saving):
    """First whole request that recovers positive extra cost at constant p50 gain."""
    if saving <= 0:
        return None
    return max(0, math.ceil(extra / saving))


def costs(trials, comparisons):
    def stats(values):
        return {"median": round(statistics.median(values), 6),
                "min": round(min(values), 6), "max": round(max(values), 6)}

    data = {}
    stages = ["watch", "bm25_common", "focus_hit"]
    for arm in LABELS:
        data[arm] = {stage: {k: stats([r[arm][stage][k] for r in trials])
                             for k in ["ms", "rss_kib", "cpu_ms", "db_bytes"]}
                     for stage in stages}
    extra = {}
    for i, name in enumerate(["watch", "watch_common", "watch_common_focus"], start=1):
        totals = {arm: [sum(r[arm][stage]["ms"] for stage in stages[:i]) for r in trials]
                  for arm in LABELS}
        delta = [new - base for new, base in zip(totals["new"], totals["base"], strict=True)]
        extra[name] = {"new_minus_base_ms": stats(delta), **{k: stats(v) for k, v in totals.items()}}
    data["cumulative_ms"] = extra
    upfront = extra["watch"]["new_minus_base_ms"]["median"]
    after_first = extra["watch_common"]["new_minus_base_ms"]["median"]
    estimates = []
    for row in comparisons:
        if row["phase"] not in ("process", "stream"):
            continue
        saving = -row["paired"]["median_new_minus_base_ms"]
        estimate = dict(case=row["case"], phase=row["phase"], paired_saving_ms=saving,
                        requests=break_even(upfront, saving))
        if row["phase"] == "process" and row["case"] == "bm25_common":
            left = break_even(after_first, saving)
            estimate["including_first"] = None if left is None else 1 + left
        estimates.append(estimate)
    data["estimates"] = estimates
    return data


def unchanged_watch(probe, cli, root, n, rounds):
    """Measure optional repeat preparation on a catalog whose titles already exist."""
    rows = []
    for i in range(rounds):
        row = {}
        for label in LABELS if i % 2 == 0 else LABELS[::-1]:
            before = snapshot(root, label)
            current = watch(probe, cli, root, label, n, label == "new")
            for key in ("revision", "posting_bytes", "terms", "titles"):
                c.require(current[key] == before[key], f"Unexpected {key} change on unchanged corpus")
            row[label] = current
        row["new_minus_base_ms"] = row["new"]["ms"] - row["base"]["ms"]
        rows.append(row)
    return rows


def revisions(probe, cli, root, n):
    """Change this run's generated fixture only, preserving the input reference."""
    records = {}
    for stage, item, prepare in [
        ("changed_plain", 1, False),
        ("reprepare", None, True),
        ("changed_warm", 2, True),
    ]:
        if item:
            doc = root / f"okf/small/item{item:06}.md"
            c.require(doc.is_file() and not doc.is_symlink() and doc.stat().st_nlink == 1,
                      "Refuse to edit anything but a unique generated file")
            content = doc.read_text(encoding="utf-8")
            changed = content.replace("release,", "revision,").replace("ref", "changedref")
            c.require(changed != content, "Mutation missing")
            doc.write_text(changed, encoding="utf-8")
        states = {}
        order = LABELS if stage == "reprepare" else LABELS[::-1]
        for label in order:
            before = snapshot(root, label)
            after = watch(probe, cli, root, label, n, prepare and label == "new")
            c.require(after["revision"] == before["revision"] + int(item is not None),
                      "Unexpected change in catalog revision")
            if not prepare:
                c.require(after["eligible"] == 0, "Old postings still eligible after update")
            states[label] = after
        proof = {}
        j = item or 1
        for key, expected in [
            (f"ref{j:06}", []),
            (f"changedref{j:06}", [f"project:small/item{j:06}.md"]),
        ]:
            replies = []
            for label in LABELS:
                data, _ = explain(cli, root, label, key, [])
                replies.append(data)
                ids = [r[0] for r in json.loads(data)["rows"]]
                c.require(ids == expected, "Wrong answer after edit")
            c.match(*replies, key)
            proof[key] = expected
        routes = verify_routes(cli, root, n, prepare)
        records[stage] = dict(watch=states, evidence=proof, routes=routes)
    return records


def experiment(args, probe, offset, n):
    root = args.out / str(n)
    root.mkdir()
    print("prepare", n, flush=True)
    fixture = c.make_fixture(root / "okf", n)
    if args.fixtures:
        previous = args.fixtures.resolve(strict=True) / str(n)
        prior = json.loads((previous / "report.json").read_text(encoding="utf-8"))["fixture"]
        c.require(prior == fixture == paths.source_digest(previous / "okf", n)[0],
                  "Generated corpus differs from supplied reference")
    before = paths.usage()
    trials = setup(probe, args.binary, root, n, args.builds, offset)
    c.write_json(root / "setup.json", trials)
    routes = verify_routes(args.binary, root, n, True)
    data = run_cases(args, probe, root, n)
    data.update(documents=n, fixture=fixture, routes=routes, setup_pairs=2 * len(trials),
                costs=costs(trials, data["comparisons"]))
    c.require(paths.source_digest(root / "okf", n)[0] == fixture, "Unexpected corpus edit")
    for label in LABELS:
        c.require(c.verify_cache(root, label, n) == n, "Incomplete title index")
    data["unchanged_watch"] = unchanged_watch(probe, args.binary, root, n, args.builds)
    edits = revisions(probe, args.binary, root, n)
    after = paths.usage()
    data["usage"] = {k: round(after[k] - before[k], 3) for k in before.keys() & after.keys()}
    data["edits"] = edits
    data["fixture_after_edits"] = paths.source_digest(root / "okf", n)[0]
    c.require(data["fixture_after_edits"] != fixture, "Missing edits")
    for label in LABELS:
        c.require(c.verify_cache(root, label, n) == n, "Invalid final index")
    c.require(all((p.stat().st_mode & 0o077) == 0 for p in root.glob("*/cache/*") if p.is_file()),
              "Benchmark cache has unexpected group or other permissions")
    c.write_json(root / "report.json", data)
    print("checked", n, data["pairs"], "pairs plus setup and edits", flush=True)
    return data


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--fixtures", type=Path, help="Check a previous paired_context.py run")
    parser.add_argument("--sizes", type=int, nargs="+", default=[200, 5000, 50000])
    parser.add_argument("--builds", type=int, default=4, help="Empty cache pairs per size")
    parser.add_argument("--rounds", type=int, default=24, help="Separate process pairs per case")
    parser.add_argument("--streams", type=int, default=8, help="Stream pairs per case")
    parser.add_argument("--batch", type=int, default=5, help="Timed requests following first response")
    args = parser.parse_args(argv)
    if not sys.platform.startswith("linux") or sys.version_info < (3, 11):
        parser.error("Use Linux and Python 3.11+")
    if not args.binary.is_file() or not os.access(args.binary, os.X_OK):
        parser.error("Expected an executable")
    if min(args.sizes) < 200 or max(args.sizes) > 999999 or len(set(args.sizes)) != len(args.sizes):
        parser.error("Use distinct corpus sizes between 200 and 999999")
    if min(args.builds, args.rounds, args.streams, args.batch) < 1:
        parser.error("Expected positive sample counts")
    if args.out.is_symlink() or (args.out.exists() and (not args.out.is_dir() or any(args.out.iterdir()))):
        parser.error("Use a new or empty output directory")
    args.out = args.out.resolve()
    args.binary = args.binary.resolve()
    os.umask(0o077)
    args.out.mkdir(parents=True, exist_ok=True)
    probe = paths.compile_probe(args.out, None)
    manifest = {
        "schema": 1, "binary": c.file_sha(args.binary), "script": c.file_sha(Path(__file__)),
        "support": {Path(m.__file__).name: c.file_sha(Path(m.__file__)) for m in [c, paths]},
        "sizes": args.sizes, "builds": args.builds, "rounds": args.rounds,
        "streams": args.streams, "batch": args.batch, "flags": c.FLAGS, "cases": CASES,
        "nice": os.getpriority(os.PRIO_PROCESS, 0),
        "base": "watch --once", "new": "watch --once --warm",
        "definitions": {
            "setup": "Paired empty caches. Order alternates. First common query, then first focus.",
            "process": "CLOCK_MONOTONIC fork to wait4, including CLI startup. RSS from wait4.",
            "stream": "Request write through newline, excluding the first reply. VmHWM per process.",
            "stream_first": "Start through first reply on each new stream.",
            "pairs": "Byte-identical responses in steady trials, including stream startup.",
            "rss_kib": "Peak KiB per process. Stream process resources repeat on each request row.",
            "db_bytes": "SQLite page count times page size. Excludes transient WAL and shared memory.",
            "unchanged_watch": "Repeated watch calls after titles were prepared in both arms.",
            "edits": "Two generated files changed. No outside files edited. Output retains the edits.",
            "estimates": "Illustrative. Paired median watch delta / positive paired median saving, "
                         "rounded up. No positive gain gives null. Stream blocks use within-block "
                         "medians and can change with stream length. Excludes first use unless noted.",
            "including_first": "One common request plus the remaining cost divided by paired saving.",
            "cpu": "Cgroup metrics include concurrent work. Hardware is not assumed exclusive.",
        },
    }
    c.write_json(args.out / "manifest.json", manifest)
    reports = [experiment(args, probe, i, n) for i, n in enumerate(args.sizes)]
    c.require(c.file_sha(args.binary) == manifest["binary"], "Executable changed during run")
    summary = {field: sum(r[field] for r in reports) for field in ("pairs", "setup_pairs", "bytes_per_arm")}
    summary.update(matching_bytes=True, edit_checks=True)
    c.write_json(args.out / "summary.json", summary)
    print(json.dumps(summary))


if __name__ == "__main__":
    main()
