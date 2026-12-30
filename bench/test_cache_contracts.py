"""Offline guardrails for warm-cache comparisons."""

from copy import deepcopy
from pathlib import Path
import tempfile
import unittest

from paired_control import build_control
from paired_postings_summary import contrast
from paired_tree import page, summarize


def samples():
    arms = ("before", "after")
    return [
        [
            dict(
                repeat="1",
                case="q1",
                position=str(i),
                group=arm,
                signature="same",
                limit="3",
                size="8",
                scored="3",
                policy="bm25",
                ms=str(i),
                touched="5",
                peak_rss_kib="999",
            )
            for i, arm in enumerate(pair, 1)
        ]
        for pair in (arms, arms[::-1])
    ]


class Contracts(unittest.TestCase):
    def test_mirrored_pairs(self):
        rows, summary = contrast(samples(), 1, 1)
        self.assertEqual(len(rows), 4)
        self.assertEqual([r["p50_ms"] for r in summary], [1.5, 1.5])
        self.assertEqual([r["n"] for r in summary], [2, 2])
        for key, val in [
            ("scored", "4"),
            ("signature", "change"),
            ("position", "1"),
            ("ms", "nan"),
            ("peak_rss_kib", "0"),
            ("case", "missing"),
        ]:
            inp = samples()
            inp[0][1][key] = val
            with self.subTest(key=key), self.assertRaises(ValueError):
                contrast(inp, 1, 1)
        with self.assertRaises(ValueError):
            contrast([deepcopy(samples()[0])] * 2, 1, 1)
        with self.assertRaises(ValueError):
            contrast(samples(), 2, 1)

    def test_tree_measurements(self):
        with self.assertRaises(ValueError):
            page(b'{"kind":"search","rows":[]}')
        g = [
            dict(
                documents=30,
                topic=k,
                arm=a,
                repeat=r,
                ms=8 if r else 100,
                peak_rss_kib=16,
                byte_count=112,
                entries=3,
            )
            for k in ("root", "child", "absent")
            for a in ("before", "after")
            for r in range(3)
        ]
        self.assertEqual(page(b'{"kind":"tree","rows":[]}')["rows"], [])
        for result in summarize(g):
            self.assertEqual(
                (result["n"], result["first_ms"], result["p50_ms"]), (2, 100, 8)
            )

    def test_disable_only_the_feature_under_test(self):
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "control"
            build_control(root, dest, {"tree-page"})
            for src in (root / "src").rglob("*.rs"):
                output = (dest / src.relative_to(root)).read_bytes()
                if src.name == "harness.rs":
                    self.assertNotIn(
                        b"return browse(&r, &local, &global, cache, branch);", output
                    )
                    self.assertIn(b"let v = tree::show(hits", output)
                else:
                    self.assertEqual(
                        output.replace(b"\r\n", b"\n"),
                        src.read_bytes().replace(b"\r\n", b"\n"),
                    )

    def test_control_sources_include_every_nested_module_and_embedded_guide(self):
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "control"
            build_control(root, dest, {
                "loader", "query-cache", "overflow", "graph-page", "hot-vectors",
                "passages", "remote-wal", "remote-decode", "shortlist-window",
                "tree-page", "pool",
            })
            listing = (dest / "sources.sha256").read_text(encoding="utf8").splitlines()
            paths = {line.split("  ", 1)[1] for line in listing}
            expected = {p.relative_to(root).as_posix() for p in (root / "src").rglob("*.rs")}
            self.assertEqual(paths, expected | {
                "Cargo.toml", "Cargo.lock", "GUIDE.md", "GUIDE.en.md", "README.md",
            })
            postings = (dest / "src/postings.rs").read_text(encoding="utf8")
            self.assertIn("word, &matches, false);", postings)
            self.assertIn("&& limit <= 8", postings)


if __name__ == "__main__":
    unittest.main()
