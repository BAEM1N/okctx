"""Render the reader documentation for GitHub Wiki without publishing anything."""
import argparse
import re
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--repo", required=True, help="GitHub OWNER/REPO")
parser.add_argument("--out", required=True, type=Path, help="New directory")
args = parser.parse_args()
if not re.fullmatch(r"[\w.-]+/[\w.-]+", args.repo):
    parser.error("expected OWNER/REPO")
root = Path(__file__).resolve().parents[1] / "docs"
pages = {p.stem: p.read_text(encoding="utf-8") for p in sorted(root.glob("*.md"))}
base = "https://github.com/" + args.repo + "/wiki/"
targets = {k: k.replace("index", "Home") for k in pages}
sidebar = []
output = {}
order = ["index", "Start", "Agents", "Markdown", "Integrations", "Context", "Capture", "Search", "Decision", "Evidence", "Benchmarks", "CLI", "Audit"]
if set(pages) != set(order) | {k + "-KO" for k in order}:
    raise SystemExit("Update the sidebar order and language pairs")
for ko in (False, True):
    sidebar.append("### 한국어" if ko else "### English")
    for name in order:
        key = name + "-KO" if ko else name
        body = pages[key]
        other = key[:-3] if ko else key + "-KO"
        if f"]({other}.md)" not in body:
            raise SystemExit(f"Missing language switch in {key}")
        title = body.splitlines()[0].removeprefix("# ")
        sidebar.append(f"- [{title}]({base}{targets[key]})")
        output[targets[key]] = re.sub(r"\]\(([\w-]+)\.md\)",
            lambda m: f"]({base}{targets[m[1]]})", body)
    sidebar.append("")
output["_Sidebar"] = "\n".join(sidebar)
args.out.mkdir(parents=True, exist_ok=False)
for name, body in output.items():
    (args.out / f"{name}.md").write_text(body, encoding="utf-8")
print(f"Exported {len(pages)} pages and a sidebar")
