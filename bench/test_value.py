import unittest
from decimal import Decimal

from paired_value import estimate


def sample(name, tokens, calls):
    return dict(
        method=name,
        n=3,
        articles=2,
        calls=calls,
        em=2,
        hit3=3,
        total=tokens,
        input=tokens - 6,
        cache_read=2,
        cache_write=1,
        output=3,
        failed=0,
    )


class JudgeValue(unittest.TestCase):
    def setUp(self):
        self.rows = [sample("base", 50, 0), sample("a", 30, 2), sample("b", 37, 1)]
        self.rates = list(map(Decimal, ["2", "0.1", "4", "10"]))

    def compare(self, calls=3, charge="0.000080"):
        return estimate(
            self.rows, "base", ["a", "b"], self.rates, calls, Decimal(charge)
        )

    def test_only_charge_the_pool_once(self):
        a, b, both = self.compare()
        self.assertEqual(a["judge_meter_usd"], "")
        self.assertEqual(b["net_saved_usd"], "")
        self.assertEqual(a["break_even_usd_per_call"], "0.000020000000")
        self.assertEqual(both["generation_tokens_delta"], -33)
        self.assertEqual(both["net_saved_usd"], "-0.0000140000")
        self.assertEqual(both["reference_generation_usd"], "0.0002444000")

    def test_more_generation_spend_cannot_break_even(self):
        self.rows[2] = sample("b", 65, 1)
        _, b, _ = self.compare()
        self.assertEqual(b["break_even_usd_per_call"], "")
        only = estimate(self.rows, "base", ["b"], self.rates, 1, Decimal(0))
        self.assertEqual(len(only), 1)
        self.assertEqual(only[0]["net_saved_usd"], "-0.0000300000")

    def test_reject_mismatched_populations_and_charges(self):
        for bad in ["NaN", "-0.005", "Infinity"]:
            with self.assertRaises(ValueError):
                self.compare(charge=bad)
        with self.assertRaises(ValueError):
            self.compare(calls=4)
        for key, value in [
            ("n", 4),
            ("articles", 3),
            ("total", 9),
            ("failed", 1),
            ("method", "a"),
        ]:
            with self.subTest(key=key):
                self.rows[2] = sample("b", 37, 1) | {key: value}
                with self.assertRaises(ValueError):
                    self.compare()
