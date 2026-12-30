"""Follow oversized, single-section KorQuAD IDs through the CLI before scoring.

Use first-page CSVs from paired_scale or paired_fresh. A null body is never
counted as delivered unless its exact contents have been reconstructed.
"""

from argparse import ArgumentParser
import csv
import json
import os
from pathlib import Path
import re
import subprocess
from time import perf_counter_ns
import tempfile

from tokenizers import Tokenizer


def resolve(root, exe, tokenizer, key, budget, token_budget, cache):
    if not re.fullmatch(r"project:p\d{5}\.md", key):
        raise ValueError("expected a project-scoped KorQuAD ID")
    # Path("./binary") drops the leading dot. Keep follow-up reads on
    # the same executable as the initial lookup, even outside PATH.
    exe = Path(exe).resolve(strict=True)
    wiki = (root / "wiki").resolve(strict=True)
    path = wiki / key.split(":", 1)[1]
    if path.is_symlink() or path.resolve(strict=True).parent != wiki:
        raise ValueError("outside fixture")
    env = dict(
        os.environ,
        OKCTX_PROJECT=str(wiki),
        OKCTX_CONFIG=str(cache / "config.json"),
        OKCTX_CACHE=str(cache),
        OKCTX_GLOBAL=str(cache / "empty"),
    )
    total = 0
    count = 0
    elapsed = 0

    def units(text):
        return len(tokenizer.encode(text, add_special_tokens=False).ids)

    def fetch(*args):
        nonlocal total, count, elapsed
        command = [
            exe,
            "context",
            key,
            "--scope",
            "project",
            "--decision",
            "off",
            "--budget",
            str(budget),
            *args,
        ]
        if token_budget is not None:
            command.extend(["--tokenizer", token_budget])
        start = perf_counter_ns()
        line = subprocess.check_output(command, env=env)
        elapsed += (perf_counter_ns() - start) / 1e6
        wire = units(line.decode())
        if (wire if token_budget is not None else len(line)) > budget:
            raise ValueError("oversize follow-up")
        total += wire
        count += 1
        return json.loads(line)

    outline = fetch()
    if (
        outline.get("kind") != "outline"
        or len(outline["rows"]) != 1
        or "next" in outline
    ):
        raise ValueError("fixture must contain one section")
    pos = 0
    whole = ""
    while True:
        part = fetch("--section", "1", "--offset", str(pos))
        if part.get("kind") != "read" or part["id"] != key or part["section"] != 1:
            raise ValueError("unexpected source")
        whole += part["text"]
        if "next" not in part:
            break
        if part["next"] <= pos or part["next"] != len(whole) or count > 1024:
            raise ValueError("invalid cursor")
        pos = part["next"]
    if whole != path.read_text(encoding="utf8").split("\n---\n", 1)[1]:
        raise ValueError("incomplete text")
    return count, total, elapsed, units(whole)


def main():
    p = ArgumentParser(description=__doc__)
    for key in ["root", "exe", "tokenizer", "source", "out"]:
        p.add_argument(key, type=Path)
    p.add_argument("--budget", type=int, default=4096)
    p.add_argument("--exact-budget", action="store_true")
    p.add_argument("--arm", help="Select a single arm from a paired_fresh CSV.")
    p.add_argument(
        "--legacy-log",
        type=Path,
        help="Candidate log for an earlier three-candidate CSV with no oversize_id column.",
    )
    a = p.parse_args()
    cases = json.loads((a.root / "questions.json").read_text(encoding="utf8"))
    tk = Tokenizer.from_file(str(a.tokenizer))
    tk.no_truncation()
    tk.no_padding()
    with a.source.open(encoding="utf8", newline="") as f:
        data = [row for row in csv.DictReader(f) if not a.arm or row["arm"] == a.arm]
    if sorted(int(r["case"]) for r in data) != list(range(len(cases))):
        p.error("exactly one row per case required")
    if a.legacy_log:
        candidates = [
            line[10:]
            for line in a.legacy_log.read_text(encoding="utf8").splitlines()
            if line.startswith("candidate=")
        ]
        if len(candidates) != len(data) * 3:
            p.error("expected three candidates per row in order")
        for ix, row in enumerate(data):
            if row.get("oversize_id"):
                p.error("use either logged IDs or captured IDs")
            target = candidates[ix * 3]
            if int(row["placeholder"]):
                row["oversize_id"] = target
            elif (
                row["results"].split()
                and "project:" + row["results"].split()[0] != target
            ):
                p.error("candidate order mismatch")
    a.out.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=a.out.parent) as d:
        for row in data:
            row.setdefault("tokens", "")
            row.setdefault("oversize_id", "")
            row.update(
                first_rank=row["rank"],
                first_ms=row["ms"],
                first_wire=row["wire_tokens"],
                first_docs=row["docs"],
                first_tokens=row["tokens"],
                oversize=row["placeholder"],
                reads=0,
            )
            if int(row["placeholder"]):
                if (
                    row["placeholder"] != "1"
                    or row["results"]
                    or not row["oversize_id"]
                ):
                    p.error("expected one oversized ID and no body")
                key = row["oversize_id"]
                n, wire, ms, t = resolve(
                    a.root,
                    a.exe.resolve(strict=True),
                    tk,
                    key,
                    a.budget,
                    a.tokenizer if a.exact_budget else None,
                    Path(d).resolve(),
                )
                row.update(
                    results=key.split(":")[1],
                    docs=1,
                    placeholder=0,
                    tokens=t,
                    reads=n,
                    rank=int(key == cases[int(row["case"])]["gold"]),
                    wire_tokens=int(row["wire_tokens"]) + wire,
                    ms=round(float(row["ms"]) + ms, 4),
                )
    with a.out.open("x", encoding="utf8", newline="") as f:
        writer = csv.DictWriter(f, list(data[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(data)
    print(
        "cases",
        len(data),
        "oversize",
        sum(int(x["oversize"]) for x in data),
        "follow-up requests",
        sum(int(x["reads"]) for x in data),
    )


if __name__ == "__main__":
    main()
