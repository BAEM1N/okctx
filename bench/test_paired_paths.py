"""Offline protocol checks for paired_paths.py."""
import json
import unittest

if __package__:
    from . import paired_paths as bench
else:
    import paired_paths as bench


def frame(value):
    return (json.dumps(value) + "\n").encode()


class PathCases(unittest.TestCase):
    def test_same_key_different_scope(self):
        scoped, _, ids = bench.request(5000, "in_wide", 7, "contains")
        bare, _, expected = bench.request(5000, "basename", 7, "prefix")
        self.assertEqual(scoped["query"], bare["query"])
        self.assertEqual(scoped["under"], "project:wide/")
        self.assertNotIn("under", bare)
        self.assertEqual(ids, expected)
        self.assertTrue(bench.check(frame({"kind": "path", "rows": [[ids[0]]]}),
                                    "in_wide", scoped, 1, ids)["hit1"])
        self.assertFalse(bench.check(frame({"kind": "path", "rows": []}),
                                     "basename", bare, 1, ids)["hit1"])

    def test_ranked_titles_may_have_extra_candidates(self):
        turn, total, ids = bench.request(200, "qualified", 0, "bm25")
        reply = frame({"kind": "search", "rows": [[ids[0], "Target"], ["project:other/x.md", "Other"]]})
        result = bench.check(reply, "qualified", turn, total, ids)
        self.assertTrue(result["hit1"])
        self.assertFalse(result["matches"])

    def test_pages_and_counts(self):
        for size in [200, 5000, 50000]:
            for name, n in [("many", size // 2), ("small_many", 32)]:
                turn, total, ids = bench.request(size, name, 0, "prefix")
                self.assertEqual(total, n)
                page = {"kind": "path", "rows": [[x] for x in ids], "next": 5}
                self.assertTrue(bench.check(frame(page), name, turn, total, ids)["matches"])
                del page["next"]
                with self.assertRaises(ValueError):
                    bench.check(frame(page), name, turn, total, ids)
                turn, _, _ = bench.request(size, name, 0, "contains_count")
                self.assertTrue(turn["count"])
                self.assertTrue(bench.check(frame({"kind": "count", "rows": [[n]]}),
                                            name, turn, total, ids)["matches"])
                with self.assertRaises(ValueError):
                    bench.check(frame({"kind": "count", "rows": [[n+1]]}), name, turn, total, ids)

    def test_reject_wrong_scope_and_unexpected_rows(self):
        for method in ["bm25", "contains"]:
            task = bench.request(200, "in_small", 1, method)
            kind = "search" if method == "bm25" else "path"
            with self.assertRaises(ValueError):
                bench.check(frame({"kind": kind, "rows": [["project:wide/item000032.md"]]}),
                            "in_small", *task)


if __name__ == "__main__":
    unittest.main()
