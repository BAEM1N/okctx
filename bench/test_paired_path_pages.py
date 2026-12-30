import contextlib
import io
import json
import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

if __package__:
    from . import paired_path_pages as p
else:
    import paired_path_pages as p


class Oracle(unittest.TestCase):
    def test_relative_prefix_and_contains(self):
        names = ["ops/Item.md", "ops/a/item.md", "ops/item.md", "other/item.md"]
        self.assertEqual(p.oracle(names, p.turn("item", "ops", prefix=True))["rows"],
                         [["project:ops/item.md"]])
        self.assertEqual(p.oracle(names, p.turn("item", "ops", count=True))["rows"], [[2]])
        self.assertEqual(p.oracle(names, p.turn("ops/", "ops"))["rows"], [])
        self.assertEqual(p.oracle(names, p.turn("s/a/it"))["rows"], [["project:ops/a/item.md"]])

    def test_unicode_and_exact_count(self):
        names = [f"한글/검증{i}.md" for i in range(6)]
        page = p.oracle(names, p.turn("검증"))
        self.assertEqual((page["next"], len(page["rows"])), (5, 5))
        self.assertEqual(p.oracle(names, p.turn("한글/검", count=True))["rows"], [[6]])
        self.assertNotIn("next", p.oracle(names[:5], p.turn("검증")))
        with self.assertRaises(ValueError):
            p.validate("count", b'{"kind":"count","rows":[[5]]}\n',
                       p.oracle(names, p.turn("검증", count=True)))

    def test_generated_corpus_and_edits(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            initial, names = p.generate(root, 200)
            self.assertEqual(len(initial), 64)
            for case in p.CASES:
                req = p.request(case, 200, 0)
                result = p.oracle(names, req)
                if case in ("missing", "under_excludes_parent"):
                    self.assertFalse(result["rows"])
                elif case == "missing_count":
                    self.assertEqual(result["rows"], [[0]])
                elif case in ("under_half_count", "prefix_count"):
                    self.assertEqual(result["rows"], [[100]])
                else:
                    self.assertTrue(result["rows"])
            for kind, count in zip(("body", "rename", "add", "delete"), (200, 200, 201, 200), strict=True):
                checks = p.apply_edit(root, names, kind, 0)
                self.assertEqual(len(names), count)
                self.assertEqual(names, sorted(x.relative_to(root / "okf").as_posix()
                                               for x in (root / "okf").rglob("*.md")))
                for key, req in checks.items():
                    result = p.oracle(names, req)
                    if key in ("body_only", "old", "absent"):
                        self.assertEqual(result["rows"], [])
                    elif key == "added_count":
                        self.assertEqual(result["rows"], [[int(kind == "add")]])
                    elif key == "folder_count":
                        self.assertEqual(result["rows"], [[count - 100]])
                    else:
                        self.assertEqual(len(result["rows"]), 1)
            self.assertTrue((root / "departed/추가000032.md").is_file())

    def test_expiring_snapshot_uses_normal_watch(self):
        obj = p.Comparison.__new__(p.Comparison)
        obj.root, obj.source, obj.probe = Path("."), Path("docs"), None
        obj.bins, obj.refreshes = {"base": None}, []
        old, fresh = {"checked": 30, "revision": 8}, {"checked": 75, "revision": 8}
        with patch.object(p.c, "status", side_effect=[old, fresh]), \
                patch.object(p.time, "time", return_value=75), \
                patch.object(p.warm, "standalone", return_value=(b'{"kind":"checked"}', {"ms": 1})) as run:
            self.assertEqual(obj.before_request("base", "query"), fresh)
            self.assertEqual(run.call_args.args[-1], ["watch", "--once", "--markdown", "docs"])
            self.assertEqual(obj.refreshes[0]["kind"], "watch_once")

    def test_byte_divergence_rejected(self):
        obj = p.Comparison.__new__(p.Comparison)
        obj.root, obj.source, obj.probe = Path("."), Path("."), None
        obj.names, obj.expected, obj.samples = [], {}, []
        obj.bins = {"base": None, "new": None}
        obj.before_request = lambda *args: None
        reply = p.oracle([], p.turn("missing"))
        frames = [json.dumps(reply).encode() + b"\n", json.dumps(reply).encode() + b" \n"]
        responses = [([(raw, 0.5)], 1234, 0.3) for raw in frames]
        with patch.object(p.paths, "standalone", side_effect=responses), \
                patch.object(p.c, "status", return_value=None), self.assertRaises(ValueError):
            obj.pair(io.StringIO(), "process", "missing", 0, [0], [p.turn("missing")], False)


class Pages(unittest.TestCase):
    def test_absent_then_prepared(self):
        db = sqlite3.connect(":memory:")
        try:
            self.assertEqual(p.page_map(db), ({}, None))
            db.executescript("""
                CREATE TABLE path_chunks_v1(tail TEXT PRIMARY KEY, data BLOB);
                CREATE TABLE path_ready_v1(revision INTEGER);
                INSERT INTO path_ready_v1 VALUES(4);
                INSERT INTO path_chunks_v1 VALUES('one',x'001122');
                INSERT INTO path_chunks_v1 VALUES('two',x'0044');
            """)
            first, revision = p.page_map(db)
            self.assertEqual(revision, 4)
            self.assertEqual(p.compare_pages({}, first)["payload_bytes"], 5)
            db.execute("UPDATE path_chunks_v1 SET tail='moved' WHERE tail='one'")
            second, _ = p.page_map(db)
            state = p.compare_pages(first, second)
            self.assertEqual((state["same_key_and_blob"], state["same_blob"]), (1, 2))
            db.execute("UPDATE path_chunks_v1 SET data=x'11' WHERE tail='two'")
            third, _ = p.page_map(db)
            self.assertEqual(p.compare_pages(second, third)["new_or_changed"], 1)
        finally:
            db.close()

    def test_identical_blobs_counted_with_multiplicity(self):
        before = {"a": ("hash", 10), "b": ("hash", 10)}
        after = {"b": ("hash", 10)}
        delta = p.compare_pages(before, after)
        self.assertEqual(delta["same_blob"], 1)
        self.assertEqual(delta["removed_or_changed"], 1)
        self.assertEqual(delta["new_or_changed"], 0)

    def test_refuse_nonempty_output(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            p.options(["--baseline", "/bin/true", "--candidate", "/bin/true",
                       "--out", str(Path(__file__).parent)])


if __name__ == "__main__":
    unittest.main()
