"""Create a temporary, unbuilt control crate for paired CPU tests.

The checkout, release configuration and user's data are left untouched.
The output is a separate source tree. Changing one condition is preferable
when timing a new optimization. Never ship a control binary.
"""

import argparse
import hashlib
from pathlib import Path
import shutil


def replace_once(s, old, new):
    if s.count(old) != 1:
        raise ValueError("Unexpected source revision near " + old[:40])
    return s.replace(old, new)


def build_control(root, dest, disable):
    native = (root / "src/native.rs").read_text(encoding="utf8")
    harness = (root / "src/harness.rs").read_text(encoding="utf8")
    if "loader" in disable:
        native = replace_once(native, "qwen::open(&builder, folder)", "None::<Session>")
    if "hot-vectors" in disable:
        native = replace_once(
            native,
            "const MAX_HOT_VECTORS: usize = 1024;",
            "const MAX_HOT_VECTORS: usize = 0;",
        )
    if "overflow" in disable:
        native = replace_once(
            native,
            "let (i, full) = select().unwrap_or((0, false));",
            "let (i, _) = select().unwrap_or((0, false)); let full = false;",
        )
    if "query-cache" in disable:
        native = replace_once(
            native,
            "query_slot(db.as_deref(), model, &key)",
            'format!("q-{}", key.as_bytes()[0] % 128)',
        )
        # The one-slot control has no eviction sequence. Reuse the schema,
        # but omit the sequence write from the foreground transaction.
        left = native.index('    if slot.starts_with("q-") {')
        right = native.index("    Ok(())", left)
        if native[left:right].count("INSERT OR REPLACE INTO query_order_v1") != 1:
            raise ValueError("Updated query cache schema")
        native = native[:left] + native[right:]
    if "passages" in disable:
        harness = replace_once(
            harness,
            "const MAX_BYTES: usize = 128 * 1024;",
            "const MAX_BYTES: usize = 0;",
        )

    if "tree-page" in disable:
        harness = replace_once(
            harness,
            """    if via == Via::Tree && !r.handoffs && (r.via != Via::Auto || scoped) {
        return browse(&r, &local, &global, cache, branch);
    }
""",
            "",
        )

    edited = {"native.rs": native, "harness.rs": harness}
    if "remote-wal" in disable:
        edited["store.rs"] = replace_once(
            (root / "src/store.rs").read_text(encoding="utf8"),
            "PRAGMA journal_mode=WAL;\n            PRAGMA synchronous=NORMAL;\n            CREATE TABLE IF NOT EXISTS vectors(",
            "CREATE TABLE IF NOT EXISTS vectors(",
        )
    if "remote-decode" in disable:
        # Restore the owned BLOB copy and intermediate JSON tree. Same
        # credentials, response limits and vector validation in both arms.
        remote = (root / "src/remote.rs").read_text(encoding="utf8")
        remote = replace_once(
            remote,
            "let reply: Embeddings = decision::post_limited(",
            "let reply:serde_json::Value = decision::post_limited(",
        )
        remote = replace_once(
            remote,
            "unpack(reply.data, chunk.len(), model.width())",
            "unpack(serde_json::from_value::<Embeddings>(reply)?.data, chunk.len(), model.width())",
        )
        remote = replace_once(
            remote,
            ".as_blob()?\n                    .chunks_exact(4)",
            ".as_blob()?.to_vec()\n                    .chunks_exact(4)",
        )
        edited["remote.rs"] = remote
    if "shortlist-window" in disable:
        postings = (root / "src/postings.rs").read_text(encoding="utf8")
        postings = replace_once(postings, "&& limit <= 32", "&& limit <= 8")
        postings = replace_once(
            postings,
            "remember_list(&mut bundles[0].1.frequencies, word, &matches, true);",
            "remember_list(&mut bundles[0].1.frequencies, word, &matches, false);",
        )
        edited["postings.rs"] = postings
    if "graph-page" in disable:
        edited["ann.rs"] = replace_once(
            (root / "src/ann.rs").read_text(encoding="utf8"),
            "const GRAPH_PAGE_BYTES: usize = 2 * 1024 * 1024;",
            "const GRAPH_PAGE_BYTES: usize = 0;",
        )
    if "pool" in disable:
        edited["decision.rs"] = replace_once(
            (root / "src/decision.rs").read_text(encoding="utf8"),
            ".max_idle_connections(2)",
            ".max_idle_connections(0)",
        )

    # Include nested Rust modules and every document embedded via include_str!.
    # Keep transformations scoped to their exact relative source path.
    dest.mkdir(parents=True, exist_ok=False)
    docs = ("Cargo.toml", "Cargo.lock", "README.md", "GUIDE.md", "GUIDE.en.md")
    files = []
    for path in sorted((root / "src").rglob("*.rs")) + [root / rel for rel in docs]:
        if path.is_symlink() or not path.is_file() or not path.resolve().is_relative_to(root.resolve()):
            raise ValueError("Use regular source files in this checkout")
        rel = path.relative_to(root)
        out = dest / rel
        out.parent.mkdir(parents=True, exist_ok=True)
        if rel.parent == Path("src") and path.name in edited:
            out.write_bytes(edited[path.name].encode())
        else:
            shutil.copyfile(path, out)
        files.append(out)
    with (dest / "sources.sha256").open("x", encoding="utf8", newline="\n") as fp:
        for path in files:
            fp.write(
                f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.relative_to(dest).as_posix()}\n"
            )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("dest", type=Path)
    p.add_argument(
        "--disable",
        required=True,
        nargs="+",
        choices=[
            "loader",
            "query-cache",
            "overflow",
            "graph-page",
            "hot-vectors",
            "passages",
            "remote-wal",
            "remote-decode",
            "shortlist-window",
            "tree-page",
            "pool",
        ],
    )
    a = p.parse_args()
    root = Path(__file__).resolve().parents[1]
    if a.dest.resolve().is_relative_to(root / "src"):
        p.error("Use a directory outside src")
    build_control(root, a.dest, set(a.disable))
    print("Disabled", ", ".join(a.disable))
    print("Build from the control directory with cargo build --release --locked")
