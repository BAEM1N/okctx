"""Opt-in live test. Uses the configured omp default model and can incur API charges."""

import argparse
import csv
import json
import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("okctx", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--live", action="store_true", required=True)
args = parser.parse_args()
exe = args.okctx.resolve()
tool = "./okctx.exe" if os.name == "nt" else "./okctx"
names = ["Atlas", "Beacon", "Orion", "Harbor", "Dawn", "Haven"]
fields = ["Rollback", "Check", "Contact"]
flags = [
    "omp",
    "-p",
    "--mode=json",
    "--no-tools",
    "--tools=bash",
    "--no-context-files",
    "--no-skills",
    "--no-rules",
    "--no-extensions",
    "--no-session",
    "--no-title",
    "--no-lsp",
    "--no-pty",
    "--system-prompt=Answer the lookup using only the requested read-only CLI commands with bash. Do not modify anything. Return only the code.",
]


def codes(j):
    return [f"RB-{327 + 11 * j}", f"CK-{703 + 13 * j}", f"OP-{911 + 17 * j}"]


def run(j, focus):
    with tempfile.TemporaryDirectory(dir=exe.parent) as tmp:
        root = Path(tmp)
        docs = root / "okf"
        docs.mkdir()
        for i, name in enumerate(names):
            rollback, check, contact = codes(i)
            text = f'---\ntype: Playbook\ntitle: "{name} rollout"\ndescription: "Verify or undo the {name} deployment"\n---\n# {name} rollout\n\n## Check\n\nUse check code {check}.\n\n## Rollback\n\nUse recovery code {rollback}.\n\n## Contact\n\nCall team {contact}.\n'
            (docs / f"note{i}.md").write_text(text, encoding="utf8")
        shutil.copy2(exe, root / Path(tool).name)
        env = dict(
            os.environ,
            OKCTX_CACHE=str(root / "cache"),
            OKCTX_PROJECT=str(docs),
            OKCTX_NO_MODEL_TIMEOUT="1",
            OKCTX_GLOBAL=str(root / "none"),
            OKCTX_CONFIG=str(root / "cfg"),
        )
        field = fields[j % 3]
        prompt = (
            f'Find the {field} code for {names[j]} rollout. Run {tool} context "{names[j]} rollout {field}" --scope project --decision off'
            + (" --focus" if focus else "")
            + f". If kind is search, run {tool} context ID for the correct returned ID. For outline, run {tool} context ID --section N with the matching number. Stop when you have read the evidence. Return only the code."
        )
        start = time.perf_counter()
        proc = subprocess.run(
            [*flags, prompt],
            env=env,
            cwd=root,
            capture_output=True,
            check=False,
        )
        elapsed = time.perf_counter() - start
        events = []
        for line in proc.stdout.splitlines():
            try:
                events.append(json.loads(line))
            except ValueError:
                continue
        messages = [e["message"] for e in events if e.get("type") == "message_end"]
        replies = [m for m in messages if m.get("role") == "assistant"]
        results = [m for m in messages if m.get("role") == "toolResult"]
        expected = codes(j)[j % 3]
        actual = (
            "".join(c.get("text", "") for c in replies[-1]["content"])
            if replies
            else ""
        )
        good = (
            not proc.returncode
            and actual.strip() == expected
            and any(expected in str(m["content"]) for m in results)
        )
        usage = [m.get("usage", {}) for m in replies]
        return [
            j,
            "focus" if focus else "staged",
            replies[-1].get("model", "unknown") if replies else "error",
            int(good),
            len(results),
            round(elapsed, 3),
            *[
                sum(u.get(k, 0) for u in usage)
                for k in ("input", "cacheRead", "cacheWrite", "output", "totalTokens")
            ],
        ]


with args.output.open("w", encoding="utf8", newline="") as f:
    writer = csv.writer(f, lineterminator="\n")
    writer.writerow(
        [
            "case",
            "mode",
            "model",
            "correct",
            "tools",
            "seconds",
            "input",
            "cache_read",
            "cache_write",
            "output",
            "total",
        ]
    )
    for j in range(len(names)):
        for focus in (bool(j % 2), not bool(j % 2)):
            row = run(j, focus)
            print(row, flush=True)
            writer.writerow(row)
            f.flush()
