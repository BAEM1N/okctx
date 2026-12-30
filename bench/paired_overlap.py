"""Compare serial routing with one optional speculative CPU query.

Use a public KorQuAD fixture. A local smoke test replaces the provider with
a loopback stub and checks cache/skip behavior. Only --live contacts Jev.
"""

import argparse
import csv
import hashlib
import json
import os
import random
import re
import sqlite3
import tempfile
import threading
import time
from contextlib import ExitStack, closing, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace
from tokenizers import Tokenizer
from paired_routes import open_stream, measure

ARMS = ("serial", "overlap")


@contextmanager
def stub(frozen=None):
    calls = []

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *args):
            pass

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path != "/v1/systemone" or set(body) != {
                "model",
                "state",
                "questions",
            }:
                self.send_error(400)
                return
            q = body["state"]
            calls.append(q)
            mode = "bm25" if len(calls) == 3 else "hybrid"
            choices = {"route": mode, "depth": "single"}
            data = json.dumps(
                {
                    "answers": {
                        k: {"choice": v, "probabilities": {v: 1.0}}
                        for k, v in choices.items()
                    }
                }
            ).encode()
            if frozen is not None:
                result = frozen.get(q)
                if result is None:
                    self.send_error(400)
                    return
                data = json.dumps(
                    {
                        "answers": {
                            name: {
                                "choice": result[name],
                                "probabilities": {result[name]: result[key]},
                            }
                            for name, key in (
                                ("route", "probability"),
                                ("depth", "depth_probability"),
                            )
                        }
                    }
                ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    old = {k: os.environ.get(k) for k in ("LITELLM_API_KEY", "LITELLM_BASE_URL")}
    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        os.environ.update(
            LITELLM_API_KEY="fixture",
            LITELLM_BASE_URL="http://127.0.0.1:" + str(server.server_port),
        )
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield calls
        finally:
            server.shutdown()
            thread.join()
            for name, val in old.items():
                if val is None:
                    os.environ.pop(name, None)
                else:
                    os.environ[name] = val


def observe(info):
    vals = re.findall(r"gemma overlap=(used|discarded) query_ms=(\d+)", info)
    if len(vals) > 1:
        raise ValueError("More than one speculative vector")
    if not vals:
        return {"overlap": "none", "query_ms": 0}
    return {"overlap": vals[0][0], "query_ms": int(vals[0][1])}


def smoke(a, cases, tk):
    from paired_fresh import request
    from paired_routes import route

    with (
        tempfile.TemporaryDirectory(dir=a.out.parent) as tmp,
        stub() as calls,
        ExitStack() as stack,
    ):
        opt = SimpleNamespace(**(vars(a) | dict(out=Path(tmp), live=True)))
        p, reader = open_stream(opt, stack, "live", a.source, overlap=True)

        def send(idx, status, expected, encoded):
            _, raw, _, info = request(p, reader, cases[idx]["query"])
            hit = route(info, status)
            if observe(info)["overlap"] != expected or hit["encoded"] != encoded:
                raise ValueError("Unexpected speculative work or cache count")
            return raw

        send(0, "live", "none", 1)
        other = send(1, "live", "used", 1)
        send(2, "live", "discarded", 0)
        if send(1, "memo", "none", 0) != other:
            raise ValueError("Cache changed the response")
        if calls != [cases[k]["query"].strip() for k in range(3)]:
            raise ValueError("Unexpected live call")
        db = opt.out / "live/cache/search.sqlite3"
        with closing(sqlite3.connect(db)) as conn, conn:
            count = conn.execute(
                "SELECT COUNT(*) FROM vectors_v1 WHERE slot GLOB 'q-*'"
            ).fetchone()[0]
            if count != 2:
                raise ValueError("Unused vector reached SQLite")
            conn.execute("DELETE FROM decisions_v2")
        if send(1, "live", "none", 0) != other:
            raise ValueError("Repeated query encoded twice")
        if len(calls) != 4:
            raise ValueError("Missing fresh route for a cached vector")
        print("OK cold, used, discarded, decision hit, vector hit")


def replay(a, cases, tk):
    """Replay serial classifications with local loopback transport. No live calls."""
    with (a.replay / "paired.csv").open(encoding="utf8", newline="") as f:
        serial = [r for r in csv.DictReader(f) if r["arm"] == "serial"]
    path = a.replay / "serial/live/trace.log"
    history = [
        json.loads(line)
        for line in path.read_text(encoding="utf8").splitlines()
        if line.startswith('{"provider":')
    ]
    n = len(cases)
    if (
        len(serial) != n
        or len(history) != n
        or {int(r["case"]) for r in serial} != set(range(n))
    ):
        raise ValueError(
            "Need the complete serial measurement and unmodified route logs"
        )
    frozen = {}
    for i, (step, r) in enumerate(zip(history, serial), 1):
        answer = step["answer"]
        if (
            step["source"] != "live"
            or r["source"] != "live"
            or int(r["order"]) != i
            or answer["route"] != r["proposed"]
            or answer["probability"] != float(r["route_score"])
            or answer["depth"] != r["depth"]
        ):
            raise ValueError("Inconsistent route trace")
        frozen[cases[int(r["case"])]["query"].strip()] = answer
    a.out.mkdir(parents=True, exist_ok=False)
    opt = SimpleNamespace(**(vars(a) | dict(live=True)))
    with (
        stub(frozen) as calls,
        ExitStack() as stack,
        (a.out / "replay.csv").open("x", encoding="utf8", newline="") as f,
    ):
        p, reader = open_stream(opt, stack, "live", a.source, overlap=True)
        writer = None
        for i, r in enumerate(serial, 1):
            k = int(r["case"])
            got = measure(opt, p, reader, "live", cases[k], tk, inspect=observe)
            if got["source"] != "live" or any(
                str(got[m]) != r[m]
                for m in (
                    "results",
                    "response",
                    "mode",
                    "docs",
                    "rank",
                    "wire_tokens",
                    "encoded",
                    "proposed",
                    "depth",
                    "route_score",
                    "followups",
                )
            ):
                raise ValueError(f"Different response or route at position {i}")
            item = dict(
                case=k,
                order=i,
                mode=got["mode"],
                response=got["response"],
                overlap=got["overlap"],
                encoded=got["encoded"],
            )
            if writer is None:
                writer = csv.DictWriter(f, fieldnames=list(item), lineterminator="\n")
                writer.writeheader()
            writer.writerow(item)
            f.flush()
            if i % 20 == 0:
                print("verified", i, flush=True)
        if calls != list(frozen):
            raise ValueError("Wrong decision request order")
    print("All serial responses verified", len(calls))


def run(a):
    data = (a.fixture / "questions.json").read_bytes()
    if hashlib.sha256(data).hexdigest() != a.sha256:
        raise ValueError("Unexpected fixture")
    cases = json.loads(data)
    if len(cases) != 460 or len({r["query"].strip() for r in cases}) != 460:
        raise ValueError("Expected 460 distinct public queries")
    tk = Tokenizer.from_file(str(a.tokenizer))
    tk.no_padding()
    tk.no_truncation()
    a.out.parent.mkdir(exist_ok=True, parents=True)
    if a.replay:
        return replay(a, cases, tk)
    if not a.live:
        smoke(a, cases, tk)
        return
    a.out.mkdir(exist_ok=False)
    ids = list(range(len(cases)))
    random.Random(20261229).shuffle(ids)
    pace = 0
    with ExitStack() as stack:
        streams = {}
        for arm in ARMS:
            sub = SimpleNamespace(**(vars(a) | dict(out=a.out / arm)))
            streams[arm] = open_stream(
                sub, stack, "live", a.source, overlap=(arm == "overlap")
            )
        f = stack.enter_context(
            (a.out / "paired.csv").open("x", encoding="utf8", newline="")
        )
        writer = None
        for i, key in enumerate(ids[: a.count]):
            for pos, arm in enumerate(ARMS[:: 1 if i % 2 == 0 else -1], 1):
                delay = pace - time.monotonic()
                if delay > 0:
                    time.sleep(delay)
                pace = time.monotonic() + 0.55
                p, reader = streams[arm]
                row = dict(
                    case=key,
                    arm=arm,
                    order=i + 1,
                    position=pos,
                    **measure(a, p, reader, "live", cases[key], tk, inspect=observe),
                )
                if row["source"] != "live":
                    raise ValueError("Expected a new decision")
                if arm == "serial" and row["overlap"] != "none":
                    raise ValueError("Control did speculative work")
                if writer is None:
                    writer = csv.DictWriter(
                        f, fieldnames=list(row), lineterminator="\n"
                    )
                    writer.writeheader()
                writer.writerow(row)
                f.flush()
            if i == 0 or (i + 1) % 20 == 0:
                print("completed", i + 1, flush=True)
        for arm, (p, _) in streams.items():
            print(
                arm,
                next(
                    x
                    for x in Path(f"/proc/{p.pid}/status").read_text().splitlines()
                    if x.startswith("VmHWM:")
                )
                if Path("/proc/self/status").is_file()
                else "RSS unavailable",
                flush=True,
            )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for n in ("exe", "fixture", "tokenizer", "source", "out"):
        p.add_argument(n, type=lambda x: Path(x).resolve())
    p.add_argument("--sha256", required=True)
    policy = p.add_mutually_exclusive_group()
    policy.add_argument(
        "--replay", type=Path, help="Serial reference directory for a full local replay"
    )
    policy.add_argument(
        "--live",
        action="store_true",
        help="Send two live routing requests per question",
    )
    p.add_argument("--count", type=int, default=460)
    a = p.parse_args()
    if not 1 <= a.count <= 460:
        p.error("count must be in 1..460")
    run(a)


if __name__ == "__main__":
    main()
