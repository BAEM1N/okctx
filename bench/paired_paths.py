#!/usr/bin/env python3
"""Compare indexed path filters with BM25 on deterministic synthetic Markdown.

Linux, Python 3.11+, paired_context.py, a C compiler and SQLite headers.
Keep the output directory empty. The run retains its private caches, the
compiled measurement helper, raw timings, query plans and summaries.

  nice -n 15 python3 paired_paths.py --binary ./okctx --out run

Optionally pass --fixtures PREVIOUS to reuse paired_context.py documents,
and --sqlite-archive LIBSQLITE3_A for the same SQLite build as the executable.
The default system SQLite planner can differ from the CLI. Query plans apply to
the prepared page/count SQL only. Initial indexing reads Markdown separately.
"""
import argparse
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
    from . import paired_context as shared
else:
    import paired_context as shared

require = shared.require
METRICS = ["prefix", "contains", "bm25"]
FILTERS = ["prefix", "contains", "prefix_count", "contains_count"]
CASES = {
    "qualified": METRICS,
    "in_wide": METRICS,
    "in_small": METRICS,
    "basename": METRICS,
    "missing": METRICS,
    "many": FILTERS,
    "small_many": FILTERS,
}
FLAGS = ["--scope", "project", "--decision", "off", "--budget", "500", "--limit", "5"]

# The fresh CLI is a child of this small C process. Its Linux ru_maxrss does
# not inherit the footprint of the Python benchmark driver before exec.
PROBE = r"""
#define _GNU_SOURCE
#include <sqlite3.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

static long long now(void) {
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t)) exit(2);
    return t.tv_sec * 1000000000LL + t.tv_nsec;
}

int main(int argc, char **argv) {
    if (argc >= 3 && !strcmp(argv[1], "run")) {
        struct rusage usage;
        int status;
        long long start = now();
        pid_t pid = fork();
        if (pid == 0) {
            execv(argv[2], argv+2);
            _exit(127);
        }
        if (pid < 0 || wait4(pid, &status, 0, &usage) != pid) return 3;
        long long elapsed = now() - start;
        if (!WIFEXITED(status) || WEXITSTATUS(status)) return 4;
        long long cpu = (usage.ru_utime.tv_sec + usage.ru_stime.tv_sec) * 1000000LL
            + usage.ru_utime.tv_usec + usage.ru_stime.tv_usec;
        fprintf(stderr, "%lld %ld %lld\n", elapsed, usage.ru_maxrss, cpu);
        return 0;
    }
    if (argc != 8 || strcmp(argv[1], "sql")) return 5;
    sqlite3 *db = NULL;
    sqlite3_stmt *q = NULL;
    if (sqlite3_open_v2(argv[2], &db, SQLITE_OPEN_READONLY, NULL)) return 6;
    if (sqlite3_prepare_v2(db, argv[3], -1, &q, NULL) || !q || !sqlite3_stmt_readonly(q)) return 7;
    int args = sqlite3_bind_parameter_count(q);
    for (int i=1; i<=args; ++i) {
        int rc;
        if (i == 1) rc = sqlite3_bind_int64(q, i, atoll(argv[4]));
        else if (i >= 5) rc = sqlite3_bind_int(q, i, i == 5 ? 6 : 0);
        else if (!strcmp(argv[3+i], "-")) rc = sqlite3_bind_null(q, i);
        else rc = sqlite3_bind_text(q, i, argv[3+i], -1, SQLITE_STATIC);
        if (rc) return 8;
    }
    int step;
    while ((step = sqlite3_step(q)) == SQLITE_ROW) {
        for (int i=0; i<sqlite3_column_count(q); ++i) {
            const unsigned char *s = sqlite3_column_text(q,i);
            printf("%s%s", i ? "\t" : "", s ? (const char*)s : "");
        }
        putchar('\n');
    }
    sqlite3_finalize(q);
    sqlite3_close(db);
    return step == SQLITE_DONE ? 0 : 9;
}
"""


def compile_probe(out, archive):
    program = out / "probe"
    libs = [str(archive.resolve(strict=True))] if archive else ["-lsqlite3"]
    subprocess.run(["cc", "-O2", "-Wall", "-std=c11", "-x", "c", "-", "-x", "none",
                    "-o", str(program), *libs, "-lpthread", "-ldl", "-lm"],
                   input=PROBE.encode(), env={**os.environ, "TMPDIR": str(out)}, check=True)
    return program


# Same partial-index query used by the path reader in src/harness/paths.rs.
COND = """ FROM docs_v2 INDEXED BY docs_path_lengths
 WHERE bundle=?1 AND meta IS NOT NULL AND path>=?2 AND path<coalesce(?3,x'')
 AND (?4 IS NULL OR instr(CASE WHEN ?2='' THEN path ELSE substr(path,length(?2)+1) END,?4)>0)"""
SELECT = "SELECT path" + COND + " ORDER BY path LIMIT ?5 OFFSET ?6"
COUNT = "SELECT count(*)" + COND


def inspect_plan(probe, binary, db):
    def sql(statement, bounds=("", "-", "-")):
        result = subprocess.run([str(probe), "sql", str(db), statement, "1", *bounds],
                                capture_output=True, check=True, text=True)
        return [line.split("\t") for line in result.stdout.splitlines()]

    version, source = sql("SELECT sqlite_version(),sqlite_source_id()")[0]
    result = {"sqlite": version, "source_id": source,
              "source_id_in_binary": source.encode() in binary.read_bytes(), "plans": []}
    roots = dict(sql("SELECT name,rootpage FROM sqlite_master WHERE name IN "
                     "('docs_v2','docs_path_lengths')"))
    require(sql("SELECT id FROM bundles_v2") == [["1"]], "Unexpected bundle")
    for label, bounds in [
        ("prefix", ("wide/item000043", "wide/item000044", "-")),
        ("contains", ("", "-", "wide/item000043")),
        ("scoped_contains", ("wide/", "wide0", "item000043")),
        ("common_prefix", ("wide/item", "wide/iten", "-")),
        ("common_contains", ("", "-", "wide/item")),
    ]:
        for mode, statement in [("ids", SELECT), ("count", COUNT)]:
            plan = sql("EXPLAIN QUERY PLAN " + statement, bounds)
            ops = sql("EXPLAIN " + statement, bounds)
            cursors = {op[2]: op[3] for op in ops if op[1] == "OpenRead"}
            columns = [(cursors.get(op[2]), op[3]) for op in ops if op[1] == "Column"]
            uses_path_index = roots["docs_path_lengths"] in cursors.values()
            table_columns = [col for page, col in columns if page == roots["docs_v2"]]
            require(uses_path_index, "Path index not opened")
            result["plans"].append({
                "case": label, "projection": mode, "sql": statement, "bounds": bounds,
                "query_plan": [row[3] for row in plan],
                "table_columns": table_columns,
                "index_columns": sorted({col for page, col in columns
                                         if page == roots["docs_path_lengths"]}),
                "deferred_seek": any(op[1] == "DeferredSeek" for op in ops),
                "opcodes": ops,
            })
    return result


def request(n, case, index, method):
    j = 32 + ((index + 2) * 7919 + 37) % (n // 2)
    stem = f"item{j:06}"
    small = f"item{(index + 1) % 32:06}"
    key, folder = {
        "qualified": ("wide/" + stem, ""),
        "in_wide": (stem, "wide"),
        "in_small": (small, "small"),
        "basename": (stem, ""),
        "missing": (f"noitem{j:06}", ""),
        "many": ("wide/item", ""),
        "small_many": ("item", "small"),
    }[case]
    if case == "missing":
        total, ids = 0, []
    elif case == "small_many":
        total, ids = 32, [f"project:small/item{i:06}.md" for i in range(5)]
    elif case == "many":
        total, ids = n // 2, [f"project:wide/item{i:06}.md" for i in range(32, 37)]
    else:
        suffix = "small/" + small if case == "in_small" else "wide/" + stem
        total, ids = 1, [f"project:{suffix}.md"]
    turn = {"query": key}
    if folder:
        turn["under"] = f"project:{folder}/"
    if method != "bm25":
        turn["path"] = method.removesuffix("_count")
        if method.endswith("_count"):
            turn["count"] = True
    return turn, total, ids


def cli(binary, source, turn):
    args = [str(binary), "context", turn["query"], "--markdown", str(source), *FLAGS]
    if "under" in turn:
        args.extend(["--under", turn["under"]])
    if "path" in turn:
        args.extend(["--via", "path" if turn["path"] == "contains" else "prefix"])
    else:
        args.extend(["--mode", "bm25"])
    if turn.get("count"):
        args.append("--count")
    if turn.get("refresh"):
        args.append("--refresh")
    return args


def check(data, case, turn, total, ids):
    require(len(data) <= 500 and data.endswith(b"\n") and data.count(b"\n") == 1,
            f"{case}: invalid frame")
    obj = json.loads(data)
    if turn.get("count"):
        require(obj == {"kind": "count", "rows": [[total]]}, f"{case}: incorrect count")
        return {"matches": True}
    if "path" in turn:
        # A basename alone cannot prefix a path that starts with a folder.
        expected = [] if case == "basename" and turn["path"] == "prefix" else ids
        result = {"kind": "path", "rows": [[key] for key in expected]}
        if total > 5:
            result["next"] = 5
        require(obj == result, f"{case}: incorrect path page")
    else:
        require(obj["kind"] == "search", f"{case}: BM25 not used")
    returned = [r[0] for r in obj["rows"]]
    require(len(set(returned)) == len(returned) <= 5, "Too many or duplicate IDs")
    require(all(k.startswith(turn.get("under", "project:")) for k in returned), "Scope escaped")
    stats = {"matches": returned == ids, "rows": len(returned)}
    if total == 1:
        stats["hit1"] = returned[:1] == ids
        stats["hit5"] = ids[0] in returned
    return stats


def standalone(probe, binary, root, source, turn):
    p = subprocess.run([str(probe), "run", *cli(binary, source, turn)],
                       cwd=root / "isolated", env=shared.env(root, "isolated"),
                       capture_output=True, stdin=subprocess.DEVNULL, check=True)
    elapsed, peak, cpu = map(int, p.stderr.split())
    return [(p.stdout, elapsed / 1e6)], peak, cpu / 1e3


def stream(binary, root, source, turns):
    args = [str(binary), "context", "-", "--stream", "--stable-index", "--mode", "bm25",
            "--markdown", str(source), *FLAGS]
    answers = []
    with tempfile.TemporaryFile(dir=root) as errors:
        start = time.perf_counter_ns()
        with subprocess.Popen(args, cwd=root / "isolated", env=shared.env(root, "isolated"),
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors) as p:
            for i, turn in enumerate(turns):
                line = (json.dumps(turn) + "\n").encode()
                if i:
                    start = time.perf_counter_ns()
                p.stdin.write(line)
                p.stdin.flush()
                data = p.stdout.readline()
                elapsed = time.perf_counter_ns() - start
                require(data, "Stream stopped early")
                answers.append((data, elapsed / 1e6))
            info = Path(f"/proc/{p.pid}/status").read_text(encoding="utf-8", errors="replace")
            peak = int(next(s for s in info.splitlines() if s.startswith("VmHWM:")).split()[1])
            p.stdin.close()
            require(not p.stdout.read(), "Stream returned extra frames")
        require(p.returncode == 0 and not errors.tell(), "Stream command failed")
    return answers, peak, None


def source_digest(source, n):
    """Recheck file identity and modes separately from byte identity."""
    import hashlib
    import stat
    content, attrs = hashlib.sha256(), hashlib.sha256()
    counts = {"small": 32, "wide": n // 2, "other": n - 32 - n // 2}
    require(not source.is_symlink() and {x.name for x in source.iterdir()} == set(counts),
            "Expected only generated test folders")
    for folder, size in counts.items():
        branch = source / folder
        require(not branch.is_symlink() and sum(1 for _ in branch.iterdir()) == size,
                "Invalid generated test folder")
    for i in range(n):
        folder = "small" if i < 32 else "wide" if i < n // 2 + 32 else "other"
        name = f"{folder}/item{i:06}.md"
        f = source / name
        st = f.lstat()
        require(stat.S_ISREG(st.st_mode), "Expected regular synthetic files")
        attrs.update(str((name, st.st_mode, st.st_mtime_ns, st.st_ino, st.st_size)).encode())
        content.update(name.encode() + b"\0" + f.read_bytes() + b"\0")
    return content.hexdigest(), attrs.digest()


def aggregate(samples):
    slots = defaultdict(list)
    for row in samples:
        slots[(row["phase"], row["case"], row["method"])].append(row)
    result = []
    for (phase, case, method), rows in sorted(slots.items()):
        stats = {"phase": phase, "case": case, "method": method}
        for name in ["ms", "bytes", "cpu_ms"]:
            if rows[0][name] is not None:
                stats[name] = shared.metric([r[name] for r in rows])
        if phase != "stream_first":
            peaks = {r["block"]: r["rss_kib"] for r in rows}
            stats["rss_kib"] = shared.metric(list(peaks.values()))
        for name in ["matches", "hit1", "hit5"]:
            if name in rows[0]:
                stats[name] = sum(r[name] for r in rows)
        stats["bytes_total"] = sum(r["bytes"] for r in rows)
        result.append(stats)
    return result


def usage():
    import resource
    point = {"wall_ms": time.monotonic_ns() / 1e6}
    for key, source in [("driver", resource.RUSAGE_SELF), ("children", resource.RUSAGE_CHILDREN)]:
        use = resource.getrusage(source)
        point[key + "_ms"] = (use.ru_utime + use.ru_stime) * 1000
    try:
        stats = dict(line.split() for line in Path("/sys/fs/cgroup/cpu.stat").read_text().splitlines())
        for name in ["usage_usec", "throttled_usec", "nr_throttled"]:
            if name in stats:
                point[name] = int(stats[name])
    except OSError:
        pass
    return point


def compare(args, probe, n):
    root = args.out / str(n)
    root.mkdir()
    (root / "isolated").mkdir()
    if args.fixtures:
        parent = args.fixtures.resolve(strict=True) / str(n)
        source = parent / "okf"
        expected = json.loads((parent / "report.json").read_text(encoding="utf-8"))["fixture"]
    else:
        source = root / "okf"
        expected = shared.make_fixture(source, n)
    identity = source_digest(source, n)
    require(identity[0] == expected, "Changed input corpus")
    print("prepare", n, flush=True)
    priming, peak, _ = standalone(probe, args.binary, root, source,
                                  {"query": "wide/item000043", "path": "prefix"})
    require(json.loads(priming[0][0])["rows"] == [["project:wide/item000043.md"]], "Priming failed")
    catalog = shared.status(root, "isolated")
    print("indexed", n, round(priming[0][1], 3), "ms", flush=True)
    randomizer = random.Random(4237 + n)
    orders = {case: randomizer.sample(methods, len(methods)) for case, methods in CASES.items()}
    refreshes = []
    samples = []
    reference = {}
    before = usage()
    with (root / "timings.jsonl").open("x", encoding="utf-8") as log:
        for phase, count in [("process", args.rounds), ("stream", args.streams)]:
            for block in range(count):
                cases = list(CASES)
                randomizer.shuffle(cases)
                for case in cases:
                    order = orders[case]
                    shift = block % len(order)
                    indices = ([block] if phase == "process" else
                               [-1, *range(block * args.batch, (block + 1) * args.batch)])
                    if time.time() - catalog["checked"] >= 45:
                        # Keep occasional reconciliations outside timed samples.
                        refresh, _, _ = standalone(probe, args.binary, root, source,
                                                   {"query": "wide/item000043", "path": "prefix",
                                                    "refresh": True})
                        refreshes.append([phase, block, case, refresh[0][1]])
                        catalog = shared.status(root, "isolated")
                    for method in order[shift:] + order[:shift]:
                        tasks = [request(n, case, i, method) for i in indices]
                        turns = [t[0] for t in tasks]
                        if phase == "process":
                            results, peak, cpu = standalone(probe, args.binary, root, source, turns[0])
                        else:
                            results, peak, cpu = stream(args.binary, root, source, turns)
                        require(shared.status(root, "isolated") == catalog, "Catalog changed during trial")
                        for i, task, (data, ms) in zip(indices, tasks, results, strict=True):
                            scores = check(data, case, *task)
                            # Prefix and contains are equivalent on anchored strings.
                            # A root-relative basename and ranked rows have different semantics.
                            group = ("count" if method.endswith("_count") else
                                     method if case == "basename" or method == "bm25" else "ids")
                            key = case, i, group
                            shared.match(reference.setdefault(key, data), data, key)
                            record = dict(phase="stream_first" if i < 0 else phase, block=block,
                                          case=case, method=method, index=i, ms=ms, bytes=len(data),
                                          sha256=shared.sha(data), rss_kib=peak, cpu_ms=cpu, **scores)
                            samples.append(record)
                            print(json.dumps(record), file=log)
                    log.flush()
            print(n, phase, "finished", flush=True)
    after = usage()
    workload = {k: round(after[k] - before[k], 3) for k in before.keys() & after.keys()}
    db = root / "isolated/cache/search.sqlite3"
    shared.verify_cache(root, "isolated", n)
    shared.write_json(root / "plans.json", inspect_plan(probe, args.binary, db))
    protected = all((p.stat().st_mode & 0o077) == 0 for p in db.parent.iterdir() if p.is_file())
    require(identity == source_digest(source, n), "Input identity, permissions or content changed")
    require(protected, "Unexpected group or other access to benchmark cache")
    report = {"documents": n, "fixture": expected, "index_ms": priming[0][1],
              "db_bytes": catalog["db_bytes"], "untimed_refreshes": refreshes, "usage": workload,
              "source_unchanged": True, "cache_private": True, "observations": len(samples),
              "results": aggregate(samples)}
    shared.write_json(root / "report.json", report)
    print("checked", n, len(samples), "frames", flush=True)
    return len(samples)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--fixtures", type=Path, help="Reuse a previous paired_context.py output")
    parser.add_argument("--sqlite-archive", type=Path, help="Optional trusted SQLite static library")
    parser.add_argument("--sizes", nargs="+", type=int, default=[200, 5000, 50000])
    parser.add_argument("--rounds", type=int, default=24)
    parser.add_argument("--streams", type=int, default=8)
    parser.add_argument("--batch", type=int, default=5)
    args = parser.parse_args(argv)
    if not sys.platform.startswith("linux") or sys.version_info < (3, 11):
        parser.error("Linux with Python 3.11+ required")
    if not args.binary.is_file() or not os.access(args.binary, os.X_OK):
        parser.error("Expected an executable")
    if min(args.sizes) < 200 or max(args.sizes) > 999999 or len(set(args.sizes)) != len(args.sizes):
        parser.error("Use distinct sizes between 200 and 999999")
    if min(args.rounds, args.streams, args.batch) < 1:
        parser.error("Expected positive sample counts")
    if args.out.is_symlink() or (args.out.exists() and (not args.out.is_dir() or any(args.out.iterdir()))):
        parser.error("Provide a new or empty output directory")
    args.out = args.out.resolve()
    args.binary = args.binary.resolve()
    os.umask(0o077)
    args.out.mkdir(parents=True, exist_ok=True)
    probe = compile_probe(args.out, args.sqlite_archive)
    manifest = {
        "schema": 1, "binary": shared.file_sha(args.binary), "script": shared.file_sha(Path(__file__)),
        "support": shared.file_sha(Path(shared.__file__)), "flags": FLAGS, "sizes": args.sizes,
        "rounds": args.rounds, "streams": args.streams, "batch": args.batch,
        "nice": os.getpriority(os.PRIO_PROCESS, 0),
        "archive": shared.file_sha(args.sqlite_archive) if args.sqlite_archive else None,
        "definitions": {
            "process": "CLOCK_MONOTONIC fork to wait4, including CLI startup. RSS from wait4.",
            "stream": "Request write through newline, after first reply. VmHWM per stream process.",
            "stream_first": "Start through first reply. Excluded from warm request distributions.",
            "matches": "Exact target ID list ignoring titles. For count cases, exact expected count.",
            "hit1": "Top ID equals the unique target. An unqualified basename cannot match a prefix.",
            "bytes": "UTF-8 bytes including newline. BM25 returns titles too. Path queries return IDs.",
            "index_ms": "First prefix request in an empty independent cache. OS cache retained.",
            "plans": "Read-only EXPLAIN of page/count SQL. Does not trace catalog validation or building.",
            "cpu": "Cgroup values include other processes. No claim of exclusive hardware.",
        },
    }
    shared.write_json(args.out / "manifest.json", manifest)
    total = sum(compare(args, probe, n) for n in args.sizes)
    require(shared.file_sha(args.binary) == manifest["binary"], "Executable changed")
    shared.write_json(args.out / "summary.json", {"observations": total})
    print("finished", total)


if __name__ == "__main__":
    main()
