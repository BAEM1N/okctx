#!/usr/bin/env python3
"""Compare two okctx binaries before and after preparing a Markdown path index.

Linux, Python 3.11+, cc, SQLite headers, paired_context.py, paired_paths.py and
paired_warm.py. No model or network operations. Use an empty output directory.
The benchmark retains the synthetic corpus, SQLite files and per-request data.

  nice -n 15 python3 paired_path_pages.py --baseline ./before --candidate ./after --out run

By default, the candidate must expose path_pages and path_bytes after warming.
Use --control for testing the runner against two builds without that feature.
Writes and edits target only this run's generated documents. Removal is modeled
by moving the newly added file outside the corpus. No source files are deleted.
"""
import argparse
import hashlib
import json
import os
import random
import statistics
import subprocess
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

if __package__:
    from . import paired_context as c
    from . import paired_paths as paths
    from . import paired_warm as warm
else:
    import paired_context as c
    import paired_paths as paths
    import paired_warm as warm

LABELS = c.LABELS
SEED = 2843
CASES = [
    "filename", "middle", "missing", "common", "korean", "korean_rare", "two_ascii",
    "two_korean", "under_half", "under_32", "under_excludes_parent", "prefix",
    "filename_count", "missing_count", "common_count", "korean_count", "two_ascii_count",
    "under_half_count", "prefix_count",
]


def generate(root, n):
    """Start with the shared synthetic corpus and localize a subset of other/."""
    source = root / "okf"
    initial = c.make_fixture(source, n)
    local = source / "other/한글/배포"
    local.mkdir(parents=True)
    for i in range(32 + n // 2, n, 10):
        (source / f"other/item{i:06}.md").rename(local / f"검증{i:06}.md")
    names = sorted(p.relative_to(source).as_posix() for p in source.rglob("*.md"))
    c.require(len(names) == len(set(names)) == n, "Fixture count mismatch")
    return initial, names


def digest(source, names):
    result = hashlib.sha256()
    for name in names:
        result.update(name.encode() + b"\0" + (source / name).read_bytes() + b"\0")
    return result.hexdigest()


def turn(query, folder="", prefix=False, count=False):
    request = {"query": query, "path": "prefix" if prefix else "contains"}
    if folder:
        request["under"] = f"project:{folder}/"
    if count:
        request["count"] = True
    return request


def request(case, n, index):
    i = 32 + ((index + 2) * 7919 + 37) % (n // 2)
    start = 32 + n // 2
    j = start + 10 * ((index + 1) % len(range(start, n, 10)))
    stem = f"item{i:06}"
    table = {
        "filename": turn(stem + ".md"),
        "middle": turn("de/" + stem),
        "missing": turn(f"absent{i:06}"),
        "common": turn("item"),
        "korean": turn("글/배포/검"),
        "korean_rare": turn(f"검증{j:06}"),
        "two_ascii": turn("em"),
        "two_korean": turn("검증"),
        "under_half": turn(stem, "wide"),
        "under_32": turn(f"item{(index + 1) % 32:06}", "small"),
        "under_excludes_parent": turn("wide/", "wide"),
        "prefix": turn("wide/" + stem, prefix=True),
    }
    req = table[case.removesuffix("_count")]
    if case.endswith("_count"):
        req["count"] = True
        if case == "prefix_count":
            req["query"] = "wide/item"
        if case == "under_half_count":
            req["query"] = "item"
    return req


def oracle(names, req):
    """Python literal matching on folder-relative paths in UTF-8 binary order."""
    start = req.get("under", "project:").removeprefix("project:")
    key = req["query"]
    prefix = req["path"] == "prefix"
    ids = []
    total = 0
    for name in names:
        if not name.startswith(start):
            continue
        relative = name[len(start):]
        match = relative.startswith(key) if prefix else key in relative
        if not match:
            continue
        total += 1
        if len(ids) < 5:
            ids.append(["project:" + name])
        if total > 5 and not req.get("count"):
            break
    if req.get("count"):
        return {"kind": "count", "rows": [[total]]}
    return {"kind": "path", "rows": ids, **({"next": 5} if total > 5 else {})}


def validate(case, data, expected):
    c.require(data.endswith(b"\n") and data.count(b"\n") == 1 and len(data) <= 500,
              f"{case}: invalid response frame")
    c.require(json.loads(data) == expected, f"{case}: response differs from synthetic path oracle")


def page_map(db):
    """Read only page keys and encoded path data, independent of the query code."""
    tables = {row[0] for row in db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    pages = {}
    if "path_chunks_v1" in tables:
        for tail, blob in db.execute("SELECT tail,data FROM path_chunks_v1 ORDER BY tail"):
            c.require(tail not in pages and isinstance(blob, bytes), "Invalid path chunk")
            pages[tail] = (c.sha(blob), len(blob))
    revision = None
    if "path_ready_v1" in tables:
        rows = db.execute("SELECT revision FROM path_ready_v1").fetchall()
        c.require(len(rows) <= 1, "Expected a single project")
        if rows:
            revision = rows[0][0]
    return pages, revision


def compare_pages(previous, current):
    same = sum(current.get(tail) == value for tail, value in previous.items())
    retained = sum((Counter(previous.values()) & Counter(current.values())).values())
    return {
        "before": len(previous), "after": len(current), "same_key_and_blob": same,
        "same_blob": retained, "removed_or_changed": len(previous) - retained,
        "new_or_changed": len(current) - retained,
        "payload_bytes": sum(size for _, size in current.values()),
    }


def apply_edit(root, names, kind, block):
    """Modify one generated file at a time. No links or external paths."""
    source = root / "okf"
    j = 32 + block
    old = f"wide/item{j:06}.md"
    renamed = f"wide/수정{j:06}.md"
    added = f"wide/추가{j:06}.md"

    def existing(name):
        path = source / name
        c.require(name in names and path.is_file() and path.resolve() == path
                  and path.stat().st_nlink == 1, "Expected a private generated document")
        return path

    if kind == "body":
        file = existing(old)
        with file.open("a", encoding="utf-8") as f:
            f.write(f"\n본문 수정 {block}\n")
        probes = {"current": turn(old), "body_only": turn("본문 수정")}
    elif kind == "rename":
        c.require(not (source / renamed).exists(), "Rename collision")
        existing(old).rename(source / renamed)
        names.remove(old)
        names.append(renamed)
        probes = {"current": turn(renamed), "old": turn(old)}
    elif kind == "add":
        with (source / added).open("xb") as f:
            f.write(existing(renamed).read_bytes())
        names.append(added)
        probes = {"current": turn(added), "added_count": turn("추가", "wide", count=True)}
    elif kind == "delete":
        outside = root / "departed"
        outside.mkdir(exist_ok=True)
        target = outside / Path(added).name
        c.require(not target.exists(), "Archive collision")
        existing(added).rename(target)
        names.remove(added)
        probes = {"absent": turn(added), "added_count": turn("추가", "wide", count=True)}
    else:
        raise ValueError(kind)
    names.sort()
    probes["folder_count"] = turn(".md", "wide", count=True)
    return probes


def summary(samples):
    metrics = c.summarize(samples)
    for item in metrics:
        for label in LABELS:
            subset = [r for r in samples if r["phase"] == item["phase"] and
                      r["case"] == item["case"] and r["binary"] == label]
            item[label]["bytes"] = c.metric([r["bytes"] for r in subset])
            if item["phase"] not in ("stream", "stream_first"):
                item[label]["rss_kib"] = c.metric([r["rss_kib"] for r in subset])
    return metrics


def watch_summary(rows):
    groups = defaultdict(list)
    for r in rows:
        groups[r["stage"]].append(r)
    result = {}
    for stage, pairs in groups.items():
        record = {"n": len(pairs)}
        for label in LABELS:
            record[label] = {key: c.metric([p[label][key] for p in pairs])
                             for key in ("ms", "cpu_ms", "rss_kib", "db_bytes", "path_payload_bytes")}
        record["paired_new_minus_base_ms"] = statistics.median(
            p["new"]["ms"] - p["base"]["ms"] for p in pairs)
        result[stage] = record
    return result


class Comparison:
    def __init__(self, root, args, probe, n, names):
        self.root, self.args, self.probe, self.n = root, args, probe, n
        self.source, self.names = root / "okf", names
        self.bins = {"base": args.baseline, "new": args.candidate}
        self.maps = {label: {} for label in LABELS}
        self.watches, self.samples, self.refreshes = [], [], []
        self.expected = {}
        self.routes = {}
        self.rng = random.Random(SEED + n)
        self.order = {case: self.rng.randrange(2) for case in CASES}
        for label in LABELS:
            (root / label / "isolated").mkdir(parents=True)

    def expected_output(self, req):
        key = tuple(sorted(req.items()))
        if key not in self.expected:
            self.expected[key] = oracle(self.names, req)
        return self.expected[key]

    def watch(self, stage, block, prepare):
        record = {"stage": stage, "block": block, "warm": prepare}
        seq = LABELS if (block + int(prepare)) % 2 == 0 else LABELS[::-1]
        record["order"] = seq
        for label in seq:
            home = self.root / label
            cmd = ["watch", "--once", "--markdown", str(self.source)]
            data, usage = warm.standalone(self.probe, self.bins[label], home, "isolated",
                                          cmd + (["--warm"] if prepare else []))
            obj = json.loads(data)
            state = warm.snapshot(home, "isolated")
            c.require(obj["kind"] == ("prepared" if prepare else "checked"), "Wrong watch operation")
            c.require(obj["revision"] == state["revision"] and obj["scope"] == "project",
                      "Inconsistent watch response")
            db = c.open_cache(home, "isolated")
            try:
                pages, revision = page_map(db)
                count, = db.execute("SELECT count(*) FROM docs_v2 WHERE meta IS NOT NULL").fetchone()
            finally:
                db.close()
            c.require(count == len(self.names), "Watch missed a document change")
            changed = compare_pages(self.maps[label], pages)
            if prepare:
                c.require(obj["documents"] == count, "Incorrect prepared document count")
                if label == "new" and not self.args.control:
                    c.require(obj.get("path_pages", 0) > 0 and obj.get("path_bytes", 0) > 0,
                              "Candidate did not report prepared path pages")
                    c.require(obj["path_pages"] == len(pages), "Path page count mismatch")
                    c.require(revision == state["revision"], "Prepared path revision mismatch")
            self.maps[label] = pages
            record[label] = dict(**state, **usage, watch=obj, stdout_bytes=len(data),
                                 page_delta=changed, path_revision=revision,
                                 path_payload_bytes=changed["payload_bytes"])
        self.watches.append(record)
        print(self.n, stage, block, *(round(record[k]["ms"], 3) for k in LABELS), flush=True)

    def before_request(self, label, key):
        home = self.root / label
        prior = c.status(home, "isolated")
        if time.time() - prior["checked"] >= 40:
            # --refresh is a forced re-read. A plain watch checks mtime and
            # length without invalidating prepared data on unchanged inputs.
            cmd = ["watch", "--once", "--markdown", str(self.source)]
            raw, usage = warm.standalone(self.probe, self.bins[label], home, "isolated", cmd)
            current = c.status(home, "isolated")
            c.require(json.loads(raw)["kind"] == "checked", "Ordinary watch check failed")
            c.require(current["revision"] == prior["revision"], "Unchanged input revision drifted")
            c.require(current["checked"] > prior["checked"], "Validation time did not advance")
            self.refreshes.append(dict(key=key, binary=label, kind="watch_once", ms=usage["ms"]))
            prior = current
        return prior

    def inspect_routes(self, stage):
        checked = {}
        for case in ("filename", "common_count", "prefix", "two_korean", "under_half"):
            req = request(case, self.n, 0)
            expected = self.expected_output(req)
            diag, raw = {}, {}
            for label in LABELS:
                home = self.root / label
                cmd = paths.cli(self.bins[label], self.source, req)
                result = subprocess.run([*cmd, "--explain"], cwd=home / "isolated",
                                        env=c.env(home, "isolated"), capture_output=True,
                                        stdin=subprocess.DEVNULL, check=True)
                raw[label] = result.stdout
                validate(case, result.stdout, expected)
                diag[label] = [line for line in result.stderr.decode().splitlines()
                               if line.startswith("sqlite path")]
            c.match(raw["base"], raw["new"], case)
            checked[case] = diag
        self.routes[stage] = checked

    def pair(self, log, phase, case, block, indices, requests, reverse):
        reference = None
        expected = [self.expected_output(req) for req in requests]
        stream = phase == "stream"
        for label in LABELS[::-1] if reverse else LABELS:
            home = self.root / label
            key = (phase, case, block)
            before = self.before_request(label, key)
            if stream:
                got, rss, cpu = paths.stream(self.bins[label], home, self.source, requests)
            else:
                got, rss, cpu = paths.standalone(self.probe, self.bins[label], home,
                                                 self.source, requests[0])
            c.require(before == c.status(home, "isolated"), "Unexpected catalog change during query")
            for i, req, answer, (data, ms) in zip(indices, requests, expected, got, strict=True):
                validate(case, data, answer)
                record = dict(binary=label, phase="stream_first" if i < 0 else phase, case=case,
                              block=block, index=i, ms=ms, rss_kib=rss, cpu_ms=cpu,
                              bytes=len(data), sha256=c.sha(data), request=req)
                self.samples.append(record)
                print(json.dumps(record, ensure_ascii=False), file=log)
            if reference is not None:
                for (left, _), (right, _) in zip(reference, got, strict=True):
                    c.match(left, right, key)
            reference = got
        log.flush()

    def cases(self, log, phase, count):
        for block in range(count):
            order = list(CASES)
            self.rng.shuffle(order)
            for case in order:
                if phase == "stream":
                    indices = [-1, *range(block * self.args.batch, (block + 1) * self.args.batch)]
                else:
                    indices = [block]
                requests = [request(case, self.n, i) for i in indices]
                self.pair(log, phase, case, block, indices, requests, (self.order[case] + block) % 2)
        print(self.n, phase, "checked", flush=True)

    def edits(self, log):
        for block in range(self.args.changes):
            for j, kind in enumerate(["body", "rename", "add", "delete"]):
                queries = apply_edit(self.root, self.names, kind, block)
                self.expected.clear()
                for stage, prepare in [("sync", False), ("rewarm", True)]:
                    self.watch(f"{kind}_{stage}", block, prepare)
                    for k, (name, req) in enumerate(queries.items()):
                        self.pair(log, stage, f"{kind}_{name}", block, [block], [req],
                                  (block + j + k + prepare) % 2)
                    if block == 0:
                        self.inspect_routes(f"{kind}_{stage}")

    def run(self):
        with (self.root / "timings.jsonl").open("x", encoding="utf-8") as log:
            self.watch("initial", 0, False)
            self.inspect_routes("fallback")
            self.cases(log, "fallback", self.args.sql_rounds)
            self.watch("first_warm", 0, True)
            self.inspect_routes("first_warm")
            for block in range(self.args.rechecks):
                self.watch("unchanged_warm", block, True)
            self.cases(log, "process", self.args.rounds)
            self.cases(log, "stream", self.args.streams)
            self.edits(log)
        for label in LABELS:
            c.verify_cache(self.root / label, "isolated", len(self.names))
            cache = self.root / label / "isolated/cache"
            c.require(all((p.stat().st_mode & 0o077) == 0 for p in cache.iterdir() if p.is_file()),
                      "Unexpected cache permissions")
        frames = self.args.sql_rounds + self.args.rounds + self.args.streams * (self.args.batch + 1)
        expected = len(CASES) * frames + 4 * 3 * 2 * self.args.changes
        c.require(len(self.samples) == 2 * expected, "Unexpected sample count")
        c.write_json(self.root / "watch.json", self.watches)
        return dict(documents=self.n, pairs=expected, watch=watch_summary(self.watches),
                    comparisons=summary(self.samples), untimed_refreshes=self.refreshes,
                    routes=self.routes, cache_private=True,
                    bytes_per_arm=sum(row["bytes"] for row in self.samples if row["binary"] == "base"))


def options(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--sizes", type=int, nargs="+", default=[50000])
    parser.add_argument("--sql-rounds", type=int, default=4, help="Processes per case before warming")
    parser.add_argument("--rounds", type=int, default=24, help="Processes per case after warming")
    parser.add_argument("--streams", type=int, default=8)
    parser.add_argument("--batch", type=int, default=5, help="Timed queries per stream after first reply")
    parser.add_argument("--rechecks", type=int, default=4, help="Repeated unchanged warm operations")
    parser.add_argument("--changes", type=int, default=4, help="Rounds of body/rename/add/remove")
    parser.add_argument("--control", action="store_true", help="Allow candidates without path pages")
    args = parser.parse_args(argv)
    if not sys.platform.startswith("linux") or sys.version_info < (3, 11):
        parser.error("Use Linux and Python 3.11+")
    for binary in (args.baseline, args.candidate):
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error("Expected two executables")
    if min(args.sizes) < 200 or max(args.sizes) > 999999 or len(set(args.sizes)) != len(args.sizes):
        parser.error("Use distinct corpus sizes between 200 and 999999")
    if min(args.sql_rounds, args.rounds, args.streams, args.batch, args.rechecks, args.changes) < 1:
        parser.error("Use positive sample counts")
    if args.changes > min(args.sizes) // 2:
        parser.error("Too many rounds of edits for corpus size")
    if args.out.is_symlink() or (args.out.exists() and (not args.out.is_dir() or any(args.out.iterdir()))):
        parser.error("Use a new or empty output directory")
    args.out = args.out.resolve()
    args.baseline = args.baseline.resolve()
    args.candidate = args.candidate.resolve()
    return args


def main(argv=None):
    args = options(argv)
    os.umask(0o077)
    args.out.mkdir(parents=True, exist_ok=True)
    probe = paths.compile_probe(args.out, None)
    binaries = {"base": args.baseline, "new": args.candidate}
    manifest = {
        "schema": 1, "binaries": {k: c.file_sha(v) for k, v in binaries.items()},
        "script": c.file_sha(Path(__file__)),
        "support": {Path(m.__file__).name: c.file_sha(Path(m.__file__)) for m in (c, paths, warm)},
        "sizes": args.sizes, "rounds": args.rounds, "sql_rounds": args.sql_rounds,
        "streams": args.streams, "batch": args.batch, "rechecks": args.rechecks,
        "changes": args.changes, "control": args.control, "cases": CASES, "flags": paths.FLAGS,
        "nice": os.getpriority(os.PRIO_PROCESS, 0),
        "definitions": {
            "base": "Reference binary in a private home. new is the candidate in another home.",
            "initial": "watch --once on an empty catalog with OS caches retained, one observation.",
            "fallback": "Requests after initial sync, before any optional preparation.",
            "first_warm": "First watch --once --warm on that existing catalog, one observation.",
            "unchanged_warm": "Repeat with no edits, including the normal filesystem check.",
            "process": "CLOCK_MONOTONIC fork to wait4, including CLI startup. Peak RSS from wait4.",
            "stream": "Serial write through newline after first reply. One VmHWM per stream.",
            "stream_first": "Process start through first reply, excluded from warm stream timings.",
            "sync": "First plain watch after one change, followed by standalone path checks.",
            "rewarm": "Explicit warm after sync. Same checks. Edit costs must include sync too.",
            "page_delta": "SHA-256 of encoded payloads across observations. Retention describes "
                          "identical content, not actual SQLite write counts.",
            "bytes_per_arm": "Search stdout only, including newline. Watch JSON may differ.",
            "db_bytes": "SQLite page count times page size. WAL and shared memory excluded.",
            "cpu": "Cgroup counters also include other activity. Hardware is not assumed exclusive.",
        },
    }
    c.write_json(args.out / "manifest.json", manifest)
    totals = {"pairs": 0, "bytes_per_arm": 0, "matching_bytes": True, "oracle": True}
    for n in args.sizes:
        print("prepare", n, flush=True)
        root = args.out / str(n)
        root.mkdir()
        initial, names = generate(root, n)
        fingerprint = digest(root / "okf", names)
        bench = Comparison(root, args, probe, n, names)
        before = paths.usage()
        report = bench.run()
        after = paths.usage()
        report.update(original_fixture=initial, fixture=fingerprint,
                      fixture_after_edits=digest(root / "okf", names),
                      usage={k: round(after[k] - before[k], 3) for k in before.keys() & after.keys()})
        c.write_json(root / "report.json", report)
        for key in ("pairs", "bytes_per_arm"):
            totals[key] += report[key]
        print(n, "checked", report["pairs"], "pairs", flush=True)
    c.require({k: c.file_sha(v) for k, v in binaries.items()} == manifest["binaries"],
              "Executable changed during run")
    c.write_json(args.out / "summary.json", totals)
    print(json.dumps(totals))


if __name__ == "__main__":
    main()
