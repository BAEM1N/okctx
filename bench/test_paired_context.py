"""Offline unit tests for paired_context. Run with python3 test_paired_context.py."""
import contextlib
import io
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest
from unittest.mock import patch

if __package__:
    from . import paired_context as bench
else:
    import paired_context as bench


class Corpus(unittest.TestCase):
    def test_fixture_identity_and_branches(self):
        with tempfile.TemporaryDirectory() as path:
            root = Path(path) / "okf"
            self.assertEqual(bench.make_fixture(root, 200), "1e90880ea617c8acfedde69f1c5fcfc5ad94578a0a0ad2bf6fb7998ef62c5c55")
            self.assertEqual(len(list((root / "small").glob("*.md"))), 32)
            self.assertEqual(len(list((root / "wide").glob("*.md"))), 100)
            self.assertEqual(len(bench.cases(200)), 10)

    def test_untrusted_environment_is_not_forwarded(self):
        with patch.dict(os.environ, {"LITELLM_API_KEY": "example", "OKCTX_CONFIG": "other"}):
            config = bench.env(Path("run"), "new")
        self.assertNotIn("LITELLM_API_KEY", config)
        self.assertEqual(config["OKCTX_CONFIG"], str(Path("run/new/settings.json")))
        self.assertEqual(config["RAYON_NUM_THREADS"], "1")

    def test_focus_and_scope_are_independently_checked(self):
        data = {"kind": "read", "section": 2, "id": "project:small/item000001.md",
                "text": "## 검증\n상태 코드 000001\n"}
        frame = (json.dumps(data) + "\n").encode()
        bench.check("focus_hit", frame, 0, 200)
        with self.assertRaises(ValueError):
            bench.check("focus_hit", frame, 1, 200)
        wrong = b'{"kind":"search","rows":[["project:wide/x.md","title"]]}\n'
        with self.assertRaises(ValueError):
            bench.check("under_32", wrong, 0, 200)
        with self.assertRaises(ValueError):
            bench.check("focus_miss", wrong, 0, 200)
        with self.assertRaises(ValueError):
            bench.check("focus_hit", b" " * 500 + frame, 0, 200)
        with self.assertRaises(ValueError):
            bench.check("focus_hit", frame.rstrip(), 0, 200)

    def test_title_formats(self):
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        self.assertIsNone(bench.title_count(db))
        db.executescript("CREATE TABLE title_keys_v1(doc INTEGER); INSERT INTO title_keys_v1 VALUES(1);")
        self.assertEqual(bench.title_count(db), 1)
        db.execute("CREATE TABLE title_pages_v2(data BLOB)")
        self.assertEqual(bench.title_count(db), 0)
        db.execute("INSERT INTO title_pages_v2 VALUES (zeroblob(32)), (zeroblob(16))")
        self.assertEqual(bench.title_count(db), 3)
        db.execute("INSERT INTO title_pages_v2 VALUES (zeroblob(3)), (zeroblob(13))")
        with self.assertRaises(ValueError):
            bench.title_count(db)


class Pairing(unittest.TestCase):
    def test_exact_bytes_and_nearest_rank(self):
        with self.assertRaises(ValueError):
            bench.match(b"{}\n", b"{ }\n", "case")
        self.assertEqual(bench.metric(list(range(1, 25))), {"n": 24, "p50": 12.5, "p95": 23})

    def test_streams_count_independent_processes(self):
        rows = []
        for label, times in [("base", [1, 2, 3, 4]), ("new", [3, 4, 2, 3])]:
            for i, ms in enumerate(times):
                rows.append(dict(binary=label, case="focus_hit", phase="stream",
                                 index=i, block=i // 2, ms=ms, rss_kib=120,
                                 bytes=80, sha256=str(i)))
        result, = bench.summarize(rows)
        self.assertEqual(result["base"]["n"], 4)
        self.assertEqual(result["base"]["rss_kib"]["n"], 2)
        self.assertEqual(result["new"]["bytes_total"], 320)
        self.assertEqual(result["paired"]["new_faster"], 1)
        self.assertEqual(result["paired"]["median_new_minus_base_ms"], 0.5)
        with self.assertRaises(ValueError):
            bench.summarize(rows[:-1])
        rows[-1]["sha256"] = "changed"
        with self.assertRaises(ValueError):
            bench.summarize(rows)

    @unittest.skipUnless(sys.platform.startswith("linux") and sys.version_info >= (3, 11),
                         "Linux Python 3.11+ required")
    def test_empty_output_only(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stderr(io.StringIO()):
            flags = ["--baseline", sys.executable, "--candidate", sys.executable, "--out", folder]
            self.assertEqual(bench.options(flags).sizes, [200, 5000, 50000])
            for bad in [["--sizes", "199"], ["--sizes", "200", "200"], ["--streams", "0"]]:
                with self.assertRaises(SystemExit):
                    bench.options(flags + bad)
            sentinel = Path(folder) / "existing.txt"
            sentinel.write_bytes(b"keep")
            with self.assertRaises(SystemExit):
                bench.main(flags)
            self.assertEqual(sentinel.read_bytes(), b"keep")


if __name__ == "__main__":
    unittest.main()
