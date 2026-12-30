"""Measure HTTP connection reuse with a deterministic loopback gateway.

Uses synthetic responses, separate dummy credentials and no external services.
The benchmark verifies results, batches, byte budgets, and call counts. Timings
include process startup, local search and response parsing without inference.
"""

import argparse
import hashlib
import json
import os
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer, ThreadingHTTPServer
from pathlib import Path
from statistics import median

from paired_summary import write, quantile


class Stub(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def setup(self):
        super().setup()
        self.connection.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        with self.server.lock:
            self.server.connections += 1

    def do_POST(self):
        size = int(self.headers["Content-Length"])
        body = json.loads(self.rfile.read(size))
        keys = self.headers.get_all("Authorization")
        if self.path == "/v1/embeddings":
            batch = body["input"]
            if keys != ["Bearer vector-only"] or not 1 <= len(batch) <= 16:
                self.send_error(400)
                return
            with self.server.lock:
                self.server.batches.append(len(batch))
            payload = dict(
                data=[dict(index=i, embedding=[1] * 768) for i in range(len(batch))]
            )
        elif self.path == "/v1/systemone":
            if keys != ["Bearer judge-only"] or "sufficient" not in body["questions"]:
                self.send_error(400)
                return
            with self.server.lock:
                self.server.judgments += 1
            payload = {
                "answers": {
                    "sufficient": {"choice": "no", "probabilities": {"no": 0.99}}
                }
            }
        else:
            self.send_error(404)
            return
        raw = json.dumps(payload, separators=(",", ":")).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(raw)))
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(raw)


def measure(exe, root, count, threaded):
    server_type = ThreadingHTTPServer if threaded else HTTPServer
    with server_type(("127.0.0.1", 0), Stub) as gateway:
        gateway.connections = 0
        gateway.judgments = 0
        gateway.batches = []
        gateway.lock = threading.Lock()
        url = f"http://127.0.0.1:{gateway.server_port}"
        worker = threading.Thread(
            target=gateway.serve_forever, kwargs={"poll_interval": 0.01}
        )
        worker.start()
        try:
            with tempfile.TemporaryDirectory(dir=root) as tmp:
                folder = Path(tmp)
                env = {
                    k: v
                    for k, v in os.environ.items()
                    if not k.startswith(("OKCTX_", "LITELLM_"))
                }
                env.update(
                    OKCTX_PROJECT=str(root / "okf"),
                    OKCTX_GLOBAL=str(folder / "absent"),
                    OKCTX_CONFIG=str(folder / "none"),
                    OKCTX_CACHE=str(folder / "cache"),
                    OKCTX_EMBEDDING_URL=url,
                    OKCTX_EMBEDDING_KEY="vector-only",
                    OKCTX_EMBEDDING_MODEL="embeddinggemma-2",
                    LITELLM_BASE_URL=url,
                    LITELLM_API_KEY="judge-only",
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
                    "jev",
                    "--limit",
                    "3",
                    "--budget",
                    "4096",
                ]
                digest = hashlib.sha256()
                times = []
                start = time.perf_counter_ns()
                with subprocess.Popen(
                    cmd,
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    cwd=folder,
                    env=env,
                ) as proc:
                    try:
                        for i in range(count):
                            tick = start if i == 0 else time.perf_counter_ns()
                            proc.stdin.write(
                                (
                                    json.dumps(f"Nimbus release procedure {i:04d}")
                                    + "\n"
                                ).encode()
                            )
                            proc.stdin.flush()
                            line = proc.stdout.readline()
                            times.append((time.perf_counter_ns() - tick) / 1e6)
                            result = json.loads(line)
                            if (
                                len(line) > 4096
                                or result["kind"] != "evidence"
                                or len(result["rows"]) != 3
                            ):
                                raise ValueError(
                                    "Invalid disclosure or incomplete request"
                                )
                            digest.update(line)
                    finally:
                        proc.stdin.close()
                    if proc.wait():
                        raise RuntimeError("okctx failed")
        finally:
            gateway.shutdown()
            worker.join()
        if gateway.batches != [16, 16] + [1] * count or gateway.judgments != count:
            raise ValueError(
                f"Unexpected calls {gateway.batches} / {gateway.judgments}"
            )
        return dict(
            queries=count,
            connections=gateway.connections,
            vector_calls=len(gateway.batches),
            judge_calls=gateway.judgments,
            first_ms=round(times[0], 4),
            warm_p50_ms=round(median(times[1:]), 4),
            warm_p95_ms=round(quantile(times[1:]), 4),
            sum_ms=round(sum(times), 4),
            result_sha256=digest.hexdigest(),
        )


def run(old, new, rounds, count, threaded=False):
    if rounds < 1 or count < 2:
        raise ValueError("At least one pair and two queries required")
    result = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        wiki = root / "okf"
        wiki.mkdir()
        for i in range(35):
            (wiki / f"n{i:02}.md").write_text(
                f"---\ntype: Topic\ntitle: Nimbus {i}\ndescription: Nimbus release procedure {i}\n---\nEvidence for release {i}.\n",
                encoding="utf-8",
            )
        for repeat in range(rounds):
            arms = [("before", old), ("after", new)]
            if repeat % 2:
                arms.reverse()
            for position, (arm, exe) in enumerate(arms):
                row = measure(exe, root, count, threaded)
                if result and result[0]["result_sha256"] != row["result_sha256"]:
                    raise ValueError("Different output for an identical fixture")
                result.append(
                    dict(pair=repeat + 1, arm=arm, position=position + 1, **row)
                )
    return result


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("before", type=Path)
    p.add_argument("after", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--rounds", type=int, default=12)
    p.add_argument("--queries", type=int, default=40)
    p.add_argument(
        "--threaded",
        action="store_true",
        help="Start one server thread per accepted connection instead of one worker for all requests",
    )
    args = p.parse_args()
    if args.out.exists():
        p.error("Select a new output path")
    result = run(
        args.before.resolve(strict=True),
        args.after.resolve(strict=True),
        args.rounds,
        args.queries,
        args.threaded,
    )
    write(args.out, result)
    for label in ("before", "after"):
        group = [r for r in result if r["arm"] == label]
        print(
            label,
            {
                k: median(r[k] for r in group)
                for k in ("connections", "sum_ms", "warm_p50_ms", "warm_p95_ms")
            },
        )
