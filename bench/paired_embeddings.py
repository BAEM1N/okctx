"""Paired loopback measurement of vector decoding and SQLite hits.

Only the CLI talks to a socket, bound to localhost. Synthetic negative and
positive floats exercise normalization and nontrivial ranking. SHA-256 checks
cover all retrieved page bytes and the exact stored vectors across both arms.
"""

import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import tempfile
import threading
import time
from contextlib import closing
from functools import lru_cache
from http.server import HTTPServer
from pathlib import Path
from statistics import median

from paired_connections import Stub
from paired_summary import quantile, write

MODELS = {"embeddinggemma-2": 768, "qwen3-embedding-0.6b": 1024}


@lru_cache(maxsize=512)
def values(text, width):
    seq = hashlib.shake_128(text.encode()).digest(width)
    return json.dumps(
        [round((x - 127.5) / 2048, 9) for x in seq], separators=(",", ":")
    ).encode()


class VectorStub(Stub):
    def do_POST(self):
        content = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        model = content["model"]
        batch = content["input"]
        if (
            self.path != "/v1/embeddings"
            or self.headers.get_all("Authorization") != ["Bearer vector-only"]
            or model != self.server.model
            or not 1 <= len(batch) <= 16
        ):
            self.send_error(400)
            return
        self.server.batches.append(len(batch))
        data = b",".join(
            b'{"index":%d,"embedding":' % i + values(batch[i], MODELS[model]) + b"}"
            for i in reversed(range(len(batch)))
        )
        raw = b'{"object":"list","data":[' + data + b'],"usage":{"total_tokens":81}}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)


def high_water(pid):
    path = Path(f"/proc/{pid}/status")
    if path.exists():
        for s in path.read_text().splitlines():
            if s.startswith("VmHWM:"):
                return int(s.split()[1])
    return ""


def run_process(exe, base, gateway, count, repeats):
    url = f"http://127.0.0.1:{gateway.server_port}"
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        root = Path(tmp)
        cache = root / "cache"
        env = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith(("OKCTX_", "LITELLM_"))
        }
        env.update(
            OKCTX_PROJECT=str(base / "okf"),
            OKCTX_GLOBAL=str(root / "none"),
            OKCTX_CONFIG=str(root / "none"),
            OKCTX_CACHE=str(cache),
            OKCTX_EMBEDDING_URL=url,
            OKCTX_EMBEDDING_MODEL=gateway.model,
            OKCTX_EMBEDDING_KEY="vector-only",
            OKCTX_NO_MODEL_TIMEOUT="1",
        )
        cmd = [
            exe,
            "context",
            "-",
            "--stream",
            "--stable-index",
            "--scope",
            "project",
            "--decision",
            "off",
            "--mode",
            "remote",
            "--evidence",
            "all",
            "--limit",
            "3",
            "--budget",
            "4096",
        ]
        inputs = [
            (json.dumps(f"Nimbus release procedure {i:04d}") + "\n").encode()
            for i in range(count)
        ]
        times = []
        pages = []
        started = tick = time.perf_counter_ns()
        with subprocess.Popen(
            cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd=root, env=env
        ) as p:
            try:
                for turn in range(1 + repeats):
                    for i, q in enumerate(inputs):
                        if times:
                            tick = time.perf_counter_ns()
                        p.stdin.write(q)
                        p.stdin.flush()
                        raw = p.stdout.readline()
                        times.append((time.perf_counter_ns() - tick) / 1e6)
                        value = json.loads(raw)
                        if (
                            len(raw) > 4096
                            or value["kind"] != "evidence"
                            or len(value["rows"]) != 3
                        ):
                            raise ValueError("Unexpected result")
                        if not turn:
                            pages.append(raw)
                        elif raw != pages[i]:
                            raise ValueError("Rank changed after reload")
                rss = high_water(p.pid)
                io_path = Path(f"/proc/{p.pid}/io")
                ios = {}
                if io_path.exists():
                    ios = {
                        s.split(":")[0]: int(s.split()[1])
                        for s in io_path.read_text().splitlines()
                    }
                files = list(cache.glob("remote.sqlite3*"))
                open_bytes = sum(f.stat().st_size for f in files)
                closing_tick = time.perf_counter_ns()
            finally:
                p.stdin.close()
            if p.wait():
                raise RuntimeError("okctx failed")
        end = time.perf_counter_ns()
        closed_bytes = sum(f.stat().st_size for f in cache.glob("remote.sqlite3*"))
        if gateway.batches != [16, 16] + [1] * count:
            raise ValueError(f"Unexpected vector batches {gateway.batches}")
        with closing(
            sqlite3.connect((cache / "remote.sqlite3").as_uri() + "?mode=ro", uri=True)
        ) as db:
            vectors = [
                x for (x,) in db.execute("SELECT vector FROM vectors ORDER BY vector")
            ]
        if (
            len(vectors) != count + 32
            or len(set(vectors)) != len(vectors)
            or any(len(v) != 4 * MODELS[gateway.model] for v in vectors)
        ):
            raise ValueError("Unexpected vectors")
        warm = times[count:]
        return dict(
            queries=count,
            repeats=repeats,
            vector_calls=len(gateway.batches),
            connections=gateway.connections,
            unique_vectors=len(vectors),
            first_ms=round(times[0], 4),
            fresh_ms=round(sum(times[:count]), 4),
            warm_ms=round(sum(warm), 4),
            warm_p50_ms=round(median(warm), 4),
            warm_p95_ms=round(quantile(warm, 0.95), 4),
            peak_rss_kib=rss,
            elapsed_ms=round((end - started) / 1e6, 4),
            exit_ms=round((end - closing_tick) / 1e6, 4),
            open_bytes=open_bytes,
            closed_bytes=closed_bytes,
            read_calls=ios.get("syscr", ""),
            write_calls=ios.get("syscw", ""),
            logical_writes=ios.get("wchar", ""),
            scheduled_writes=ios.get("write_bytes", ""),
            vector_sha256=hashlib.sha256(b"".join(vectors)).hexdigest(),
            result_sha256=hashlib.sha256(b"".join(pages)).hexdigest(),
        )


def measure(exe, root, model, n, repeats):
    with HTTPServer(("127.0.0.1", 0), VectorStub) as gateway:
        gateway.model = model
        gateway.connections = 0
        gateway.batches = []
        gateway.lock = threading.Lock()
        worker = threading.Thread(
            target=gateway.serve_forever, kwargs={"poll_interval": 0.01}
        )
        worker.start()
        try:
            return run_process(exe, root, gateway, n, repeats)
        finally:
            gateway.shutdown()
            worker.join()


def compare(old, new, rounds, n, repeats):
    if rounds < 1 or repeats < 1 or not 2 <= n <= 192:
        raise ValueError(
            "Use one or more pairs, at least one repeat and 2 to 192 queries"
        )
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        wiki = root / "okf"
        wiki.mkdir()
        for i in range(35):
            (wiki / f"n{i:02}.md").write_text(
                f"---\ntype: Topic\ntitle: Nimbus {i}\ndescription: Nimbus release procedure {i}\n---\nEvidence for release {i}.\n",
                encoding="utf-8",
            )
        for model in MODELS:
            reference = measure(old, root, model, n, repeats)
            # Prime the server payload cache and binaries. Neither warmup contributes timing data.
            measure(new, root, model, n, repeats)
            for pair in range(rounds):
                order = [("before", old), ("after", new)]
                if pair % 2:
                    order.reverse()
                for pos, (arm, exe) in enumerate(order, 1):
                    row = measure(exe, root, model, n, repeats)
                    if any(
                        row[k] != reference[k]
                        for k in (
                            "vector_sha256",
                            "result_sha256",
                            "connections",
                            "vector_calls",
                        )
                    ):
                        raise ValueError(
                            "Mismatched embeddings, pages or socket activity"
                        )
                    rows.append(
                        dict(model=model, pair=pair + 1, arm=arm, position=pos, **row)
                    )
    return rows


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("before", type=Path)
    p.add_argument("after", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--rounds", type=int, default=12)
    p.add_argument("--queries", type=int, default=32)
    p.add_argument("--repeats", type=int, default=4)
    a = p.parse_args()
    if a.out.exists():
        p.error("Select a new output path")
    rows = compare(
        a.before.resolve(strict=True),
        a.after.resolve(strict=True),
        a.rounds,
        a.queries,
        a.repeats,
    )
    write(a.out, rows)
    for model in MODELS:
        for arm in ("before", "after"):
            group = [r for r in rows if r["model"] == model and r["arm"] == arm]
            print(
                model,
                arm,
                {
                    k: median(r[k] for r in group)
                    for k in (
                        "elapsed_ms",
                        "fresh_ms",
                        "warm_ms",
                        "exit_ms",
                        "open_bytes",
                        "closed_bytes",
                        "write_calls",
                        "scheduled_writes",
                        "peak_rss_kib",
                    )
                    if group[0][k] != ""
                },
            )
