#!/usr/bin/env python3
"""Compare two local okctx binaries on a deterministic Korean/English OKF corpus.

Linux with Python 3.11+ and /proc. No third-party packages or model calls.
Use an empty output directory. It will retain generated documents, isolated
SQLite caches, per-request JSONL timings and aggregate JSON reports. Set aside
about 600 MiB at the default sizes. Run one instance at a time, for example:

  nice -n 15 python3 paired_context.py --baseline ./old --candidate ./new --out run

Each process sees a fresh HOME and one fixed project. The two binaries never
share a cache. A cold run starts with empty SQLite, without flushing OS pages.
The timing loop uses alternating order and the same shuffled cases each round.
All raw replies must be byte-identical, including the trailing newline.
"""
import argparse
import hashlib
import json
import math
import os
import platform
import random
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from pathlib import Path

FLAGS = [
    "--mode", "bm25", "--scope", "project", "--decision", "off",
    "--budget", "500", "--limit", "3",
]
SEED = 1701
LABELS = ("base", "new")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def file_sha(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def write_json(path, data):
    with path.open("x", encoding="utf-8") as f:
        json.dump(data, f, indent=2, ensure_ascii=False)
        f.write("\n")


def make_fixture(root, n):
    """Every 100th document has a duplicate title. Small has exactly 32 documents."""
    digest = hashlib.sha256()
    for branch in ("small", "wide", "other"):
        (root / branch).mkdir(parents=True)
    for i in range(n):
        branch = "small" if i < 32 else "wide" if i < n // 2 + 32 else "other"
        name = f"{branch}/item{i:06}.md"
        title = f"Gateway {i:06}" if i % 100 else "공통 지침"
        raw = (
            f"---\ntype: Playbook\ntitle: {title}\n"
            f"description: 배포 후 서비스 확인 ref{i:06}\n"
            f"tags: [release, zone{i % 11}]\n---\n"
            f"# {title}\n## 검증\n상태 코드 {i:06}\n## 복구\nUndo {i:06}\n"
        ).encode()
        digest.update(name.encode() + b"\0" + raw + b"\0")
        (root / name).write_bytes(raw)
    return digest.hexdigest()


def cases(n):
    focus = ["--focus"]
    small = ["--under", "project:small/"]
    wide = ["--under", "project:wide/"]
    return {
        "focus_hit": (focus, lambda i: f"Gateway {1 + i % 30:06} 검증"),
        "focus_duplicate": (focus, lambda i: "공통 지침 검증"),
        "focus_miss": (focus, lambda i: f"unseen{i:06}"),
        "focus_no_heading": (focus, lambda i: f"Gateway {1 + i % 30:06} absent"),
        "focus_in_folder": (small + focus, lambda i: "공통 지침 검증"),
        "under_32": (small, lambda i: f"release zone{i % 11}"),
        "under_half": (wide, lambda i: f"release zone{i % 11}"),
        "under_half_rare": (wide, lambda i: f"ref{32 + i % (n // 2):06}"),
        "bm25_rare": ([], lambda i: f"ref{i % n:06}"),
        "bm25_common": ([], lambda i: f"release zone{i % 11}"),
    }


def check(case, data, index, n):
    """Reject two equally wrong replies as well as divergent results."""
    require(data.endswith(b"\n") and data.count(b"\n") == 1 and len(data) <= 500,
            f"{case}: invalid output frame")
    obj = json.loads(data)
    if case in ("focus_hit", "focus_in_folder"):
        j = 1 + index % 30 if case == "focus_hit" else 0
        require(obj["kind"] == "read" and obj["section"] == 2, f"{case}: expected section 2")
        require(obj["id"] == f"project:small/item{j:06}.md", f"{case}: wrong document")
        require(obj["text"] == f"## 검증\n상태 코드 {j:06}\n", f"{case}: wrong passage")
        return
    require(obj["kind"] == "search", f"{case}: expected search results")
    ids = [row[0] for row in obj["rows"]]
    require(len(ids) <= 3 and len(set(ids)) == len(ids), f"{case}: invalid top three")
    require(all(key.startswith("project:") for key in ids), f"{case}: unexpected scope")
    if case == "focus_miss":
        require(not ids, f"{case}: unexpected result")
    elif case in ("bm25_rare", "under_half_rare"):
        j = index % n if case == "bm25_rare" else 32 + index % (n // 2)
        require(len(ids) == 1 and ids[0].endswith(f"/item{j:06}.md"), f"{case}: wrong rare hit")
    else:
        require(ids, f"{case}: empty results")
    if case.startswith("under"):
        branch = "small" if case == "under_32" else "wide"
        require(all(x.startswith(f"project:{branch}/") for x in ids), f"{case}: outside folder")


def env(root, label):
    scratch = root / label
    return {
        "PATH": os.environ.get("PATH", ""),
        "HOME": str(scratch),
        "OKCTX_PROJECT": str(root / "okf"),
        "OKCTX_GLOBAL": str(scratch / "global"),
        "OKCTX_CACHE": str(scratch / "cache"),
        "OKCTX_MODELS": str(scratch / "models"),
        "OKCTX_CONFIG": str(scratch / "settings.json"),
        "TMPDIR": str(scratch),
        "RAYON_NUM_THREADS": "1",
        "OMP_NUM_THREADS": "1",
    }


def open_cache(root, label):
    db = root / label / "cache/search.sqlite3"
    wal = db.with_suffix(".sqlite3-wal")
    mode = "ro" if wal.exists() and wal.stat().st_size else "ro&immutable=1"
    return sqlite3.connect(db.as_uri() + "?mode=" + mode, uri=True)


def status(root, label):
    """Logical database size. Excludes transient WAL and shared memory sidecars."""
    conn = open_cache(root, label)
    try:
        checked, revision = conn.execute("SELECT checked, revision FROM bundles_v2").fetchone()
        pages, = conn.execute("PRAGMA page_count").fetchone()
        page_size, = conn.execute("PRAGMA page_size").fetchone()
        return dict(db_bytes=pages * page_size, checked=checked, revision=revision)
    finally:
        conn.close()


def title_count(conn):
    tables = {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    if "title_pages_v2" in tables:
        total, tail = conn.execute(
            "SELECT coalesce(sum(length(data)), 0), coalesce(sum(length(data) % 16), 0) "
            "FROM title_pages_v2"
        ).fetchone()
        require(tail == 0, "Invalid packed title records")
        return total // 16
    if "title_keys_v1" in tables:
        return conn.execute("SELECT count(*) FROM title_keys_v1").fetchone()[0]
    return None


def verify_cache(root, label, n):
    conn = open_cache(root, label)
    try:
        require(conn.execute("PRAGMA quick_check").fetchall() == [("ok",)], "SQLite check failed")
        require(conn.execute("PRAGMA foreign_key_check").fetchone() is None, "Broken foreign key")
        docs, = conn.execute("SELECT count(*) FROM docs_v2 WHERE meta IS NOT NULL").fetchone()
        require(docs == n, f"Incomplete index for {label}")
        return title_count(conn)
    finally:
        conn.close()


def run(binary, work, case, n, phase, indices):
    opts, query = cases(n)[case]
    stream = phase == "stream"
    args = [str(binary), "context", "-" if stream else query(indices[0]), *FLAGS, *opts]
    if stream:
        args += ["--stream", "--stable-index"]
    samples = []
    # Keep diagnostics out of the stdout protocol. A file avoids filling an
    # unread stderr pipe if a broken build emits repeated warnings.
    with tempfile.TemporaryFile(dir=work["HOME"]) as diagnostics:
        t0 = time.perf_counter_ns()
        with subprocess.Popen(
            args, env=work, cwd=work["HOME"], stdout=subprocess.PIPE,
            stdin=subprocess.PIPE if stream else subprocess.DEVNULL, stderr=diagnostics,
        ) as p:
            if stream:
                for i in [-1, *indices]:
                    buf = (json.dumps(query(i), ensure_ascii=False) + "\n").encode()
                    start = time.perf_counter_ns()
                    p.stdin.write(buf)
                    p.stdin.flush()
                    row = p.stdout.readline()
                    end = time.perf_counter_ns()
                    require(row, f"{case}: unexpected EOF")
                    samples.append((i, end - (t0 if i == -1 else start), row))
                # After the last timed reply while the CLI awaits new input.
                info = Path(f"/proc/{p.pid}/status").read_text(encoding="utf-8", errors="replace")
                peak = int(next(s for s in info.splitlines() if s.startswith("VmHWM:")).split()[1])
                p.stdin.close()
            raw = p.stdout.read()
            _, code, usage = os.wait4(p.pid, 0)
            end = time.perf_counter_ns()
            p.returncode = os.waitstatus_to_exitcode(code)
        if p.returncode or diagnostics.tell():
            diagnostics.seek(0)
            raise RuntimeError((phase, case, p.returncode, diagnostics.read(300)))
    if stream:
        require(not raw, f"{case}: unexpected extra stream reply")
    else:
        samples.append((indices[0], end - t0, raw))
    rows = []
    for i, ns, data in samples:
        check(case, data, i, n)
        row = dict(phase="stream_first" if i == -1 else phase, case=case,
                   index=i, ms=ns / 1e6, bytes=len(data), sha256=sha(data))
        rows.append((row, data))
    # wait4 may include the Python launcher's pre-exec memory. Report only
    # stream VmHWM in aggregates. CPU and RSS are per process, not per query.
    resources = dict(rss_kib=peak if stream else usage.ru_maxrss,
                     rss_method="VmHWM" if stream else "wait4",
                     cpu_ms=(usage.ru_utime + usage.ru_stime) * 1000)
    return rows, resources


def metric(xs):
    return {"n": len(xs), "p50": round(statistics.median(xs), 6),
            "p95": round(sorted(xs)[math.ceil(len(xs) * .95) - 1], 6)}


def match(a, b, case):
    require(a == b, f"{case}: different output bytes ({sha(a)} vs {sha(b)})")


def summarize(records):
    groups = defaultdict(lambda: defaultdict(list))
    for r in records:
        groups[(r["phase"], r["case"])][r["binary"]].append(r)
    out = []
    for (phase, case), group in groups.items():
        row = dict(phase=phase, case=case)
        blocks = {}
        keys = ["block", "index", "bytes", "sha256"]
        left, right = [sorted(tuple(r[k] for k in keys) for r in group[label]) for label in LABELS]
        require(left == right, f"{phase}: {case}: mismatched results")
        require(len({r[:2] for r in left}) == len(left), f"{case}: duplicate trial")
        for label in LABELS:
            values = group[label]
            row[label] = metric([x["ms"] for x in values])
            row[label]["bytes_total"] = sum(x["bytes"] for x in values)
            if phase == "stream":
                peaks = {x["block"]: x["rss_kib"] for x in values}
                row[label]["rss_kib"] = metric(list(peaks.values()))
            elif phase != "stream_first":
                row[label]["cpu_ms"] = metric([x["cpu_ms"] for x in values])
            by_block = defaultdict(list)
            for x in values:
                by_block[x["block"]].append(x["ms"])
            blocks[label] = {i: statistics.median(xs) for i, xs in by_block.items()}
        # For streams, compare each fresh process's own median, without
        # treating its five requests as five independent processes.
        differences = [v - blocks["base"][i] for i, v in blocks["new"].items()]
        row["paired"] = {"blocks": len(differences), "new_faster": sum(x < 0 for x in differences),
                         "median_new_minus_base_ms": round(statistics.median(differences), 6)}
        row["p50_base_over_new"] = round(row["base"]["p50"] / row["new"]["p50"], 3)
        out.append(row)
    return out


def refresh_if_due(binary, root, label, refreshes, trial):
    before = status(root, label)
    # Reconcile outside a measured sample before the 60 s validation window
    # elapses. The benchmark does not edit cache timestamps.
    if time.time() - before["checked"] >= 45:
        subprocess.run([str(binary), "search", "ref000001", "--scope", "project",
                        "--mode", "bm25", "--decision", "off"],
                       env=env(root, label), cwd=root / label,
                       stdout=subprocess.DEVNULL, check=True)
        refreshed = status(root, label)
        require(before["revision"] == refreshed["revision"], "Unexpected catalog update")
        refreshes.append((*trial, label))
        before = refreshed
    return before


def compare(folder, binaries, n, rounds, streams, batch):
    root = folder / str(n)
    root.mkdir()
    digest = make_fixture(root / "okf", n)
    rng = random.Random(SEED + n)
    meta = {"documents": n, "fixture": digest, "seed": SEED + n, "flags": FLAGS,
            "binaries": {k: file_sha(p) for k, p in binaries.items()}}
    print("start", n, flush=True)
    records = []
    pending = {}
    labels = list(LABELS)
    refreshes = []
    with (root / "timings.jsonl").open("x", encoding="utf-8") as f:
        def sample(label, case, phase, indices, block=0):
            rows, usage = run(binaries[label], env(root, label), case, n, phase, indices)
            for row, raw in rows:
                key = (row["phase"], case, block, row["index"])
                if key in pending:
                    other, reference = pending.pop(key)
                    require(other != label, f"{case}: duplicate binary")
                    match(reference, raw, key)
                else:
                    pending[key] = label, raw
                row.update(usage, binary=label, block=block)
                records.append(row)
                print(json.dumps(row), file=f)
            f.flush()

        for label in labels:
            (root / label).mkdir()
        if n % 3:
            labels.reverse()
        for phase, case in [("build_bm25", "bm25_rare"), ("first_focus", "focus_hit")]:
            meta[phase] = {}
            for label in labels:
                sample(label, case, phase, [0])
                meta[phase][label] = {**status(root, label), **records[-1]}
            labels.reverse()
            print(n, phase, {k: round(v["ms"], 3) for k, v in meta[phase].items()}, flush=True)

        # Alternate AB then BA separately for each case. Vary case order.
        first = {case: rng.randrange(2) for case in cases(n)}
        for phase, count in [("process", rounds), ("stream", streams)]:
            for block in range(count):
                order = list(first)
                rng.shuffle(order)
                for case in order:
                    even = (first[case] + block) % 2 == 0
                    indices = ([block] if phase == "process"
                               else list(range(block * batch, (block + 1) * batch)))
                    for label in labels if even else labels[::-1]:
                        before = refresh_if_due(binaries[label], root, label, refreshes,
                                                (phase, block, case))
                        sample(label, case, phase, indices, block)
                        require(before == status(root, label), f"{case}: cache changed during a sample")
            print(n, phase, "finished", flush=True)
    require(not pending, "Incomplete pairs")
    meta["untimed_refreshes"] = refreshes
    meta["comparisons"] = summarize(records)
    meta["pairs"] = len(records) // 2
    expected = 2 + len(cases(n)) * (rounds + streams * (1 + batch))
    require(meta["pairs"] == expected, "Wrong sample count")
    meta["output_bytes_per_binary"] = sum(x["bytes"] for x in records if x["binary"] == "base")
    meta["title_entries"] = {label: verify_cache(root, label, n) for label in labels}
    write_json(root / "report.json", meta)
    print(n, "matched", meta["pairs"], "pairs", flush=True)
    return meta


def cold_paths(folder, binaries, meta, index, direct):
    """One observation per path. Never include them in steady-state timings."""
    n = meta["documents"]
    root = folder / str(n)
    path = "direct" if direct else "small-first"
    sub = root / path
    sub.mkdir()
    order = LABELS if (index % 2 == 0) == direct else LABELS[::-1]
    sequence = ("focus_hit",) if direct else ("bm25_rare", "focus_in_folder", "focus_hit")
    variants = {}
    reference = {}
    for label in order:
        (sub / label).mkdir()
        scratch = path + "/" + label
        records = []
        for case in sequence:
            rows, _ = run(binaries[label], env(root, scratch), case, n, path, [0])
            (sample, data), = rows
            if case in reference:
                match(reference[case], data, (case, path))
            reference[case] = data
            if case == "focus_hit":
                require(meta["first_focus"][label]["sha256"] == sample["sha256"],
                        "Different results after a cold start")
            conn = open_cache(root, scratch)
            try:
                titles = title_count(conn)
            finally:
                conn.close()
            sample.update(status(root, scratch), titles=titles)
            records.append(sample)
        if direct:
            build = meta["build_bm25"][label]["ms"]
            first = meta["first_focus"][label]["ms"]
            variants[label] = {**records[0], "regular_index_ms": build, "next_focus_ms": first,
                               "regular_plus_focus_ms": build + first,
                               "direct_focus_ms": records[0]["ms"]}
        else:
            variants[label] = records
        print(n, label, path, [(round(x["ms"], 3), x["titles"]) for x in records], flush=True)
    write_json(sub / "report.json", variants)


def options(argv):
    cli = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    cli.add_argument("--baseline", required=True, type=Path, help="Reference CLI executable")
    cli.add_argument("--candidate", required=True, type=Path, help="Second CLI executable")
    cli.add_argument("--out", required=True, type=Path, help="New or empty directory")
    cli.add_argument("--sizes", type=int, nargs="+", default=[200, 5000, 50000])
    cli.add_argument("--rounds", type=int, default=24, help="Separate CLI processes per case")
    cli.add_argument("--streams", type=int, default=8, help="Fresh streams per case")
    cli.add_argument("--batch", type=int, default=5, help="Timed requests after each stream's first reply")
    args = cli.parse_args(argv)
    if not sys.platform.startswith("linux") or sys.version_info < (3, 11):
        cli.error("Use Linux with Python 3.11 or later")
    if min(args.sizes) < 200 or min(args.rounds, args.streams, args.batch) <= 0:
        cli.error("At least 200 documents and one sample required")
    if len(set(args.sizes)) != len(args.sizes):
        cli.error("Provide distinct sizes")
    for executable in [args.baseline, args.candidate]:
        if not executable.is_file() or not os.access(executable, os.X_OK):
            cli.error(f"Expected an executable file: {executable}")
    if args.out.is_symlink() or (args.out.exists()
                                 and (not args.out.is_dir() or any(args.out.iterdir()))):
        cli.error("Expected a new or empty output directory")
    return args


def main(argv=None):
    args = options(argv)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    bins = {"base": args.baseline.resolve(strict=True), "new": args.candidate.resolve(strict=True)}
    hashes = {k: file_sha(p) for k, p in bins.items()}
    manifest = {
        "schema": 1, "binaries": hashes, "sizes": args.sizes, "rounds": args.rounds,
        "streams": args.streams, "batch": args.batch, "nice": os.getpriority(os.PRIO_PROCESS, 0),
        "machine": platform.machine(), "python": platform.python_version(), "sqlite": sqlite3.sqlite_version,
        "script_sha256": file_sha(Path(__file__)),
        "labels": {"base": "baseline", "new": "candidate"},
        "definitions": {
            "process": "Wall milliseconds from Popen through exit. OS page cache retained.",
            "stream_first": "Process start through first reply. Excluded from stream aggregates.",
            "stream": "One serialized request through newline reply. One prior request per stream.",
            "percentiles": "Median and nearest-rank p95. Paired deltas use within-block medians.",
            "rss_kib": "VmHWM after each stream. Short-process wait4 RSS may include the launcher.",
            "cpu_ms": "User plus system time for one child, shared by its stream requests.",
            "db_bytes": "SQLite page count times page size. Excludes WAL and shared memory.",
            "cold": "Single observations. Default sizes build the candidate first and focus the baseline first.",
            "order": "Process and stream trials alternate binary order per case across shuffled blocks.",
            "p50_base_over_new": "Ratio of marginal medians. Paired deltas can differ on noisy runs.",
            "output_bytes_per_binary": "All measured primary frames, including stream startup and newline.",
            "data": "Synthetic documents. Exact reply equality does not measure QA quality.",
        },
    }
    write_json(out / "manifest.json", manifest)
    reports = [compare(out, bins, n, args.rounds, args.streams, args.batch) for n in args.sizes]
    for direct in [True, False]:
        for i, report in enumerate(reports):
            cold_paths(out, bins, report, i, direct)
    require({k: file_sha(p) for k, p in bins.items()} == hashes, "Executable changed during run")
    summary = {"pairs": sum(row["pairs"] for row in reports), "cold_pairs": 4 * len(reports),
               "output_bytes_per_binary": sum(row["output_bytes_per_binary"] for row in reports),
               "matching_bytes": True}
    write_json(out / "summary.json", summary)
    print(json.dumps(summary))


if __name__ == "__main__":
    main()
