#!/usr/bin/env python3
"""Compare three okctx releases on the same immutable Markdown path corpus.

Linux, Python 3.11+, /proc, a C compiler, SQLite headers and the sibling paired
benchmark modules. No model or network traffic. Run one instance at a time.

  nice -n 15 python3 paired_path_streams.py --baseline ./old --reference ./prior \
      --candidate ./next --out stream-run

With --source FIXTURE, validate and reuse an unmodified synthetic okf/ directory.
The benchmark only reads that directory. A previous edit experiment's *final*
corpus will not match. Without --source, generate one corpus below --out and
reuse its okf/ directory in later runs. Every binary gets a fresh private cache.
"""
import argparse
import hashlib
import itertools
import json
import os
import random
import statistics
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from pathlib import Path

if __package__:
    from . import paired_context as c
    from . import paired_path_pages as pages
    from . import paired_paths as paths
    from . import paired_warm as warm
else:
    import paired_context as c
    import paired_path_pages as pages
    import paired_paths as paths
    import paired_warm as warm

LABELS = ("baseline", "reference", "candidate")
SEED = 2947
FIXTURE_SHA256 = "952c7982a72644e28a8bde8fc2f5689a544957e9ebcc078c5bbb6aa81e962efe"
CASES = (
    "filename", "filename_repeat", "middle", "missing", "korean_rare",
    "two_korean", "two_ascii", "common", "under_32", "under_half", "prefix",
    "common_count", "filename_count", "missing_count", "korean_count",
    "under_half_count", "prefix_count", "mixed",
)


def expected_name(i, n):
    start = 32 + n // 2
    if i < 32:
        return f"small/item{i:06}.md"
    if i < start:
        return f"wide/item{i:06}.md"
    if (i - start) % 10 == 0:
        return f"other/한글/배포/검증{i:06}.md"
    return f"other/item{i:06}.md"


def check_source(source, n, expected):
    """Read deterministic fixture paths only. Reject extra files, links and changed inputs."""
    c.require(not source.is_symlink() and source.is_dir(), "Expected a real fixture directory")
    folders = {"small", "wide", "other", "other/한글", "other/한글/배포"}
    names = sorted(expected_name(i, n) for i in range(n))
    found, subdirs = [], set()
    content, identity = hashlib.sha256(), hashlib.sha256()

    def fingerprint(name, st):
        identity.update(str((name, st.st_dev, st.st_ino, st.st_mode, st.st_size,
                             st.st_mtime_ns, st.st_ctime_ns, st.st_nlink)).encode() + b"\0")

    def visit(path, prefix):
        fingerprint(prefix, path.stat())
        with os.scandir(path) as entries:
            for entry in sorted(entries, key=lambda e: e.name):
                name = prefix + entry.name
                c.require(not entry.is_symlink(), "Fixture links are not supported")
                if entry.is_dir(follow_symlinks=False):
                    c.require(name in folders, "Unexpected fixture directory")
                    subdirs.add(name)
                    visit(Path(entry.path), name + "/")
                else:
                    c.require(entry.is_file(follow_symlinks=False), "Expected a regular file")
                    found.append(name)

    visit(source, "")
    c.require(subdirs == folders and sorted(found) == names, "Unexpected fixture layout")
    for name in names:
        file = source / name
        flags = os.O_RDONLY | os.O_NOFOLLOW
        try:
            fd = os.open(file, flags | getattr(os, "O_NOATIME", 0))
        except PermissionError:
            fd = os.open(file, flags)
        with os.fdopen(fd, "rb") as f:
            st = os.fstat(f.fileno())
            c.require(st.st_nlink == 1 and st.st_size <= 4096, "Expected a synthetic document")
            fingerprint(name, st)
            content.update(name.encode() + b"\0" + f.read() + b"\0")
    if expected:
        c.require(content.hexdigest() == expected, "Fixture hash mismatch")
    return names, content.hexdigest(), identity.hexdigest()


def window(position):
    if position == 0:
        return "process"
    if position == 1:
        return "first"
    if position == 2:
        return "second"
    if position <= 6:
        return "3-6"
    if position <= 32:
        return "7-32"
    return "33+"


def request(case, size, index):
    if case == "mixed":
        case = CASES[index % (len(CASES) - 1)]
    if case == "filename_repeat":
        return pages.request("filename", size, 0)
    return pages.request(case, size, index)


def sequence(case, size, block, count):
    """Rotate unique keys within a fixed set, preserving a common mixed order."""
    for offset in range(count):
        index = offset if case == "mixed" else (offset + 19 * block) % count
        yield request(case, size, index)


def rotations(seed):
    rng = random.Random(seed)
    schedules = {}
    for case in CASES:
        orders = list(itertools.permutations(LABELS))
        rng.shuffle(orders)
        schedules[case] = orders
    return schedules


def memory(pid):
    info = Path(f"/proc/{pid}/status").read_text(encoding="utf-8", errors="replace")
    values = {line.split(":")[0]: int(line.split()[1]) for line in info.splitlines()
              if line.startswith(("VmHWM:", "VmRSS:"))}
    return dict(peak_kib=values["VmHWM"], resident_kib=values["VmRSS"])


def stream(binary, home, source, requests):
    cmd = [str(binary), "context", "-", "--stream", "--stable-index", "--mode", "bm25",
           "--markdown", str(source), *paths.FLAGS]
    lines = [(json.dumps(q, ensure_ascii=False) + "\n").encode() for q in requests]
    replies, rss = [], {}
    settings = c.env(home, "isolated")
    with tempfile.TemporaryFile(dir=home) as errors:
        start = time.perf_counter_ns()
        with subprocess.Popen(cmd, cwd=home / "isolated", env=settings, stderr=errors,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
            for pos, line in enumerate(lines, start=1):
                if pos > 1:
                    start = time.perf_counter_ns()
                p.stdin.write(line)
                p.stdin.flush()
                output = p.stdout.readline()
                elapsed = time.perf_counter_ns() - start
                c.require(output, "Stream ended early")
                replies.append((output, elapsed / 1e6))
                if pos in (1, 2, 6, 32, len(lines)):
                    rss[window(pos)] = memory(p.pid)
            p.stdin.close()
            c.require(not p.stdout.read(), "Unexpected extra response")
            _, code, usage = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(code)
        if p.returncode or errors.tell():
            errors.seek(0)
            raise RuntimeError((p.returncode, errors.read(400)))
    return replies, {"cpu_ms": 1000 * (usage.ru_stime + usage.ru_utime), "rss": rss}


def paired(values):
    """Compare matched block medians. Individual requests in one stream are correlated."""
    result = {}
    for left, right in [("reference", "candidate"), ("baseline", "candidate"),
                        ("baseline", "reference")]:
        a, b = values[left], values[right]
        c.require(a.keys() == b.keys(), "Unmatched process blocks")
        diffs = [b[k] - a[k] for k in a]
        result[f"{right}_minus_{left}"] = dict(
            median_ms=round(statistics.median(diffs), 6),
            faster_blocks=sum(x < 0 for x in diffs), blocks=len(diffs),
        )
    return result



def parse_trace(stderr, count):
    """Align one optional packed-page summary with each path projection."""
    pending, frames = None, []
    for line in stderr.decode().splitlines():
        if line.startswith("sqlite paths: packed pages loaded="):
            c.require(pending is None, "Multiple packed summaries for one query")
            pending = {k: int(v) for k, v in (s.split("=") for s in line.split()[4:])}
            c.require(set(pending) == {"loaded", "skipped", "reused"}, "Unknown path counters")
        elif line.startswith("sqlite paths: filter="):
            frames.append(pending)
            pending = None
    c.require(len(frames) == count and pending is None, "Missing path projections")
    return frames


def aggregate(records, processes):
    groups = defaultdict(lambda: defaultdict(list))
    block_usage = defaultdict(lambda: defaultdict(list))
    for row in records:
        case, phase = row["case"], row["phase"]
        for label in LABELS:
            groups[case, phase][label].append((row["block"], row["ms"][label]))
    for run in processes:
        for label in LABELS:
            resource = run["usage"][label]
            for phase, rss in resource["rss"].items():
                block_usage[run["case"], phase][label].append(rss)
    result = []
    for (case, phase), samples in groups.items():
        out = dict(case=case, phase=phase)
        medians = {}
        for label in LABELS:
            raw = samples[label]
            blocks = defaultdict(list)
            for i, ms in raw:
                blocks[i].append(ms)
            medians[label] = {k: statistics.median(v) for k, v in blocks.items()}
            out[label] = c.metric([v for _, v in raw])
            for key in ["peak_kib", "resident_kib"]:
                data = [r[key] for r in block_usage[case, phase][label] if key in r]
                if data:
                    out[label][key] = c.metric(data)
        out["paired"] = paired(medians)
        result.append(out)
    cpu = []
    for (case, phase) in sorted({(r["case"], r["mode"]) for r in processes}):
        subset = [r for r in processes if r["case"] == case and r["mode"] == phase]
        row = dict(case=case, mode=phase)
        values = {}
        for label in LABELS:
            values[label] = {r["block"]: r["usage"][label]["cpu_ms"] for r in subset}
            row[label] = c.metric(list(values[label].values()))
        row["paired"] = paired(values)
        cpu.append(row)
    return result, cpu


def prepare(probe, binary, home, source, n):
    args = ["watch", "--once", "--warm", "--markdown", str(source)]
    data, usage = warm.standalone(probe, binary, home, "isolated", args)
    obj = json.loads(data)
    info = warm.snapshot(home, "isolated")
    c.require(obj["kind"] == "prepared" and obj["documents"] == n, "Incomplete warm preparation")
    c.require(obj["revision"] == info["revision"], "Preparation revision mismatch")
    db = c.open_cache(home, "isolated")
    try:
        exists = db.execute("SELECT 1 FROM sqlite_master WHERE name='path_masks_v1'").fetchone()
        if exists:
            count, size = db.execute("SELECT count(*),coalesce(sum(length(bits)),0) "
                                     "FROM path_masks_v1").fetchone()
            info.update(mask_count=count, mask_bytes=size)
    finally:
        db.close()
    return dict(watch=obj, **usage, **info)


def validate_snapshot(probe, binary, home, source):
    """Recheck normally outside timing windows, without forcing any rebuild."""
    before = c.status(home, "isolated")
    if time.time() - before["checked"] < 40:
        return before, None
    args = ["watch", "--once", "--markdown", str(source)]
    data, usage = warm.standalone(probe, binary, home, "isolated", args)
    after = c.status(home, "isolated")
    c.require(json.loads(data)["kind"] == "checked" and after["revision"] == before["revision"]
              and after["checked"] > before["checked"], "Immutable input revision changed")
    return after, usage


def frame(case, block, position, req, expected, responses):
    reference = responses["baseline"][0]
    pages.validate(case, reference, expected)
    for label in ("reference", "candidate"):
        c.match(reference, responses[label][0], (case, block, position, label))
    return dict(case=case, block=block, position=position, phase=window(position),
                query=req, bytes=len(reference), sha256=c.sha(reference),
                ms={label: responses[label][1] for label in LABELS})


class Run:
    def __init__(self, args, probe, source, names):
        self.args, self.probe = args, probe
        self.source, self.names = source, names
        self.bins = {label: getattr(args, label) for label in LABELS}
        self.homes = {label: args.out / label for label in LABELS}
        self.orders = rotations(SEED + args.size)
        self.rng = random.Random(SEED + args.size + 1)
        self.truth, self.rechecks = {}, []
        self.records, self.processes = [], []

    def expected(self, req):
        key = tuple(sorted(req.items()))
        if key not in self.truth:
            self.truth[key] = pages.oracle(self.names, req)
        return self.truth[key]

    def setup(self):
        # Precompute all answers before starting any timer or cache validation clock.
        for case in CASES:
            for i in range(max(self.args.requests, self.args.rounds)):
                self.expected(request(case, self.args.size, i))
        result = {}
        for label in LABELS:
            home = self.homes[label]
            (home / "isolated").mkdir(parents=True)
            result[label] = prepare(self.probe, self.bins[label], home, self.source, self.args.size)
            print("indexed", label, result[label]["ms"], "ms", flush=True)
        return result

    def trial(self, mode, case, block, timings, processes):
        if mode == "stream":
            queries = list(sequence(case, self.args.size, block, self.args.requests))
        else:
            queries = [request(case, self.args.size, block)]
        expected = [self.expected(q) for q in queries]
        order = self.orders[case][block % 6]
        snapshots = {}
        # Keep routine checks out of the measurements for all three arms.
        for label in order:
            snapshots[label], check = validate_snapshot(self.probe, self.bins[label],
                                                        self.homes[label], self.source)
            if check:
                self.rechecks.append(dict(case=case, mode=mode, block=block, label=label, **check))
        data, usage = {}, {}
        for label in order:
            home, binary = self.homes[label], self.bins[label]
            if mode == "stream":
                data[label], usage[label] = stream(binary, home, self.source, queries)
            else:
                raw, peak, cpu = paths.standalone(self.probe, binary, home, self.source, queries[0])
                data[label] = raw
                usage[label] = dict(cpu_ms=cpu, rss={"process": {"peak_kib": peak}})
            c.require(c.status(home, "isolated") == snapshots[label], "Catalog changed within trial")
            c.require(len(data[label]) == len(queries), "Incomplete process response")
        run = dict(case=case, mode=mode, block=block, order=order, usage=usage)
        self.processes.append(run)
        print(json.dumps(run), file=processes, flush=True)
        for i, req in enumerate(queries):
            position = i + 1 if mode == "stream" else 0
            row = frame(case, block, position, req, expected[i],
                        {label: data[label][i] for label in LABELS})
            self.records.append(row)
            print(json.dumps(row, ensure_ascii=False), file=timings)
        timings.flush()

    def routes(self):
        result = {}
        for case in CASES:
            if case in ("mixed", "filename_repeat"):
                continue
            req = request(case, self.args.size, 0)
            result[case] = {}
            for label in LABELS:
                home = self.homes[label]
                cmd = paths.cli(self.bins[label], self.source, req)
                p = subprocess.run([*cmd, "--explain"], env=c.env(home, "isolated"),
                                   cwd=home / "isolated", capture_output=True,
                                   stdin=subprocess.DEVNULL, check=True)
                pages.validate(case, p.stdout, self.expected(req))
                result[case][label] = [s for s in p.stderr.decode().splitlines()
                                       if s.startswith("sqlite path")]
        return result

    def stream_traces(self, routes):
        """Replay the first process block outside measurement with diagnostics enabled."""
        result = {}
        for label in LABELS:
            enabled = any("packed pages loaded=" in line for r in routes.values() for line in r[label])
            if not enabled:
                continue
            home = self.homes[label]
            cmd = [str(self.bins[label]), "context", "-", "--stream", "--stable-index",
                   "--explain", "--mode", "bm25", "--markdown", str(self.source), *paths.FLAGS]
            result[label] = {}
            for case in CASES:
                requests = list(sequence(case, self.args.size, 0, self.args.requests))
                raw = b"".join((json.dumps(q, ensure_ascii=False) + "\n").encode() for q in requests)
                p = subprocess.run(cmd, env=c.env(home, "isolated"), cwd=home / "isolated",
                                   input=raw, capture_output=True, check=True)
                replies = p.stdout.splitlines(keepends=True)
                for req, data in zip(requests, replies, strict=True):
                    pages.validate(case, data, self.expected(req))
                result[label][case] = parse_trace(p.stderr, len(requests))
        return result

    def execute(self):
        prepared = self.setup()
        c.write_json(self.args.out / "setup.json", prepared)
        before = paths.usage()
        with (self.args.out / "timings.jsonl").open("x", encoding="utf-8") as timings, \
                (self.args.out / "processes.jsonl").open("x", encoding="utf-8") as processes:
            for mode, count in (("process", self.args.rounds), ("stream", self.args.streams)):
                for block in range(count):
                    cases = list(CASES)
                    self.rng.shuffle(cases)
                    for case in cases:
                        self.trial(mode, case, block, timings, processes)
                    print(mode, block + 1, "of", count, "done", flush=True)
        after = paths.usage()
        expected = len(CASES) * (self.args.rounds + self.args.streams * self.args.requests)
        c.require(len(self.records) == expected, "Wrong number of comparisons")
        c.require(len(self.processes) == len(CASES) * (self.args.rounds + self.args.streams),
                  "Wrong number of process groups")
        routes = self.routes()
        c.write_json(self.args.out / "traces.json", self.stream_traces(routes))
        for label, home in self.homes.items():
            c.verify_cache(home, "isolated", self.args.size)
            state = c.status(home, "isolated")
            c.require(state["revision"] == prepared[label]["revision"], "Index revision changed")
            c.require(all(p.stat().st_mode & 0o077 == 0 for p in (home / "isolated/cache").iterdir()
                          if p.is_file()), "Cache permissions too broad")
        result, cpu = aggregate(self.records, self.processes)
        return dict(triples=expected, bytes_per_binary=sum(row["bytes"] for row in self.records),
                    matching_bytes=True, oracle=True, routes=routes,
                    startup=prepared, untimed_watch_checks=self.rechecks,
                    windows=result, process_cpu_ms=cpu, private_caches=True,
                    usage={key: round(after[key] - before[key], 3)
                           for key in before.keys() & after.keys()})


def options(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for label in LABELS:
        parser.add_argument("--" + label, type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="New or empty output directory")
    parser.add_argument("--source", type=Path, help="Read-only, unmodified generated okf directory")
    parser.add_argument("--size", type=int, default=50000)
    parser.add_argument("--rounds", type=int, default=12, help="Standalone processes, multiple of six")
    parser.add_argument("--streams", type=int, default=6, help="Streams per case, multiple of six")
    parser.add_argument("--requests", type=int, default=128, help="Requests per stream including startup")
    args = parser.parse_args(argv)
    if not sys.platform.startswith("linux") or sys.version_info < (3, 11):
        parser.error("Use Linux with Python 3.11+")
    for label in LABELS:
        path = getattr(args, label)
        if not path.is_file() or not os.access(path, os.X_OK):
            parser.error(f"Expected an executable for {label}")
        setattr(args, label, path.resolve())
    if not 200 <= args.size <= 999999 or args.requests < 6:
        parser.error("Use 200 to 999999 documents and at least six requests per stream")
    if args.rounds < 0 or args.streams < 6 or args.rounds % 6 or args.streams % 6:
        parser.error("Use complete six-permutation blocks")
    if args.out.is_symlink() or (args.out.exists() and (not args.out.is_dir() or any(args.out.iterdir()))):
        parser.error("Output directory must be new or empty")
    args.out = args.out.resolve()
    if args.source:
        if not args.source.is_dir() or args.source.is_symlink():
            parser.error("Source must be a real directory")
        args.source = args.source.resolve(strict=True)
        if args.out.is_relative_to(args.source) or args.source.is_relative_to(args.out):
            parser.error("Output and source must be separate directories")
    return args


def main(argv=None):
    args = options(argv)
    os.umask(0o077)
    args.out.mkdir(parents=True, exist_ok=True)
    source = args.source or (args.out / "okf")
    if args.source is None:
        pages.generate(args.out, args.size)
    names, fixture, identity = check_source(
        source, args.size, FIXTURE_SHA256 if args.size == 50000 else None,
    )
    probe = paths.compile_probe(args.out, None)
    compared = Run(args, probe, source, names)
    binary_hashes = {label: c.file_sha(p) for label, p in compared.bins.items()}
    manifest = {
        "schema": 1, "binaries": binary_hashes, "script": c.file_sha(Path(__file__)),
        "support": {Path(m.__file__).name: c.file_sha(Path(m.__file__)) for m in (c, paths, warm, pages)},
        "fixture": fixture, "reused_fixture": bool(args.source), "documents": args.size,
        "rounds": args.rounds, "streams": args.streams, "requests": args.requests,
        "cases": CASES, "flags": paths.FLAGS, "seed": SEED + args.size,
        "nice": os.getpriority(os.PRIO_PROCESS, 0),
        "definitions": {
            "process": "Single CLI fork through wait4, with a small C launcher. Peak RSS from wait4.",
            "first": "Stream Popen through the first newline, including CLI startup.",
            "windows": "Position 2, 3-6, 7-32 and 33 through the end. One blocking request at a time.",
            "ms": "Wall time. P50 median, p95 nearest rank. Frames in the same process are correlated.",
            "paired": "Median difference of process-block medians. Negative favors the first named arm.",
            "peak_kib": "VmHWM at each stream window end. resident_kib is current VmRSS at that time.",
            "cpu_ms": "Process user + system CPU through exit, not per-query CPU.",
            "bytes": "UTF-8 stdout bytes including newline. All three replies must be identical.",
            "order": "Every case uses all six execution orders per six process or stream blocks.",
            "source": "Same synthetic Markdown root, new isolated SQLite catalog for each binary.",
            "setup": "One watch --once --warm per binary. Setup order is fixed. OS cache retained.",
            "mixed": "Cycle through all other cases in listed order. Individual repeated keys also "
                     "appear in dedicated cases. Query sequences are stored in timings.jsonl.",
            "traces": "Untimed --explain replay of stream block zero on builds exposing page counters. "
                      "Null means no packed-page summary for that request.",
            "usage": "CPU cgroup data can include other work. No claim of hardware exclusivity.",
        },
    }
    c.write_json(args.out / "manifest.json", manifest)
    report = compared.execute()
    c.require(check_source(source, args.size, fixture) == (names, fixture, identity),
              "Fixture contents, permissions or identity changed")
    c.require({label: c.file_sha(p) for label, p in compared.bins.items()} == binary_hashes,
              "Binary changed during run")
    report.update(fixture=fixture, source_unchanged=True)
    c.write_json(args.out / "report.json", report)
    print("checked", report["triples"], "triples", report["bytes_per_binary"], "bytes per binary")


if __name__ == "__main__":
    main()
