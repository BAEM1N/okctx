"""Offline integrity checks for the paired QA protocol."""

import tempfile
import unittest
from pathlib import Path

from paired_answers import reuse
from paired_report import compare, report, rows, verify, write


class PairedReportTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.answers = [
            {
                "digest": f"{i:064x}",
                "case": min(i, 1),
                "article": min(i, 1),
                "model": "deepseek-v4.1-flash-eco",
                "em": int(i < 2),
                "char_f1": float(i < 2),
                "seconds": 0.1,
                "input": 5,
                "cache_read": 2,
                "cache_write": 1,
                "output": 2 + i,
                "total": 10 + i,
            }
            for i in range(3)
        ]
        self.arms = [
            {
                "case": self.answers[i]["case"],
                "method": name,
                "digest": self.answers[i]["digest"],
                "rank": int(i < 2),
                "ms": 10,
            }
            for name, pair in (("gated_v2", (0, 1)), ("gemma_auto", (0, 2)))
            for i in pair
        ]
        write(self.root / "unique.csv", self.answers)
        write(self.root / "pairing.csv", self.arms)

    def test_deduplication_and_reuse(self):
        report(self.root, self.root, draws=100)
        totals = next(rows(self.root / "calls.csv"))
        self.assertEqual(
            (totals["n"], totals["evaluations"], totals["total"]), ("3", "4", "33")
        )
        delta = next(rows(self.root / "contrasts.csv"))
        self.assertEqual(
            (delta["same_input"], delta["em_pp"], delta["tokens_per_question"]),
            ("1", "50.0", "-0.5"),
        )
        dest = self.root / "seed.csv"
        jobs = {
            a["digest"]: (a["case"], {"article": a["article"]}, [])
            for a in self.answers
        }
        reuse(self.root, dest, jobs)
        reuse(self.root, dest, jobs)
        self.assertEqual(list(rows(dest)), list(rows(self.root / "unique.csv")))
        jobs.pop(self.answers[0]["digest"])
        with self.assertRaises(ValueError):
            reuse(self.root, dest, jobs)

        selected = self.root / "selected.csv"
        reuse(self.root, selected, jobs, matching=True)
        reuse(self.root, selected, jobs, matching=True)
        self.assertEqual({r["digest"] for r in rows(selected)}, set(jobs))
        with self.assertRaises(ValueError):
            reuse(self.root, self.root / "empty.csv", {}, matching=True)
        first = next(iter(jobs))
        jobs[first] = (999, {"article": 1}, [])
        with self.assertRaises(ValueError):
            reuse(self.root, selected, jobs, matching=True)

    def test_article_is_the_resampling_unit(self):
        arms, _ = verify(self.root)
        for a in arms.values():
            for item in a.values():
                item["article"] = 99
        d = compare("a", "b", arms["gated_v2"], arms["gemma_auto"], 100)
        self.assertEqual(d["em_pp_lo"], 50)
        self.assertEqual(d["em_pp_hi"], 50)

    def test_reject_corrupt_usage_and_unpaired_cases(self):
        for field, value in [
            ("total", 99),
            ("char_f1", 2),
            ("model", "other"),
            ("article", 7),
            ("seconds", "nan"),
        ]:
            with self.subTest(field=field):
                bad = self.answers.copy()
                bad[2] = dict(bad[2], **{field: value})
                write(self.root / "unique.csv", bad)
                with self.assertRaises(ValueError):
                    verify(self.root)
        write(self.root / "unique.csv", self.answers)
        for bad in [self.arms[1:], self.arms + [self.arms[0]], self.arms[:-1]]:
            write(self.root / "pairing.csv", bad)
            with self.assertRaises(ValueError):
                verify(self.root)


if __name__ == "__main__":
    unittest.main()
