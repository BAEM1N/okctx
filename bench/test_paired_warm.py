import contextlib
import io
import sqlite3
import tempfile
import unittest
from pathlib import Path

if __package__:
    from . import paired_warm as w
else:
    import paired_warm as w


class Estimates(unittest.TestCase):
    def test_break_even(self):
        self.assertEqual(w.break_even(10.1, 5), 3)
        self.assertEqual(w.break_even(-1, 5), 0)
        self.assertIsNone(w.break_even(1, 0))
        self.assertIsNone(w.break_even(1, -2))

    def test_costs_use_paired_differences(self):
        def run(watch, common, focus):
            return {k: dict(ms=ms, cpu_ms=ms, rss_kib=1, db_bytes=2) for k, ms in
                    zip(("watch", "bm25_common", "focus_hit"), (watch, common, focus), strict=True)}
        rows = [
            dict(base=run(a, 5, 4), new=run(b, 3, 1))
            for a, b in [(1, 4), (50, 58), (92, 93)]
        ]
        estimates = w.costs(rows, [dict(phase="process", case="bm25_common",
                                      paired={"median_new_minus_base_ms": -1})])
        self.assertEqual(estimates["cumulative_ms"]["watch"]["new_minus_base_ms"]["median"], 3)
        self.assertEqual(estimates["estimates"][0]["requests"], 3)
        self.assertEqual(estimates["estimates"][0]["including_first"], 2)

    def test_revision_ineligibility(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache = root / "new" / "cache"
            cache.mkdir(parents=True)
            db = sqlite3.connect(cache / "search.sqlite3")
            try:
                db.executescript("""
                  CREATE TABLE bundles_v2(checked, revision);
                  INSERT INTO bundles_v2 VALUES(1,2);
                  CREATE TABLE prepared_terms_v1(revision INTEGER,packed BLOB);
                  INSERT INTO prepared_terms_v1 VALUES(1,zeroblob(34));
                """)
                db.commit()
                info = w.snapshot(root, "new")
                self.assertEqual((info["terms"], info["eligible"], info["posting_bytes"]), (1, 0, 34))
                db.execute("UPDATE prepared_terms_v1 SET revision=2")
                db.commit()
                self.assertEqual(w.snapshot(root, "new")["eligible"], 1)
                db.execute("UPDATE prepared_terms_v1 SET packed=zeroblob(4194305)")
                db.commit()
                with self.assertRaises(ValueError):
                    w.snapshot(root, "new")
            finally:
                db.close()

    def test_reject_nonempty_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            sentry = Path(tmp) / "sentinel"
            sentry.write_text("unchanged", encoding="utf-8")
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                w.main(["--binary", "/bin/true", "--out", tmp])
            self.assertEqual(sentry.read_text(encoding="utf-8"), "unchanged")


if __name__ == "__main__":
    unittest.main()
