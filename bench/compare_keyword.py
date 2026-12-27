"""Isolated, keyword-only comparison. Run with Python containing okf-tools and numpy."""

import argparse, csv, os, re, subprocess, tempfile
from pathlib import Path
import numpy as np
from okf_tools.search import VectorIndex

p = argparse.ArgumentParser()
p.add_argument("okctx", type=Path)
p.add_argument("qmd", type=Path, help="path to @tobilu/qmd/bin/qmd")
p.add_argument("--tool", choices=["okctx", "ripgrep", "okf-tools", "QMD"])
p.add_argument("--out", type=Path, required=True)
args = p.parse_args()
data = []
for lang, source in [("ko", "cases.txt"), ("en", "cases.en.txt")]:
    for line in (
        Path(__file__).with_name(source).read_text(encoding="utf8").splitlines()
    ):
        title, desc, question, short = line.split("|")
        phrase = " ".join(desc.split()[:2])
        assert phrase.lower() not in title.lower() and not re.search(r"doc\d+", line)
        data.append((title, desc, question, short, phrase, lang))
for *_, phrase, lang in data:
    assert sum(phrase.lower() in (t + "\n" + d).lower() for t, d, *_ in data) == 1
binary = args.okctx.resolve()
qmd = ["node", args.qmd.resolve()]
okf = Path(__import__("sys").executable).with_name(
    "okf.exe" if os.name == "nt" else "okf"
)


def run(*args):
    cp = subprocess.run(args, env=env, cwd=docs, capture_output=True)
    if cp.returncode and not (args[0] == "rg" and cp.returncode == 1):
        raise RuntimeError(cp.stderr.decode("utf8", "replace")[-1000:])
    return cp.stdout.decode("utf8")


work = Path(__file__).resolve().parent.parent / "target"
work.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=work) as tmp:
    root = Path(tmp)
    docs = root / "docs"
    docs.mkdir()
    env = dict(
        os.environ,
        OKCTX_PROJECT=str(docs),
        OKCTX_CONFIG=str(root / "config"),
        OKCTX_CACHE=str(root / "cache"),
        INDEX_PATH=str(root / "index.sqlite"),
        QMD_CONFIG_DIR=str(root / "qmd"),
        PYTHONUTF8="1",
    )
    (docs / ".okf/index").mkdir(parents=True)
    (docs / ".okf/config.json").write_text("{}")
    idx = VectorIndex(docs / ".okf/index/okf.db")
    for i, (title, desc, *_) in enumerate(data):
        name = f"doc{i:02d}"
        (docs / (name + ".md")).write_text(
            f"---\ntype: Reference\ntitle: {title}\ndescription: {desc}\n---\n# {title}\n\n{desc}\n",
            encoding="utf8",
        )
        # FTS5 only. VectorIndex requires an unused 384-dimensional slot.
        idx.upsert(
            name,
            np.zeros(384, dtype=np.float32),
            dict(
                title=title,
                type="Reference",
                snippet=desc,
                body=f"# {title}\n\n{desc}\n",
                mtime=0,
            ),
        )
    idx.close()
    if args.tool in (None, "QMD"):
        run(*qmd, "collection", "add", docs, "--name", "bench")
    commands = {
        "okctx": lambda q: [
            binary,
            "search",
            q,
            "--scope",
            "project",
            "--mode",
            "bm25",
            "--limit",
            "3",
        ],
        "ripgrep": lambda q: [
            "rg",
            "--no-config",
            "-ilF",
            "--sort",
            "path",
            "-g",
            "*.md",
            "-e",
            q,
            ".",
        ],
        "okf-tools": lambda q: [
            okf,
            "fetch",
            q,
            "--mode",
            "keyword",
            "--top-n",
            "3",
            "--format",
            "json",
        ],
        "QMD": lambda q: [*qmd, "search", q, "-n", "3", "--json"],
    }
    with args.out.open("w", encoding="utf8", newline="") as file:
        rows = csv.writer(file, lineterminator="\n")
        rows.writerow(["tool", "lang", "group", "expected", "first", "second", "third"])
        for tool, cmd in commands.items():
            if args.tool and args.tool != tool:
                continue

            def search(query):
                out = run(*cmd(query))
                ids = list(dict.fromkeys(re.findall(r"doc\d+", out)))
                if not ids and out.strip() not in ("", "[]", "No results found."):
                    raise RuntimeError(f"{tool} unexpected output: {out[:300]}")
                return ids[:3]

            if "doc00" not in search(data[0][4]):
                raise RuntimeError(f"{tool} description probe failed")
            for group, col in [("phrase", 4), ("short", 3), ("question", 2)]:
                hits = []
                for i, row in enumerate(data):
                    ids = search(row[col])
                    expected = f"doc{i:02d}"
                    rows.writerow(
                        [tool, row[-1], group, expected, *ids, *([""] * (3 - len(ids)))]
                    )
                    hits.append(ids.index(expected) + 1 if expected in ids else 0)
                file.flush()
                print(
                    tool,
                    group,
                    len(hits),
                    hits.count(1),
                    sum(bool(x) for x in hits),
                    flush=True,
                )
